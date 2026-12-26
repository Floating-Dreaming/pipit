#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

extern crate pipit_platform as pipit_platform_windows;

mod benchmark;
mod bundled_plugins;
mod cli;
mod commands;
mod content_search;
mod context_actions;
mod demo_data;
mod dynamic_query;
mod file_index;
pub use pipit_catalog::frecency;
mod ime_log;
mod perf_monitor;
mod plugin_packages;
mod plugin_pages;
mod plugin_runtime;
mod plugins;
mod qrcode_view;
mod quicklinks;
mod scopes;
mod search_history;
mod source_hints;
pub use pipit_catalog::search_text;
mod session;
mod settings;
mod theme;
mod tray_menu;
mod windows_metrics;

use pipit_devtools_core::{calculator, devtools, transform_tools, units};

use std::{
    cell::RefCell,
    collections::HashMap,
    env,
    error::Error,
    path::{Path, PathBuf},
    process::Command,
    process::ExitCode,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use benchmark::{QueryTiming, Recorder};
use cli::{Cli, ParseOutcome, PluginSubcommand};
use commands::{
    Action, AppEntry, Catalog, ClipboardEntry, FileEntry, ProcessEntry, SearchResult, WindowEntry,
    WindowLayout,
};
use context_actions::{
    ActionPagePlan, CONTEXT_ACTION_STALE_MESSAGE, ContextActionChoice, ContextActionSnapshot,
    HostContextTarget,
};
use dynamic_query::{
    DYNAMIC_QUERY_DEBOUNCE, DynamicQueryCache, DynamicQueryCacheKey, DynamicQueryDebounce,
    DynamicQueryDecision, DynamicQueryMode, DynamicQueryRequest, PendingDynamicQuery,
    decide_dynamic_query,
};
use frecency::Frecency;
use ime_log::{ImeCommitLog, ImeCommitRecord};
use pipit_platform_windows::{
    GlobalHotkey, HotkeyCapture, HotkeyCaptureEvent, HotkeyPlatform, HotkeyRegistrationError,
    HotkeySpec, hotkey_label, hotkey_label_for, hotkey_modifier_hint, hotkey_presets_for,
    start_hotkey_capture,
};
use pipit_protocol::detail::{DetailBlock, DynamicActionSpec, DynamicDetail, DynamicDetailAction};
use pipit_protocol::view::{
    LauncherPageBlock, PLUGIN_DYNAMIC_DETAIL_PAGE_KIND, SettingsSnapshot as BaseSettingsSnapshot,
};
use pipit_ui::{
    LauncherActivationHandle, LauncherHandle, LauncherItem, LauncherPage, LauncherWindow,
    PageActionItem, PageDiffLineItem, PageRowItem, SettingsHotkeyPreset, SettingsHotkeySnapshot,
    SettingsInstalledPluginItem, SettingsPluginItem, SettingsPluginSettingItem,
    SettingsPriorityItem, SettingsQuickLinkItem, SettingsRestorableBundledPlugin,
    SettingsScopeItem, SettingsSnapshot, SettingsSuggestionsState, SettingsThemeItem,
    SettingsWebSearchState, UiAction, UiEvent,
};
use plugins::{BuiltinPluginId, builtin_plugins};
use quicklinks::QuickLink;
use settings::{AppSettings, DisplayMode, LaunchBehavior};
use slint::{Timer, TimerMode};
use theme::ColorMode;

const SLINT_VERSION: &str = "1.19.1";

struct BenchmarkProgress {
    target_samples: u32,
    completed_samples: u32,
    pending_injection_at: Option<Instant>,
}

enum SearchBackend {
    Demo(Vec<LauncherItem>),
    Commands(Box<Catalog>),
}

struct AppState {
    backend: SearchBackend,
    current_results: Vec<SearchResult>,
    full_results: Vec<SearchResult>,
    scope_registry: scopes::ScopeRegistry,
    active_scope_id: String,
    visible_primary_scope_ids: Vec<String>,
    visible_sub_scope_ids: Vec<String>,
    more_scopes: HashMap<u64, String>,
    source_hints: HashMap<u64, String>,
    action_options: Vec<ActionOption>,
    action_panel: Option<ActionPanelState>,
    query: String,
    active_tool: Option<ToolQueryContext>,
    selected_key: Option<u64>,
    status_hint: String,
    frecency: Frecency,
    search_history: search_history::SearchHistory,
    settings: AppSettings,
    perf: perf_monitor::PerfMonitor,
    hotkey_guard: Option<GlobalHotkey>,
    hotkey_warning: Option<String>,
    hotkey_capture: Option<HotkeyCapture>,
    scope_hotkeys_guards: HashMap<String, GlobalHotkey>,
    activation_handle: LauncherActivationHandle,
    content_generation: Arc<AtomicU64>,
    content_cancel: Arc<AtomicBool>,
    clipboard_watcher: Option<pipit_platform_windows::ClipboardWatcher>,
    clipboard_entries: Vec<ClipboardEntry>,
    clipboard_sequence: u64,
    clipboard_persist: bool,
    started_at: Instant,
    ime_log: Option<ImeCommitLog>,
    ime_sequence: u64,
    recorder: Option<Rc<RefCell<Recorder>>>,
    benchmark: Option<BenchmarkProgress>,
    runtime_error: Option<String>,
    active_page: Option<ActivePage>,
    installed_plugins: Vec<plugin_packages::InstalledPlugin>,
    bundled_warning: Option<String>,
    plugin_settings_cache: plugin_packages::PluginSettingsCache,
    plugin_runtime: plugin_runtime::PluginRuntimeManager,
    plugin_service: plugin_runtime::PluginServiceHandle,
    dynamic_plugin_owner: Option<Arc<plugin_packages::InstalledPlugin>>,
    dynamic_plugin_scope_id: String,
    dynamic_plugin_query: String,
    dynamic_plugin_items: Vec<pipit_protocol::rpc::DynamicPluginItem>,
    dynamic_plugin_error: Option<String>,
    plugin_query_generation: u64,
    dynamic_query_debounce: DynamicQueryDebounce,
    dynamic_query_cache: DynamicQueryCache,
    dynamic_query_timer: Option<Timer>,
    last_theme_key: String,
    idle_reap_timer: Option<Timer>,
    full_results_query: String,
    content_hit_count: usize,
    content_hits: Vec<SearchResult>,
    last_file_refresh: Option<Instant>,
    file_refresh_in_flight: Arc<AtomicBool>,
    volatile_refresh_in_flight: Arc<AtomicBool>,
}

#[derive(Clone, Debug)]
enum ActivePage {
    Json {
        status: String,
        output_is_error: bool,
    },
    Diff {
        diff_lines: Vec<PageDiffLineItem>,
        added: usize,
        removed: usize,
        output: String,
        status: String,
        output_is_error: bool,
    },
    Clipboard {
        filter: String,
        selected: Option<u64>,
        status: String,
    },
    Windows {
        filter: String,
        selected: Option<u64>,
        status: String,
    },
    PluginList {
        plugin_id: String,
        page_id: String,
        filter: String,
        selected: Option<u64>,
        status: String,
    },
    PluginDetail {
        plugin_id: String,
        page_id: String,
        status: String,
    },
    DynamicDetail {
        plugin_id: String,
        plugin_name: String,
        result_key: u64,
        resolved_scope_id: String,
        raw_scope_id: String,
        query: String,
        detail: DynamicDetail,
        actions: Vec<DynamicDetailAction>,
        status: String,
    },
}

#[derive(Clone)]
struct ActionOption {
    ui: UiAction,
    kind: ActionKind,
}

#[derive(Clone)]
enum ActionKind {
    Primary(Action),
    Secondary(Action),
    Context(Box<ContextActionSnapshot>),
    PageNext,
    PageBack,
}

#[derive(Clone)]
struct ActionPanelState {
    result_key: u64,
    target: Option<HostContextTarget>,
    all_options: Vec<ActionOption>,
    page: usize,
}

#[derive(Clone, Debug)]
struct ToolQueryContext {
    prefix: String,
    label: String,
    previous_query: String,
    previous_scope_id: String,
}

/// 以尾随空白结尾的 `FillQuery` 表示“进入工具并等待参数”的导航 token。
fn tool_prefix_label(prefix: &str) -> Option<&str> {
    let label = prefix.trim_end();
    (!label.is_empty() && label.len() < prefix.len()).then_some(label)
}

struct PluginQueryResponse {
    query: String,
    items: Vec<pipit_protocol::rpc::DynamicPluginItem>,
    error: Option<String>,
}

fn accept_plugin_query_result(
    current_request_id: u64,
    request_id: u64,
    cached_query: &mut String,
    cached_items: &mut Vec<pipit_protocol::rpc::DynamicPluginItem>,
    cached_error: &mut Option<String>,
    response: PluginQueryResponse,
) -> bool {
    if current_request_id != request_id {
        return false;
    }
    *cached_query = response.query;
    *cached_items = response.items;
    *cached_error = response.error;
    true
}

struct PluginQueryAcceptContext<'a> {
    current_generation: u64,
    request_id: u64,
    owner_matches: bool,
    current_resolved_scope_id: &'a str,
    event_plugin_id: &'a str,
    event_raw_scope_id: &'a str,
    event_query: &'a str,
    event_items: Vec<pipit_protocol::rpc::DynamicPluginItem>,
    event_error: Option<String>,
}

/// Accepts a `PluginQueryFinished` event and writes successful results that
/// belong to the current dynamic snapshot into the session cache.
fn accept_and_cache_plugin_query(
    cache: &mut DynamicQueryCache,
    cached_query: &mut String,
    cached_items: &mut Vec<pipit_protocol::rpc::DynamicPluginItem>,
    cached_error: &mut Option<String>,
    context: PluginQueryAcceptContext<'_>,
    now: Instant,
) -> bool {
    let expected_scope_id = format!("{}:{}", context.event_plugin_id, context.event_raw_scope_id);
    let matches_current = context.owner_matches
        && context.current_resolved_scope_id == expected_scope_id
        && cached_query == context.event_query;
    let accepted = accept_plugin_query_result(
        context.current_generation,
        context.request_id,
        cached_query,
        cached_items,
        cached_error,
        PluginQueryResponse {
            query: context.event_query.to_owned(),
            items: context.event_items,
            error: context.event_error,
        },
    );
    if accepted && cached_error.is_none() && matches_current {
        cache.insert(
            DynamicQueryCacheKey::new(
                context.event_plugin_id.to_owned(),
                context.event_raw_scope_id.to_owned(),
                context.event_query.to_owned(),
            ),
            cached_items.clone(),
            now,
        );
    }
    accepted
}

/// Disjoint mutable view of the dynamic query fields of `AppState`, so the
/// cleanup paths can be shared and unit-tested without a Slint window.
struct DynamicQueryFieldsMut<'a> {
    owner: &'a mut Option<Arc<plugin_packages::InstalledPlugin>>,
    resolved_scope_id: &'a mut String,
    query: &'a mut String,
    items: &'a mut Vec<pipit_protocol::rpc::DynamicPluginItem>,
    error: &'a mut Option<String>,
    generation: &'a mut u64,
    debounce: &'a mut DynamicQueryDebounce,
    cache: &'a mut DynamicQueryCache,
    timer: &'a Option<Timer>,
}

fn dynamic_query_fields(state: &mut AppState) -> DynamicQueryFieldsMut<'_> {
    DynamicQueryFieldsMut {
        owner: &mut state.dynamic_plugin_owner,
        resolved_scope_id: &mut state.dynamic_plugin_scope_id,
        query: &mut state.dynamic_plugin_query,
        items: &mut state.dynamic_plugin_items,
        error: &mut state.dynamic_plugin_error,
        generation: &mut state.plugin_query_generation,
        debounce: &mut state.dynamic_query_debounce,
        cache: &mut state.dynamic_query_cache,
        timer: &state.dynamic_query_timer,
    }
}

impl DynamicQueryFieldsMut<'_> {
    fn stop_timer(&self) {
        if let Some(timer) = self.timer {
            timer.stop();
        }
    }

    fn cancel_pending(&mut self) -> Option<PendingDynamicQuery> {
        let pending = self.debounce.cancel();
        if pending.is_some() {
            self.stop_timer();
        }
        pending
    }

    /// Clears the current dynamic snapshot and invalidates in-flight results
    /// while keeping the session cache (used when leaving a dynamic scope).
    fn reset_snapshot(&mut self) {
        self.debounce.cancel();
        self.stop_timer();
        *self.owner = None;
        *self.generation = (*self.generation).wrapping_add(1);
        self.resolved_scope_id.clear();
        self.query.clear();
        self.items.clear();
        *self.error = None;
    }

    /// Clears the dynamic snapshot, pending debounce and session cache.
    fn clear_session(&mut self) {
        self.cache.clear();
        self.reset_snapshot();
    }

    /// Prepares an explicit retry for `request`: removes the cached entry so
    /// the next submit cannot reuse a stale result, cancels any pending
    /// debounce, clears the visible snapshot and invalidates in-flight
    /// responses. The caller submits the query immediately afterwards.
    fn prepare_retry(&mut self, request: &DynamicQueryRequest) {
        self.cache.remove(&request.cache_key());
        self.cancel_pending();
        *self.resolved_scope_id = request.resolved_scope_id.clone();
        *self.query = request.query.clone();
        self.items.clear();
        *self.error = None;
        *self.generation = (*self.generation).wrapping_add(1);
    }
}

fn submit_dynamic_plugin_query(
    state: &mut AppState,
    plugin: &Arc<plugin_packages::InstalledPlugin>,
    raw_scope_id: String,
    query: String,
) {
    let request_id = state.plugin_service.query(
        Arc::clone(plugin),
        state.plugin_settings_cache.clone(),
        raw_scope_id,
        query,
        20,
    );
    // Request ids are allocated monotonically by `plugin_service.query`, so
    // assigning the new id invalidates every older in-flight response.
    state.plugin_query_generation = request_id;
}

fn arm_dynamic_query_debounce(state: &mut AppState, owner: &Rc<RefCell<AppState>>) {
    let Some(token) = state.dynamic_query_debounce.pending_token() else {
        return;
    };
    let weak_state = Rc::downgrade(owner);
    let timer = state.dynamic_query_timer.get_or_insert_with(Timer::default);
    timer.start(TimerMode::SingleShot, DYNAMIC_QUERY_DEBOUNCE, move || {
        if let Some(state) = weak_state.upgrade() {
            let mut state_ref = state.borrow_mut();
            fire_dynamic_query_debounce(&mut state_ref, token);
        }
    });
}

fn fire_dynamic_query_debounce(state: &mut AppState, token: u64) {
    let Some(pending) = state.dynamic_query_debounce.pending().cloned() else {
        return;
    };
    if state.dynamic_plugin_scope_id != pending.request.resolved_scope_id
        || state.dynamic_plugin_query != pending.request.query
    {
        return;
    }
    let Some(request) = state
        .dynamic_query_debounce
        .take_if_current(token, &pending.request)
    else {
        return;
    };
    let Some(plugin) = state
        .dynamic_plugin_owner
        .as_ref()
        .filter(|plugin| plugin.package.id == request.plugin_id)
        .map(Arc::clone)
    else {
        return;
    };
    submit_dynamic_plugin_query(state, &plugin, request.raw_scope_id, request.query);
}

fn status_for_state(state: &AppState) -> String {
    match &state.active_tool {
        Some(tool) => format!("{} · 输入参数后 Enter · Backspace 退出", tool.label),
        None => state.status_hint.clone(),
    }
}

fn apply_plain_query(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, query: &str) {
    {
        let mut state_ref = state.borrow_mut();
        state_ref.active_tool = None;
        state_ref.query = query.to_owned();
    }
    view.set_active_tool("", "");
    view.set_query_with_cursor(query, query.len());
}

fn dismiss_active_tool(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) -> bool {
    let previous_query = {
        let mut state_ref = state.borrow_mut();
        let Some(context) = state_ref.active_tool.take() else {
            return false;
        };
        let previous_query = context.previous_query;
        state_ref.query = previous_query.clone();
        state_ref.active_scope_id = context.previous_scope_id;
        state_ref.selected_key = None;
        previous_query
    };
    view.set_active_tool("", "");
    view.set_query_with_cursor(&previous_query, previous_query.len());
    true
}

fn enter_tool_token(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    prefix: &str,
    label: &str,
) {
    {
        let mut state_ref = state.borrow_mut();
        let previous_query = std::mem::take(&mut state_ref.query);
        let previous_scope_id = std::mem::replace(&mut state_ref.active_scope_id, "all".to_owned());
        state_ref.query = prefix.to_owned();
        state_ref.content_cancel.store(true, Ordering::Relaxed);
        state_ref.selected_key = None;
        state_ref.active_tool = Some(ToolQueryContext {
            prefix: prefix.to_owned(),
            label: label.to_owned(),
            previous_query,
            previous_scope_id,
        });
    }
    view.set_active_tool(prefix, label);
    view.set_query_with_cursor("", 0);
    refresh_current_view(view, state);
    let status = status_for_state(&state.borrow());
    view.set_status(&status);
    view.request_redraw();
}

fn main() -> ExitCode {
    let main_started_at = Instant::now();
    match run(main_started_at) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pipit: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(main_started_at: Instant) -> Result<(), Box<dyn Error>> {
    let cli = match cli::parse(env::args().skip(1)).map_err(invalid_input)? {
        ParseOutcome::Help => {
            print!("{}", cli::HELP);
            return Ok(());
        }
        ParseOutcome::Version => {
            println!(
                "pipit {} (Slint {SLINT_VERSION})",
                env!("CARGO_PKG_VERSION")
            );
            return Ok(());
        }
        ParseOutcome::Plugin(subcmd) => {
            return run_plugin_cli(subcmd).map_err(|msg| invalid_input(msg).into());
        }
        ParseOutcome::Run(cli) => cli,
    };

    let recorder = create_recorder(&cli)?;
    let demo_mode = cli.items > 0 || cli.benchmark_dir.is_some();
    let frecency = Frecency::load_from(
        pipit_platform_windows::paths::current().map(|paths| paths.frecency_file()),
    );
    let search_history = search_history::SearchHistory::load();
    let settings = if demo_mode {
        AppSettings::default()
    } else {
        AppSettings::load()
    };
    if !demo_mode {
        quicklinks::QuickLinks::load().ensure_file_exists();
        let _ = file_index::ensure_folders_file();
    }
    record_memory(&recorder, "before_backend")?;

    let view = if demo_mode {
        LauncherWindow::new()?
    } else {
        LauncherWindow::new_product()?
    };
    let bundled_warning = if demo_mode {
        None
    } else {
        let report = bundled_plugins::sync_bundled_plugins();
        let warning = report.warning_message();
        if let Some(warning) = &warning {
            eprintln!("pipit: {warning}");
        }
        warning
    };
    let installed_plugins = if demo_mode {
        Vec::new()
    } else {
        plugin_packages::load_installed()
    };
    view.set_single_click_open(settings.single_click_open);
    view.set_hide_on_focus_lost(settings.hide_on_focus_lost);
    view.set_preserve_session(settings.preserve_session);
    view.set_compact_mode(settings.display_mode == DisplayMode::Compact);
    {
        let palette = theme::resolve_theme(
            settings.color_mode,
            settings.liquid_glass,
            settings.frosted,
            settings.shadow,
            &settings.active_theme,
            &installed_plugins,
            pipit_platform_windows::system_uses_light_theme(),
        );
        view.apply_theme(&palette);
    }
    record_startup(&recorder, "component_created", main_started_at);
    record_memory(&recorder, "after_component_created")?;

    let plugin_settings_cache = plugin_packages::build_settings_cache(&installed_plugins);
    let mut plugin_runtime = plugin_runtime::PluginRuntimeManager::new();
    plugin_runtime.reload(&installed_plugins);
    let plugin_ui = view.plugin_handle();
    let plugin_service = plugin_runtime::PluginServiceHandle::start(move |event| match event {
        plugin_runtime::PluginServiceEvent::QueryFinished {
            request_id,
            plugin_id,
            scope_id,
            query,
            result,
        } => {
            let (items, error) = match result {
                Ok(items) => (items, None),
                Err(error) => (Vec::new(), Some(error)),
            };
            plugin_ui.report(UiEvent::PluginQueryFinished {
                request_id,
                plugin_id,
                scope_id,
                query,
                items,
                error,
            });
        }
        plugin_runtime::PluginServiceEvent::ActionFinished {
            request_id,
            plugin_id,
            result,
        } => {
            let (outcome, error) = match result {
                Ok(outcome) => (Some(outcome), None),
                Err(error) => (None, Some(error)),
            };
            plugin_ui.report(UiEvent::PluginActionFinished {
                request_id,
                plugin_id,
                outcome,
                error,
            });
        }
    });
    let initial_tray_items = tray_menu::build_tray_quick_items(&settings, &installed_plugins);
    view.set_tray_quick_items(&initial_tray_items);
    let (backend, mut rows, mut current_results, initial_status) = if demo_mode {
        let items = demo_data::generate(cli.items);
        let status = format!("{} 条演示结果 · 用于基准测试", items.len());
        (
            SearchBackend::Demo(items.clone()),
            items,
            Vec::new(),
            status,
        )
    } else {
        let mut catalog = Catalog::new();
        #[cfg(target_os = "macos")]
        catalog.use_macos_commands();
        catalog.set_clipboard_page_enabled(settings.plugins.clipboard_page);
        catalog.set_installed_plugins_with_cache(installed_plugins.clone(), &plugin_settings_cache);
        let results = catalog.home_suggestions_with_settings(&frecency, &settings);
        let rows = rows_for_results(&results, "", settings.suggestions.limit);
        (
            SearchBackend::Commands(Box::new(catalog)),
            rows,
            results,
            format!("{} 唤起 · Esc 隐藏", hotkey_label(settings.hotkey)),
        )
    };
    let mut initial_selection = demo_data::selected_key(&rows, None);
    let mut initial_query = String::new();
    if let Some(query) = &cli.initial_query {
        let (searched_rows, searched_results) =
            search_backend(&backend, &frecency, &search_history, &settings, query);
        rows = searched_rows;
        current_results = searched_results;
        initial_selection = demo_data::selected_key(&rows, None);
        initial_query = query.clone();
    }
    view.set_query(&initial_query);
    view.set_rows(rows, initial_selection);
    view.set_status(&initial_status);
    record_startup(&recorder, "model_loaded", main_started_at);
    record_memory(&recorder, "after_model_loaded")?;

    let activation_handle = view.activation_handle();
    let ime_log = cli
        .ime_log
        .as_deref()
        .map(ImeCommitLog::create)
        .transpose()?;
    let initial_scopes = scopes::ScopeRegistry::build_with_cache(
        &installed_plugins,
        &settings,
        &plugin_settings_cache,
    );
    let initial_query_key = initial_query.trim().to_owned();
    let state = Rc::new(RefCell::new(AppState {
        backend,
        current_results: current_results.clone(),
        full_results: current_results,
        scope_registry: initial_scopes,
        active_scope_id: "all".to_owned(),
        visible_primary_scope_ids: Vec::new(),
        visible_sub_scope_ids: Vec::new(),
        more_scopes: HashMap::new(),
        source_hints: HashMap::new(),
        action_options: Vec::new(),
        action_panel: None,
        query: initial_query,
        active_tool: None,
        selected_key: initial_selection,
        status_hint: initial_status,
        frecency,
        search_history,
        settings,
        perf: perf_monitor::PerfMonitor::new(),
        hotkey_guard: None,
        hotkey_warning: None,
        hotkey_capture: None,
        scope_hotkeys_guards: HashMap::new(),
        activation_handle,
        content_generation: Arc::new(AtomicU64::new(0)),
        content_cancel: Arc::new(AtomicBool::new(false)),
        clipboard_watcher: None,
        clipboard_entries: Vec::new(),
        clipboard_sequence: 0,
        clipboard_persist: false,
        started_at: main_started_at,
        ime_log,
        ime_sequence: 0,
        recorder: recorder.clone(),
        benchmark: recorder.as_ref().map(|_| BenchmarkProgress {
            target_samples: cli.samples,
            completed_samples: 0,
            pending_injection_at: None,
        }),
        runtime_error: None,
        active_page: None,
        installed_plugins,
        bundled_warning,
        plugin_settings_cache,
        plugin_runtime,
        plugin_service,
        dynamic_plugin_owner: None,
        dynamic_plugin_scope_id: String::new(),
        dynamic_plugin_query: String::new(),
        dynamic_plugin_items: Vec::new(),
        dynamic_plugin_error: None,
        plugin_query_generation: 0,
        dynamic_query_debounce: DynamicQueryDebounce::default(),
        dynamic_query_cache: DynamicQueryCache::new(),
        dynamic_query_timer: None,
        last_theme_key: String::new(),
        idle_reap_timer: None,
        full_results_query: initial_query_key,
        content_hit_count: 0,
        content_hits: Vec::new(),
        last_file_refresh: None,
        file_refresh_in_flight: Arc::new(AtomicBool::new(false)),
        volatile_refresh_in_flight: Arc::new(AtomicBool::new(false)),
    }));

    let weak_view = view.downgrade();
    let handler_state = Rc::clone(&state);
    view.set_event_handler(move |event| {
        handle_ui_event(&weak_view, &handler_state, event);
    });
    ensure_idle_reap_timer(&state);

    let _instance_guard =
        if !demo_mode && cli.auto_close_ms.is_none() && cli.initial_query.is_none() {
            let activation = view.activation_handle();
            match pipit_platform_windows::acquire_single_instance(move || activation.show()) {
                Ok(pipit_platform_windows::InstanceAcquisition::Primary(guard)) => Some(guard),
                Ok(pipit_platform_windows::InstanceAcquisition::AlreadyRunning) => {
                    if let Err(error) = pipit_platform_windows::signal_existing_instance() {
                        eprintln!("pipit: unable to wake existing instance: {error}");
                    }
                    return Ok(());
                }
                Err(error) => {
                    eprintln!("pipit: single-instance guard unavailable: {error}");
                    None
                }
            }
        } else {
            None
        };

    if !demo_mode {
        let (want_clipboard, want_persist) = {
            let state = state.borrow();
            (
                state.settings.plugins.clipboard,
                state.settings.plugins.clipboard_persist,
            )
        };
        // A stale data file must never opt a Mac user back into clipboard monitoring.
        let has_store = !cfg!(target_os = "macos")
            && !pipit_platform_windows::load_clipboard_store().is_empty();
        if want_clipboard || has_store {
            let persist = want_persist || has_store;
            state.borrow_mut().settings.plugins.clipboard = true;
            state.borrow_mut().settings.plugins.clipboard_persist = persist;
            enable_clipboard(&view, &state, persist, false);
        }
    }

    if !demo_mode && cli.auto_close_ms.is_none() && cli.initial_query.is_none() {
        let desired_hotkey = state.borrow().settings.hotkey;
        let platform = HotkeyPlatform::current();
        let desired_label = hotkey_label_for(platform, desired_hotkey);
        let registration = match pipit_platform_windows::capability_status(
            pipit_platform_windows::Capability::GlobalHotkey,
        ) {
            pipit_platform_windows::CapabilityStatus::Available => {
                let activation = view.activation_handle();
                register_startup_hotkey(desired_hotkey, move |spec| {
                    pipit_platform_windows::register_spec(spec, move || activation.toggle())
                })
            }
            pipit_platform_windows::CapabilityStatus::RequiresPermission(reason)
            | pipit_platform_windows::CapabilityStatus::Unavailable(reason) => {
                Err(HotkeyRegistrationError::backend(reason))
            }
        };
        match registration {
            Ok(hotkey) => {
                let status = format!("{} 唤起 · Esc 隐藏", hotkey.shortcut());
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.hotkey_guard = Some(hotkey);
                    state_ref.hotkey_warning = None;
                    state_ref.status_hint = status.clone();
                }
                view.set_status(&status);
                persist_hotkey_migration(&state);
            }
            Err(error) => {
                let message = error.user_message(platform, &desired_label);
                eprintln!("pipit: global hotkey unavailable: {message}");
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.hotkey_guard = None;
                    state_ref.hotkey_warning = Some(message);
                    state_ref.status_hint = "热键不可用 · 仅窗口模式".to_owned();
                }
                view.set_status("热键不可用 · 仅窗口模式");
            }
        }
        let _ = rebuild_scopes_and_hotkeys(&state, true);
    }

    if !demo_mode {
        state.borrow_mut().status_hint = "启动中 · 正在载入应用和文件".to_owned();
        view.set_status("启动中 · 正在载入应用和文件");
    }

    if !demo_mode {
        let (scan_apps, scan_files, file_in_flight) = {
            let mut s = state.borrow_mut();
            let scan_apps = s.settings.plugins.apps;
            let scan_files = s.settings.plugins.files;
            if scan_files {
                s.last_file_refresh = Some(Instant::now());
                s.file_refresh_in_flight.store(true, Ordering::Relaxed);
            }
            (scan_apps, scan_files, Arc::clone(&s.file_refresh_in_flight))
        };
        let files_handle = view.files_handle();
        if let Err(error) = std::thread::Builder::new()
            .name("pipit-file-index".to_owned())
            .spawn(move || {
                if scan_apps {
                    let apps = pipit_platform_windows::scan_installed_apps(2_000)
                        .into_iter()
                        .enumerate()
                        .filter_map(|(index, app)| {
                            let parsed = app
                                .key
                                .strip_prefix("app-")
                                .and_then(|hex| u64::from_str_radix(hex, 16).ok())?;
                            let key = parsed | (1_u64 << 63);
                            Some(pipit_ui::FileHit {
                                id: key,
                                name: app.name,
                                path: app.path.to_string_lossy().into_owned(),
                                group: app.group,
                                is_directory: false,
                                is_app: true,
                                icon: (index < if cfg!(target_os = "macos") { 512 } else { 64 })
                                    .then(|| icon_from_path(&app.path, key))
                                    .flatten(),
                            })
                        })
                        .collect::<Vec<_>>();
                    files_handle.report(apps);
                }

                if scan_files {
                    let files = file_index::scan_common_files(3_000)
                        .into_iter()
                        .enumerate()
                        .map(|(index, file)| pipit_ui::FileHit {
                            id: file.id,
                            name: file.name,
                            path: file.path.to_string_lossy().into_owned(),
                            group: file.group,
                            is_directory: file.is_directory,
                            is_app: false,
                            icon: (index < 24)
                                .then(|| icon_from_path(&file.path, file.id))
                                .flatten(),
                        })
                        .collect::<Vec<_>>();
                    files_handle.report(files);
                    file_in_flight.store(false, Ordering::Relaxed);
                }
                files_handle.report_finished();
            })
        {
            state
                .borrow()
                .file_refresh_in_flight
                .store(false, Ordering::Relaxed);
            eprintln!("pipit: unable to start background file index: {error}");
        }
    }

    if cli.hidden && !demo_mode {
        record_memory(&recorder, "before_hidden_loop")?;
    } else {
        record_memory(&recorder, "before_show")?;
        view.show()?;
        if cli.open_actions {
            view.open_actions_for_selection();
            if let Some(index) = cli.initial_action {
                view.move_action_selection(index as i32);
            }
        }
        record_startup(&recorder, "show_returned", main_started_at);
        record_memory(&recorder, "shown_before_event_loop")?;

        view.request_redraw();
        record_startup(&recorder, "redraw_requested", main_started_at);
    }

    let run_result = {
        let _timers = if let Some(recorder) = &recorder {
            (
                Some(setup_benchmark_timers(
                    &view,
                    &state,
                    Rc::clone(recorder),
                    &cli,
                    main_started_at,
                )),
                None,
            )
        } else {
            (
                None,
                cli.auto_close_ms
                    .and_then(|delay_ms| schedule_auto_close(&view, delay_ms)),
            )
        };

        view.run().map_err(|error| error.to_string())
    };
    {
        let mut s = state.borrow_mut();
        s.hotkey_guard.take();
        s.scope_hotkeys_guards.clear();
        s.idle_reap_timer.take();
        s.plugin_service.shutdown();
    }

    if let Some(recorder) = &recorder {
        recorder.borrow_mut().record_memory("after_event_loop")?;
    }
    let runtime_error = state.borrow_mut().runtime_error.take();

    drop(view);
    drop(state);

    if let Some(recorder) = &recorder {
        recorder
            .borrow_mut()
            .record_memory("after_component_drop")?;
        recorder.borrow().write()?;
    }

    if let Some(error) = runtime_error {
        return Err(error.into());
    }
    run_result.map_err(|error| error.into())
}

fn create_recorder(cli: &Cli) -> Result<Option<Rc<RefCell<Recorder>>>, Box<dyn Error>> {
    cli.benchmark_dir
        .as_deref()
        .map(|directory| {
            Recorder::new(directory, cli.items, cli.samples, cli.idle_ms)
                .map(|recorder| Rc::new(RefCell::new(recorder)))
        })
        .transpose()
        .map_err(Into::into)
}

fn record_memory(
    recorder: &Option<Rc<RefCell<Recorder>>>,
    phase: &'static str,
) -> Result<(), String> {
    if let Some(recorder) = recorder {
        recorder.borrow_mut().record_memory(phase)?;
    }
    Ok(())
}

fn record_startup(recorder: &Option<Rc<RefCell<Recorder>>>, phase: &'static str, from: Instant) {
    if let Some(recorder) = recorder {
        recorder
            .borrow_mut()
            .record_startup(phase, duration_micros(from.elapsed()));
    }
}

fn schedule_auto_close(view: &LauncherWindow, delay_ms: u64) -> Option<Rc<Timer>> {
    let weak_view = view.downgrade();
    let timer = Rc::new(Timer::default());
    timer.start(
        TimerMode::SingleShot,
        Duration::from_millis(delay_ms),
        move || {
            if let Some(view) = weak_view.upgrade()
                && let Err(error) = view.hide()
            {
                eprintln!("pipit: failed to hide window: {error}");
            }
            let _ = slint::quit_event_loop();
        },
    );
    Some(timer)
}

struct BenchmarkTimers {
    _visible: Rc<Timer>,
    _warmup: Rc<Timer>,
    _idle: Rc<Timer>,
    _update: Rc<Timer>,
}

fn setup_benchmark_timers(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    recorder: Rc<RefCell<Recorder>>,
    cli: &Cli,
    main_started_at: Instant,
) -> BenchmarkTimers {
    let visible_timer = Rc::new(Timer::default());
    let warmup_timer = Rc::new(Timer::default());
    let idle_timer = Rc::new(Timer::default());
    let update_timer = Rc::new(Timer::default());

    let weak_view = view.downgrade();
    let visible_state = Rc::clone(state);
    let visible_recorder = Rc::clone(&recorder);
    let warmup_for_visible = Rc::clone(&warmup_timer);
    let idle_for_visible = Rc::clone(&idle_timer);
    let update_for_idle = Rc::clone(&update_timer);
    let idle_ms = cli.idle_ms;
    visible_timer.start(
        TimerMode::SingleShot,
        Duration::from_millis(50),
        move || {
            if let Err(error) = visible_recorder
                .borrow_mut()
                .record_memory("visible_after_event_loop")
            {
                visible_state.borrow_mut().runtime_error = Some(error);
                let _ = slint::quit_event_loop();
                return;
            }
            visible_recorder.borrow_mut().record_startup(
                "visible_event_loop_probe",
                duration_micros(main_started_at.elapsed()),
            );

            warmup_for_visible.start(
                TimerMode::SingleShot,
                Duration::from_millis(1_000),
                warmup_callback(
                    weak_view.clone(),
                    Rc::clone(&visible_state),
                    Rc::clone(&visible_recorder),
                    Rc::clone(&update_for_idle),
                    Rc::clone(&idle_for_visible),
                    idle_ms,
                ),
            );
        },
    );

    BenchmarkTimers {
        _visible: visible_timer,
        _warmup: warmup_timer,
        _idle: idle_timer,
        _update: update_timer,
    }
}

fn warmup_callback(
    weak_view: LauncherHandle,
    state: Rc<RefCell<AppState>>,
    recorder: Rc<RefCell<Recorder>>,
    update_timer: Rc<Timer>,
    idle_timer: Rc<Timer>,
    idle_ms: u64,
) -> impl FnMut() + 'static {
    let mut payload = Some((weak_view, state, recorder, update_timer, idle_timer));
    move || {
        let Some((weak_view, state, recorder, update_timer, idle_timer)) = payload.take() else {
            return;
        };
        if let Err(error) = recorder.borrow_mut().record_memory("visible_warm") {
            state.borrow_mut().runtime_error = Some(error);
            let _ = slint::quit_event_loop();
            return;
        }
        idle_timer.start(
            TimerMode::SingleShot,
            Duration::from_millis(idle_ms.max(1)),
            idle_callback(weak_view, state, recorder, update_timer),
        );
    }
}

fn idle_callback(
    weak_view: LauncherHandle,
    state: Rc<RefCell<AppState>>,
    recorder: Rc<RefCell<Recorder>>,
    update_timer: Rc<Timer>,
) -> impl FnMut() + 'static {
    let mut payload = Some((weak_view, state, recorder, update_timer));
    move || {
        let Some((weak_view, state, recorder, update_timer)) = payload.take() else {
            return;
        };
        if let Err(error) = recorder.borrow_mut().record_memory("visible_idle_end") {
            state.borrow_mut().runtime_error = Some(error);
            let _ = slint::quit_event_loop();
            return;
        }
        start_query_sweep(weak_view, state, recorder, update_timer);
    }
}

fn start_query_sweep(
    weak_view: LauncherHandle,
    state: Rc<RefCell<AppState>>,
    recorder: Rc<RefCell<Recorder>>,
    update_timer: Rc<Timer>,
) {
    let weak_update_timer = Rc::downgrade(&update_timer);
    let timer_view = weak_view.clone();
    let timer_state = Rc::clone(&state);
    let timer_recorder = Rc::clone(&recorder);

    update_timer.start(TimerMode::Repeated, Duration::from_millis(4), move || {
        let Some(view) = timer_view.upgrade() else {
            return;
        };
        let (query, target) = {
            let mut state = timer_state.borrow_mut();
            let Some(progress) = state.benchmark.as_mut() else {
                return;
            };
            if progress.completed_samples >= progress.target_samples {
                (None, progress.target_samples)
            } else {
                let query = demo_data::benchmark_queries()[progress.completed_samples as usize % 8];
                progress.pending_injection_at = Some(Instant::now());
                (Some(query), progress.target_samples)
            }
        };

        if let Some(query) = query {
            view.commit_query_for_benchmark(query);
        }

        let completed_now = timer_state
            .borrow()
            .benchmark
            .as_ref()
            .map_or(target, |progress| progress.completed_samples);
        if completed_now < target {
            return;
        }

        if let Some(timer) = weak_update_timer.upgrade() {
            timer.stop();
        }
        if let Err(error) = timer_recorder
            .borrow_mut()
            .record_memory("after_query_sweep")
        {
            timer_state.borrow_mut().runtime_error = Some(error);
            let _ = slint::quit_event_loop();
            return;
        }

        if let Err(error) = view.hide() {
            timer_state.borrow_mut().runtime_error = Some(error.to_string());
            let _ = slint::quit_event_loop();
            return;
        }
        if let Err(error) = timer_recorder
            .borrow_mut()
            .record_memory("hidden_immediately")
        {
            timer_state.borrow_mut().runtime_error = Some(error);
        }
        let _ = slint::quit_event_loop();
    });
}

fn handle_ui_event(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>, event: UiEvent) {
    match event {
        UiEvent::QueryEdited { text, at } => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let state_owner = Rc::clone(state);
            let mut state = state.borrow_mut();
            invalidate_action_panel(Some(&view), &mut state);
            let pending_injection_at = state
                .benchmark
                .as_mut()
                .and_then(|progress| progress.pending_injection_at.take());

            state.ime_sequence += 1;
            if let Some(log) = &state.ime_log {
                let sequence = state.ime_sequence;
                log.record(ImeCommitRecord {
                    sequence,
                    monotonic_micros: duration_micros(
                        at.saturating_duration_since(state.started_at),
                    ),
                    utf8_bytes: text.len(),
                    char_count: text.chars().count(),
                });
            }

            state.query = text.clone();
            if let Some(prefix) = state
                .active_tool
                .as_ref()
                .map(|context| context.prefix.clone())
                && !text.starts_with(&prefix)
            {
                state.active_tool = None;
                view.set_active_tool("", "");
            }
            // Cancel any in-flight file content search whenever query changes.
            state.content_cancel.store(true, Ordering::Relaxed);
            let tool_active = state.active_tool.is_some();
            let explicit_content = if tool_active {
                None
            } else {
                content_search::parse_content_query(&text).map(str::to_owned)
            };
            let resolved = if tool_active {
                scopes::ResolvedQuery {
                    scope_id: "all".to_owned(),
                    effective_query: text.clone(),
                    inline_triggered: false,
                }
            } else {
                state
                    .scope_registry
                    .parse_scoped_query(&text, &state.active_scope_id)
            };
            if !text.trim().is_empty() {
                schedule_volatile_refresh_if_needed(&view, &mut state);
            }
            let is_explicit_content = explicit_content.is_some();
            if is_explicit_content {
                // Leaving for the content-search view must drop any pending
                // dynamic debounce and snapshot so an old timer cannot fire a
                // stale dynamic query while the content view is showing.
                dynamic_query_fields(&mut state).reset_snapshot();
                let needle = explicit_content.unwrap_or_else(|| resolved.effective_query.clone());
                let next_gen = state.content_generation.fetch_add(1, Ordering::Relaxed) + 1;
                let cancel_flag = Arc::new(AtomicBool::new(false));
                state.content_cancel = Arc::clone(&cancel_flag);
                state.content_hit_count = 0;
                state.content_hits.clear();
                if state.full_results_query != needle {
                    let (_, base_results) = search_backend_with_home(
                        &state.backend,
                        &state.frecency,
                        &state.search_history,
                        &state.settings,
                        &needle,
                        false,
                    );
                    state.full_results = base_results;
                    state.full_results_query = needle.clone();
                }
                let placeholder = content_search_placeholder(&needle);
                let rows = vec![placeholder.item.clone()];
                let selected_key = Some(placeholder.item.id);
                state.selected_key = selected_key;
                state.current_results = vec![placeholder];
                state.more_scopes.clear();
                state.source_hints.clear();
                let count_overrides = scope_count_overrides(&state, &needle, None);
                let primary_chips = state.scope_registry.primary_chips_with_overrides(
                    &state.full_results,
                    "files:content",
                    &count_overrides,
                    state.settings.hide_empty_tabs,
                );
                state.visible_primary_scope_ids =
                    primary_chips.iter().map(|c| c.key.clone()).collect();
                let sub_chips = state.scope_registry.sub_scope_chips_with_overrides(
                    &state.full_results,
                    "files:content",
                    &count_overrides,
                    state.settings.hide_empty_tabs,
                );
                state.visible_sub_scope_ids = sub_chips.iter().map(|c| c.key.clone()).collect();
                let scope_placeholder = state
                    .scope_registry
                    .get("files:content")
                    .map_or(scopes::DEFAULT_PLACEHOLDER, |s| s.placeholder.as_str())
                    .to_owned();
                let active_label = state.scope_registry.display_label("files:content");
                let too_short = needle.chars().count() < 2;
                let files_handle = view.files_handle();
                if !too_short && state.settings.plugins.files {
                    spawn_content_search_worker(files_handle, next_gen, cancel_flag, needle);
                }
                view.set_scope_state(&active_label, &scope_placeholder, primary_chips, sub_chips);
                view.set_rows(rows, selected_key);
                view.set_status(if too_short {
                    "文件内容搜索 · 请至少输入 2 个字符"
                } else {
                    "文件内容搜索 · 正在后台检索文本与代码…"
                });
                view.request_redraw();
                return;
            }
            let query_started = Instant::now();
            let show_home = text.trim().is_empty() && state.active_scope_id == "all";
            let (rows, current_results, primary_chips, sub_chips, active_label, scope_placeholder) =
                compute_scoped_view(
                    &mut state,
                    &text,
                    &resolved,
                    show_home,
                    false,
                    DynamicQueryMode::Debounced,
                );
            arm_dynamic_query_debounce(&mut state, &state_owner);
            let matched_rows = rows.iter().filter(|row| !row.is_header).count();
            // Always default selection to the first selectable item when query changes so Enter opens it directly.
            let selected_key = default_selection_for_rows(&rows, &state.source_hints);
            state.selected_key = selected_key;
            state.current_results = current_results;
            if scope_needs_content_scan(&resolved.scope_id)
                && state.settings.plugins.files
                && resolved.effective_query.chars().count() >= 2
            {
                let next_gen = state.content_generation.fetch_add(1, Ordering::Relaxed) + 1;
                let cancel_flag = Arc::new(AtomicBool::new(false));
                state.content_cancel = Arc::clone(&cancel_flag);
                state.content_hit_count = 0;
                state.content_hits.clear();
                spawn_content_search_worker(
                    view.files_handle(),
                    next_gen,
                    cancel_flag,
                    resolved.effective_query.clone(),
                );
            }
            state
                .perf
                .record_query(duration_micros(query_started.elapsed()));

            view.set_scope_state(&active_label, &scope_placeholder, primary_chips, sub_chips);
            view.set_rows(rows, selected_key);
            let status = status_for_state(&state);
            view.set_status(&status);
            let model_committed_at = Instant::now();
            view.request_redraw();
            let redraw_requested_at = Instant::now();

            let recorder = state.recorder.as_ref().cloned();
            if let (Some(injection_at), Some(progress), Some(recorder)) =
                (pending_injection_at, state.benchmark.as_mut(), recorder)
            {
                progress.completed_samples += 1;
                let sequence = progress.completed_samples;
                recorder.borrow_mut().record_query(
                    sequence,
                    QueryTiming {
                        injection_to_callback_us: duration_micros(
                            at.saturating_duration_since(injection_at),
                        ),
                        callback_to_model_commit_us: duration_micros(
                            model_committed_at.saturating_duration_since(at),
                        ),
                        injection_to_model_commit_us: duration_micros(
                            model_committed_at.saturating_duration_since(injection_at),
                        ),
                        injection_to_redraw_requested_us: duration_micros(
                            redraw_requested_at.saturating_duration_since(injection_at),
                        ),
                        matched_rows,
                    },
                );
            }
        }
        UiEvent::RowSelected(key) => {
            let had_panel = {
                let mut state_ref = state.borrow_mut();
                select_result_in_state(&mut state_ref, key)
            };
            if had_panel
                && let Some(view) = weak_view.upgrade()
                && view.is_actions_open()
            {
                view.close_actions();
            }
        }
        UiEvent::RowActivated(key) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            activate_row(&view, state, key);
        }
        UiEvent::RowClicked(key) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let target = {
                let state_ref = state.borrow();
                row_clicked_target(
                    key,
                    &state_ref.source_hints,
                    &state_ref.more_scopes,
                    &state_ref.current_results,
                    state_ref
                        .dynamic_plugin_owner
                        .as_ref()
                        .map(|plugin| plugin.package.id.as_str()),
                    &state_ref.dynamic_plugin_items,
                )
            };
            if target == RowClickedTarget::DynamicDetail {
                {
                    let mut state_ref = state.borrow_mut();
                    invalidate_action_panel(Some(&view), &mut state_ref);
                }
                let plugin_id = {
                    let state_ref = state.borrow();
                    state_ref
                        .current_results
                        .iter()
                        .find(|result| result.item.id == key)
                        .and_then(|result| result.plugin_id.clone())
                        .unwrap_or_default()
                };
                open_dynamic_detail(&view, state, &plugin_id, key);
                return;
            }
            activate_row(&view, state, key);
        }
        UiEvent::PageAction { key } => {
            if let Some(view) = weak_view.upgrade() {
                handle_page_action(&view, state, &key);
            }
        }
        UiEvent::PageFilterEdited(text) => {
            if let Some(view) = weak_view.upgrade() {
                handle_page_filter_edited(&view, state, &text);
            }
        }
        UiEvent::PageRowSelected(index) => {
            if let Some(view) = weak_view.upgrade() {
                handle_page_row_selected(&view, state, index);
            }
        }
        UiEvent::PageRowActivated(index) => {
            if let Some(view) = weak_view.upgrade() {
                handle_page_row_activated(&view, state, index);
            }
        }
        UiEvent::PageRowSecondaryActivated(index) => {
            if let Some(view) = weak_view.upgrade() {
                handle_page_row_secondary_activated(&view, state, index);
            }
        }
        UiEvent::PageMoveSelection(delta) => {
            if let Some(view) = weak_view.upgrade() {
                handle_page_move_selection(&view, state, delta);
            }
        }
        UiEvent::PageBlockCopy(index) => {
            if let Some(view) = weak_view.upgrade() {
                handle_page_block_copy(&view, state, index);
            }
        }
        UiEvent::PageClosed => {
            let mut state_ref = state.borrow_mut();
            let mut selected_key = state_ref.selected_key;
            restore_selection_after_page_close(&state_ref.active_page, &mut selected_key);
            state_ref.selected_key = selected_key;
            state_ref.active_page = None;
        }
        UiEvent::ScopeSelected(scope_key) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            select_scope(&view, state, &scope_key);
        }
        UiEvent::CycleScope(delta) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            cycle_visible_scope(&view, state, false, delta);
        }
        UiEvent::CyclePrimaryScope(delta) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            cycle_visible_scope(&view, state, true, delta);
        }
        UiEvent::ToolTokenDismissed => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            if dismiss_active_tool(&view, state) {
                refresh_current_view(&view, state);
                view.set_status("已退出当前工具 · 可继续搜索");
                view.request_redraw();
            }
        }
        UiEvent::EscapePressed => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            if dismiss_active_tool(&view, state) {
                refresh_current_view(&view, state);
                view.set_status("已退出当前工具 · 可继续搜索");
                view.request_redraw();
                return;
            }
            let reset_scope = {
                let mut state_ref = state.borrow_mut();
                if state_ref.active_scope_id != "all" {
                    state_ref.active_scope_id = "all".to_owned();
                    state_ref.content_cancel.store(true, Ordering::Relaxed);
                    true
                } else {
                    false
                }
            };
            if reset_scope {
                refresh_current_view(&view, state);
            } else {
                let _ = view.hide();
                #[cfg(windows)]
                {
                    let hwnd = pipit_platform_windows::last_foreground_window();
                    if hwnd != 0 && !pipit_platform_windows::foreground_is_lock_screen() {
                        pipit_platform_windows::activate_window(hwnd);
                    }
                }
            }
        }
        UiEvent::RowSecondaryActivated(key) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let (target, had_panel) = {
                let mut state = state.borrow_mut();
                if state.source_hints.contains_key(&key) {
                    return;
                }
                let target =
                    secondary_activation_target(&state.current_results, &state.source_hints, key);
                let had_panel = select_result_in_state(&mut state, key);
                (target, had_panel)
            };
            if should_close_action_overlay(had_panel, view.is_actions_open()) {
                view.close_actions();
            }
            match target {
                SecondaryActivationTarget::Result(Some(action)) => {
                    execute_secondary_action(action, &view, state, key);
                }
                SecondaryActivationTarget::Result(None) | SecondaryActivationTarget::SourceHint => {
                    view.set_status("此结果没有辅助动作");
                    view.request_redraw();
                }
            }
        }
        UiEvent::ActionsRequested => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let prepared = {
                let state_ref = state.borrow();
                state_ref.selected_key.and_then(|key| {
                    let result = state_ref
                        .current_results
                        .iter()
                        .find(|result| result.item.id == key)?;
                    let (target, context_choices) =
                        collect_context_choices_for_state(&state_ref, result);
                    let has_detail = result_is_dynamic_detail(&state_ref, result);
                    let all_options =
                        action_options_for_panel(result, &context_choices, has_detail);
                    let (page_options, plan) = paginated_action_options(&all_options, 0);
                    Some((key, target, all_options, page_options, plan.page))
                })
            };
            let Some((key, target, all_options, page_options, page)) = prepared else {
                {
                    let mut state_ref = state.borrow_mut();
                    clear_action_panel(&mut state_ref);
                }
                view.set_status("当前条目没有可用操作");
                view.request_redraw();
                return;
            };
            if page_options.is_empty() {
                {
                    let mut state_ref = state.borrow_mut();
                    clear_action_panel(&mut state_ref);
                }
                view.set_status("当前条目没有可用操作");
                view.request_redraw();
                return;
            }
            let ui_actions = page_options
                .iter()
                .map(|option| option.ui.clone())
                .collect();
            {
                let mut state_ref = state.borrow_mut();
                state_ref.action_options = page_options;
                state_ref.action_panel = Some(ActionPanelState {
                    result_key: key,
                    target,
                    all_options,
                    page,
                });
            }
            if view.set_actions(ui_actions) {
                view.set_status("操作 · ↑↓ 选择 · Enter 执行 · Esc 返回");
                view.request_redraw();
            } else {
                let mut state_ref = state.borrow_mut();
                clear_action_panel(&mut state_ref);
            }
        }
        UiEvent::ActionsDismissed => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            {
                let mut state_ref = state.borrow_mut();
                clear_action_panel(&mut state_ref);
            }
            let hint = status_for_state(&state.borrow());
            view.set_status(&hint);
            view.request_redraw();
        }
        UiEvent::ActionSelected(_) => {}
        UiEvent::ActionActivated(index) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let option = { state.borrow().action_options.get(index).cloned() };
            let Some(option) = option else {
                return;
            };
            if matches!(&option.kind, ActionKind::PageNext | ActionKind::PageBack) {
                let delta = if matches!(&option.kind, ActionKind::PageNext) {
                    1
                } else {
                    -1
                };
                if apply_action_panel_page(&view, state, delta) {
                    return;
                }
                {
                    let mut state_ref = state.borrow_mut();
                    clear_action_panel(&mut state_ref);
                }
                view.close_actions();
                view.set_status(CONTEXT_ACTION_STALE_MESSAGE);
                view.request_redraw();
                return;
            }
            if let ActionKind::Context(snapshot) = &option.kind {
                execute_context_action(snapshot, &view, state);
                return;
            }
            view.close_actions();
            {
                let mut state_ref = state.borrow_mut();
                clear_action_panel(&mut state_ref);
            }
            let (key, hint) = {
                let state_ref = state.borrow();
                (
                    state_ref.selected_key.unwrap_or(0),
                    status_for_state(&state_ref),
                )
            };
            view.set_status(&hint);
            match option.kind {
                ActionKind::Primary(action) => execute_action(action, &view, state, key),
                ActionKind::Secondary(action) => {
                    execute_secondary_action(action, &view, state, key)
                }
                ActionKind::Context(_) | ActionKind::PageNext | ActionKind::PageBack => {}
            }
        }
        UiEvent::ClipboardCaptured(text) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            if text.is_empty() {
                return;
            }
            let (rows, selected, hint) = {
                let mut state_ref = state.borrow_mut();
                if state_ref.clipboard_watcher.is_none() {
                    return;
                }
                state_ref.clipboard_sequence = state_ref.clipboard_sequence.saturating_add(1);
                let sequence = state_ref.clipboard_sequence;
                push_clipboard_entry(
                    &mut state_ref.clipboard_entries,
                    ClipboardEntry { sequence, text },
                );
                if state_ref.clipboard_persist {
                    let stored = state_ref
                        .clipboard_entries
                        .iter()
                        .map(|entry| pipit_platform_windows::StoredClipboardEntry {
                            text: entry.text.clone(),
                            captured_at: pipit_platform_windows::clipboard_store::now_unix(),
                        })
                        .collect::<Vec<_>>();
                    if let Err(e) = pipit_platform_windows::persist_clipboard_store(&stored) {
                        state_ref.status_hint = format!("历史仅保留在内存中，保存失败：{e}");
                    }
                }
                let entries = state_ref.clipboard_entries.clone();
                if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                    catalog.set_clipboard_entries(entries);
                }
                let query = state_ref.query.clone();
                let (rows, results) = search_backend(
                    &state_ref.backend,
                    &state_ref.frecency,
                    &state_ref.search_history,
                    &state_ref.settings,
                    &query,
                );
                let selected = demo_data::selected_key(&rows, state_ref.selected_key);
                state_ref.selected_key = selected;
                state_ref.current_results = results;
                state_ref.source_hints.clear();
                invalidate_action_panel(Some(&view), &mut state_ref);
                if let Some(ActivePage::Clipboard {
                    status: page_status,
                    ..
                }) = &mut state_ref.active_page
                {
                    page_status.clear();
                }
                let hint = status_for_state(&state_ref);
                (rows, selected, hint)
            };

            view.set_rows(rows, selected);
            view.set_status(&hint);
            view.request_redraw();
            if matches!(
                state.borrow().active_page,
                Some(ActivePage::Clipboard { .. })
            ) {
                refresh_page_dynamic(&view, state);
            }
        }
        UiEvent::FilesReady { files, finished } => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let (apps, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|file| file.is_app);
            {
                let mut state = state.borrow_mut();
                if finished {
                    state.status_hint = match (&state.clipboard_watcher, state.clipboard_persist) {
                        (Some(_), true) => "剪贴板历史已开启 · 加密保存".to_owned(),
                        (Some(_), false) => "剪贴板历史已开启 · 仅内存 · 退出清空".to_owned(),
                        (None, _) => {
                            format!("{} 唤起 · Esc 隐藏", hotkey_label(state.settings.hotkey))
                        }
                    };
                }
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    if !apps.is_empty() {
                        catalog.set_apps(
                            apps.into_iter()
                                .map(|app| AppEntry {
                                    id: app.id,
                                    name: app.name,
                                    path: app.path.into(),
                                    group: app.group,
                                    icon: app.icon,
                                })
                                .collect(),
                        );
                    }
                    if !files.is_empty() {
                        catalog.set_files(
                            files
                                .into_iter()
                                .map(|file| FileEntry {
                                    id: file.id,
                                    name: file.name,
                                    path: file.path.into(),
                                    group: file.group,
                                    is_directory: file.is_directory,
                                    icon: file.icon,
                                })
                                .collect(),
                        );
                    }
                }
                if state.query.trim().is_empty() {
                    state.selected_key = None;
                }
            }
            refresh_current_view(&view, state);
        }
        UiEvent::FilesAppended(files) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let files = files
                .into_iter()
                .map(|file| FileEntry {
                    id: file.id,
                    name: file.name,
                    path: file.path.into(),
                    group: file.group,
                    is_directory: file.is_directory,
                    icon: file.icon,
                })
                .collect::<Vec<_>>();
            if let SearchBackend::Commands(catalog) = &mut state.borrow_mut().backend {
                catalog.append_files(files);
            }
            if view.is_visible() {
                refresh_current_view(&view, state);
            }
        }
        UiEvent::WindowsReady(windows) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let entries = windows
                .into_iter()
                .map(|window| WindowEntry {
                    hwnd: window.hwnd,
                    title: window.title,
                    process_name: window.process_name,
                })
                .collect::<Vec<_>>();
            let page_open = {
                let mut state = state.borrow_mut();
                state
                    .volatile_refresh_in_flight
                    .store(false, Ordering::Relaxed);
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    catalog.set_windows(entries);
                }
                if let Some(ActivePage::Windows {
                    status: page_status,
                    ..
                }) = &mut state.active_page
                {
                    page_status.clear();
                    true
                } else {
                    false
                }
            };
            if view.is_visible() {
                if page_open {
                    refresh_page_dynamic(&view, state);
                } else {
                    refresh_current_view(&view, state);
                }
            }
        }
        UiEvent::ProcessesReady(processes) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let entries = processes
                .into_iter()
                .map(|process| ProcessEntry {
                    pid: process.pid,
                    name: process.name,
                })
                .collect::<Vec<_>>();
            {
                let mut state = state.borrow_mut();
                state
                    .volatile_refresh_in_flight
                    .store(false, Ordering::Relaxed);
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    catalog.set_processes(entries);
                }
            }
            if view.is_visible() {
                refresh_current_view(&view, state);
            }
        }
        UiEvent::ContentHitsReady { generation, hits } => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let current_gen = state.borrow().content_generation.load(Ordering::Relaxed);
            if generation != current_gen {
                return;
            }
            let (
                rows,
                selected_key,
                status,
                primary_chips,
                sub_chips,
                active_label,
                scope_placeholder,
            ) = {
                let mut state_ref = state.borrow_mut();
                let resolved = state_ref
                    .scope_registry
                    .parse_scoped_query(&state_ref.query, &state_ref.active_scope_id);
                let explicit_content =
                    content_search::parse_content_query(&state_ref.query).map(str::to_owned);
                let in_files_scope = scope_needs_content_scan(&resolved.scope_id);
                if explicit_content.is_none() && !in_files_scope {
                    return;
                }
                let active_scope_id = if explicit_content.is_some() {
                    "files:content"
                } else {
                    resolved.scope_id.as_str()
                };
                let hit_count = hits.len();
                let content_results = hits
                    .into_iter()
                    .map(|hit| {
                        let path_buf = PathBuf::from(&hit.path);
                        SearchResult {
                            item: LauncherItem {
                                id: hit.id,
                                title: hit.name,
                                subtitle: format!("第 {} 行 · {}", hit.line_number, hit.snippet),
                                description: format!("{}（第 {} 行）", hit.path, hit.line_number),
                                group: "文件内容".to_owned(),
                                icon_text: "文".to_owned(),
                                icon_kind: "content".to_owned(),
                                accent: 2,
                                shortcut: "打开".to_owned(),
                                icon: None,
                                is_header: false,
                            },
                            action: Action::OpenPath(path_buf),
                            plugin_id: None,
                            telemetry_id: None,
                            secondary_actions: Vec::new(),
                        }
                    })
                    .collect::<Vec<_>>();
                state_ref.content_hit_count = hit_count;
                invalidate_action_panel(Some(&view), &mut state_ref);
                state_ref.content_hits = content_results.clone();
                let needle = explicit_content
                    .clone()
                    .unwrap_or_else(|| resolved.effective_query.clone());
                let scoped_override = (active_scope_id == "files:content")
                    .then_some(("files:content", content_results.len()));
                let count_overrides = scope_count_overrides(&state_ref, &needle, scoped_override);
                let primary_chips = state_ref.scope_registry.primary_chips_with_overrides(
                    &state_ref.full_results,
                    active_scope_id,
                    &count_overrides,
                    state_ref.settings.hide_empty_tabs,
                );
                state_ref.visible_primary_scope_ids =
                    primary_chips.iter().map(|c| c.key.clone()).collect();
                let sub_chips = state_ref.scope_registry.sub_scope_chips_with_overrides(
                    &state_ref.full_results,
                    active_scope_id,
                    &count_overrides,
                    state_ref.settings.hide_empty_tabs,
                );
                state_ref.visible_sub_scope_ids = sub_chips.iter().map(|c| c.key.clone()).collect();
                let scope_placeholder = state_ref
                    .scope_registry
                    .get(active_scope_id)
                    .map_or(scopes::DEFAULT_PLACEHOLDER, |s| s.placeholder.as_str())
                    .to_owned();
                let active_label = if explicit_content.is_some() || active_scope_id != "all" {
                    state_ref.scope_registry.display_label(active_scope_id)
                } else {
                    String::new()
                };
                if explicit_content.is_some() && content_results.is_empty() {
                    let item = LauncherItem {
                        id: u64::MAX - 61,
                        title: "未找到匹配的文本内容".to_owned(),
                        subtitle: "仅扫描常用及自定义目录中的文本/代码文件（≤512 KiB）".to_owned(),
                        description: String::new(),
                        group: "文件内容".to_owned(),
                        icon_text: "文".to_owned(),
                        icon_kind: "content".to_owned(),
                        accent: 2,
                        shortcut: String::new(),
                        icon: None,
                        is_header: false,
                    };
                    let placeholder = SearchResult {
                        item: item.clone(),
                        action: Action::OpenSearchFoldersFile,
                        plugin_id: None,
                        telemetry_id: None,
                        secondary_actions: Vec::new(),
                    };
                    state_ref.current_results = vec![placeholder];
                    state_ref.more_scopes.clear();
                    state_ref.source_hints.clear();
                    state_ref.selected_key = Some(item.id);
                    (
                        vec![item],
                        Some(u64::MAX - 61),
                        "文件内容搜索 · 0 条匹配".to_owned(),
                        primary_chips,
                        sub_chips,
                        active_label,
                        scope_placeholder,
                    )
                } else {
                    let mut merged =
                        if explicit_content.is_some() || active_scope_id == "files:content" {
                            content_results
                        } else {
                            let mut combined = state_ref
                                .scope_registry
                                .filter_results(&state_ref.full_results, "files");
                            combined.extend(content_results);
                            combined
                        };
                    merged.truncate(state_ref.settings.results.limit);
                    let (rows, more_scopes) = rows_for_search_results(
                        &merged,
                        &state_ref.settings,
                        &state_ref.scope_registry,
                        active_scope_id,
                    );
                    let selected = first_selectable_key(&rows);
                    let merged_len = merged.len();
                    state_ref.current_results = merged;
                    state_ref.more_scopes = more_scopes;
                    state_ref.source_hints.clear();
                    state_ref.selected_key = selected;
                    let status = if explicit_content.is_some() {
                        format!("文件内容搜索 · 找到 {hit_count} 个文件")
                    } else {
                        format!("文件搜索 · 共 {merged_len} 项（含 {hit_count} 个内容匹配）")
                    };
                    (
                        rows,
                        selected,
                        status,
                        primary_chips,
                        sub_chips,
                        active_label,
                        scope_placeholder,
                    )
                }
            };
            view.set_scope_state(&active_label, &scope_placeholder, primary_chips, sub_chips);
            view.set_rows(rows, selected_key);
            view.set_status(&status);
            view.request_redraw();
        }
        UiEvent::PluginQueryFinished {
            request_id,
            plugin_id,
            scope_id,
            query,
            items,
            error,
        } => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let accepted = {
                let mut state_ref = state.borrow_mut();
                let AppState {
                    plugin_query_generation,
                    dynamic_plugin_owner,
                    dynamic_plugin_scope_id,
                    dynamic_plugin_query,
                    dynamic_plugin_items,
                    dynamic_plugin_error,
                    dynamic_query_cache,
                    ..
                } = &mut *state_ref;
                let owner_matches = dynamic_plugin_owner
                    .as_ref()
                    .is_some_and(|plugin| plugin.package.id == plugin_id);
                accept_and_cache_plugin_query(
                    dynamic_query_cache,
                    dynamic_plugin_query,
                    dynamic_plugin_items,
                    dynamic_plugin_error,
                    PluginQueryAcceptContext {
                        current_generation: *plugin_query_generation,
                        request_id,
                        owner_matches,
                        current_resolved_scope_id: dynamic_plugin_scope_id.as_str(),
                        event_plugin_id: &plugin_id,
                        event_raw_scope_id: &scope_id,
                        event_query: &query,
                        event_items: items,
                        event_error: error.clone(),
                    },
                    Instant::now(),
                )
            };
            if accepted {
                refresh_current_view(&view, state);
                if let Some(error) = error {
                    view.set_status(&format!("插件查询失败：{error}"));
                }
            }
        }
        UiEvent::PluginActionFinished {
            request_id: _,
            plugin_id: _,
            outcome,
            error,
        } => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            if let Some(error) = error {
                view.set_status(&format!("插件执行失败：{error}"));
            } else if let Some(outcome) = outcome {
                apply_plugin_action_outcome(&view, outcome);
            }
        }
        UiEvent::LauncherHidden => {
            let view = weak_view.upgrade();
            let mut state_ref = state.borrow_mut();
            state_ref.content_cancel.store(true, Ordering::Relaxed);
            invalidate_action_panel(view.as_ref(), &mut state_ref);
            state_ref.plugin_service.reap_idle();
            {
                let mut fields = dynamic_query_fields(&mut state_ref);
                if fields.cancel_pending().is_some() {
                    // Hiding cancels the pending debounce; reset the snapshot so
                    // the next show re-evaluates instead of staying empty.
                    fields.reset_snapshot();
                }
            }
            let windows_page_open =
                matches!(state_ref.active_page, Some(ActivePage::Windows { .. }));
            if session::should_clear_volatile_on_hide(windows_page_open)
                && let SearchBackend::Commands(catalog) = &mut state_ref.backend
            {
                catalog.clear_volatile();
            }
            if !state_ref.settings.preserve_session {
                state_ref.active_page = None;
                state_ref.active_tool = None;
                state_ref.query.clear();
                state_ref.active_scope_id = "all".to_owned();
                state_ref.visible_primary_scope_ids.clear();
                state_ref.visible_sub_scope_ids.clear();
                state_ref.full_results.clear();
                state_ref.full_results.shrink_to_fit();
                state_ref.full_results_query.clear();
                state_ref.current_results.clear();
                state_ref.current_results.shrink_to_fit();
                state_ref.more_scopes.clear();
                state_ref.source_hints.clear();
                state_ref.content_hit_count = 0;
                state_ref.content_hits.clear();
                dynamic_query_fields(&mut state_ref).clear_session();
            }
        }
        UiEvent::LauncherShown => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let (reset_tool, active_page_kind, should_refresh_files, file_in_flight) = {
                let mut state_ref = state.borrow_mut();
                let preserve = state_ref.settings.preserve_session;
                let reset_tool = if preserve {
                    false
                } else {
                    state_ref.active_page = None;
                    state_ref.active_scope_id = "all".to_owned();
                    let had_tool = state_ref.active_tool.take().is_some();
                    if had_tool {
                        state_ref.query.clear();
                    }
                    dynamic_query_fields(&mut state_ref).clear_session();
                    had_tool
                };
                let active_page_kind = match &state_ref.active_page {
                    Some(ActivePage::Windows { .. }) => Some("windows"),
                    Some(ActivePage::Clipboard { .. }) => Some("clipboard"),
                    Some(ActivePage::Json { .. }) => Some("json"),
                    Some(ActivePage::Diff { .. }) => Some("diff"),
                    Some(ActivePage::PluginList { .. }) => Some("plugin_list"),
                    Some(ActivePage::PluginDetail { .. }) => Some("plugin_detail"),
                    Some(ActivePage::DynamicDetail { .. }) => Some("plugin_dynamic_detail"),
                    None => None,
                };
                let now = Instant::now();
                let should_refresh_files = session::should_refresh_files(
                    state_ref.settings.plugins.files,
                    state_ref.file_refresh_in_flight.load(Ordering::Relaxed),
                    state_ref.last_file_refresh,
                    now,
                );
                if should_refresh_files {
                    state_ref.last_file_refresh = Some(now);
                    state_ref
                        .file_refresh_in_flight
                        .store(true, Ordering::Relaxed);
                }
                (
                    reset_tool,
                    active_page_kind,
                    should_refresh_files,
                    Arc::clone(&state_ref.file_refresh_in_flight),
                )
            };
            if reset_tool {
                view.set_active_tool("", "");
                view.set_query_with_cursor("", 0);
            }
            apply_current_theme(&view, state);
            match active_page_kind {
                Some("windows") => {
                    schedule_volatile_refresh_if_needed(&view, &mut state.borrow_mut());
                    refresh_page_dynamic(&view, state);
                }
                Some("clipboard") => {
                    refresh_page_dynamic(&view, state);
                }
                Some("json") | Some("diff") | Some("plugin_dynamic_detail") => {}
                _ => {
                    refresh_current_view(&view, state);
                }
            }
            if should_refresh_files {
                let files_handle = view.files_handle();
                let thread_in_flight = Arc::clone(&file_in_flight);
                if let Err(error) = std::thread::Builder::new()
                    .name("pipit-file-incremental".to_owned())
                    .spawn(move || {
                        let files = file_index::scan_common_files(3_000)
                            .into_iter()
                            .take(300)
                            .map(|file| pipit_ui::FileHit {
                                id: file.id,
                                name: file.name,
                                path: file.path.to_string_lossy().into_owned(),
                                group: file.group,
                                is_directory: file.is_directory,
                                is_app: false,
                                icon: None,
                            })
                            .collect::<Vec<_>>();
                        files_handle.report_appended(files);
                        thread_in_flight.store(false, Ordering::Relaxed);
                    })
                {
                    file_in_flight.store(false, Ordering::Relaxed);
                    eprintln!("pipit: unable to refresh file snapshot: {error}");
                }
            }
        }
        UiEvent::SettingsRequested => {
            if let Some(view) = weak_view.upgrade() {
                open_settings_window(&view, state);
            }
        }
        UiEvent::SettingsToggleSuggestion { key, enabled } => {
            if let Some(view) = weak_view.upgrade() {
                let mut changed = true;
                {
                    let mut state_ref = state.borrow_mut();
                    match key.as_str() {
                        "installed_apps" => state_ref.settings.suggestions.installed_apps = enabled,
                        "builtin_tools" => state_ref.settings.suggestions.builtin_tools = enabled,
                        "system_commands" => {
                            state_ref.settings.suggestions.system_commands = enabled
                        }
                        "folders" => state_ref.settings.suggestions.folders = enabled,
                        "pipit_commands" => state_ref.settings.suggestions.pipit_commands = enabled,
                        "recent_files" => state_ref.settings.suggestions.recent_files = enabled,
                        "clipboard" => state_ref.settings.suggestions.clipboard = enabled,
                        _ => changed = false,
                    }
                    if changed {
                        save_settings_with_feedback(&view, &state_ref.settings, "建议设置已保存");
                    }
                }
                if changed {
                    refresh_current_view(&view, state);
                    view.update_settings(build_settings_snapshot(&state.borrow()));
                }
            }
        }
        UiEvent::SettingsSetSuggestionLimit(limit) => {
            if let Some(view) = weak_view.upgrade() {
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.suggestions.limit = limit.clamp(
                        settings::MIN_SUGGESTION_LIMIT,
                        settings::MAX_SUGGESTION_LIMIT,
                    );
                    save_settings_with_feedback(&view, &state_ref.settings, "建议数量已更新");
                }
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsSetResultLimit(limit) => {
            if let Some(view) = weak_view.upgrade() {
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.results.limit =
                        limit.clamp(settings::MIN_RESULT_LIMIT, settings::MAX_RESULT_LIMIT);
                    save_settings_with_feedback(&view, &state_ref.settings, "搜索结果数量已更新");
                }
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsSetSectionLimit(limit) => {
            if let Some(view) = weak_view.upgrade() {
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.results.section_limit =
                        limit.clamp(settings::MIN_SECTION_LIMIT, settings::MAX_SECTION_LIMIT);
                    save_settings_with_feedback(&view, &state_ref.settings, "分类预览数量已更新");
                }
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsToggleBehavior { key, enabled } => {
            if let Some(view) = weak_view.upgrade() {
                match key.as_str() {
                    "single_click_open" => {
                        let mut state_ref = state.borrow_mut();
                        state_ref.settings.single_click_open = enabled;
                        view.set_single_click_open(enabled);
                        save_settings_with_feedback(
                            &view,
                            &state_ref.settings,
                            if enabled {
                                "已开启单击直接打开"
                            } else {
                                "已改为单击选中、双击或回车打开"
                            },
                        );
                    }
                    "hide_on_focus_lost" => {
                        let mut state_ref = state.borrow_mut();
                        state_ref.settings.hide_on_focus_lost = enabled;
                        view.set_hide_on_focus_lost(enabled);
                        save_settings_with_feedback(&view, &state_ref.settings, "失焦行为已保存");
                    }
                    "preserve_session" => {
                        let mut state_ref = state.borrow_mut();
                        state_ref.settings.preserve_session = enabled;
                        view.set_preserve_session(enabled);
                        save_settings_with_feedback(
                            &view,
                            &state_ref.settings,
                            if enabled {
                                "已开启隐藏后记忆输入与当前页面"
                            } else {
                                "已改为重新唤起时清空输入与页面"
                            },
                        );
                    }
                    "search_history" => {
                        {
                            let mut state_ref = state.borrow_mut();
                            state_ref.settings.search_history_enabled = enabled;
                            save_settings_with_feedback(
                                &view,
                                &state_ref.settings,
                                if enabled {
                                    "已开启搜索历史记录"
                                } else {
                                    "已暂停记录并隐藏搜索历史"
                                },
                            );
                        }
                        refresh_current_view(&view, state);
                    }
                    _ => {}
                }
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsSetDisplayMode(mode) => {
            if let Some(view) = weak_view.upgrade()
                && let Some(parsed) = DisplayMode::parse(&mode)
            {
                let mut state_ref = state.borrow_mut();
                state_ref.settings.display_mode = parsed;
                view.set_compact_mode(parsed == DisplayMode::Compact);
                save_settings_with_feedback(
                    &view,
                    &state_ref.settings,
                    if parsed == DisplayMode::Compact {
                        "已切换为单搜索框紧凑模式"
                    } else {
                        "已切换为搜索框+列表模式"
                    },
                );
                drop(state_ref);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsSetColorMode(mode) => {
            if let Some(view) = weak_view.upgrade()
                && let Some(parsed) = ColorMode::parse(&mode)
            {
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.color_mode = parsed;
                    save_settings_with_feedback(&view, &state_ref.settings, "配色模式已更新");
                }
                apply_current_theme(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsToggleLiquidGlass(enabled) => {
            if let Some(view) = weak_view.upgrade() {
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.liquid_glass = enabled;
                    save_settings_with_feedback(
                        &view,
                        &state_ref.settings,
                        if enabled {
                            "已开启 iOS 26 液态玻璃效果"
                        } else {
                            "已关闭液态玻璃效果"
                        },
                    );
                }
                apply_current_theme(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsToggleFrosted(enabled) => {
            if let Some(view) = weak_view.upgrade() {
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.frosted = enabled;
                    save_settings_with_feedback(
                        &view,
                        &state_ref.settings,
                        if enabled {
                            "已开启磨砂质感层"
                        } else {
                            "已关闭磨砂质感层"
                        },
                    );
                }
                apply_current_theme(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsToggleShadow(enabled) => {
            if let Some(view) = weak_view.upgrade() {
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.shadow = enabled;
                    save_settings_with_feedback(
                        &view,
                        &state_ref.settings,
                        if enabled {
                            "已开启面板投影"
                        } else {
                            "已关闭面板投影"
                        },
                    );
                }
                apply_current_theme(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsToggleAutoStart(enabled) => {
            if let Some(view) = weak_view.upgrade() {
                match pipit_platform_windows::set_auto_start_enabled(enabled) {
                    Ok(()) => view.set_settings_feedback(
                        if enabled {
                            "已开启开机自动启动"
                        } else {
                            "已关闭开机自动启动"
                        },
                        false,
                    ),
                    Err(error) => view.set_settings_feedback(&error, true),
                }
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsToggleTrayItem { id, enabled } => {
            if let Some(view) = weak_view.upgrade() {
                let tray_items = {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.tray_item_overrides.insert(id, enabled);
                    save_settings_with_feedback(&view, &state_ref.settings, "托盘快捷入口已更新");
                    tray_menu::build_tray_quick_items(
                        &state_ref.settings,
                        &state_ref.installed_plugins,
                    )
                };
                view.set_tray_quick_items(&tray_items);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::TrayQuickItemActivated(id) => {
            if let Some(view) = weak_view.upgrade() {
                activate_tray_quick_item(&view, state, &id);
            }
        }
        UiEvent::SettingsSelectTheme(theme_id) => {
            if let Some(view) = weak_view.upgrade() {
                let reenable_plugin = state
                    .borrow()
                    .installed_plugins
                    .iter()
                    .any(|p| p.package.id == theme_id && !p.enabled);
                if reenable_plugin {
                    let _ = plugin_packages::set_plugin_enabled(&theme_id, true);
                    reload_installed_plugins(&view, state);
                }
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.active_theme = theme_id;
                    save_settings_with_feedback(&view, &state_ref.settings, "主题已切换");
                }
                apply_current_theme(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsSetLaunchBehavior { target, behavior } => {
            if let Some(view) = weak_view.upgrade()
                && let Some(parsed) = LaunchBehavior::parse(&behavior)
            {
                let mut state_ref = state.borrow_mut();
                match target.as_str() {
                    "wechat" => state_ref.settings.wechat_launch_behavior = parsed,
                    "qq" => state_ref.settings.qq_launch_behavior = parsed,
                    "default" => state_ref.settings.default_launch_behavior = parsed,
                    _ => return,
                }
                save_settings_with_feedback(
                    &view,
                    &state_ref.settings,
                    if parsed == LaunchBehavior::FocusExisting {
                        "已设为优先切换已有窗口"
                    } else {
                        "已设为重新打开应用"
                    },
                );
                drop(state_ref);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsApplyHotkey(spec_text) => {
            if let Some(view) = weak_view.upgrade() {
                cancel_hotkey_recording(&view, state);
                apply_hotkey_setting(&view, state, &spec_text);
            }
        }
        UiEvent::SettingsStartHotkeyRecording => {
            if let Some(view) = weak_view.upgrade() {
                start_hotkey_recording(&view, state);
            }
        }
        UiEvent::SettingsCancelHotkeyRecording => {
            if let Some(view) = weak_view.upgrade() {
                cancel_hotkey_recording(&view, state);
            }
        }
        UiEvent::SettingsTogglePlugin { id, enabled } => {
            if let Some(view) = weak_view.upgrade() {
                toggle_plugin_setting(&view, state, &id, enabled);
            }
        }
        UiEvent::SettingsToggleClipboardPersist(enabled) => {
            if let Some(view) = weak_view.upgrade() {
                toggle_clipboard_persist_setting(&view, state, enabled);
            }
        }
        UiEvent::SettingsToggleClipboardPage(enabled) => {
            if let Some(view) = weak_view.upgrade() {
                let close_page = {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.plugins.clipboard_page = enabled;
                    save_settings_with_feedback(
                        &view,
                        &state_ref.settings,
                        if enabled {
                            "已启用剪贴板二级页面"
                        } else {
                            "已关闭剪贴板二级页面"
                        },
                    );
                    if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                        catalog.set_clipboard_page_enabled(enabled);
                    }
                    let should_close = !enabled
                        && matches!(state_ref.active_page, Some(ActivePage::Clipboard { .. }));
                    if should_close {
                        state_ref.active_page = None;
                    }
                    should_close
                };
                if close_page {
                    view.close_page();
                }
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsClearClipboard => {
            if let Some(view) = weak_view.upgrade() {
                clear_clipboard(&view, state);
                view.set_settings_feedback("已清空剪贴板历史", false);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsToggleWebEngine { key, enabled } => {
            if let Some(view) = weak_view.upgrade() {
                let mut changed = true;
                {
                    let mut state_ref = state.borrow_mut();
                    match key.as_str() {
                        "show_in_results" => {
                            state_ref.settings.web_search.show_in_results = enabled
                        }
                        "edge_bing" => state_ref.settings.web_search.edge_bing = enabled,
                        "google" => state_ref.settings.web_search.google = enabled,
                        "baidu" => state_ref.settings.web_search.baidu = enabled,
                        "github" => state_ref.settings.web_search.github = enabled,
                        "wiki" => state_ref.settings.web_search.wiki = enabled,
                        _ => changed = false,
                    }
                    if changed {
                        save_settings_with_feedback(
                            &view,
                            &state_ref.settings,
                            "网页搜索设置已保存",
                        );
                    }
                }
                if changed {
                    refresh_current_view(&view, state);
                    view.update_settings(build_settings_snapshot(&state.borrow()));
                }
            }
        }
        UiEvent::SettingsPickPluginPackage => {
            if let Some(view) = weak_view.upgrade() {
                let picker = view.settings_picker_handle();
                let _ = std::thread::Builder::new()
                    .name("pipit-pick-pkg".to_owned())
                    .spawn(move || {
                        if let Some(path) = pipit_platform_windows::pick_pipitpkg_file() {
                            picker.set_install_pkg_path(path.to_string_lossy().into_owned());
                        }
                    });
            }
        }
        UiEvent::LauncherShownWithScope(scope_id) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            view.set_active_tool("", "");
            let normalized = {
                let mut state_ref = state.borrow_mut();
                state_ref.active_page = None;
                state_ref.active_tool = None;
                state_ref.query.clear();
                let target = state_ref.scope_registry.normalize_scope_id(&scope_id);
                state_ref.active_scope_id = target.clone();
                target
            };
            apply_current_theme(&view, state);
            if normalized == "content" {
                handle_ui_event(
                    weak_view,
                    state,
                    UiEvent::QueryEdited {
                        text: String::new(),
                        at: Instant::now(),
                    },
                );
            } else {
                refresh_current_view(&view, state);
            }
        }
        UiEvent::SettingsInstallPluginPackage(path) => {
            if let Some(view) = weak_view.upgrade() {
                let trimmed = path.trim().trim_matches('"');
                if trimmed.is_empty() {
                    view.set_settings_feedback("请输入 .pipitpkg 插件包文件路径", true);
                    return;
                }
                match bundled_plugins::install_package_for_current_profile(std::path::Path::new(
                    trimmed,
                )) {
                    Ok(pkg) => {
                        reload_installed_plugins(&view, state);
                        sync_tray_items(&view, state);
                        view.clear_settings_inputs(false, false, true);
                        let scope_warnings = rebuild_scopes_and_hotkeys(state, true);
                        apply_current_theme(&view, state);
                        refresh_current_view(&view, state);
                        view.update_settings(build_settings_snapshot(&state.borrow()));
                        let feedback = if pkg.kind == plugin_packages::PluginKind::Theme {
                            format!(
                                "已安装主题插件 {} v{}，可在「外观」中切换",
                                pkg.name, pkg.version
                            )
                        } else {
                            format!("已安装插件 {} v{}", pkg.name, pkg.version)
                        };
                        let (feedback, is_error) =
                            match scope_hotkey_warnings_suffix(&scope_warnings) {
                                Some(warning) => (format!("{feedback}；{warning}"), true),
                                None => (feedback, false),
                            };
                        view.set_settings_feedback(&feedback, is_error);
                    }
                    Err(error) => view.set_settings_feedback(&error, true),
                }
            }
        }
        UiEvent::SettingsToggleThirdPartyPlugin { id, enabled } => {
            if let Some(view) = weak_view.upgrade() {
                match plugin_packages::set_plugin_enabled(&id, enabled) {
                    Ok(()) => {
                        reload_installed_plugins(&view, state);
                        sync_tray_items(&view, state);
                        let scope_warnings = rebuild_scopes_and_hotkeys(state, true);
                        apply_current_theme(&view, state);
                        refresh_current_view(&view, state);
                        view.update_settings(build_settings_snapshot(&state.borrow()));
                        let feedback = if enabled {
                            "已启用插件"
                        } else {
                            "已停用插件"
                        };
                        let (feedback, is_error) =
                            match scope_hotkey_warnings_suffix(&scope_warnings) {
                                Some(warning) => (format!("{feedback}；{warning}"), true),
                                None => (feedback.to_owned(), false),
                            };
                        view.set_settings_feedback(&feedback, is_error);
                    }
                    Err(error) => view.set_settings_feedback(&error, true),
                }
            }
        }
        UiEvent::SettingsUninstallThirdPartyPlugin(id) => {
            if let Some(view) = weak_view.upgrade() {
                let optional_name = state
                    .borrow()
                    .installed_plugins
                    .iter()
                    .find(|plugin| {
                        plugin.package.id == id
                            && plugin.bundled_policy
                                == Some(bundled_plugins::BundledPolicy::Optional)
                    })
                    .map(|plugin| plugin.package.name.clone());
                if let Some(name) = optional_name.as_deref()
                    && !pipit_platform_windows::confirm(
                        "卸载内置插件",
                        &optional_uninstall_confirmation_message(name),
                    )
                {
                    view.set_settings_feedback("已取消卸载内置插件", false);
                    return;
                }
                match bundled_plugins::uninstall_plugin_for_current_profile(&id) {
                    Ok(()) => {
                        {
                            let mut state_ref = state.borrow_mut();
                            state_ref.plugin_service.unload_plugin(id.clone(), true);
                            if state_ref.settings.active_theme == id {
                                state_ref.settings.active_theme = "builtin.default".to_owned();
                                let _ = state_ref.settings.save();
                            }
                        }
                        reload_installed_plugins(&view, state);
                        sync_tray_items(&view, state);
                        let scope_warnings = rebuild_scopes_and_hotkeys(state, true);
                        apply_current_theme(&view, state);
                        refresh_current_view(&view, state);
                        view.update_settings(build_settings_snapshot(&state.borrow()));
                        let base_feedback = match optional_name.as_deref() {
                            Some(name) => {
                                format!("已卸载内置插件「{name}」，可在插件中心底部恢复")
                            }
                            None => "插件已卸载".to_owned(),
                        };
                        let (feedback, is_error) =
                            match scope_hotkey_warnings_suffix(&scope_warnings) {
                                Some(warning) => (format!("{base_feedback}；{warning}"), true),
                                None => (base_feedback, false),
                            };
                        view.set_settings_feedback(&feedback, is_error);
                    }
                    Err(error) => view.set_settings_feedback(&error, true),
                }
            }
        }
        UiEvent::SettingsRestoreBundledPlugin { id } => {
            if let Some(view) = weak_view.upgrade() {
                match bundled_plugins::restore_optional_plugin_for_current_profile(&id) {
                    Ok(pkg) => {
                        reload_installed_plugins(&view, state);
                        sync_tray_items(&view, state);
                        let scope_warnings = rebuild_scopes_and_hotkeys(state, true);
                        apply_current_theme(&view, state);
                        refresh_current_view(&view, state);
                        view.update_settings(build_settings_snapshot(&state.borrow()));
                        let base_feedback = if pkg.settings.iter().any(|spec| spec.secret) {
                            format!(
                                "已恢复内置插件「{}」，请重新填写 AppKey 与 AppSecret",
                                pkg.name
                            )
                        } else {
                            format!("已恢复内置插件「{}」", pkg.name)
                        };
                        let (feedback, is_error) =
                            match scope_hotkey_warnings_suffix(&scope_warnings) {
                                Some(warning) => (format!("{base_feedback}；{warning}"), true),
                                None => (base_feedback, false),
                            };
                        view.set_settings_feedback(&feedback, is_error);
                    }
                    Err(error) => view.set_settings_feedback(&error, true),
                }
            }
        }
        UiEvent::SettingsSavePluginSetting {
            plugin_id,
            key,
            value,
        } => {
            if let Some(view) = weak_view.upgrade() {
                let package = state
                    .borrow()
                    .installed_plugins
                    .iter()
                    .find(|p| p.package.id == plugin_id)
                    .map(|p| p.package.clone());
                let Some(package) = package else {
                    view.set_settings_feedback("未找到对应的已安装插件", true);
                    return;
                };
                match plugin_packages::save_plugin_setting_for_package(&package, &key, &value) {
                    Ok(()) => {
                        reload_installed_plugins(&view, state);
                        state
                            .borrow_mut()
                            .plugin_runtime
                            .refresh_secret_keys(&plugin_id);
                        refresh_current_view(&view, state);
                        view.update_settings(build_settings_snapshot(&state.borrow()));
                        view.set_settings_feedback("插件配置已保存", false);
                    }
                    Err(error) => view.set_settings_feedback(&error, true),
                }
            }
        }
        UiEvent::SettingsPerfRefresh | UiEvent::PerfMonitorTick => {
            if let Some(view) = weak_view.upgrade() {
                push_perf_snapshot(&view, state);
            }
        }
        UiEvent::SettingsPerfReset => {
            if let Some(view) = weak_view.upgrade() {
                state.borrow_mut().perf.reset_stats();
                push_perf_snapshot(&view, state);
                view.set_settings_feedback("监控统计已重置", false);
            }
        }
        UiEvent::SettingsPerfReleaseIdleCaches => {
            if let Some(view) = weak_view.upgrade() {
                release_idle_caches(&view, state);
                push_perf_snapshot(&view, state);
                view.set_settings_feedback("已释放窗口/进程快照、历史图标与临时结果缓存", false);
            }
        }
        UiEvent::SettingsAddFolder(path) => {
            if let Some(view) = weak_view.upgrade() {
                match file_index::add_custom_folder(&path) {
                    Ok(_) => {
                        view.clear_settings_inputs(true, false, false);
                        view.update_settings(build_settings_snapshot(&state.borrow()));
                        start_file_index_refresh(&view);
                        view.set_settings_feedback("目录已添加并正在刷新索引", false);
                    }
                    Err(error) => view.set_settings_feedback(&error, true),
                }
            }
        }
        UiEvent::SettingsRemoveFolder(path) => {
            if let Some(view) = weak_view.upgrade() {
                match file_index::remove_custom_folder(&path) {
                    Ok(_) => {
                        view.update_settings(build_settings_snapshot(&state.borrow()));
                        start_file_index_refresh(&view);
                        view.set_settings_feedback("目录已移除并正在刷新索引", false);
                    }
                    Err(error) => view.set_settings_feedback(&error, true),
                }
            }
        }
        UiEvent::SettingsRefreshFileIndex => {
            if let Some(view) = weak_view.upgrade() {
                start_file_index_refresh(&view);
                view.set_settings_feedback("正在后台刷新文件索引…", false);
            }
        }
        UiEvent::SettingsToggleScopePinned { id, pinned } => {
            if let Some(view) = weak_view.upgrade() {
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.pinned_scopes.insert(id, pinned);
                    save_settings_with_feedback(
                        &view,
                        &state_ref.settings,
                        if pinned {
                            "已在搜索分类栏显示"
                        } else {
                            "已从搜索分类栏隐藏"
                        },
                    );
                }
                let _ = rebuild_scopes_and_hotkeys(state, false);
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsToggleHideEmptyTabs(enabled) => {
            if let Some(view) = weak_view.upgrade() {
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.hide_empty_tabs = enabled;
                    save_settings_with_feedback(
                        &view,
                        &state_ref.settings,
                        if enabled {
                            "已开启自动隐藏无结果分类 Tab"
                        } else {
                            "已显示所有已启用分类 Tab"
                        },
                    );
                }
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsToggleSourceHints(enabled) => {
            if let Some(view) = weak_view.upgrade() {
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.source_hints = enabled;
                    save_settings_with_feedback(
                        &view,
                        &state_ref.settings,
                        if enabled {
                            "已开启「在其他来源」提示"
                        } else {
                            "已关闭「在其他来源」提示"
                        },
                    );
                }
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsMoveScope { id, delta } => {
            if let Some(view) = weak_view.upgrade() {
                let moved = {
                    let mut state_ref = state.borrow_mut();
                    let mut order: Vec<String> = state_ref
                        .scope_registry
                        .configurable_primary_scopes()
                        .into_iter()
                        .map(|s| s.id.clone())
                        .collect();
                    if let Some(pos) = order.iter().position(|existing| existing == &id) {
                        let target = pos as isize + delta as isize;
                        if target >= 0 && (target as usize) < order.len() {
                            order.swap(pos, target as usize);
                            state_ref.settings.scope_order = order;
                            save_settings_with_feedback(
                                &view,
                                &state_ref.settings,
                                "已更新分类 Tab 顺序",
                            );
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                };
                if moved {
                    let _ = rebuild_scopes_and_hotkeys(state, false);
                    refresh_current_view(&view, state);
                    view.update_settings(build_settings_snapshot(&state.borrow()));
                }
            }
        }
        UiEvent::SettingsMoveMatchPriority { id, delta } => {
            if let Some(view) = weak_view.upgrade() {
                let moved = {
                    let mut state_ref = state.borrow_mut();
                    let priority = &mut state_ref.settings.match_priority;
                    let Some(position) = priority
                        .iter()
                        .position(|rule| rule.as_str().eq_ignore_ascii_case(&id))
                    else {
                        return;
                    };
                    let target = position as isize + delta as isize;
                    if target < 0 || target as usize >= priority.len() || delta == 0 {
                        false
                    } else {
                        priority.swap(position, target as usize);
                        save_settings_with_feedback(&view, &state_ref.settings, "匹配优先级已调整");
                        true
                    }
                };
                if moved {
                    refresh_current_view(&view, state);
                    view.update_settings(build_settings_snapshot(&state.borrow()));
                }
            }
        }
        UiEvent::SettingsSetScopeHotkey { id, spec } => {
            if let Some(view) = weak_view.upgrade() {
                let trimmed = spec.trim();
                let edit = if trimmed.is_empty() {
                    ScopeHotkeyEdit::Clear {
                        scope_id: id.clone(),
                    }
                } else {
                    let parsed = match HotkeySpec::parse(
                        crate::settings::current_hotkey_platform(),
                        trimmed,
                    ) {
                        Ok(s) if s.is_valid() => s,
                        Ok(_) => {
                            view.set_settings_feedback(
                                &format!("快捷键至少需要一个修饰键（{}）", hotkey_modifier_hint()),
                                true,
                            );
                            return;
                        }
                        Err(e) => {
                            view.set_settings_feedback(&hotkey_parse_feedback(&e), true);
                            return;
                        }
                    };
                    if scope_hotkey_conflicts_with_main(&state.borrow().settings, parsed) {
                        view.set_settings_feedback("该热键已被主唤起快捷键占用", true);
                        return;
                    }
                    if !state.borrow().settings.scope_hotkeys.contains_key(&id)
                        && state.borrow().settings.scope_hotkeys.len()
                            >= crate::settings::MAX_SCOPE_HOTKEYS
                    {
                        view.set_settings_feedback("作用域热键数量已达上限（最多 16 个）", true);
                        return;
                    }
                    ScopeHotkeyEdit::Set {
                        scope_id: id.clone(),
                        spec: parsed,
                    }
                };
                let platform = HotkeyPlatform::current();
                let result = {
                    let mut state_ref = state.borrow_mut();
                    let activation = state_ref.activation_handle.clone();
                    let AppState {
                        settings,
                        scope_hotkeys_guards,
                        ..
                    } = &mut *state_ref;
                    apply_scope_hotkey_edit(
                        settings,
                        scope_hotkeys_guards,
                        |guard| guard.spec(),
                        edit,
                        |scope_id, spec| register_scope_hotkey(&activation, scope_id, spec),
                        |candidate| candidate.save(),
                    )
                };
                match &result {
                    Ok(success) => {
                        let message = scope_hotkey_edit_feedback(platform, success);
                        view.set_settings_feedback(&message, false);
                    }
                    Err(failure) => {
                        let message = scope_hotkey_failure_feedback(platform, failure);
                        view.set_settings_feedback(&message, true);
                    }
                }
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsAddQuickLink {
            keyword,
            title,
            url_template,
        } => {
            if let Some(view) = weak_view.upgrade() {
                let link = QuickLink {
                    keyword: keyword.trim().to_owned(),
                    title: if title.trim().is_empty() {
                        keyword.trim().to_owned()
                    } else {
                        title.trim().to_owned()
                    },
                    url_template: url_template.trim().to_owned(),
                };
                let result = {
                    let mut state_ref = state.borrow_mut();
                    if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                        catalog.save_quicklink(link)
                    } else {
                        Ok(())
                    }
                };
                match result {
                    Ok(()) => {
                        view.clear_settings_inputs(false, true, false);
                        refresh_current_view(&view, state);
                        view.update_settings(build_settings_snapshot(&state.borrow()));
                        view.set_settings_feedback("快捷链接已保存", false);
                    }
                    Err(error) => view.set_settings_feedback(&error, true),
                }
            }
        }
        UiEvent::SettingsRemoveQuickLink(keyword) => {
            if let Some(view) = weak_view.upgrade() {
                let result = {
                    let mut state_ref = state.borrow_mut();
                    if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                        catalog.delete_quicklink(&keyword)
                    } else {
                        Ok(false)
                    }
                };
                match result {
                    Ok(true) => {
                        refresh_current_view(&view, state);
                        view.update_settings(build_settings_snapshot(&state.borrow()));
                        view.set_settings_feedback("快捷链接已删除", false);
                    }
                    Ok(false) => view.set_settings_feedback("未找到该快捷链接", true),
                    Err(error) => view.set_settings_feedback(&error, true),
                }
            }
        }
        UiEvent::SettingsClearSearchHistory => {
            if let Some(view) = weak_view.upgrade()
                && pipit_platform_windows::confirm("Pipit", "确定清空所有已保存的搜索历史吗？")
            {
                state.borrow_mut().search_history.clear();
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
                view.set_settings_feedback("搜索历史已清空", false);
            }
        }
        UiEvent::SettingsResetFrecency => {
            if let Some(view) = weak_view.upgrade()
                && pipit_platform_windows::confirm(
                    "Pipit",
                    "确定重置使用频率排序学习数据吗？（不会删除搜索历史）",
                )
            {
                state.borrow_mut().frecency.clear();
                refresh_current_view(&view, state);
                view.set_settings_feedback("已重置排序学习数据", false);
            }
        }
        UiEvent::SettingsOpenAbout => {
            if let Some(view) = weak_view.upgrade()
                && let Err(error) = view.show_about()
            {
                view.set_settings_feedback(&format!("无法打开关于窗口：{error}"), true);
            }
        }
        UiEvent::OpenPathFailed { path, error } => {
            if let Some(view) = weak_view.upgrade() {
                handle_open_path_failure(&view, state, &path, &error);
            }
        }
    }
}

/// 首页空查询时的历史查询行。
///
/// 「建议」= 最常用，「最近」= 最近用过且不与「建议」重复。
/// 回车把查询词填回输入框（`Action::FillSearchQuery`），不直接执行。
fn search_history_rows(history: &search_history::SearchHistory) -> Vec<SearchResult> {
    const PER_GROUP: usize = 5;
    const SUGGESTED_ID_BASE: u64 = u64::MAX - 700;
    const RECENT_ID_BASE: u64 = u64::MAX - 720;

    let suggested = history.most_used_entries(PER_GROUP);
    let mut rows = Vec::with_capacity(PER_GROUP * 2);
    for (index, record) in suggested.iter().enumerate() {
        rows.push(search_history_result(
            record,
            "建议",
            SUGGESTED_ID_BASE - index as u64,
            history,
        ));
    }
    let mut recent_index = 0u64;
    for record in history.recent_entries(PER_GROUP * 2) {
        if suggested.iter().any(|item| item.query == record.query) {
            continue;
        }
        if recent_index >= PER_GROUP as u64 {
            break;
        }
        rows.push(search_history_result(
            &record,
            "最近",
            RECENT_ID_BASE - recent_index,
            history,
        ));
        recent_index += 1;
    }
    rows
}

fn search_history_result(
    record: &search_history::HistoryRecord,
    group: &str,
    id: u64,
    history: &search_history::SearchHistory,
) -> SearchResult {
    let meta = record.meta.as_ref();
    let kind_label = meta
        .map(|meta| meta.kind_label.trim())
        .filter(|label| !label.is_empty());
    let subtitle = match kind_label {
        Some(label) => format!("{group} · {label}"),
        None => format!("{group} · 搜索记录"),
    };
    let icon_kind = meta
        .map(|meta| meta.icon_kind.as_str())
        .filter(|kind| !kind.is_empty())
        .unwrap_or("history");
    let icon_text = meta
        .map(|meta| meta.icon_text.as_str())
        .filter(|text| !text.is_empty())
        .unwrap_or("史");
    let accent = meta.map_or(4, |meta| meta.accent);
    SearchResult {
        item: LauncherItem {
            id,
            title: record.query.clone(),
            subtitle,
            description: "你之前执行过的搜索词；回车填入搜索框，右键或 Ctrl+K 可删除这条记录。"
                .to_owned(),
            group: group.to_owned(),
            icon_text: icon_text.to_owned(),
            icon_kind: icon_kind.to_owned(),
            accent,
            shortcut: String::new(),
            icon: history.icon_for_record(record),
            is_header: false,
        },
        action: Action::FillSearchQuery(record.query.clone()),
        plugin_id: None,
        telemetry_id: None,
        secondary_actions: Vec::new(),
    }
}

fn search_backend(
    backend: &SearchBackend,
    frecency: &Frecency,
    search_history: &search_history::SearchHistory,
    settings: &AppSettings,
    query: &str,
) -> (Vec<LauncherItem>, Vec<SearchResult>) {
    search_backend_with_home(
        backend,
        frecency,
        search_history,
        settings,
        query,
        query.trim().is_empty(),
    )
}

fn search_backend_with_home(
    backend: &SearchBackend,
    frecency: &Frecency,
    search_history: &search_history::SearchHistory,
    settings: &AppSettings,
    query: &str,
    home: bool,
) -> (Vec<LauncherItem>, Vec<SearchResult>) {
    match backend {
        SearchBackend::Demo(items) => (demo_data::filter(items, query), Vec::new()),
        SearchBackend::Commands(catalog) => {
            let (mut results, is_home) = if home {
                (
                    catalog.home_suggestions_with_settings(frecency, settings),
                    true,
                )
            } else if query.trim().is_empty() {
                (catalog.browse_with_settings(settings), false)
            } else {
                (
                    catalog.search_with_settings(query, frecency, settings),
                    false,
                )
            };
            // 首页空查询时把历史查询前置：「建议」= 最常用，「最近」= 最近用过。
            // 回车填充该查询词到输入框，复用已有的 FillQuery 动作。
            if is_home && settings.search_history_enabled {
                let mut history = search_history_rows(search_history);
                if !history.is_empty() {
                    history.extend(results);
                    results = history;
                }
            }
            let rows = rows_for_results_with_home(&results, settings.suggestions.limit, is_home);
            (rows, results)
        }
    }
}

fn rows_for_results(results: &[SearchResult], query: &str, home_limit: usize) -> Vec<LauncherItem> {
    rows_for_results_with_home(results, home_limit, query.trim().is_empty())
}

fn rows_for_results_with_home(
    results: &[SearchResult],
    home_limit: usize,
    home: bool,
) -> Vec<LauncherItem> {
    if home {
        let limit = home_limit.clamp(
            settings::MIN_SUGGESTION_LIMIT,
            settings::MAX_SUGGESTION_LIMIT,
        );
        return results
            .iter()
            .take(limit)
            .map(|result| result.item.clone())
            .collect();
    }

    // Group non-empty search results into Raycast-style categories with subtle section headers.
    let mut sections: Vec<(&'static str, Vec<LauncherItem>)> = vec![
        ("计算与转换", Vec::new()),
        ("开发工具", Vec::new()),
        ("应用", Vec::new()),
        ("插件", Vec::new()),
        ("文件夹", Vec::new()),
        ("文件", Vec::new()),
        ("文件内容", Vec::new()),
        ("命令与系统", Vec::new()),
        ("窗口与进程", Vec::new()),
        ("剪贴板", Vec::new()),
        ("网页与链接", Vec::new()),
        ("软件设置", Vec::new()),
    ];
    for result in results {
        let slot = section_index_for_group(&result.item.group);
        sections[slot].1.push(result.item.clone());
    }

    let mut rows = Vec::with_capacity(results.len() + sections.len());
    for (idx, (title, items)) in sections.into_iter().enumerate() {
        if items.is_empty() {
            continue;
        }
        rows.push(LauncherItem {
            id: u64::MAX - 900 - idx as u64,
            title: title.to_owned(),
            subtitle: String::new(),
            description: String::new(),
            group: String::new(),
            icon_text: String::new(),
            icon_kind: String::new(),
            accent: 0,
            shortcut: String::new(),
            icon: None,
            is_header: true,
        });
        rows.extend(items);
    }
    rows
}

fn rows_for_search_results(
    results: &[SearchResult],
    settings: &AppSettings,
    registry: &scopes::ScopeRegistry,
    active_scope_id: &str,
) -> (Vec<LauncherItem>, HashMap<u64, String>) {
    let grouped = rows_for_results_with_home(results, settings.suggestions.limit, false);
    let preview_limit = settings.results.section_limit;
    let hide_section_headers = !results.is_empty()
        && registry.get(active_scope_id).is_some_and(|scope| {
            scope.parent_id.is_some() && registry.children_of(active_scope_id).is_empty()
        })
        && results
            .iter()
            .all(|result| registry.scope_for_group(&result.item.group) == Some(active_scope_id));
    let mut rows = Vec::with_capacity(grouped.len() + 4);
    let mut more_scopes = HashMap::new();
    let mut index = 0usize;
    let mut more_index = 0u64;
    while index < grouped.len() {
        if !grouped[index].is_header {
            rows.push(grouped[index].clone());
            index += 1;
            continue;
        }
        let mut header = grouped[index].clone();
        index += 1;
        let section_start = index;
        while index < grouped.len() && !grouped[index].is_header {
            index += 1;
        }
        let items = &grouped[section_start..index];
        if items
            .iter()
            .any(|item| item.group == "文件" || item.group == "路径")
        {
            header.title = if active_scope_id.starts_with("files") {
                "名称".to_owned()
            } else {
                "文件名称".to_owned()
            };
        } else if items.iter().any(|item| item.group == "文件内容") {
            header.title = if active_scope_id.starts_with("files") {
                "内容".to_owned()
            } else {
                "文件内容".to_owned()
            };
        }
        let target_scope = items
            .iter()
            .find_map(|item| registry.scope_for_group(&item.group))
            .map(str::to_owned);
        let should_preview = target_scope
            .as_deref()
            .is_some_and(|target| target != active_scope_id);
        let shown = if should_preview {
            items.len().min(preview_limit)
        } else {
            items.len()
        };
        if !hide_section_headers {
            rows.push(header);
        }
        rows.extend(items.iter().take(shown).cloned());
        if shown < items.len()
            && let Some(target) = target_scope
        {
            let id = u64::MAX - 100_000 - more_index;
            more_index += 1;
            rows.push(LauncherItem {
                id,
                title: "查看全部".to_owned(),
                subtitle: String::new(),
                description: format!(
                    "进入 {} 查看这一类的全部结果",
                    registry.display_label(&target)
                ),
                group: registry.display_label(&target),
                icon_text: "›".to_owned(),
                icon_kind: "search".to_owned(),
                accent: 4,
                shortcut: "Enter".to_owned(),
                icon: None,
                is_header: false,
            });
            more_scopes.insert(id, target);
        }
    }
    (rows, more_scopes)
}

const SOURCE_HINTS_HEADER_ID: u64 = u64::MAX - 200_100;

fn append_source_hints(
    rows: &mut Vec<LauncherItem>,
    settings: &AppSettings,
    registry: &scopes::ScopeRegistry,
    resolved: &scopes::ResolvedQuery,
    active_tool: bool,
    raw_query: &str,
) -> HashMap<u64, String> {
    if !settings.source_hints
        || active_tool
        || resolved.inline_triggered
        || resolved.scope_id != "all"
        || raw_query.trim().is_empty()
    {
        return HashMap::new();
    }
    let candidates = registry.suggest_candidates();
    let hints = source_hints::generate_source_hints(
        settings.source_hints,
        &resolved.scope_id,
        resolved.inline_triggered,
        active_tool,
        raw_query,
        &candidates,
    );
    if hints.is_empty() {
        return HashMap::new();
    }
    rows.push(LauncherItem {
        id: SOURCE_HINTS_HEADER_ID,
        title: source_hints::SOURCE_HINTS_GROUP_TITLE.to_owned(),
        subtitle: String::new(),
        description: String::new(),
        group: String::new(),
        icon_text: String::new(),
        icon_kind: String::new(),
        accent: 0,
        shortcut: String::new(),
        icon: None,
        is_header: true,
    });
    let mut map = HashMap::with_capacity(hints.len());
    for hint in hints {
        rows.push(hint.to_launcher_item());
        map.insert(hint.row_id, hint.target_scope_id.clone());
    }
    map
}

fn assemble_scoped_rows(
    filtered: &[SearchResult],
    settings: &AppSettings,
    registry: &scopes::ScopeRegistry,
    resolved: &scopes::ResolvedQuery,
    active_tool: bool,
    raw_query: &str,
) -> (
    Vec<LauncherItem>,
    HashMap<u64, String>,
    HashMap<u64, String>,
) {
    let (mut rows, more_scopes) =
        rows_for_search_results(filtered, settings, registry, &resolved.scope_id);
    let source_hints = append_source_hints(
        &mut rows,
        settings,
        registry,
        resolved,
        active_tool,
        raw_query,
    );
    (rows, more_scopes, source_hints)
}

fn section_index_for_group(group: &str) -> usize {
    match group {
        "计算" | "换算" | "转换" => 0,
        "开发工具" | "工具" => 1,
        "应用" => 2,
        "插件" => 3,
        "文件夹" => 4,
        "文件" | "路径" => 5,
        "文件内容" => 6,
        "系统" | "系统设置" | "电源" => 7,
        "窗口" | "窗口管理" | "进程" => 8,
        "剪贴板" => 9,
        "网页" | "快捷链接" => 10,
        "Pipit" | "设置" => 11,
        _ => 10,
    }
}

fn scope_hotkey_conflicts_with_main(settings: &AppSettings, spec: HotkeySpec) -> bool {
    settings.hotkey == spec
}

fn register_scope_hotkey(
    activation: &LauncherActivationHandle,
    scope_id: &str,
    spec: HotkeySpec,
) -> Result<GlobalHotkey, HotkeyRegistrationError> {
    let activation = activation.clone();
    let scope_id = scope_id.to_owned();
    pipit_platform_windows::register_spec(spec, move || {
        activation.show_with_scope(scope_id.clone());
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ScopeHotkeyEdit {
    Set { scope_id: String, spec: HotkeySpec },
    Clear { scope_id: String },
}

#[derive(Debug)]
enum ScopeHotkeyEditError {
    Register(HotkeyRegistrationError),
    Save(String),
}

#[derive(Debug)]
struct ScopeHotkeyEditFailure {
    scope_id: String,
    spec: Option<HotkeySpec>,
    error: ScopeHotkeyEditError,
}

#[derive(Debug, PartialEq, Eq)]
struct ScopeHotkeyEditSuccess {
    scope_id: String,
    spec: Option<HotkeySpec>,
    changed: bool,
}

fn scope_hotkey_edit_feedback(
    platform: HotkeyPlatform,
    success: &ScopeHotkeyEditSuccess,
) -> String {
    match success.spec {
        Some(spec) if success.changed => {
            format!("已绑定作用域热键 {}", hotkey_label_for(platform, spec))
        }
        Some(spec) => format!("作用域热键已是 {}", hotkey_label_for(platform, spec)),
        None => "已清除作用域热键".to_owned(),
    }
}

fn scope_hotkey_failure_feedback(
    platform: HotkeyPlatform,
    failure: &ScopeHotkeyEditFailure,
) -> String {
    match &failure.error {
        ScopeHotkeyEditError::Register(error) => {
            let label = failure
                .spec
                .map(|spec| hotkey_label_for(platform, spec))
                .unwrap_or_default();
            format!(
                "作用域 {} 注册失败：{}",
                failure.scope_id,
                error.user_message(platform, &label)
            )
        }
        ScopeHotkeyEditError::Save(error) => {
            format!("无法保存作用域热键设置：{error}；已保留原配置与热键")
        }
    }
}

fn apply_scope_hotkey_edit<G>(
    settings: &mut AppSettings,
    guards: &mut HashMap<String, G>,
    guard_spec: impl Fn(&G) -> HotkeySpec,
    edit: ScopeHotkeyEdit,
    register: impl FnOnce(&str, HotkeySpec) -> Result<G, HotkeyRegistrationError>,
    save: impl FnOnce(&AppSettings) -> Result<(), String>,
) -> Result<ScopeHotkeyEditSuccess, ScopeHotkeyEditFailure> {
    match edit {
        ScopeHotkeyEdit::Set { scope_id, spec } => {
            if !spec.is_valid() {
                return Err(ScopeHotkeyEditFailure {
                    scope_id,
                    spec: Some(spec),
                    error: ScopeHotkeyEditError::Register(HotkeyRegistrationError::Invalid),
                });
            }
            let existing_same_guard = guards
                .get(&scope_id)
                .is_some_and(|guard| guard_spec(guard) == spec);
            let same_settings = settings.scope_hotkeys.get(&scope_id) == Some(&spec);
            if existing_same_guard && same_settings {
                return Ok(ScopeHotkeyEditSuccess {
                    scope_id,
                    spec: Some(spec),
                    changed: false,
                });
            }
            let new_guard = if existing_same_guard {
                None
            } else {
                match register(&scope_id, spec) {
                    Ok(guard) => Some(guard),
                    Err(error) => {
                        return Err(ScopeHotkeyEditFailure {
                            scope_id,
                            spec: Some(spec),
                            error: ScopeHotkeyEditError::Register(error),
                        });
                    }
                }
            };
            let mut candidate = settings.clone();
            candidate.set_scope_hotkey(scope_id.clone(), spec);
            if let Err(error) = save(&candidate) {
                drop(new_guard);
                return Err(ScopeHotkeyEditFailure {
                    scope_id,
                    spec: Some(spec),
                    error: ScopeHotkeyEditError::Save(error),
                });
            }
            if let Some(new_guard) = new_guard {
                let old_guard = guards.insert(scope_id.clone(), new_guard);
                drop(old_guard);
            }
            *settings = candidate;
            Ok(ScopeHotkeyEditSuccess {
                scope_id,
                spec: Some(spec),
                changed: true,
            })
        }
        ScopeHotkeyEdit::Clear { scope_id } => {
            if !settings.scope_hotkeys.contains_key(&scope_id) {
                return Ok(ScopeHotkeyEditSuccess {
                    scope_id,
                    spec: None,
                    changed: false,
                });
            }
            let mut candidate = settings.clone();
            candidate.clear_scope_hotkey(&scope_id);
            if let Err(error) = save(&candidate) {
                return Err(ScopeHotkeyEditFailure {
                    scope_id,
                    spec: None,
                    error: ScopeHotkeyEditError::Save(error),
                });
            }
            *settings = candidate;
            let old_guard = guards.remove(&scope_id);
            drop(old_guard);
            Ok(ScopeHotkeyEditSuccess {
                scope_id,
                spec: None,
                changed: true,
            })
        }
    }
}

fn sync_scope_hotkeys<G>(
    mut old_guards: HashMap<String, G>,
    desired: Vec<(String, HotkeySpec)>,
    guard_spec: impl Fn(&G) -> HotkeySpec,
    mut register: impl FnMut(&str, HotkeySpec) -> Result<G, HotkeyRegistrationError>,
    platform: HotkeyPlatform,
) -> (HashMap<String, G>, Vec<(String, String)>) {
    let desired_ids: std::collections::HashSet<String> = desired
        .iter()
        .map(|(scope_id, _)| scope_id.clone())
        .collect();
    old_guards.retain(|scope_id, _| desired_ids.contains(scope_id));
    let mut next_guards = HashMap::new();
    let mut warnings = Vec::new();
    for (scope_id, spec) in desired {
        if old_guards
            .get(&scope_id)
            .is_some_and(|guard| guard_spec(guard) == spec)
        {
            let guard = old_guards.remove(&scope_id).expect("guard checked above");
            next_guards.insert(scope_id, guard);
            continue;
        }
        let label = hotkey_label_for(platform, spec);
        match register(&scope_id, spec) {
            Ok(guard) => {
                let old_guard = old_guards.remove(&scope_id);
                next_guards.insert(scope_id, guard);
                drop(old_guard);
            }
            Err(error) => {
                warnings.push((
                    scope_id.clone(),
                    format!(
                        "作用域 {scope_id}：{}",
                        error.user_message(platform, &label)
                    ),
                ));
                if let Some(old_guard) = old_guards.remove(&scope_id) {
                    next_guards.insert(scope_id, old_guard);
                }
            }
        }
    }
    drop(old_guards);
    (next_guards, warnings)
}

fn scope_hotkey_warnings_suffix(warnings: &[(String, String)]) -> Option<String> {
    (!warnings.is_empty()).then(|| {
        format!(
            "作用域热键警告：{}",
            warnings
                .iter()
                .map(|(_, warning)| warning.as_str())
                .collect::<Vec<_>>()
                .join("；")
        )
    })
}

fn rebuild_scopes_and_hotkeys(
    state: &Rc<RefCell<AppState>>,
    reregister_hotkeys: bool,
) -> Vec<(String, String)> {
    let (bindings, activation, old_guards) = {
        let mut state_ref = state.borrow_mut();
        let reg = scopes::ScopeRegistry::build_with_cache(
            &state_ref.installed_plugins,
            &state_ref.settings,
            &state_ref.plugin_settings_cache,
        );
        state_ref.active_scope_id = reg.normalize_scope_id(&state_ref.active_scope_id);
        let bindings = if reregister_hotkeys {
            let mut list = Vec::new();
            let mut keys: Vec<(&String, &HotkeySpec)> =
                state_ref.settings.scope_hotkeys.iter().collect();
            keys.sort_by_key(|(k, _)| *k);
            for (scope_id, spec) in keys {
                if reg.contains(scope_id) {
                    list.push((scope_id.clone(), *spec));
                }
            }
            Some(list)
        } else {
            None
        };
        let old = if reregister_hotkeys {
            std::mem::take(&mut state_ref.scope_hotkeys_guards)
        } else {
            HashMap::new()
        };
        state_ref.scope_registry = reg;
        (bindings, state_ref.activation_handle.clone(), old)
    };

    let Some(bindings) = bindings else {
        return Vec::new();
    };
    let expected: HashMap<String, HotkeySpec> = bindings.iter().cloned().collect();
    let platform = HotkeyPlatform::current();
    let (new_guards, warnings) = sync_scope_hotkeys(
        old_guards,
        bindings,
        |guard| guard.spec(),
        |scope_id, spec| register_scope_hotkey(&activation, scope_id, spec),
        platform,
    );
    let active_scope_ids: Vec<String> = new_guards
        .iter()
        .filter(|(scope_id, guard)| {
            expected
                .get(*scope_id)
                .is_some_and(|spec| guard.spec() == *spec)
        })
        .map(|(scope_id, _)| scope_id.clone())
        .collect();
    state.borrow_mut().scope_hotkeys_guards = new_guards;
    let migration_candidate = {
        let state_ref = state.borrow();
        let mut candidate = state_ref.settings.clone();
        let mut changed = false;
        for scope_id in &active_scope_ids {
            if candidate.scope_hotkey_needs_migration(scope_id) {
                candidate.mark_scope_hotkey_migrated(scope_id);
                changed = true;
            }
        }
        changed.then_some(candidate)
    };
    if let Some(candidate) = migration_candidate {
        match candidate.save() {
            Ok(()) => state.borrow_mut().settings = candidate,
            Err(error) => eprintln!("pipit: unable to persist migrated scope hotkeys: {error}"),
        }
    }
    for (scope_id, warning) in &warnings {
        eprintln!("pipit: scope hotkey `{scope_id}` warning: {warning}");
    }
    warnings
}

fn first_selectable_key(rows: &[LauncherItem]) -> Option<u64> {
    rows.iter().find(|row| !row.is_header).map(|row| row.id)
}

fn default_selection_for_rows(
    rows: &[LauncherItem],
    source_hints: &HashMap<u64, String>,
) -> Option<u64> {
    rows.iter()
        .find(|row| !row.is_header && !source_hints.contains_key(&row.id))
        .map(|row| row.id)
        .or_else(|| {
            rows.iter()
                .find(|row| !row.is_header && source_hints.contains_key(&row.id))
                .map(|row| row.id)
        })
        .or_else(|| first_selectable_key(rows))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RowActivationTarget {
    SourceHint(String),
    BrowseScope(String),
    Result,
}

fn row_activation_target(
    key: u64,
    source_hints: &HashMap<u64, String>,
    more_scopes: &HashMap<u64, String>,
) -> RowActivationTarget {
    if let Some(target) = source_hints.get(&key) {
        return RowActivationTarget::SourceHint(target.clone());
    }
    if let Some(target) = more_scopes.get(&key) {
        return RowActivationTarget::BrowseScope(target.clone());
    }
    RowActivationTarget::Result
}

#[derive(Debug, Clone, PartialEq)]
enum SecondaryActivationTarget {
    SourceHint,
    Result(Option<Action>),
}

fn secondary_activation_target(
    current_results: &[SearchResult],
    source_hints: &HashMap<u64, String>,
    key: u64,
) -> SecondaryActivationTarget {
    if source_hints.contains_key(&key) {
        return SecondaryActivationTarget::SourceHint;
    }
    SecondaryActivationTarget::Result(
        current_results
            .iter()
            .find(|result| result.item.id == key)
            .map(|result| result.action.clone()),
    )
}

/// First synthetic id assigned to a dynamic plugin query result. Dynamic
/// results occupy `DYNAMIC_RESULT_ID_BASE - index`.
const DYNAMIC_RESULT_ID_BASE: u64 = u64::MAX - 400;
const GUIDANCE_RESULT_ID: u64 = u64::MAX - 5_000;

fn dynamic_result_id(index: usize) -> u64 {
    DYNAMIC_RESULT_ID_BASE - index as u64
}

fn dynamic_result_index(key: u64) -> Option<usize> {
    const MAX_DYNAMIC_RESULTS: u64 = 1024;
    let offset = DYNAMIC_RESULT_ID_BASE.checked_sub(key)?;
    (offset < MAX_DYNAMIC_RESULTS).then_some(offset as usize)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RowClickedTarget {
    SourceHint(String),
    BrowseScope(String),
    DynamicDetail,
    ActivateResult,
}

fn row_clicked_target(
    key: u64,
    source_hints: &HashMap<u64, String>,
    more_scopes: &HashMap<u64, String>,
    current_results: &[SearchResult],
    dynamic_owner_id: Option<&str>,
    dynamic_items: &[pipit_protocol::rpc::DynamicPluginItem],
) -> RowClickedTarget {
    if let Some(target) = source_hints.get(&key) {
        return RowClickedTarget::SourceHint(target.clone());
    }
    if let Some(target) = more_scopes.get(&key) {
        return RowClickedTarget::BrowseScope(target.clone());
    }
    let has_detail = current_results
        .iter()
        .find(|result| result.item.id == key)
        .is_some_and(|result| {
            let Some(plugin_id) = result.plugin_id.as_deref() else {
                return false;
            };
            dynamic_owner_id == Some(plugin_id)
                && dynamic_result_index(key)
                    .and_then(|index| dynamic_items.get(index))
                    .is_some_and(|item| item.detail.is_some())
        });
    if has_detail {
        RowClickedTarget::DynamicDetail
    } else {
        RowClickedTarget::ActivateResult
    }
}

fn result_is_dynamic_detail(state: &AppState, result: &SearchResult) -> bool {
    let Some(plugin_id) = result.plugin_id.as_deref() else {
        return false;
    };
    state
        .dynamic_plugin_owner
        .as_ref()
        .is_some_and(|owner| owner.package.id == plugin_id)
        && dynamic_result_index(result.item.id)
            .and_then(|index| state.dynamic_plugin_items.get(index))
            .is_some_and(|item| item.detail.is_some())
}

/// Maps one validated dynamic action spec onto a host `Action`, enforcing the
/// ADR-0047 per-kind checks before anything executes. Unknown kinds and
/// invalid payloads are rejected instead of falling back to copy.
fn map_dynamic_action_spec(
    package: &plugin_packages::PluginPackage,
    spec: &DynamicActionSpec,
) -> Result<Action, String> {
    match spec.action_kind.as_str() {
        "copy_text" => Ok(Action::CopyText(spec.action_value.clone())),
        "open_url" => {
            if pipit_protocol::plugin::is_safe_http_url(&spec.action_value) {
                Ok(Action::OpenUri(spec.action_value.clone()))
            } else {
                Err("open_url 只允许安全的 http/https 地址".to_owned())
            }
        }
        "notify" => Ok(Action::Notify {
            title: package.name.clone(),
            body: spec.action_value.clone(),
        }),
        "enter_scope" => {
            let raw = spec.action_value.as_str();
            let valid_raw =
                !raw.trim().is_empty() && raw.len() <= 48 && !raw.chars().any(char::is_control);
            if valid_raw && package.scopes.iter().any(|scope| scope.id == raw) {
                Ok(Action::DynamicEnterScope {
                    plugin_id: package.id.clone(),
                    scope_id: raw.to_owned(),
                })
            } else {
                Err("enter_scope 必须指向同一插件声明的 scope".to_owned())
            }
        }
        "retry_query" => Ok(Action::DynamicRetryQuery {
            plugin_id: package.id.clone(),
        }),
        "open_plugin_settings" => Ok(Action::OpenPluginSettings {
            plugin_id: package.id.clone(),
        }),
        "plugin_command" => {
            let command_id = spec.action_value.as_str();
            let runtime_ok = matches!(
                package.runtime,
                plugin_packages::PluginRuntime::Wasm | plugin_packages::PluginRuntime::Native
            );
            let declared = package
                .commands
                .iter()
                .any(|command| command.id == command_id);
            if runtime_ok && declared && !command_id.trim().is_empty() {
                Ok(Action::PluginCommand {
                    plugin_id: package.id.clone(),
                    command_id: command_id.to_owned(),
                    argument: spec.action_argument.clone(),
                })
            } else {
                Err("plugin_command 必须指向该插件声明的命令".to_owned())
            }
        }
        other => Err(format!("不支持的动态动作类型 `{other}`")),
    }
}

fn map_dynamic_secondary_actions(
    package: &plugin_packages::PluginPackage,
    item: &pipit_protocol::rpc::DynamicPluginItem,
) -> Vec<(String, Action)> {
    item.secondary_actions
        .iter()
        .filter_map(|spec| {
            map_dynamic_action_spec(package, spec)
                .ok()
                .map(|action| (spec.label.clone(), action))
        })
        .take(pipit_protocol::detail::MAX_DYNAMIC_SECONDARY_ACTIONS)
        .collect()
}

/// Labels of required settings whose effective value is missing or blank.
/// Only labels/keys are returned; values (including secrets) never appear.
fn missing_required_settings(
    package: &plugin_packages::PluginPackage,
    settings: Option<&HashMap<String, String>>,
) -> Vec<String> {
    package
        .settings
        .iter()
        .filter(|spec| spec.required)
        .filter(|spec| {
            settings
                .and_then(|values| values.get(&spec.key))
                .is_none_or(|value| value.trim().is_empty())
        })
        .map(|spec| {
            let label = spec.label.trim();
            if label.is_empty() {
                spec.key.clone()
            } else {
                label.to_owned()
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DynamicScopePreflight {
    Guidance(Vec<String>),
    Query,
}

/// Preflight for entering a dynamic plugin scope. Missing required settings
/// short-circuit before any cache lookup, debounce scheduling or plugin query.
fn dynamic_scope_preflight(
    package: &plugin_packages::PluginPackage,
    settings: Option<&HashMap<String, String>>,
) -> DynamicScopePreflight {
    let missing = missing_required_settings(package, settings);
    if missing.is_empty() {
        DynamicScopePreflight::Query
    } else {
        DynamicScopePreflight::Guidance(missing)
    }
}

fn guidance_result_for(
    plugin: &plugin_packages::InstalledPlugin,
    missing_labels: &[String],
    icon: Option<pipit_protocol::IconImage>,
) -> SearchResult {
    let (icon_kind, icon_text, accent) = plugin_packages::plugin_visual(&plugin.package);
    SearchResult {
        item: LauncherItem {
            id: GUIDANCE_RESULT_ID,
            title: format!(
                "「{}」需要配置：{}",
                plugin.package.name,
                missing_labels.join(" / ")
            ),
            subtitle: format!("前往 设置 → 插件 → {} 填写", plugin.package.name),
            description: String::new(),
            group: "插件".to_owned(),
            icon_text,
            icon_kind,
            accent,
            shortcut: "Enter".to_owned(),
            is_header: false,
            icon,
        },
        action: Action::OpenPluginSettings {
            plugin_id: plugin.package.id.clone(),
        },
        plugin_id: Some(plugin.package.id.clone()),
        telemetry_id: Some(plugin.package.id.clone()),
        secondary_actions: Vec::new(),
    }
}

fn current_dynamic_plugin_id(state: &AppState) -> Option<String> {
    let scope_id = state.active_scope_id.as_str();
    match &state.scope_registry.get(scope_id)?.provider {
        scopes::ScopeProvider::PluginScoped { plugin_id, .. } => state
            .installed_plugins
            .iter()
            .any(|installed| installed.enabled && installed.package.id == *plugin_id)
            .then(|| plugin_id.clone()),
        _ => None,
    }
}

fn current_dynamic_request(
    state: &AppState,
) -> Option<(Arc<plugin_packages::InstalledPlugin>, DynamicQueryRequest)> {
    let scope_id = state.active_scope_id.clone();
    let (plugin_id, raw_scope_id) = match &state.scope_registry.get(&scope_id)?.provider {
        scopes::ScopeProvider::PluginScoped {
            plugin_id,
            scope_id,
            ..
        } => (plugin_id.clone(), scope_id.clone()),
        _ => return None,
    };
    let plugin = state
        .installed_plugins
        .iter()
        .find(|installed| installed.enabled && installed.package.id == plugin_id)?
        .clone();
    if !state
        .dynamic_plugin_owner
        .as_ref()
        .is_some_and(|owner| owner.package.id == plugin_id)
    {
        return None;
    }
    let resolved = state
        .scope_registry
        .parse_scoped_query(&state.query, &scope_id);
    if resolved.scope_id != scope_id {
        return None;
    }
    let request =
        DynamicQueryRequest::new(plugin_id, scope_id, raw_scope_id, resolved.effective_query);
    if state.dynamic_plugin_scope_id != request.resolved_scope_id
        || state.dynamic_plugin_query != request.query
    {
        return None;
    }
    Some((Arc::new(plugin), request))
}

fn prepare_dynamic_retry(
    state: &mut AppState,
) -> Option<(Arc<plugin_packages::InstalledPlugin>, DynamicQueryRequest)> {
    let (plugin, request) = current_dynamic_request(state)?;
    dynamic_query_fields(state).prepare_retry(&request);
    Some((plugin, request))
}

fn launcher_page_block(kind: &str) -> LauncherPageBlock {
    LauncherPageBlock {
        kind: kind.to_owned(),
        label: String::new(),
        title: String::new(),
        text: String::new(),
        tone: String::new(),
        copyable: false,
        items: Vec::new(),
    }
}

fn page_block_for_detail_block(block: &DetailBlock) -> LauncherPageBlock {
    match block {
        DetailBlock::Heading { text } => {
            let mut item = launcher_page_block("heading");
            item.text = text.clone();
            item
        }
        DetailBlock::Paragraph { text } => {
            let mut item = launcher_page_block("paragraph");
            item.text = text.clone();
            item
        }
        DetailBlock::KeyValue {
            key,
            value,
            copyable,
        } => {
            let mut item = launcher_page_block("key_value");
            item.label = key.clone();
            item.text = value.clone();
            item.copyable = *copyable;
            item
        }
        DetailBlock::List { title, items } => {
            let mut item = launcher_page_block("list");
            item.title = title.clone().unwrap_or_default();
            item.items = items.clone();
            item
        }
        DetailBlock::Copyable { label, text } => {
            let mut item = launcher_page_block("copyable");
            item.label = label.clone();
            item.text = text.clone();
            item.copyable = true;
            item
        }
        DetailBlock::Notice { tone, text } => {
            let mut item = launcher_page_block("notice");
            item.tone = tone.as_str().to_owned();
            item.text = text.clone();
            item
        }
    }
}

fn detail_action_key(index: usize) -> String {
    format!("detail-action-{index}")
}

fn detail_action_index(key: &str) -> Option<usize> {
    key.strip_prefix("detail-action-")?.parse::<usize>().ok()
}

fn dynamic_detail_page(
    plugin_name: &str,
    scope_label: &str,
    detail: &DynamicDetail,
    actions: &[DynamicDetailAction],
    status: &str,
) -> LauncherPage {
    let title = if detail.title.trim().is_empty() {
        if !scope_label.trim().is_empty() {
            scope_label.to_owned()
        } else {
            plugin_name.to_owned()
        }
    } else {
        detail.title.clone()
    };
    let subtitle = if detail.subtitle.trim().is_empty() {
        plugin_name.to_owned()
    } else {
        detail.subtitle.clone()
    };
    let blocks = detail
        .blocks
        .iter()
        .map(page_block_for_detail_block)
        .collect();
    let page_actions: Vec<PageActionItem> = actions
        .iter()
        .enumerate()
        .map(|(index, action)| PageActionItem {
            key: detail_action_key(index),
            label: action.spec.label.clone(),
            primary: action.primary,
            danger: false,
            align_right: false,
        })
        .collect();
    let primary_key = actions
        .iter()
        .position(|action| action.primary)
        .map(detail_action_key)
        .unwrap_or_default();
    LauncherPage {
        kind: PLUGIN_DYNAMIC_DETAIL_PAGE_KIND.to_owned(),
        title,
        subtitle,
        status: status.to_owned(),
        primary_key,
        actions: page_actions,
        blocks,
        ..LauncherPage::default()
    }
}

fn detail_copyable_block(detail: &DynamicDetail, index: usize) -> Option<(&str, &str)> {
    match detail.blocks.get(index)? {
        DetailBlock::Copyable { label, text } => Some((label.as_str(), text.as_str())),
        _ => None,
    }
}

fn plugin_settings_route_allowed(
    current_plugin_id: Option<&str>,
    installed: &[plugin_packages::InstalledPlugin],
    plugin_id: &str,
) -> bool {
    current_plugin_id == Some(plugin_id)
        && installed
            .iter()
            .any(|plugin| plugin.enabled && plugin.package.id == plugin_id)
}

fn dynamic_enter_scope_target(
    current_plugin_id: Option<&str>,
    installed: &[plugin_packages::InstalledPlugin],
    registry: &scopes::ScopeRegistry,
    plugin_id: &str,
    raw_scope_id: &str,
) -> Result<String, &'static str> {
    if current_plugin_id != Some(plugin_id) {
        return Err("只能进入当前插件的作用域");
    }
    let declared = installed.iter().any(|plugin| {
        plugin.enabled
            && plugin.package.id == plugin_id
            && plugin
                .package
                .scopes
                .iter()
                .any(|scope| scope.id == raw_scope_id)
    });
    let full = format!("{plugin_id}:{raw_scope_id}");
    if !declared || registry.get(&full).is_none() {
        return Err("该插件未声明目标作用域");
    }
    Ok(full)
}

fn page_closes_on_plugin_reload(active_page: &Option<ActivePage>) -> bool {
    matches!(active_page, Some(ActivePage::DynamicDetail { .. }))
}

fn restore_selection_after_page_close(
    active_page: &Option<ActivePage>,
    selected_key: &mut Option<u64>,
) {
    if let Some(ActivePage::DynamicDetail { result_key, .. }) = active_page {
        *selected_key = Some(*result_key);
    }
}

fn activate_row(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: u64) {
    let activation = {
        let state_ref = state.borrow();
        row_activation_target(key, &state_ref.source_hints, &state_ref.more_scopes)
    };
    match activation {
        RowActivationTarget::SourceHint(scope_key) => {
            if view.is_actions_open() {
                view.close_actions();
            }
            select_scope(view, state, &scope_key);
            return;
        }
        RowActivationTarget::BrowseScope(scope_key) => {
            let had_panel = {
                let mut state = state.borrow_mut();
                select_result_in_state(&mut state, key)
            };
            if should_close_action_overlay(had_panel, view.is_actions_open()) {
                view.close_actions();
            }
            select_scope(view, state, &scope_key);
            return;
        }
        RowActivationTarget::Result => {}
    }
    let (action, had_panel) = {
        let mut state = state.borrow_mut();
        let had_panel = select_result_in_state(&mut state, key);
        let action = state
            .current_results
            .iter()
            .find(|result| result.item.id == key)
            .map(|result| result.action.clone());
        (action, had_panel)
    };
    if should_close_action_overlay(had_panel, view.is_actions_open()) {
        view.close_actions();
    }

    if let Some(action) = action {
        execute_action(action, view, state, key);
    } else {
        view.set_status("演示数据项 · 不执行真实动作");
        view.request_redraw();
    }
}

fn content_search_placeholder(needle: &str) -> SearchResult {
    let item = LauncherItem {
        id: u64::MAX - 60,
        title: if needle.chars().count() < 2 {
            "输入关键词以搜索文件内容".to_owned()
        } else {
            format!("正在文件内容中搜索 “{needle}”…")
        },
        subtitle: "支持 txt / md / rs / py / js / ts / json / toml / log 等文本文件".to_owned(),
        description: "在后台线程有界扫描常用目录和自定义项目目录（≤512 KiB/文件）。".to_owned(),
        group: "文件内容".to_owned(),
        icon_text: "文".to_owned(),
        icon_kind: "content".to_owned(),
        accent: 0,
        shortcut: String::new(),
        icon: None,
        is_header: false,
    };
    SearchResult {
        item,
        action: Action::OpenSearchFoldersFile,
        plugin_id: None,
        telemetry_id: None,
        secondary_actions: Vec::new(),
    }
}

fn push_clipboard_entry(entries: &mut Vec<ClipboardEntry>, entry: ClipboardEntry) {
    const MAX_ENTRIES: usize = 100;
    const MAX_BYTES: usize = 512 * 1024;

    entries.retain(|existing| existing.text != entry.text);
    entries.insert(0, entry);
    entries.truncate(MAX_ENTRIES);
    let mut total_bytes = 0usize;
    let mut keep = entries.len();
    for (index, item) in entries.iter().enumerate() {
        total_bytes = total_bytes.saturating_add(item.text.len());
        if total_bytes > MAX_BYTES {
            keep = index.max(1);
            break;
        }
    }
    entries.truncate(keep);
}

fn action_option(
    title: &str,
    subtitle: impl Into<String>,
    icon_text: &str,
    accent: u8,
    kind: ActionKind,
) -> ActionOption {
    let icon_kind = match title {
        "打开" | "打开链接" | "新开实例" => "app",
        "在资源管理器中显示" | "在访达中显示" => "folder",
        "在终端中打开所在位置" => "command",
        "以管理员身份运行" => "settings",
        "移到回收站" | "删除这一条" | "结束进程" => "power",
        "生成二维码" => "qr",
        "切换到窗口" | "最大化窗口" | "最小化窗口" | "左半屏" | "右半屏" | "左上分屏"
        | "右上分屏" | "窗口居中" => "window",
        _ => "clipboard",
    };
    ActionOption {
        ui: UiAction {
            title: title.to_owned(),
            subtitle: subtitle.into(),
            icon_text: icon_text.to_owned(),
            icon_kind: icon_kind.to_owned(),
            accent,
        },
        kind,
    }
}

fn host_action_options_for(result: &SearchResult) -> Vec<ActionOption> {
    let item = &result.item;
    let mut options = Vec::new();
    match &result.action {
        Action::FillSearchQuery(query) => {
            options.push(action_option(
                "填入搜索框",
                format!("搜索“{query}”"),
                "填",
                4,
                ActionKind::Primary(Action::FillSearchQuery(query.clone())),
            ));
            options.push(action_option(
                "删除这条搜索记录",
                "从建议和最近记录中移除",
                "删",
                1,
                ActionKind::Primary(Action::DeleteSearchHistory(query.clone())),
            ));
        }
        Action::DeleteSearchHistory(query) => {
            options.push(action_option(
                "删除这条搜索记录",
                format!("移除“{query}”"),
                "删",
                1,
                ActionKind::Primary(Action::DeleteSearchHistory(query.clone())),
            ));
        }
        Action::OpenPath(path) => {
            let path_text = path.to_string_lossy().into_owned();
            options.push(action_option(
                "打开",
                path_text.clone(),
                "开",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
            options.push(action_option(
                if cfg!(target_os = "macos") {
                    "在访达中显示"
                } else {
                    "在资源管理器中显示"
                },
                "选中该文件或文件夹",
                "显",
                1,
                ActionKind::Secondary(result.action.clone()),
            ));
            options.push(action_option(
                "复制路径",
                path_text.clone(),
                "路",
                2,
                ActionKind::Primary(Action::CopyText(path_text.clone())),
            ));
            options.push(action_option(
                "复制名称",
                item.title.clone(),
                "名",
                3,
                ActionKind::Primary(Action::CopyText(item.title.clone())),
            ));
            if item.group == "应用" && !cfg!(target_os = "macos") {
                options.push(action_option(
                    "新开实例",
                    "忽略已有窗口，重新启动应用",
                    "新",
                    4,
                    ActionKind::Primary(Action::OpenPathNewInstance(path.clone())),
                ));
            }
            if item.group != "应用" {
                options.push(action_option(
                    "在终端中打开所在位置",
                    path.parent().unwrap_or(path).display().to_string(),
                    "终",
                    4,
                    ActionKind::Primary(Action::OpenPathInTerminal(path.clone())),
                ));
                #[cfg(not(target_os = "macos"))]
                options.push(action_option(
                    "移到回收站",
                    "可稍后从回收站恢复",
                    "删",
                    1,
                    ActionKind::Primary(Action::MoveToRecycleBin(path.clone())),
                ));
            }
            if path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
            {
                options.push(action_option(
                    "以管理员身份运行",
                    path_text,
                    "管",
                    0,
                    ActionKind::Primary(Action::OpenPathAsAdmin(path.clone())),
                ));
            }
        }
        Action::Launch(program) => {
            options.push(action_option(
                "打开",
                (*program).to_owned(),
                "开",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
            options.push(action_option(
                "复制启动命令",
                (*program).to_owned(),
                "复",
                2,
                ActionKind::Primary(Action::CopyText((*program).to_owned())),
            ));
        }
        Action::OpenUri(uri) => {
            options.push(action_option(
                "打开链接",
                uri.clone(),
                "开",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
            options.push(action_option(
                "复制链接",
                uri.clone(),
                "链",
                2,
                ActionKind::Primary(Action::CopyText(uri.clone())),
            ));
            if uri.len() <= 4 * 1024 {
                options.push(action_option(
                    "生成二维码",
                    "使用本机网页打开二维码",
                    "码",
                    4,
                    ActionKind::Primary(Action::ShowQrCode(uri.clone())),
                ));
            }
        }
        Action::CopyText(text) => {
            let preview = text
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(72)
                .collect::<String>();
            options.push(action_option(
                "复制",
                preview,
                "复",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
            if text.len() <= 16 * 1024 && !text.contains('\n') {
                options.push(action_option(
                    "生成二维码",
                    "使用本机网页打开二维码",
                    "码",
                    4,
                    ActionKind::Primary(Action::ShowQrCode(text.clone())),
                ));
            }
        }
        Action::CopyClipboardEntry(sequence) => {
            options.push(action_option(
                "复制到剪贴板",
                item.title.clone(),
                "复",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
            options.push(action_option(
                "固定条目",
                "固定在剪贴板历史顶部",
                "钉",
                2,
                ActionKind::Primary(Action::PinClipboardEntry(*sequence)),
            ));
            options.push(action_option(
                "删除这一条",
                "从历史中移除，不影响系统剪贴板",
                "删",
                1,
                ActionKind::Primary(Action::RemoveClipboardEntry(*sequence)),
            ));
        }
        Action::FocusWindow(hwnd) => {
            options.push(action_option(
                "切换到窗口",
                item.title.clone(),
                "切",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
            for (title, subtitle, icon_text, accent, layout) in [
                (
                    "最大化窗口",
                    "铺满当前屏幕",
                    "大",
                    1,
                    WindowLayout::Maximize,
                ),
                ("左半屏", "贴靠到屏幕左侧", "左", 2, WindowLayout::Left),
                ("右半屏", "贴靠到屏幕右侧", "右", 2, WindowLayout::Right),
                (
                    "左上分屏",
                    "贴靠到屏幕左上象限",
                    "↖",
                    2,
                    WindowLayout::TopLeft,
                ),
                (
                    "右上分屏",
                    "贴靠到屏幕右上象限",
                    "↗",
                    2,
                    WindowLayout::TopRight,
                ),
                (
                    "窗口居中",
                    "在当前显示器居中",
                    "中",
                    4,
                    WindowLayout::Center,
                ),
            ] {
                options.push(action_option(
                    title,
                    subtitle,
                    icon_text,
                    accent,
                    ActionKind::Primary(Action::Layout(*hwnd, layout)),
                ));
            }
        }
        Action::TerminateProcess { pid, name } => {
            options.push(action_option(
                "结束进程",
                format!("{name} ({pid})"),
                "结",
                1,
                ActionKind::Primary(result.action.clone()),
            ));
            options.push(action_option(
                "复制进程名",
                name.clone(),
                "复",
                2,
                ActionKind::Primary(Action::CopyText(name.clone())),
            ));
            options.push(action_option(
                "复制 PID",
                pid.to_string(),
                "号",
                2,
                ActionKind::Primary(Action::CopyText(pid.to_string())),
            ));
            if let Some(path) = pipit_processes::image_path(*pid) {
                options.push(action_option(
                    if cfg!(target_os = "macos") {
                        "在访达中显示"
                    } else {
                        "在资源管理器中显示"
                    },
                    path.display().to_string(),
                    "显",
                    4,
                    ActionKind::Primary(Action::RevealPath(path)),
                ));
            }
        }
        _ => {
            options.push(action_option(
                "执行",
                item.subtitle.clone(),
                "行",
                0,
                ActionKind::Primary(result.action.clone()),
            ));
        }
    }
    if !matches!(result.action, Action::CopyText(_)) {
        options.push(action_option(
            "复制标题",
            item.title.clone(),
            "题",
            3,
            ActionKind::Primary(Action::CopyText(item.title.clone())),
        ));
    }
    options
}

fn context_action_option(choice: &ContextActionChoice) -> ActionOption {
    let snapshot = choice.snapshot.clone();
    ActionOption {
        ui: UiAction {
            title: snapshot.action.label.clone(),
            subtitle: snapshot.plugin_name.clone(),
            icon_text: choice.icon_text.clone(),
            icon_kind: choice.icon_kind.clone(),
            accent: choice.accent,
        },
        kind: ActionKind::Context(Box::new(snapshot)),
    }
}

fn secondary_action_options_for(result: &SearchResult) -> Vec<ActionOption> {
    result
        .secondary_actions
        .iter()
        .map(|(label, sec_action)| {
            action_option(
                label,
                "插件辅助动作",
                "插",
                4,
                ActionKind::Primary(sec_action.clone()),
            )
        })
        .collect()
}

#[cfg(test)]
fn action_options_for(result: &SearchResult) -> Vec<ActionOption> {
    action_options_for_panel(result, &[], false)
}

/// Fixed action-panel order: host actions (including copy title), then plugin
/// context actions, then the host "查看详情" entry for V5 dynamic results that
/// carry a detail, then the result's existing secondary actions.
fn action_options_for_panel(
    result: &SearchResult,
    context_choices: &[ContextActionChoice],
    has_dynamic_detail: bool,
) -> Vec<ActionOption> {
    let mut options = host_action_options_for(result);
    options.extend(context_choices.iter().map(context_action_option));
    if has_dynamic_detail {
        options.push(action_option(
            "查看详情",
            result.item.title.clone(),
            "详",
            4,
            ActionKind::Primary(Action::OpenDynamicDetail {
                plugin_id: result.plugin_id.clone().unwrap_or_default(),
                result_key: result.item.id,
            }),
        ));
    }
    options.extend(secondary_action_options_for(result));
    options
}

fn paginated_action_options(
    all_options: &[ActionOption],
    requested_page: usize,
) -> (Vec<ActionOption>, ActionPagePlan) {
    let plan = context_actions::action_page_plan(all_options.len(), requested_page);
    let mut options = all_options[plan.start..plan.end].to_vec();
    if plan.remaining > 0 {
        options.push(action_option(
            &format!("更多操作（{}）…", plan.remaining),
            "下一页",
            "更",
            4,
            ActionKind::PageNext,
        ));
    }
    if plan.has_previous {
        options.push(action_option(
            "返回",
            "上一页",
            "返",
            1,
            ActionKind::PageBack,
        ));
    }
    (options, plan)
}

fn host_context_target_for_state(
    state: &AppState,
    result: &SearchResult,
) -> Option<HostContextTarget> {
    if result.plugin_id.is_some() {
        return None;
    }
    match &state.backend {
        SearchBackend::Commands(catalog) => catalog.host_context_target_for(result),
        SearchBackend::Demo(_) => None,
    }
}

fn collect_context_choices_for_state(
    state: &AppState,
    result: &SearchResult,
) -> (Option<HostContextTarget>, Vec<ContextActionChoice>) {
    let target = host_context_target_for_state(state, result)
        .filter(|target| target.result_key == result.item.id);
    let choices = match &target {
        Some(target) => {
            context_actions::collect_context_actions_for_host(target, &state.installed_plugins)
        }
        None => Vec::new(),
    };
    (target, choices)
}

fn take_action_panel(
    action_options: &mut Vec<ActionOption>,
    action_panel: &mut Option<ActionPanelState>,
) -> bool {
    let had_panel = action_panel.is_some() || !action_options.is_empty();
    action_options.clear();
    action_options.shrink_to_fit();
    *action_panel = None;
    had_panel
}

fn clear_action_panel(state: &mut AppState) -> bool {
    take_action_panel(&mut state.action_options, &mut state.action_panel)
}

fn should_close_action_overlay(had_panel: bool, actions_open: bool) -> bool {
    had_panel && actions_open
}

fn invalidate_action_panel(view: Option<&LauncherWindow>, state: &mut AppState) -> bool {
    let had_panel = clear_action_panel(state);
    if let Some(view) = view
        && should_close_action_overlay(had_panel, view.is_actions_open())
    {
        view.close_actions();
    }
    had_panel
}

fn select_result_key(
    selected_key: &mut Option<u64>,
    action_options: &mut Vec<ActionOption>,
    action_panel: &mut Option<ActionPanelState>,
    key: u64,
) -> bool {
    *selected_key = Some(key);
    take_action_panel(action_options, action_panel)
}

fn select_result_in_state(state: &mut AppState, key: u64) -> bool {
    select_result_key(
        &mut state.selected_key,
        &mut state.action_options,
        &mut state.action_panel,
        key,
    )
}

fn page_action(
    key: &str,
    label: &str,
    primary: bool,
    danger: bool,
    align_right: bool,
) -> PageActionItem {
    PageActionItem {
        key: key.to_owned(),
        label: label.to_owned(),
        primary,
        danger,
        align_right,
    }
}

fn json_page_actions() -> Vec<PageActionItem> {
    vec![
        page_action("format", "格式化", true, false, false),
        page_action("minify", "压缩", false, false, false),
        page_action("validate", "校验", false, false, false),
        page_action("escape", "转义", false, false, false),
        page_action("unescape", "去转义", false, false, false),
        page_action("pick_file", "读取文件", false, false, true),
        page_action("clear", "清空", false, false, true),
        page_action("copy", "复制结果", false, false, true),
    ]
}

fn diff_page_actions() -> Vec<PageActionItem> {
    vec![
        page_action("compare", "对比", true, false, false),
        page_action("pick_left", "读取原文", false, false, true),
        page_action("pick_right", "读取对比", false, false, true),
        page_action("clear", "清空", false, false, true),
        page_action("copy", "复制 Patch", false, false, true),
    ]
}

fn clipboard_page_actions() -> Vec<PageActionItem> {
    vec![
        page_action("unpin_all", "取消全部固定", false, false, true),
        page_action("clear", "清空历史", false, true, true),
    ]
}

fn windows_page_actions() -> Vec<PageActionItem> {
    #[cfg(target_os = "macos")]
    if !pipit_platform_windows::window_access() {
        return vec![page_action(
            "accessibility",
            "打开辅助功能设置",
            true,
            false,
            true,
        )];
    }
    vec![
        page_action("maximize", "最大化", true, false, false),
        page_action("minimize", "最小化", false, false, false),
        page_action("restore", "恢复", false, false, false),
        page_action("left", "左半屏", false, false, false),
        page_action("right", "右半屏", false, false, false),
        page_action("top_left", "左上", false, false, false),
        page_action("top_right", "右上", false, false, false),
        page_action("center", "居中", false, false, true),
    ]
}

fn json_page(input: String, output: String, status: String, output_is_error: bool) -> LauncherPage {
    LauncherPage {
        kind: "json".to_owned(),
        title: "JSON 工具".to_owned(),
        subtitle: "本地处理 · 不上传内容 · 校验、格式化、压缩、转义与去转义".to_owned(),
        input_a: input,
        output,
        placeholder_a: "在此粘贴 JSON，或点击「读取文件」载入 UTF-8 文本…".to_owned(),
        status,
        note: "Ctrl+Enter 格式化".to_owned(),
        primary_key: "format".to_owned(),
        output_is_error,
        actions: json_page_actions(),
        ..LauncherPage::default()
    }
}

struct DiffViewData {
    lines: Vec<PageDiffLineItem>,
    added: usize,
    removed: usize,
}

fn diff_page(
    input_a: String,
    input_b: String,
    output: String,
    status: String,
    output_is_error: bool,
    diff: DiffViewData,
) -> LauncherPage {
    LauncherPage {
        kind: "diff".to_owned(),
        title: "文本 / 文件 Diff".to_owned(),
        subtitle: "git diff 统一差异视图 · 双栏行号 · 复制输出标准 patch".to_owned(),
        input_a,
        input_b,
        output,
        placeholder_a: "粘贴原始文本，或点击「读取原文」选择文件…".to_owned(),
        placeholder_b: "粘贴对比文本，或点击「读取对比」选择文件…".to_owned(),
        status,
        note: "Ctrl+Enter 对比".to_owned(),
        primary_key: "compare".to_owned(),
        output_is_error,
        actions: diff_page_actions(),
        diff_lines: diff.lines,
        diff_added: diff.added,
        diff_removed: diff.removed,
        ..LauncherPage::default()
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix = chars.by_ref().take(max_chars).collect::<String>();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn clipboard_preview(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "（空白文本）".to_owned()
    } else {
        truncate_chars(&collapsed, 110)
    }
}

fn clipboard_text_stats(text: &str) -> (usize, usize) {
    (text.chars().count(), text.lines().count().max(1))
}

fn clipboard_page_model(
    state: &AppState,
    filter: &str,
    selected: Option<u64>,
    status: Option<&str>,
) -> (LauncherPage, Option<u64>) {
    let terms = filter
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let pinned_state = match &state.backend {
        SearchBackend::Commands(catalog) => Some(catalog),
        SearchBackend::Demo(_) => None,
    };
    let mut matching = state
        .clipboard_entries
        .iter()
        .filter(|entry| {
            let text = entry.text.to_lowercase();
            terms.iter().all(|term| text.contains(term))
        })
        .map(|entry| {
            (
                entry,
                pinned_state.is_some_and(|catalog| catalog.is_clipboard_pinned(entry.sequence)),
            )
        })
        .collect::<Vec<_>>();
    matching.sort_by_key(|(entry, pinned)| (!*pinned, std::cmp::Reverse(entry.sequence)));

    let effective_selected = selected
        .filter(|sequence| {
            matching
                .iter()
                .any(|(entry, _)| entry.sequence == *sequence)
        })
        .or_else(|| matching.first().map(|(entry, _)| entry.sequence));
    let selected_row = effective_selected
        .and_then(|sequence| {
            matching
                .iter()
                .position(|(entry, _)| entry.sequence == sequence)
        })
        .map_or(-1, |index| index as i32);
    let rows = matching
        .iter()
        .map(|(entry, pinned)| {
            let (chars, lines) = clipboard_text_stats(&entry.text);
            let subtitle = if *pinned {
                format!("固定 · {chars} 字符 · {lines} 行")
            } else {
                format!("{chars} 字符 · {lines} 行")
            };
            PageRowItem {
                id: entry.sequence,
                title: clipboard_preview(&entry.text),
                subtitle,
                icon_kind: "clipboard".to_owned(),
                icon_text: "剪".to_owned(),
                accent: 4,
                selected: effective_selected == Some(entry.sequence),
                pinned: *pinned,
                icon: None,
            }
        })
        .collect::<Vec<_>>();
    let default_status = if state.clipboard_entries.is_empty() {
        "暂无记录 · 在任意应用复制文本后会自动出现".to_owned()
    } else if filter.trim().is_empty() {
        format!("共 {} 条 · Enter 复制 · 右键固定或取消固定", rows.len())
    } else {
        format!("筛选到 {} 条", rows.len())
    };
    let page = LauncherPage {
        kind: "clipboard".to_owned(),
        title: "剪贴板历史".to_owned(),
        subtitle: format!(
            "内置剪贴板插件 · {} 条文本记录",
            state.clipboard_entries.len()
        ),
        filter: filter.to_owned(),
        placeholder_filter: "筛选剪贴板内容…".to_owned(),
        status: status
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or(default_status),
        note: "Enter 复制 · 右键固定/取消固定 · ↑↓ 选择".to_owned(),
        actions: clipboard_page_actions(),
        rows,
        selected_row,
        ..LauncherPage::default()
    };
    (page, effective_selected)
}

fn window_row_id(hwnd: isize) -> u64 {
    hwnd as usize as u64
}

fn hwnd_from_row_id(id: u64) -> isize {
    id as usize as isize
}

fn windows_page_model(
    state: &AppState,
    filter: &str,
    selected: Option<u64>,
    status: Option<&str>,
) -> (LauncherPage, Option<u64>) {
    let terms = filter
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let windows = match &state.backend {
        SearchBackend::Commands(catalog) => catalog.window_entries(),
        SearchBackend::Demo(_) => &[],
    };
    let matching = windows
        .iter()
        .filter(|window| {
            let title = window.title.to_lowercase();
            let process = window.process_name.to_lowercase();
            terms
                .iter()
                .all(|term| title.contains(term) || process.contains(term))
        })
        .collect::<Vec<_>>();
    let effective_selected = selected
        .filter(|id| {
            matching
                .iter()
                .any(|window| window_row_id(window.hwnd) == *id)
        })
        .or_else(|| matching.first().map(|window| window_row_id(window.hwnd)));
    let selected_row = effective_selected
        .and_then(|id| {
            matching
                .iter()
                .position(|window| window_row_id(window.hwnd) == id)
        })
        .map_or(-1, |index| index as i32);
    let rows = matching
        .iter()
        .map(|window| {
            let title = if window.title.trim().is_empty() {
                "未命名窗口".to_owned()
            } else {
                truncate_chars(window.title.trim(), 90)
            };
            PageRowItem {
                id: window_row_id(window.hwnd),
                title,
                subtitle: window.process_name.clone(),
                icon_kind: "window".to_owned(),
                icon_text: "窗".to_owned(),
                accent: 5,
                selected: effective_selected == Some(window_row_id(window.hwnd)),
                pinned: false,
                icon: None,
            }
        })
        .collect::<Vec<_>>();
    let default_status = if rows.is_empty() {
        "未检测到可管理窗口 · 打开应用后会自动刷新".to_owned()
    } else if filter.trim().is_empty() {
        format!("{} 个窗口 · Enter 切换 · 右键最大化", rows.len())
    } else {
        format!("筛选到 {} 个窗口", rows.len())
    };
    #[cfg(target_os = "macos")]
    let default_status = if pipit_platform_windows::window_access() {
        default_status
    } else {
        "当前可切换应用。分屏需在辅助功能中允许 Pipit，授权后重新打开此页。".into()
    };
    let page = LauncherPage {
        kind: "windows".to_owned(),
        title: "窗口管理".to_owned(),
        subtitle: format!(
            "首方内置原生插件 builtin.windows · {} 个可管理窗口",
            windows.len()
        ),
        filter: filter.to_owned(),
        placeholder_filter: "筛选窗口标题或进程名…".to_owned(),
        status: status
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or(default_status),
        note: "Enter 切换 · 右键最大化 · ↑↓ 选择".to_owned(),
        primary_key: "maximize".to_owned(),
        actions: windows_page_actions(),
        rows,
        selected_row,
        ..LauncherPage::default()
    };
    (page, effective_selected)
}

fn close_active_page(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    state.borrow_mut().active_page = None;
    view.close_page();
}

fn set_page_status(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, message: &str) {
    match &mut state.borrow_mut().active_page {
        Some(ActivePage::Json { status, .. }) | Some(ActivePage::Diff { status, .. }) => {
            *status = message.to_owned();
        }
        Some(ActivePage::Clipboard { status, .. })
        | Some(ActivePage::Windows { status, .. })
        | Some(ActivePage::PluginList { status, .. })
        | Some(ActivePage::PluginDetail { status, .. })
        | Some(ActivePage::DynamicDetail { status, .. }) => {
            *status = message.to_owned();
        }
        None => {}
    }
    view.set_status(message);
    refresh_page_dynamic(view, state);
}

fn update_diff_status(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    status: &str,
    output_is_error: bool,
) {
    {
        let mut state_ref = state.borrow_mut();
        if let Some(ActivePage::Diff {
            status: slot,
            output_is_error: error_slot,
            ..
        }) = &mut state_ref.active_page
        {
            *slot = status.to_owned();
            *error_slot = output_is_error;
        }
    }
    view.set_status(status);
    refresh_page_dynamic(view, state);
}

fn pick_text_file_for_page(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    title: &str,
) -> Option<PathBuf> {
    let should_suppress = state.borrow().settings.hide_on_focus_lost;
    if should_suppress {
        view.begin_native_dialog();
    }
    let picked = pipit_platform_windows::pick_text_file(title);
    view.finish_native_dialog();
    picked
}

fn refresh_page_dynamic(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let current = state.borrow().active_page.clone();
    let Some(current) = current else {
        return;
    };
    match current {
        ActivePage::Json {
            status,
            output_is_error,
        } => {
            let page = json_page(
                view.page_input_a(),
                view.page_output(),
                status,
                output_is_error,
            );
            view.update_page_dynamic(&page);
        }
        ActivePage::Diff {
            diff_lines,
            added,
            removed,
            output,
            status,
            output_is_error,
        } => {
            let page = diff_page(
                view.page_input_a(),
                view.page_input_b(),
                output,
                status,
                output_is_error,
                DiffViewData {
                    lines: diff_lines,
                    added,
                    removed,
                },
            );
            view.update_page_dynamic(&page);
        }
        ActivePage::Clipboard {
            filter,
            selected,
            status,
        } => {
            let (page, effective_selected) = {
                let state_ref = state.borrow();
                clipboard_page_model(
                    &state_ref,
                    &filter,
                    selected,
                    (!status.trim().is_empty()).then_some(status.as_str()),
                )
            };
            if let Some(ActivePage::Clipboard {
                selected: selection,
                ..
            }) = &mut state.borrow_mut().active_page
            {
                *selection = effective_selected;
            }
            view.update_page_dynamic(&page);
        }
        ActivePage::Windows {
            filter,
            selected,
            status,
        } => {
            let (page, effective_selected) = {
                let state_ref = state.borrow();
                windows_page_model(
                    &state_ref,
                    &filter,
                    selected,
                    (!status.trim().is_empty()).then_some(status.as_str()),
                )
            };
            if let Some(ActivePage::Windows {
                selected: selection,
                ..
            }) = &mut state.borrow_mut().active_page
            {
                *selection = effective_selected;
            }
            view.update_page_dynamic(&page);
        }
        ActivePage::PluginList {
            plugin_id,
            page_id,
            filter,
            selected,
            status,
        } => {
            let model = {
                let state_ref = state.borrow();
                plugin_pages::build_plugin_page_model(
                    &state_ref.installed_plugins,
                    &state_ref.plugin_settings_cache,
                    &plugin_id,
                    &page_id,
                    &filter,
                    selected,
                    (!status.trim().is_empty()).then_some(status.as_str()),
                )
            };
            let Some((page, effective_selected)) = model else {
                close_active_page(view, state);
                return;
            };
            if let Some(ActivePage::PluginList {
                selected: selection,
                ..
            }) = &mut state.borrow_mut().active_page
            {
                *selection = effective_selected;
            }
            view.update_page_dynamic(&page);
        }
        ActivePage::PluginDetail {
            plugin_id,
            page_id,
            status,
        } => {
            let model = {
                let state_ref = state.borrow();
                plugin_pages::build_plugin_page_model(
                    &state_ref.installed_plugins,
                    &state_ref.plugin_settings_cache,
                    &plugin_id,
                    &page_id,
                    "",
                    None,
                    (!status.trim().is_empty()).then_some(status.as_str()),
                )
            };
            let Some((page, _)) = model else {
                close_active_page(view, state);
                return;
            };
            view.update_page_dynamic(&page);
        }
        ActivePage::DynamicDetail {
            plugin_name,
            detail,
            actions,
            status,
            ..
        } => {
            let page = dynamic_detail_page(&plugin_name, "", &detail, &actions, &status);
            view.update_page_dynamic(&page);
        }
    }
}

fn handle_page_action(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: &str) {
    let active = state.borrow().active_page.clone();
    match active {
        Some(ActivePage::Json { .. }) => handle_json_page_action(view, state, key),
        Some(ActivePage::Diff { .. }) => handle_diff_page_action(view, state, key),
        Some(ActivePage::Clipboard { .. }) => handle_clipboard_page_action(view, state, key),
        Some(ActivePage::Windows { .. }) => handle_windows_page_action(view, state, key),
        Some(ActivePage::PluginList {
            plugin_id, page_id, ..
        })
        | Some(ActivePage::PluginDetail {
            plugin_id, page_id, ..
        }) => {
            let resolved = {
                let state_ref = state.borrow();
                plugin_pages::resolve_page_toolbar_action(
                    &state_ref.installed_plugins,
                    &state_ref.plugin_settings_cache,
                    &plugin_id,
                    &page_id,
                    key,
                )
            };
            if let Some(action) = resolved {
                execute_action(action, view, state, 0);
            }
        }
        Some(ActivePage::DynamicDetail { .. }) => {
            if let Some(index) = detail_action_index(key) {
                handle_dynamic_detail_action(view, state, index);
            }
        }
        None => {}
    }
}

fn handle_dynamic_detail_action(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    let (plugin_id, spec, snapshot_current) = {
        let state_ref = state.borrow();
        let Some(ActivePage::DynamicDetail {
            plugin_id,
            resolved_scope_id,
            raw_scope_id,
            query,
            actions,
            ..
        }) = &state_ref.active_page
        else {
            return;
        };
        let Some(action) = actions.get(index) else {
            return;
        };
        let expected_scope = format!("{plugin_id}:{raw_scope_id}");
        let current = *resolved_scope_id == state_ref.dynamic_plugin_scope_id
            && expected_scope == state_ref.active_scope_id
            && *query == state_ref.dynamic_plugin_query;
        (plugin_id.clone(), action.spec.clone(), current)
    };
    if !snapshot_current {
        set_page_status(view, state, "详情已过期，请重新查询");
        return;
    }
    let Some(package) = state
        .borrow()
        .installed_plugins
        .iter()
        .find(|plugin| plugin.enabled && plugin.package.id == plugin_id)
        .map(|plugin| plugin.package.clone())
    else {
        set_page_status(view, state, "插件已停用或已卸载");
        return;
    };
    let action = match map_dynamic_action_spec(&package, &spec) {
        Ok(action) => action,
        Err(error) => {
            set_page_status(view, state, &format!("动作不可执行：{error}"));
            return;
        }
    };
    match action {
        Action::CopyText(text) => {
            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
                Ok(()) => set_page_status(view, state, &format!("已复制{}", spec.label)),
                Err(error) => set_page_status(view, state, &format!("无法复制：{error}")),
            }
        }
        Action::OpenUri(uri) => {
            execute_action(Action::OpenUri(uri), view, state, 0);
        }
        Action::Notify { title, body } => {
            let _ = pipit_platform_windows::show_notification(&title, &body);
            set_page_status(view, state, "已发送通知");
        }
        Action::DynamicEnterScope {
            plugin_id,
            scope_id,
        } => {
            execute_dynamic_enter_scope(view, state, &plugin_id, &scope_id);
        }
        Action::DynamicRetryQuery { plugin_id } => {
            execute_dynamic_retry_query(view, state, &plugin_id);
        }
        Action::OpenPluginSettings { plugin_id } => {
            open_plugin_settings_page(view, state, &plugin_id);
        }
        Action::PluginCommand {
            plugin_id,
            command_id,
            argument,
        } => {
            queue_plugin_command(view, state, &plugin_id, &command_id, &argument);
            let still_detail = matches!(
                state.borrow().active_page,
                Some(ActivePage::DynamicDetail { .. })
            );
            if still_detail {
                set_page_status(view, state, "插件正在执行…");
            }
        }
        _ => set_page_status(view, state, "动作不可执行"),
    }
}

fn handle_page_block_copy(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, index: usize) {
    let candidate = {
        let state_ref = state.borrow();
        let Some(ActivePage::DynamicDetail { detail, .. }) = &state_ref.active_page else {
            return;
        };
        detail_copyable_block(detail, index)
            .map(|(label, text)| (label.to_owned(), text.to_owned()))
    };
    let Some((label, text)) = candidate else {
        return;
    };
    match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
        Ok(()) => set_page_status(view, state, &format!("已复制{label}")),
        Err(error) => set_page_status(view, state, &format!("无法复制：{error}")),
    }
}

fn open_dynamic_detail(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    plugin_id: &str,
    result_key: u64,
) {
    let prepared = {
        let state_ref = state.borrow();
        let Some(result) = state_ref
            .current_results
            .iter()
            .find(|result| result.item.id == result_key)
        else {
            drop(state_ref);
            view.set_status("当前结果已失效");
            view.request_redraw();
            return;
        };
        if result.plugin_id.as_deref() != Some(plugin_id) {
            drop(state_ref);
            view.set_status("当前结果不属于该插件");
            view.request_redraw();
            return;
        }
        let Some(owner) = state_ref
            .dynamic_plugin_owner
            .as_ref()
            .filter(|owner| owner.package.id == plugin_id)
            .cloned()
        else {
            drop(state_ref);
            view.set_status("当前插件结果已失效");
            view.request_redraw();
            return;
        };
        let resolved = state_ref
            .scope_registry
            .parse_scoped_query(&state_ref.query, &state_ref.active_scope_id);
        if resolved.scope_id != state_ref.dynamic_plugin_scope_id
            || resolved.effective_query != state_ref.dynamic_plugin_query
        {
            drop(state_ref);
            view.set_status("详情已过期，请重新查询");
            view.request_redraw();
            return;
        }
        let raw_scope_id = match state_ref
            .scope_registry
            .get(&resolved.scope_id)
            .map(|scope| &scope.provider)
        {
            Some(scopes::ScopeProvider::PluginScoped { scope_id, .. }) => scope_id.clone(),
            _ => {
                drop(state_ref);
                view.set_status("当前作用域没有可用的插件详情");
                view.request_redraw();
                return;
            }
        };
        let Some(index) = dynamic_result_index(result_key) else {
            drop(state_ref);
            view.set_status("当前结果没有详情");
            view.request_redraw();
            return;
        };
        let Some(detail) = state_ref
            .dynamic_plugin_items
            .get(index)
            .and_then(|item| item.detail.clone())
        else {
            drop(state_ref);
            view.set_status("当前结果没有详情");
            view.request_redraw();
            return;
        };
        let scope_label = state_ref
            .scope_registry
            .get(&resolved.scope_id)
            .map(|scope| scope.label.clone())
            .unwrap_or_default();
        let plugin_name = owner.package.name.clone();
        let status = format!("{plugin_name} · Esc 返回");
        let actions = detail.actions.clone();
        let page = dynamic_detail_page(&plugin_name, &scope_label, &detail, &actions, &status);
        let active_page = ActivePage::DynamicDetail {
            plugin_id: plugin_id.to_owned(),
            plugin_name,
            result_key,
            resolved_scope_id: resolved.scope_id.clone(),
            raw_scope_id,
            query: resolved.effective_query.clone(),
            detail,
            actions,
            status: status.clone(),
        };
        (active_page, page)
    };
    let (active_page, page) = prepared;
    state.borrow_mut().active_page = Some(active_page);
    view.set_status(&page.status);
    view.show_page(page);
}

fn close_dynamic_detail_if_open(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) -> bool {
    let open = matches!(
        state.borrow().active_page,
        Some(ActivePage::DynamicDetail { .. })
    );
    if open {
        state.borrow_mut().active_page = None;
        view.close_page();
    }
    open
}

fn execute_dynamic_enter_scope(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    plugin_id: &str,
    raw_scope_id: &str,
) {
    let target = {
        let state_ref = state.borrow();
        let current = current_dynamic_plugin_id(&state_ref);
        match dynamic_enter_scope_target(
            current.as_deref(),
            &state_ref.installed_plugins,
            &state_ref.scope_registry,
            plugin_id,
            raw_scope_id,
        ) {
            Ok(full) => full,
            Err(message) => {
                drop(state_ref);
                view.set_status(message);
                view.request_redraw();
                return;
            }
        }
    };
    close_dynamic_detail_if_open(view, state);
    select_scope(view, state, &target);
}

fn execute_dynamic_retry_query(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    plugin_id: &str,
) {
    if current_dynamic_plugin_id(&state.borrow()).as_deref() != Some(plugin_id) {
        view.set_status("只能重试当前插件的查询");
        view.request_redraw();
        return;
    }
    retry_dynamic_query(view, state);
}

fn retry_dynamic_query(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    close_dynamic_detail_if_open(view, state);
    let prepared = {
        let mut state_ref = state.borrow_mut();
        prepare_dynamic_retry(&mut state_ref)
    };
    let Some((_plugin, _request)) = prepared else {
        view.set_status("当前没有可重试的动态查询");
        view.request_redraw();
        return;
    };
    refresh_current_view_with_mode(view, state, true, DynamicQueryMode::Retry);
    view.set_status("正在重新查询…");
    view.request_redraw();
}

fn open_plugin_settings_page(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    plugin_id: &str,
) {
    let allowed = {
        let state_ref = state.borrow();
        let current = current_dynamic_plugin_id(&state_ref);
        plugin_settings_route_allowed(current.as_deref(), &state_ref.installed_plugins, plugin_id)
    };
    if !allowed {
        view.set_status("只能打开当前插件的设置");
        view.request_redraw();
        return;
    }
    state.borrow_mut().active_page = None;
    if view.is_page_open() {
        view.close_page();
    }
    let snapshot = build_settings_snapshot(&state.borrow());
    if let Err(error) = view.show_settings_plugin(snapshot, plugin_id) {
        show_action_error(view, format!("无法打开插件设置：{error}"));
    }
}

fn handle_json_page_action(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: &str) {
    if !state.borrow().settings.plugins.transforms {
        close_active_page(view, state);
        return;
    }
    if key == "close" {
        close_active_page(view, state);
        return;
    }
    let mut input = view.page_input_a();
    let mut output = view.page_output();
    let status: String;
    let mut output_is_error = false;
    match key {
        "format" | "minify" => match devtools::json_format(&input, key == "minify") {
            Ok(result) => {
                let bytes = result.len();
                output = result;
                status = if key == "minify" {
                    format!("已压缩 JSON · {bytes} 字节")
                } else {
                    format!("已格式化 JSON · {bytes} 字节")
                };
            }
            Err(error) => {
                output = format!("JSON 错误：{error}");
                status = error;
                output_is_error = true;
            }
        },
        "validate" => match devtools::json_validate(&input) {
            Ok(message) => {
                output.clear();
                status = message;
            }
            Err(error) => {
                output = format!("JSON 错误：{error}");
                status = error;
                output_is_error = true;
            }
        },
        "escape" | "unescape" => {
            let result = if key == "escape" {
                devtools::json_escape(&input)
            } else {
                devtools::json_unescape(&input)
            };
            match result {
                Ok(result) => {
                    let chars = result.chars().count();
                    output = result;
                    status = if key == "escape" {
                        format!("转义完成 · {chars} 字符")
                    } else {
                        format!("去转义完成 · {chars} 字符")
                    };
                }
                Err(error) => {
                    output = format!("处理失败：{error}");
                    status = error;
                    output_is_error = true;
                }
            }
        }
        "pick_file" => {
            let Some(path) = pick_text_file_for_page(view, state, "选择 JSON 或文本文件")
            else {
                return;
            };
            match devtools::load_text_file(&path) {
                Ok(text) => {
                    let chars = text.chars().count();
                    input = text;
                    view.set_page_input_a(&input);
                    output.clear();
                    status = format!(
                        "已读取 {} · {chars} 字符",
                        path.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string())
                    );
                }
                Err(error) => {
                    output = format!("读取失败：{error}");
                    status = error;
                    output_is_error = true;
                }
            }
        }
        "clear" => {
            input.clear();
            output.clear();
            view.set_page_input_a("");
            status = "已清空输入与结果".to_owned();
        }
        "copy" => {
            if output.is_empty() {
                status = "暂无可复制的结果".to_owned();
                output_is_error = true;
            } else {
                match arboard::Clipboard::new()
                    .and_then(|mut clipboard| clipboard.set_text(output.clone()))
                {
                    Ok(()) => status = "已复制结果".to_owned(),
                    Err(error) => {
                        status = format!("无法复制结果：{error}");
                        output_is_error = true;
                    }
                }
            }
        }
        _ => return,
    }
    state.borrow_mut().active_page = Some(ActivePage::Json {
        status: status.clone(),
        output_is_error,
    });
    view.set_status(&status);
    let page = json_page(input, output, status, output_is_error);
    view.update_page_dynamic(&page);
}

fn handle_diff_page_action(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: &str) {
    if !state.borrow().settings.plugins.transforms {
        close_active_page(view, state);
        return;
    }
    match key {
        "close" => {
            close_active_page(view, state);
            return;
        }
        "clear" => {
            view.set_page_inputs("", "");
            let status = "已清空原文、对比文本与差异结果".to_owned();
            state.borrow_mut().active_page = Some(ActivePage::Diff {
                diff_lines: Vec::new(),
                added: 0,
                removed: 0,
                output: String::new(),
                status: status.clone(),
                output_is_error: false,
            });
            view.set_status(&status);
            let page = diff_page(
                String::new(),
                String::new(),
                String::new(),
                status,
                false,
                DiffViewData {
                    lines: Vec::new(),
                    added: 0,
                    removed: 0,
                },
            );
            view.update_page_dynamic(&page);
            return;
        }
        "copy" => {
            let output = view.page_output();
            if output.is_empty() {
                update_diff_status(view, state, "暂无可复制的差异 Patch", true);
                return;
            }
            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(output)) {
                Ok(()) => update_diff_status(view, state, "已复制 unified git diff Patch", false),
                Err(error) => {
                    let message = format!("无法复制差异 Patch：{error}");
                    update_diff_status(view, state, &message, true);
                }
            }
            return;
        }
        "pick_left" | "pick_right" => {
            let title = if key == "pick_left" {
                "选择原始文本文件"
            } else {
                "选择对比文本文件"
            };
            let Some(path) = pick_text_file_for_page(view, state, title) else {
                return;
            };
            match devtools::load_text_file(&path) {
                Ok(text) => {
                    if key == "pick_left" {
                        view.set_page_input_a(&text);
                    } else {
                        view.set_page_input_b(&text);
                    }
                }
                Err(error) => {
                    {
                        let mut state_ref = state.borrow_mut();
                        if let Some(ActivePage::Diff {
                            diff_lines,
                            added,
                            removed,
                            output,
                            status,
                            output_is_error,
                        }) = &mut state_ref.active_page
                        {
                            diff_lines.clear();
                            *added = 0;
                            *removed = 0;
                            *output = format!("读取失败：{error}");
                            *status = error;
                            *output_is_error = true;
                        }
                    }
                    refresh_page_dynamic(view, state);
                    view.set_status("无法读取所选文件");
                    return;
                }
            }
        }
        "compare" => {}
        _ => return,
    }

    let input_a = view.page_input_a();
    let input_b = view.page_input_b();
    match devtools::diff_text(&input_a, &input_b) {
        Ok(result) => {
            let diff_lines = result
                .lines
                .iter()
                .map(|line| PageDiffLineItem {
                    old_line: line.old_line.map_or_else(String::new, |n| n.to_string()),
                    new_line: line.new_line.map_or_else(String::new, |n| n.to_string()),
                    marker: line.marker.to_owned(),
                    text: line.content.clone(),
                    tone: match line.tone {
                        devtools::DiffTone::Context => "context",
                        devtools::DiffTone::Added => "added",
                        devtools::DiffTone::Removed => "removed",
                        devtools::DiffTone::Meta => "meta",
                        devtools::DiffTone::Hunk => "hunk",
                    }
                    .to_owned(),
                })
                .collect::<Vec<_>>();
            let status = if result.added == 0 && result.removed == 0 {
                "两段文本完全一致，无差异".to_owned()
            } else {
                format!(
                    "git diff 完成 · 新增 {} 行 · 删除 {} 行",
                    result.added, result.removed
                )
            };
            let output = result.text;
            let added = result.added;
            let removed = result.removed;
            {
                let mut state_ref = state.borrow_mut();
                state_ref.active_page = Some(ActivePage::Diff {
                    diff_lines: diff_lines.clone(),
                    added,
                    removed,
                    output: output.clone(),
                    status: status.clone(),
                    output_is_error: false,
                });
            }
            view.set_status(&status);
            let page = diff_page(
                input_a,
                input_b,
                output,
                status,
                false,
                DiffViewData {
                    lines: diff_lines,
                    added,
                    removed,
                },
            );
            view.update_page_dynamic(&page);
        }
        Err(error) => {
            let output = format!("对比失败：{error}");
            {
                let mut state_ref = state.borrow_mut();
                state_ref.active_page = Some(ActivePage::Diff {
                    diff_lines: Vec::new(),
                    added: 0,
                    removed: 0,
                    output: output.clone(),
                    status: error.clone(),
                    output_is_error: true,
                });
            }
            view.set_status(&error);
            let page = diff_page(
                input_a,
                input_b,
                output,
                error,
                true,
                DiffViewData {
                    lines: Vec::new(),
                    added: 0,
                    removed: 0,
                },
            );
            view.update_page_dynamic(&page);
        }
    }
}

fn handle_clipboard_page_action(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: &str) {
    match key {
        "close" => close_active_page(view, state),
        "clear" => {
            {
                let mut state_ref = state.borrow_mut();
                state_ref.clipboard_entries.clear();
                state_ref.clipboard_sequence = 0;
                state_ref.status_hint = "剪贴板历史已清空".to_owned();
                if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                    catalog.clear_pinned_clipboard();
                    catalog.set_clipboard_entries(Vec::new());
                }
                if let Some(ActivePage::Clipboard {
                    selected, status, ..
                }) = &mut state_ref.active_page
                {
                    *selected = None;
                    *status = "剪贴板历史已清空".to_owned();
                }
            }
            let _ = pipit_platform_windows::clear_clipboard_store();
            refresh_current_view(view, state);
            refresh_page_dynamic(view, state);
            view.set_status("剪贴板历史已清空");
        }
        "unpin_all" => {
            {
                let mut state_ref = state.borrow_mut();
                if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                    catalog.clear_pinned_clipboard();
                }
                if let Some(ActivePage::Clipboard { status, .. }) = &mut state_ref.active_page {
                    *status = "已取消全部固定".to_owned();
                }
            }
            refresh_current_view(view, state);
            refresh_page_dynamic(view, state);
            view.set_status("已取消全部固定");
        }
        _ => {}
    }
}

fn apply_window_layout_result(hwnd: isize, layout: WindowLayout) -> Result<(), String> {
    match layout {
        WindowLayout::Maximize => pipit_platform_windows::maximize_window(hwnd),
        WindowLayout::Minimize => pipit_platform_windows::minimize_window(hwnd),
        WindowLayout::Restore => pipit_platform_windows::restore_window(hwnd),
        WindowLayout::Left => pipit_platform_windows::snap_window_left(hwnd),
        WindowLayout::Right => pipit_platform_windows::snap_window_right(hwnd),
        WindowLayout::TopLeft => pipit_platform_windows::snap_window_top_left(hwnd),
        WindowLayout::TopRight => pipit_platform_windows::snap_window_top_right(hwnd),
        WindowLayout::Center => pipit_platform_windows::center_window_on_monitor(hwnd),
    }
}

fn selected_window_hwnd(state: &Rc<RefCell<AppState>>) -> Option<isize> {
    let state_ref = state.borrow();
    let Some(ActivePage::Windows {
        filter, selected, ..
    }) = &state_ref.active_page
    else {
        return None;
    };
    let (page, effective) = windows_page_model(&state_ref, filter, *selected, None);
    page.rows
        .iter()
        .find(|row| Some(row.id) == effective)
        .map(|row| hwnd_from_row_id(row.id))
}

fn handle_windows_page_action(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: &str) {
    if key == "close" {
        close_active_page(view, state);
        return;
    }
    #[cfg(target_os = "macos")]
    if key == "accessibility" {
        if let Err(e) = pipit_platform_windows::open_settings_uri(
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
        ) {
            set_page_status(view, state, &e);
        }
        return;
    }
    let layout = match key {
        "maximize" => WindowLayout::Maximize,
        "minimize" => WindowLayout::Minimize,
        "restore" => WindowLayout::Restore,
        "left" => WindowLayout::Left,
        "right" => WindowLayout::Right,
        "top_left" => WindowLayout::TopLeft,
        "top_right" => WindowLayout::TopRight,
        "center" => WindowLayout::Center,
        _ => return,
    };
    let Some(hwnd) = selected_window_hwnd(state) else {
        set_page_status(view, state, "请先选择一个可管理的窗口");
        return;
    };
    match apply_window_layout_result(hwnd, layout) {
        Ok(()) => {
            state.borrow_mut().active_page = None;
            let _ = view.hide();
        }
        Err(error) => {
            let message = format!("无法调整窗口：{error}");
            set_page_status(view, state, &message);
        }
    }
}

fn handle_page_filter_edited(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, text: &str) {
    {
        let mut state_ref = state.borrow_mut();
        match &mut state_ref.active_page {
            Some(ActivePage::Clipboard {
                filter,
                selected,
                status,
            })
            | Some(ActivePage::Windows {
                filter,
                selected,
                status,
            })
            | Some(ActivePage::PluginList {
                filter,
                selected,
                status,
                ..
            }) => {
                *filter = text.to_owned();
                *selected = None;
                status.clear();
            }
            _ => return,
        }
    }
    refresh_page_dynamic(view, state);
    view.scroll_page_row(0);
}

fn handle_page_row_selected(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, index: usize) {
    let active = state.borrow().active_page.clone();
    let Some(active) = active else {
        return;
    };
    match active {
        ActivePage::Clipboard {
            filter, selected, ..
        } => {
            let id = {
                let state_ref = state.borrow();
                clipboard_page_model(&state_ref, &filter, selected, None)
                    .0
                    .rows
                    .get(index)
                    .map(|row| row.id)
            };
            if let Some(id) = id {
                {
                    let mut state_ref = state.borrow_mut();
                    if let Some(ActivePage::Clipboard { selected: slot, .. }) =
                        &mut state_ref.active_page
                    {
                        *slot = Some(id);
                    }
                }
                refresh_page_dynamic(view, state);
            }
        }
        ActivePage::Windows {
            filter, selected, ..
        } => {
            let id = {
                let state_ref = state.borrow();
                windows_page_model(&state_ref, &filter, selected, None)
                    .0
                    .rows
                    .get(index)
                    .map(|row| row.id)
            };
            if let Some(id) = id {
                {
                    let mut state_ref = state.borrow_mut();
                    if let Some(ActivePage::Windows { selected: slot, .. }) =
                        &mut state_ref.active_page
                    {
                        *slot = Some(id);
                    }
                }
                refresh_page_dynamic(view, state);
            }
        }
        ActivePage::PluginList {
            plugin_id,
            page_id,
            filter,
            selected,
            ..
        } => {
            let id = {
                let state_ref = state.borrow();
                plugin_pages::build_plugin_page_model(
                    &state_ref.installed_plugins,
                    &state_ref.plugin_settings_cache,
                    &plugin_id,
                    &page_id,
                    &filter,
                    selected,
                    None,
                )
                .and_then(|(page, _)| page.rows.get(index).map(|row| row.id))
            };
            if let Some(id) = id {
                {
                    let mut state_ref = state.borrow_mut();
                    if let Some(ActivePage::PluginList { selected: slot, .. }) =
                        &mut state_ref.active_page
                    {
                        *slot = Some(id);
                    }
                }
                refresh_page_dynamic(view, state);
            }
        }
        _ => {}
    }
}

fn handle_page_move_selection(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, delta: i32) {
    let active = state.borrow().active_page.clone();
    let Some(active) = active else {
        return;
    };
    let (rows, selected_row) = {
        let state_ref = state.borrow();
        match active {
            ActivePage::Clipboard {
                filter, selected, ..
            } => {
                let (page, _) = clipboard_page_model(&state_ref, &filter, selected, None);
                (page.rows, page.selected_row)
            }
            ActivePage::Windows {
                filter, selected, ..
            } => {
                let (page, _) = windows_page_model(&state_ref, &filter, selected, None);
                (page.rows, page.selected_row)
            }
            ActivePage::PluginList {
                plugin_id,
                page_id,
                filter,
                selected,
                ..
            } => {
                let Some((page, _)) = plugin_pages::build_plugin_page_model(
                    &state_ref.installed_plugins,
                    &state_ref.plugin_settings_cache,
                    &plugin_id,
                    &page_id,
                    &filter,
                    selected,
                    None,
                ) else {
                    return;
                };
                (page.rows, page.selected_row)
            }
            _ => return,
        }
    };
    if rows.is_empty() {
        return;
    }
    let len = rows.len() as i32;
    let next = if selected_row < 0 {
        if delta >= 0 { 0 } else { len - 1 }
    } else {
        (selected_row + delta).rem_euclid(len)
    };
    let Some(row) = rows.get(next as usize) else {
        return;
    };
    let id = row.id;
    {
        let mut state_ref = state.borrow_mut();
        match &mut state_ref.active_page {
            Some(ActivePage::Clipboard { selected: slot, .. })
            | Some(ActivePage::Windows { selected: slot, .. })
            | Some(ActivePage::PluginList { selected: slot, .. }) => *slot = Some(id),
            _ => return,
        }
    }
    refresh_page_dynamic(view, state);
    view.scroll_page_row(next);
}

fn handle_page_row_activated(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, index: usize) {
    let active = state.borrow().active_page.clone();
    let Some(active) = active else {
        return;
    };
    match active {
        ActivePage::Clipboard {
            filter, selected, ..
        } => {
            let text = {
                let state_ref = state.borrow();
                let (page, _) = clipboard_page_model(&state_ref, &filter, selected, None);
                let Some(row) = page.rows.get(index) else {
                    return;
                };
                state_ref
                    .clipboard_entries
                    .iter()
                    .find(|entry| entry.sequence == row.id)
                    .map(|entry| entry.text.clone())
            };
            let Some(text) = text else {
                set_page_status(view, state, "该剪贴板条目已不存在");
                return;
            };
            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
                Ok(()) => {
                    state.borrow_mut().active_page = None;
                    view.close_page();
                    let _ = view.hide();
                }
                Err(error) => {
                    let message = format!("无法复制到剪贴板：{error}");
                    set_page_status(view, state, &message);
                }
            }
        }
        ActivePage::Windows {
            filter, selected, ..
        } => {
            let hwnd = {
                let state_ref = state.borrow();
                let (page, _) = windows_page_model(&state_ref, &filter, selected, None);
                let Some(row) = page.rows.get(index) else {
                    return;
                };
                hwnd_from_row_id(row.id)
            };
            state.borrow_mut().active_page = None;
            view.close_page();
            let _ = view.hide();
            let _ = std::thread::Builder::new()
                .name("pipit-focus-window".to_owned())
                .spawn(move || {
                    let _ = pipit_platform_windows::focus_window(hwnd);
                });
        }
        ActivePage::PluginList {
            plugin_id,
            page_id,
            filter,
            selected,
            ..
        } => {
            let resolved = {
                let state_ref = state.borrow();
                plugin_pages::build_plugin_page_model(
                    &state_ref.installed_plugins,
                    &state_ref.plugin_settings_cache,
                    &plugin_id,
                    &page_id,
                    &filter,
                    selected,
                    None,
                )
                .and_then(|(page, _)| page.rows.get(index).map(|row| row.id))
                .and_then(|item_id| {
                    plugin_pages::resolve_page_item_action(
                        &state_ref.installed_plugins,
                        &state_ref.plugin_settings_cache,
                        &plugin_id,
                        &page_id,
                        item_id,
                    )
                })
            };
            if let Some(action) = resolved {
                execute_action(action, view, state, 0);
            }
        }
        _ => {}
    }
}

fn handle_page_row_secondary_activated(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    index: usize,
) {
    let active = state.borrow().active_page.clone();
    let Some(active) = active else {
        return;
    };
    match active {
        ActivePage::Clipboard {
            filter, selected, ..
        } => {
            let sequence = {
                let state_ref = state.borrow();
                let (page, _) = clipboard_page_model(&state_ref, &filter, selected, None);
                let Some(row) = page.rows.get(index) else {
                    return;
                };
                row.id
            };
            let pinned = {
                let mut state_ref = state.borrow_mut();
                let pinned = if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                    if catalog.is_clipboard_pinned(sequence) {
                        catalog.unpin_clipboard(sequence);
                        false
                    } else {
                        catalog.pin_clipboard(sequence);
                        true
                    }
                } else {
                    false
                };
                if let Some(ActivePage::Clipboard {
                    status,
                    selected: slot,
                    ..
                }) = &mut state_ref.active_page
                {
                    *slot = Some(sequence);
                    *status = if pinned {
                        "已固定该剪贴板条目".to_owned()
                    } else {
                        "已取消固定该剪贴板条目".to_owned()
                    };
                }
                pinned
            };
            refresh_current_view(view, state);
            refresh_page_dynamic(view, state);
            view.set_status(if pinned {
                "已固定该剪贴板条目"
            } else {
                "已取消固定该剪贴板条目"
            });
        }
        ActivePage::Windows {
            filter, selected, ..
        } => {
            let hwnd = {
                let state_ref = state.borrow();
                let (page, _) = windows_page_model(&state_ref, &filter, selected, None);
                let Some(row) = page.rows.get(index) else {
                    return;
                };
                hwnd_from_row_id(row.id)
            };
            match apply_window_layout_result(hwnd, WindowLayout::Maximize) {
                Ok(()) => {
                    state.borrow_mut().active_page = None;
                    view.close_page();
                    let _ = view.hide();
                }
                Err(error) => {
                    let message = format!("无法最大化该窗口：{error}");
                    set_page_status(view, state, &message);
                }
            }
        }
        _ => {}
    }
}

fn open_json_page(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: u64) {
    if !state.borrow().settings.plugins.transforms {
        show_action_error(view, "开发转换工具插件已停用，请先在设置中开启".to_owned());
        return;
    }
    record_success(state, key);
    let status = "粘贴 JSON 后按 Ctrl+Enter 格式化，也可校验、压缩、转义或去转义".to_owned();
    state.borrow_mut().active_page = Some(ActivePage::Json {
        status: status.clone(),
        output_is_error: false,
    });
    view.set_status(&status);
    view.show_page(json_page(String::new(), String::new(), status, false));
}

fn open_diff_page(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: u64) {
    if !state.borrow().settings.plugins.transforms {
        show_action_error(view, "开发转换工具插件已停用，请先在设置中开启".to_owned());
        return;
    }
    record_success(state, key);
    let status = "粘贴左右文本后按 Ctrl+Enter 生成 git diff，也可读取本地 UTF-8 文件".to_owned();
    state.borrow_mut().active_page = Some(ActivePage::Diff {
        diff_lines: Vec::new(),
        added: 0,
        removed: 0,
        output: String::new(),
        status: status.clone(),
        output_is_error: false,
    });
    view.set_status(&status);
    view.show_page(diff_page(
        String::new(),
        String::new(),
        String::new(),
        status,
        false,
        DiffViewData {
            lines: Vec::new(),
            added: 0,
            removed: 0,
        },
    ));
}

fn open_clipboard_page(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: u64) {
    let (enabled, page_enabled) = {
        let state_ref = state.borrow();
        (
            state_ref.settings.plugins.clipboard && state_ref.clipboard_watcher.is_some(),
            state_ref.settings.plugins.clipboard_page,
        )
    };
    if !enabled {
        show_action_error(view, "请先在设置中开启剪贴板历史插件".to_owned());
        return;
    }
    if !page_enabled {
        show_action_error(view, "剪贴板二级页面已在设置中关闭".to_owned());
        return;
    }
    record_success(state, key);
    let (page, effective_selected) = {
        let state_ref = state.borrow();
        clipboard_page_model(&state_ref, "", None, None)
    };
    state.borrow_mut().active_page = Some(ActivePage::Clipboard {
        filter: String::new(),
        selected: effective_selected,
        status: String::new(),
    });
    view.set_status(&page.status);
    view.show_page(page);
}

fn open_windows_page(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: u64) {
    if !state.borrow().settings.plugins.windows {
        show_action_error(view, "窗口管理插件已停用，请先在设置中开启".to_owned());
        return;
    }
    record_success(state, key);
    let (page, effective_selected) = {
        let state_ref = state.borrow();
        windows_page_model(&state_ref, "", None, None)
    };
    state.borrow_mut().active_page = Some(ActivePage::Windows {
        filter: String::new(),
        selected: effective_selected,
        status: String::new(),
    });
    view.set_status(&page.status);
    view.show_page(page);
    let files_handle = view.files_handle();
    let _ = std::thread::Builder::new()
        .name("pipit-window-page-refresh".to_owned())
        .spawn(move || {
            let windows = pipit_platform_windows::list_windows(500)
                .into_iter()
                .map(|window| pipit_ui::WindowHit {
                    hwnd: window.hwnd,
                    title: window.title,
                    process_name: window.process_name,
                })
                .collect::<Vec<_>>();
            files_handle.report_windows(windows);
        });
}

fn execute_action(action: Action, view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: u64) {
    match action {
        Action::EnableClipboard => enable_clipboard(view, state, false, true),
        Action::EnableClipboardPersistent => enable_clipboard(view, state, true, true),
        Action::DisableClipboard => disable_clipboard(view, state),
        Action::ClearClipboard => clear_clipboard(view, state),
        Action::OpenClipboardPage => open_clipboard_page(view, state, key),
        Action::OpenJsonTool => open_json_page(view, state, key),
        Action::OpenDiffTool => open_diff_page(view, state, key),
        Action::OpenWindowsPage => open_windows_page(view, state, key),
        Action::OpenPluginPage { plugin_id, page_id } => {
            open_plugin_page(view, state, &plugin_id, &page_id, key)
        }
        Action::OpenDynamicDetail {
            plugin_id,
            result_key,
        } => open_dynamic_detail(view, state, &plugin_id, result_key),
        Action::DynamicEnterScope {
            plugin_id,
            scope_id,
        } => execute_dynamic_enter_scope(view, state, &plugin_id, &scope_id),
        Action::DynamicRetryQuery { plugin_id } => {
            execute_dynamic_retry_query(view, state, &plugin_id)
        }
        Action::OpenPluginSettings { plugin_id } => {
            open_plugin_settings_page(view, state, &plugin_id)
        }
        Action::Notify { title, body } => {
            let _ = pipit_platform_windows::show_notification(&title, &body);
            view.set_status("已发送通知");
        }
        Action::PluginCommand {
            plugin_id,
            command_id,
            argument,
        } => {
            queue_plugin_command(view, state, &plugin_id, &command_id, &argument);
        }
        Action::QuickLinkAdd {
            keyword,
            title,
            url_template,
        } => save_quicklink(
            view,
            state,
            QuickLink {
                keyword,
                title,
                url_template,
            },
        ),
        Action::QuickLinkRemove(keyword) => remove_quicklink(view, state, &keyword),
        Action::OpenQuickLinksFile => {
            let path = {
                let mut state = state.borrow_mut();
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    catalog.quicklinks().path().map(PathBuf::from)
                } else {
                    None
                }
            };
            if let Some(path) = path {
                match pipit_platform_windows::open_path(&path) {
                    Ok(()) => {
                        record_success(state, key);
                        let _ = view.hide();
                    }
                    Err(error) => show_action_error(view, format!("无法打开快捷链接文件：{error}")),
                }
            }
        }
        Action::OpenSearchFoldersFile => match file_index::ensure_folders_file() {
            Ok(path) => match pipit_platform_windows::open_path(&path) {
                Ok(()) => {
                    record_success(state, key);
                    let _ = view.hide();
                }
                Err(error) => {
                    show_action_error(view, format!("无法打开搜索文件夹配置：{error}"));
                }
            },
            Err(error) => show_action_error(view, format!("无法创建搜索文件夹配置：{error}")),
        },
        Action::OpenDataFolder => match file_index::ensure_data_dir() {
            Ok(directory) => match pipit_platform_windows::open_path(&directory) {
                Ok(()) => {
                    record_success(state, key);
                    let _ = view.hide();
                }
                Err(error) => {
                    show_action_error(view, format!("无法打开数据目录：{error}"));
                }
            },
            Err(error) => show_action_error(view, format!("无法创建数据目录：{error}")),
        },
        Action::RefreshFileIndex => {
            if start_file_index_refresh(view) {
                view.set_status("正在刷新文件索引…");
                view.request_redraw();
            } else {
                show_action_error(view, "无法开始刷新文件索引".to_owned());
            }
        }
        Action::Layout(hwnd, layout) => execute_window_layout(view, hwnd, layout),
        Action::FocusWindow(hwnd) => {
            record_success(state, key);
            let _ = view.hide();
            let _ = std::thread::Builder::new()
                .name("pipit-focus-window".to_owned())
                .spawn(move || {
                    let _ = pipit_platform_windows::focus_window(hwnd);
                });
        }
        Action::TerminateProcess { pid, name } => {
            if let Some(reason) =
                pipit_processes::termination_refusal(pid, pipit_processes::current_pid(), &name)
            {
                show_action_error(view, format!("无法结束进程：{reason}"));
                return;
            }
            let confirmed = pipit_platform_windows::confirm(
                "Pipit",
                &format!("结束进程 {name} ({pid})？未保存的数据可能丢失。"),
            );
            if confirmed {
                match pipit_processes::terminate(pid, pipit_processes::TerminateSignal::Force) {
                    Ok(()) => {
                        record_success(state, key);
                        let _ = view.hide();
                    }
                    Err(error) => show_action_error(view, format!("无法结束进程：{error}")),
                }
            }
        }
        Action::LockWorkstation => {
            let _ = view.hide();
            if let Err(error) = pipit_platform_windows::lock_workstation() {
                show_action_error(view, format!("无法锁定工作站：{error}"));
            } else {
                record_success(state, key);
            }
        }
        Action::OpenRecycleBin => match pipit_platform_windows::open_recycle_bin() {
            Ok(()) => {
                record_success(state, key);
                let _ = view.hide();
            }
            Err(error) => show_action_error(view, format!("无法打开回收站：{error}")),
        },
        Action::EmptyRecycleBin => {
            if pipit_platform_windows::confirm(
                "Pipit",
                "确定要清空回收站吗？此操作不可撤销，所有已删除文件将被永久移除。",
            ) {
                match pipit_platform_windows::empty_recycle_bin() {
                    Ok(()) => {
                        record_success(state, key);
                        let _ = view.hide();
                    }
                    Err(error) => {
                        show_action_error(view, format!("无法清空回收站：{error}"));
                    }
                }
            }
        }
        Action::SleepSystem => {
            if pipit_platform_windows::confirm("Pipit", "确定让电脑进入睡眠吗？") {
                let _ = view.hide();
                if let Err(error) = pipit_platform_windows::sleep_system() {
                    show_action_error(view, format!("无法进入睡眠：{error}"));
                } else {
                    record_success(state, key);
                }
            }
        }
        Action::RestartSystem => {
            if pipit_platform_windows::confirm(
                "Pipit",
                "确定重新启动电脑吗？请先保存正在编辑的文件。",
            ) {
                match pipit_platform_windows::restart_system() {
                    Ok(()) => {
                        record_success(state, key);
                        let _ = view.hide();
                    }
                    Err(error) => show_action_error(view, format!("无法重启电脑：{error}")),
                }
            }
        }
        Action::PowerOffSystem => {
            if pipit_platform_windows::confirm("Pipit", "确定关闭电脑吗？请先保存正在编辑的文件。")
            {
                match pipit_platform_windows::power_off_system() {
                    Ok(()) => {
                        record_success(state, key);
                        let _ = view.hide();
                    }
                    Err(error) => show_action_error(view, format!("无法关机：{error}")),
                }
            }
        }
        Action::LogOffUser => {
            if pipit_platform_windows::confirm(
                "Pipit",
                "确定注销当前用户吗？未保存的工作可能丢失。",
            ) {
                match pipit_platform_windows::log_off_user() {
                    Ok(()) => {
                        record_success(state, key);
                        let _ = view.hide();
                    }
                    Err(error) => show_action_error(view, format!("无法注销：{error}")),
                }
            }
        }
        Action::ConfirmQuit => {
            if pipit_platform_windows::confirm("Pipit", "确定退出 Pipit？注销热键后需要重新启动。")
            {
                let _ = slint::quit_event_loop();
            }
        }
        Action::Launch(program) => {
            record_success(state, key);
            let _ = view.hide();
            let (behavior, process_names) =
                launch_policy_for_program(program, &state.borrow().settings);
            let _ = std::thread::Builder::new()
                .name("pipit-launch-program".to_owned())
                .spawn(move || {
                    if behavior == LaunchBehavior::FocusExisting
                        && let Some(hwnd) = pipit_platform_windows::find_window_by_process_names(
                            &process_names.iter().map(String::as_str).collect::<Vec<_>>(),
                        )
                        && pipit_platform_windows::focus_window(hwnd).is_ok()
                    {
                        return;
                    }
                    let _ = Command::new(program).spawn();
                });
        }
        Action::OpenPath(path) => {
            record_success(state, key);
            let _ = view.hide();
            let files_handle = view.files_handle();
            let (behavior, process_names) = {
                let state_ref = state.borrow();
                launch_policy_for_path(&path, &state_ref.current_results, key, &state_ref.settings)
            };
            let _ = std::thread::Builder::new()
                .name("pipit-open-path".to_owned())
                .spawn(move || {
                    if behavior == LaunchBehavior::FocusExisting
                        && !process_names.is_empty()
                        && let Some(hwnd) = pipit_platform_windows::find_window_by_process_names(
                            &process_names.iter().map(String::as_str).collect::<Vec<_>>(),
                        )
                        && pipit_platform_windows::focus_window(hwnd).is_ok()
                    {
                        return;
                    }
                    if let Err(error) = pipit_platform_windows::open_path(&path) {
                        files_handle
                            .report_open_failure(path.to_string_lossy().into_owned(), error);
                    }
                });
        }
        Action::OpenPathNewInstance(path) => {
            record_success(state, key);
            let _ = view.hide();
            let files_handle = view.files_handle();
            let _ = std::thread::Builder::new()
                .name("pipit-open-path-new".to_owned())
                .spawn(move || {
                    if let Err(error) = pipit_platform_windows::open_path(&path) {
                        files_handle
                            .report_open_failure(path.to_string_lossy().into_owned(), error);
                    }
                });
        }
        Action::OpenPathAsAdmin(path) => {
            record_success(state, key);
            let _ = view.hide();
            let files_handle = view.files_handle();
            let _ = std::thread::Builder::new()
                .name("pipit-open-admin".to_owned())
                .spawn(move || {
                    if let Err(error) = pipit_platform_windows::open_path_as_admin(&path) {
                        files_handle
                            .report_open_failure(path.to_string_lossy().into_owned(), error);
                    }
                });
        }
        Action::RevealPath(path) => match pipit_platform_windows::reveal_path(&path) {
            Ok(()) => {
                record_success(state, key);
                let _ = view.hide();
            }
            Err(error) => show_action_error(view, format!("无法定位文件：{error}")),
        },
        Action::OpenPathInTerminal(path) => {
            record_success(state, key);
            let _ = view.hide();
            let _ = std::thread::Builder::new()
                .name("pipit-open-terminal".to_owned())
                .spawn(move || {
                    let _ = pipit_platform_windows::open_in_terminal(&path);
                });
        }
        #[cfg(not(target_os = "macos"))]
        Action::MoveToRecycleBin(path) => {
            if pipit_platform_windows::confirm(
                "Pipit",
                &format!("确定把“{}”移到回收站吗？", path.display()),
            ) {
                match pipit_platform_windows::move_to_recycle_bin(&path) {
                    Ok(()) => {
                        record_success(state, key);
                        let _ = view.hide();
                    }
                    Err(error) => show_action_error(view, format!("无法移到回收站：{error}")),
                }
            }
        }
        Action::OpenUri(uri) => {
            record_success(state, key);
            let _ = view.hide();
            let _ = std::thread::Builder::new()
                .name("pipit-open-uri".to_owned())
                .spawn(move || {
                    if pipit_system_settings::is_settings_uri(&uri) {
                        let _ = pipit_platform_windows::open_settings_uri(&uri);
                    } else {
                        let _ = pipit_platform_windows::open_url(&uri);
                    }
                });
        }
        Action::CopyText(text) => {
            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
                Ok(()) => {
                    record_success(state, key);
                    let _ = view.hide();
                }
                Err(error) => show_action_error(view, format!("无法复制结果：{error}")),
            }
        }
        Action::FillQuery(prefix) => {
            let is_active_hint = state
                .borrow()
                .active_tool
                .as_ref()
                .is_some_and(|context| context.prefix == prefix);
            if is_active_hint {
                let status = status_for_state(&state.borrow());
                view.set_status(&status);
                view.request_redraw();
                return;
            }
            record_success(state, key);
            if let Some(label) = tool_prefix_label(&prefix).map(str::to_owned) {
                enter_tool_token(view, state, &prefix, &label);
            } else {
                apply_plain_query(view, state, &prefix);
                refresh_current_view(view, state);
                view.set_status("已填充查询 · 继续输入或按 Enter 执行");
                view.request_redraw();
            }
        }
        Action::FillSearchQuery(query) => {
            apply_plain_query(view, state, &query);
            refresh_current_view(view, state);
            view.set_status("已填入搜索词 · 按 Enter 执行");
            view.request_redraw();
        }
        Action::DeleteSearchHistory(query) => {
            let removed = state.borrow_mut().search_history.remove(&query);
            refresh_current_view(view, state);
            view.set_status(if removed {
                "已删除这条搜索记录"
            } else {
                "该搜索记录已不存在"
            });
            view.request_redraw();
        }
        Action::CopyClipboardEntry(sequence) => {
            let text = {
                let state = state.borrow();
                state
                    .clipboard_entries
                    .iter()
                    .find(|entry| entry.sequence == sequence)
                    .map(|entry| entry.text.clone())
            };
            let Some(text) = text else {
                show_action_error(view, "该剪贴板条目已不存在".to_owned());
                return;
            };
            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
                Ok(()) => {
                    record_success(state, key);
                    let _ = view.hide();
                }
                Err(error) => show_action_error(view, format!("无法复制到剪贴板：{error}")),
            }
        }
        Action::PinClipboardEntry(sequence) => {
            {
                let mut state = state.borrow_mut();
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    catalog.pin_clipboard(sequence);
                }
            }
            refresh_current_view(view, state);
            view.set_status("已固定该剪贴板条目");
        }
        Action::RemoveClipboardEntry(sequence) => {
            {
                let mut state = state.borrow_mut();
                state
                    .clipboard_entries
                    .retain(|entry| entry.sequence != sequence);
                let entries = state.clipboard_entries.clone();
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    catalog.remove_clipboard_entry(sequence);
                    catalog.set_clipboard_entries(entries);
                }
                if state.clipboard_persist {
                    let stored = state
                        .clipboard_entries
                        .iter()
                        .map(|entry| pipit_platform_windows::StoredClipboardEntry {
                            text: entry.text.clone(),
                            captured_at: pipit_platform_windows::clipboard_store::now_unix(),
                        })
                        .collect::<Vec<_>>();
                    if let Err(e) = pipit_platform_windows::persist_clipboard_store(&stored) {
                        view.set_status(&format!("已从内存移除，本地密文更新失败：{e}"));
                        return;
                    }
                }
            }
            refresh_current_view(view, state);
            view.set_status("已删除该剪贴板条目");
        }
        Action::ClearPinnedClipboard => {
            if let SearchBackend::Commands(catalog) = &mut state.borrow_mut().backend {
                catalog.clear_pinned_clipboard();
            }
            refresh_current_view(view, state);
            view.set_status("已取消全部固定");
        }
        Action::ShowQrCode(text) => match qrcode_view::write_preview(&text) {
            Ok(path) => match pipit_platform_windows::open_path(&path) {
                Ok(()) => {
                    record_success(state, key);
                    let _ = view.hide();
                }
                Err(error) => show_action_error(view, format!("无法打开二维码预览：{error}")),
            },
            Err(error) => show_action_error(view, format!("无法生成二维码：{error}")),
        },
        Action::OpenSettings => {
            open_settings_window(view, state);
        }
        Action::OpenMonitor => {
            state.borrow_mut().active_page = None;
            if view.is_page_open() {
                view.close_page();
            }
            let snapshot = build_settings_snapshot(&state.borrow());
            if let Err(error) = view.show_settings_tab(snapshot, 4) {
                show_action_error(view, format!("无法打开性能监控：{error}"));
            } else {
                push_perf_snapshot(view, state);
            }
        }
        Action::ShowAbout => {
            if let Err(error) = view.show_about() {
                show_action_error(view, format!("无法打开关于窗口：{error}"));
            }
        }
    }
}

fn execute_secondary_action(
    action: Action,
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    key: u64,
) {
    match action {
        Action::OpenPath(path) => match pipit_platform_windows::reveal_path(&path) {
            Ok(()) => {
                record_success(state, key);
                let _ = view.hide();
            }
            Err(error) => show_action_error(view, format!("无法定位文件：{error}")),
        },
        Action::OpenUri(uri) => {
            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(uri)) {
                Ok(()) => {
                    record_success(state, key);
                    let _ = view.hide();
                }
                Err(error) => show_action_error(view, format!("无法复制链接：{error}")),
            }
        }
        Action::CopyText(text) => {
            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)) {
                Ok(()) => {
                    record_success(state, key);
                    let _ = view.hide();
                }
                Err(error) => show_action_error(view, format!("无法复制内容：{error}")),
            }
        }
        Action::DeleteSearchHistory(query) => {
            let removed = state.borrow_mut().search_history.remove(&query);
            refresh_current_view(view, state);
            view.set_status(if removed {
                "已删除这条搜索记录"
            } else {
                "该搜索记录已不存在"
            });
            view.request_redraw();
        }
        _ => {
            view.set_status("此结果没有辅助动作");
            view.request_redraw();
        }
    }
}

fn enable_clipboard(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    persist: bool,
    reset_query: bool,
) {
    if state.borrow().clipboard_watcher.is_some() {
        return;
    }
    let clipboard_handle = view.clipboard_handle();
    match pipit_platform_windows::start_clipboard_watcher(move |event| {
        clipboard_handle.report(event.text);
    }) {
        Ok(watcher) => {
            let status = if persist {
                "剪贴板历史已开启 · 加密保存".to_owned()
            } else {
                "剪贴板历史已开启 · 仅内存 · 退出清空".to_owned()
            };
            {
                let mut state = state.borrow_mut();
                state.clipboard_watcher = Some(watcher);
                state.clipboard_persist = persist;
                state.settings.plugins.clipboard = true;
                state.settings.plugins.clipboard_persist = persist;
                let _ = state.settings.save();
                state.status_hint = status.clone();
                if reset_query {
                    state.active_tool = None;
                    state.query.clear();
                }
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    catalog.set_clipboard_enabled(true);
                }
            }
            if persist {
                let restored = pipit_platform_windows::load_clipboard_store();
                let mut state = state.borrow_mut();
                state.clipboard_entries = restored
                    .into_iter()
                    .enumerate()
                    .map(|(index, entry)| ClipboardEntry {
                        sequence: index as u64 + 1,
                        text: entry.text,
                    })
                    .collect();
                state.clipboard_sequence = state.clipboard_entries.len() as u64;
                let entries = state.clipboard_entries.clone();
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    catalog.set_clipboard_entries(entries);
                }
            }
            if reset_query {
                apply_plain_query(view, state, "");
            }
            refresh_current_view(view, state);
            view.set_status(&status);
        }
        Err(error) => show_action_error(view, format!("无法开启剪贴板监听：{error}")),
    }
}

fn disable_clipboard(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let (watcher, close_page) = {
        let mut state = state.borrow_mut();
        let watcher = state.clipboard_watcher.take();
        state.clipboard_persist = false;
        state.settings.plugins.clipboard = false;
        state.settings.plugins.clipboard_persist = false;
        let _ = state.settings.save();
        state.clipboard_entries.clear();
        state.clipboard_sequence = 0;
        state.status_hint = "剪贴板历史已关闭并清除".to_owned();
        state.active_tool = None;
        state.query.clear();
        let close_page = matches!(state.active_page, Some(ActivePage::Clipboard { .. }));
        if close_page {
            state.active_page = None;
        }
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            catalog.set_clipboard_enabled(false);
            catalog.clear_pinned_clipboard();
        }
        (watcher, close_page)
    };
    #[cfg(any(windows, target_os = "macos"))]
    drop(watcher);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = watcher;
    let _ = pipit_platform_windows::clear_clipboard_store();
    apply_plain_query(view, state, "");
    refresh_current_view(view, state);
    if close_page {
        view.close_page();
    }
    view.set_status("剪贴板历史已关闭并清空");
}

fn clear_clipboard(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let page_open = matches!(
        state.borrow().active_page,
        Some(ActivePage::Clipboard { .. })
    );
    {
        let mut state = state.borrow_mut();
        state.clipboard_entries.clear();
        state.clipboard_sequence = 0;
        state.status_hint = "剪贴板历史已清空".to_owned();
        state.active_tool = None;
        state.query.clear();
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            catalog.clear_pinned_clipboard();
            catalog.set_clipboard_entries(Vec::new());
        }
        if let Some(ActivePage::Clipboard {
            selected, status, ..
        }) = &mut state.active_page
        {
            *selected = None;
            *status = "剪贴板历史已清空".to_owned();
        }
    }
    let _ = pipit_platform_windows::clear_clipboard_store();
    apply_plain_query(view, state, "");
    refresh_current_view(view, state);
    if page_open {
        refresh_page_dynamic(view, state);
    }
    view.set_status("剪贴板历史已清空");
}

fn reload_installed_plugins(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let installed = plugin_packages::load_installed();
    let cache = plugin_packages::build_settings_cache(&installed);
    let mut state_ref = state.borrow_mut();
    if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
        catalog.set_installed_plugins_with_cache(installed.clone(), &cache);
    }
    let reg = scopes::ScopeRegistry::build_with_cache(&installed, &state_ref.settings, &cache);
    state_ref.active_scope_id = reg.normalize_scope_id(&state_ref.active_scope_id);
    state_ref.scope_registry = reg;
    let close_dynamic_detail = page_closes_on_plugin_reload(&state_ref.active_page);
    let should_close_page = match &state_ref.active_page {
        Some(ActivePage::PluginList {
            plugin_id, page_id, ..
        })
        | Some(ActivePage::PluginDetail {
            plugin_id, page_id, ..
        }) => plugin_pages::find_page(&installed, plugin_id, page_id).is_none(),
        Some(ActivePage::DynamicDetail { .. }) => true,
        _ => false,
    };
    if should_close_page {
        state_ref.active_page = None;
    }
    state_ref.plugin_runtime.reload(&installed);
    state_ref.plugin_service.unload_all();
    dynamic_query_fields(&mut state_ref).clear_session();
    state_ref.last_theme_key.clear();
    state_ref.installed_plugins = installed;
    state_ref.plugin_settings_cache = cache;
    invalidate_action_panel(Some(view), &mut state_ref);
    drop(state_ref);
    if close_dynamic_detail {
        view.close_page();
    }
}

fn open_plugin_page(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    plugin_id: &str,
    page_id: &str,
    key: u64,
) {
    let model = {
        let state_ref = state.borrow();
        let (_, spec) =
            match plugin_pages::find_page(&state_ref.installed_plugins, plugin_id, page_id) {
                Some(pair) => pair,
                None => {
                    drop(state_ref);
                    view.set_status("未找到对应的插件页面或插件已停用");
                    return;
                }
            };
        let is_list = spec.kind == plugin_packages::PluginPageKind::List;
        let Some(built) = plugin_pages::build_plugin_page_model(
            &state_ref.installed_plugins,
            &state_ref.plugin_settings_cache,
            plugin_id,
            page_id,
            "",
            None,
            None,
        ) else {
            drop(state_ref);
            view.set_status("未找到对应的插件页面或插件已停用");
            return;
        };
        (is_list, built)
    };
    let _ = key;
    if key != 0 {
        record_success(state, key);
    }
    let (is_list, (page, effective_selected)) = model;
    state.borrow_mut().active_page = Some(if is_list {
        ActivePage::PluginList {
            plugin_id: plugin_id.to_owned(),
            page_id: page_id.to_owned(),
            filter: String::new(),
            selected: effective_selected,
            status: String::new(),
        }
    } else {
        ActivePage::PluginDetail {
            plugin_id: plugin_id.to_owned(),
            page_id: page_id.to_owned(),
            status: String::new(),
        }
    });
    view.set_status(&page.status);
    view.show_page(page);
}

fn release_idle_caches(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let mut state_ref = state.borrow_mut();
    state_ref.content_cancel.store(true, Ordering::Relaxed);
    invalidate_action_panel(Some(view), &mut state_ref);
    let windows_page_open = matches!(state_ref.active_page, Some(ActivePage::Windows { .. }));
    if session::should_clear_volatile_on_hide(windows_page_open)
        && let SearchBackend::Commands(catalog) = &mut state_ref.backend
    {
        catalog.clear_volatile();
    }
    state_ref.search_history.clear_icon_cache();
    if state_ref.query.trim().is_empty() && state_ref.active_scope_id == "all" {
        state_ref.full_results.clear();
        state_ref.full_results.shrink_to_fit();
        state_ref.full_results_query.clear();
    }
}

fn schedule_volatile_refresh_if_needed(view: &LauncherWindow, state: &mut AppState) {
    let (need_windows, need_processes) = match &state.backend {
        SearchBackend::Commands(catalog) => (
            state.settings.plugins.windows && !catalog.has_windows(),
            state.settings.plugins.processes && !catalog.has_processes(),
        ),
        SearchBackend::Demo(_) => (false, false),
    };
    if !need_windows && !need_processes {
        return;
    }
    if state
        .volatile_refresh_in_flight
        .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let in_flight = Arc::clone(&state.volatile_refresh_in_flight);
    let target_hwnd = pipit_platform_windows::last_foreground_window();
    let files_handle = view.files_handle();
    if let Err(error) = std::thread::Builder::new()
        .name("pipit-volatile-refresh".to_owned())
        .spawn(move || {
            if need_windows {
                let mut windows = pipit_platform_windows::list_windows(500);
                if let Some(position) = windows.iter().position(|window| {
                    if cfg!(target_os = "macos") {
                        window.pid as isize == target_hwnd
                    } else {
                        window.hwnd == target_hwnd
                    }
                }) {
                    let target = windows.remove(position);
                    windows.insert(0, target);
                }
                let windows = windows
                    .into_iter()
                    .map(|window| pipit_ui::WindowHit {
                        hwnd: window.hwnd,
                        title: window.title,
                        process_name: window.process_name,
                    })
                    .collect::<Vec<_>>();
                files_handle.report_windows(windows);
            }
            if need_processes {
                let processes = pipit_processes::list(300)
                    .into_iter()
                    .map(|process| pipit_ui::ProcessHit {
                        pid: process.pid,
                        name: process.name,
                    })
                    .collect::<Vec<_>>();
                files_handle.report_processes(processes);
            }
            in_flight.store(false, Ordering::Relaxed);
        })
    {
        state
            .volatile_refresh_in_flight
            .store(false, Ordering::Relaxed);
        eprintln!("pipit: unable to refresh volatile snapshots: {error}");
    }
}

fn spawn_content_search_worker(
    files_handle: pipit_ui::LauncherFilesHandle,
    next_gen: u64,
    cancel_flag: Arc<AtomicBool>,
    needle: String,
) {
    let _ = std::thread::Builder::new()
        .name("pipit-content-search".to_owned())
        .spawn(move || {
            let hits = content_search::search_content(&needle, &cancel_flag)
                .into_iter()
                .map(|m| pipit_ui::ContentHit {
                    id: m.id,
                    name: m.name,
                    path: m.path.to_string_lossy().into_owned(),
                    line_number: m.line_number,
                    snippet: m.snippet,
                })
                .collect();
            if !cancel_flag.load(Ordering::Relaxed) {
                files_handle.report_content_hits(next_gen, hits);
            }
        });
}

fn scope_count_overrides<'a>(
    state: &AppState,
    effective_query: &str,
    scoped_override: Option<(&'a str, usize)>,
) -> Vec<(&'a str, usize)> {
    let mut overrides = Vec::with_capacity(4);
    if state.content_hit_count > 0 {
        let base_files = state
            .scope_registry
            .count_for_scope(&state.full_results, "files");
        overrides.push(("files", base_files + state.content_hit_count));
        overrides.push(("files:content", state.content_hit_count));
        overrides.push(("all", state.full_results.len() + state.content_hit_count));
    }
    if state.settings.plugins.clipboard && !state.clipboard_entries.is_empty() {
        let needle = effective_query.trim().to_lowercase();
        let clip_count = if needle.is_empty() {
            state.clipboard_entries.len()
        } else {
            state
                .clipboard_entries
                .iter()
                .filter(|entry| entry.text.to_lowercase().contains(&needle))
                .count()
        };
        overrides.push(("clipboard", clip_count));
    }
    if let Some((id, count)) = scoped_override {
        if let Some(existing) = overrides.iter_mut().find(|(k, _)| *k == id) {
            existing.1 = count;
        } else {
            overrides.push((id, count));
        }
    }
    overrides
}

fn compute_scoped_view(
    state: &mut AppState,
    raw_query: &str,
    resolved: &scopes::ResolvedQuery,
    show_home: bool,
    reuse_cached_base: bool,
    dynamic_query_mode: DynamicQueryMode,
) -> (
    Vec<LauncherItem>,
    Vec<SearchResult>,
    Vec<pipit_ui::SearchScopeChipItem>,
    Vec<pipit_ui::SearchScopeChipItem>,
    String,
    String,
) {
    if show_home {
        let (all_rows, all_results) = search_backend_with_home(
            &state.backend,
            &state.frecency,
            &state.search_history,
            &state.settings,
            raw_query,
            true,
        );
        state.full_results = all_results.clone();
        state.full_results_query.clear();
        state.more_scopes.clear();
        state.source_hints.clear();
        state.content_hit_count = 0;
        state.content_hits.clear();
        state.visible_primary_scope_ids.clear();
        state.visible_sub_scope_ids.clear();
        if !state.dynamic_plugin_scope_id.is_empty()
            || state.dynamic_plugin_owner.is_some()
            || state.dynamic_query_debounce.pending().is_some()
        {
            dynamic_query_fields(state).reset_snapshot();
        }
        return (
            all_rows,
            all_results,
            Vec::new(),
            Vec::new(),
            String::new(),
            scopes::DEFAULT_PLACEHOLDER.to_owned(),
        );
    }

    let base_query = if resolved.inline_triggered || resolved.scope_id != "all" {
        resolved.effective_query.as_str()
    } else {
        raw_query
    };
    let can_reuse = reuse_cached_base
        && state.full_results_query == base_query
        && !state.full_results.is_empty();
    let base_results = if can_reuse {
        state.full_results.clone()
    } else {
        let (_, all_results) = search_backend_with_home(
            &state.backend,
            &state.frecency,
            &state.search_history,
            &state.settings,
            base_query,
            false,
        );
        if state.full_results_query != base_query {
            state.content_hit_count = 0;
            state.content_hits.clear();
        }
        state.full_results = all_results.clone();
        state.full_results_query = base_query.to_owned();
        all_results
    };

    let (mut filtered, mut scoped_override) = if resolved.scope_id == "clipboard" {
        let clip_query = format!("clip {}", resolved.effective_query);
        let (_, results) = search_backend_with_home(
            &state.backend,
            &state.frecency,
            &state.search_history,
            &state.settings,
            &clip_query,
            false,
        );
        let count = results.len();
        (results, Some(("clipboard", count)))
    } else if resolved.scope_id == "files" || resolved.scope_id == "files:content" {
        let mut combined = if resolved.scope_id == "files:content" {
            Vec::new()
        } else {
            state.scope_registry.filter_results(&base_results, "files")
        };
        combined.extend(state.content_hits.clone());
        let count = combined.len();
        let scope_id = if resolved.scope_id == "files:content" {
            "files:content"
        } else {
            "files"
        };
        (combined, Some((scope_id, count)))
    } else {
        (
            state
                .scope_registry
                .filter_results(&base_results, &resolved.scope_id),
            None,
        )
    };

    let plugin_scoped = state
        .scope_registry
        .build_plugin_scope_results(&resolved.scope_id, &resolved.effective_query);
    for (idx, mut res) in plugin_scoped.into_iter().enumerate() {
        res.item.id = u64::MAX - 200 - idx as u64;
        filtered.push(res);
    }

    let dynamic_owner_id = if resolved.scope_id == "all" {
        None
    } else {
        state
            .installed_plugins
            .iter()
            .find(|installed| {
                installed.enabled
                    && installed.package.runtime != plugin_packages::PluginRuntime::Declarative
                    && installed.package.scopes.iter().any(|scope| {
                        format!("{}:{}", installed.package.id, scope.id) == resolved.scope_id
                    })
            })
            .map(|installed| installed.package.id.clone())
    };
    let dynamic_owner = dynamic_owner_id.and_then(|plugin_id| {
        let snapshot_current = state
            .dynamic_plugin_owner
            .as_ref()
            .is_some_and(|plugin| plugin.package.id == plugin_id);
        if !snapshot_current {
            state.dynamic_plugin_owner = state
                .installed_plugins
                .iter()
                .find(|installed| installed.package.id == plugin_id)
                .cloned()
                .map(Arc::new);
        }
        state.dynamic_plugin_owner.as_ref().map(Arc::clone)
    });
    if let Some(plugin) = dynamic_owner {
        let raw_scope_id = match state
            .scope_registry
            .get(&resolved.scope_id)
            .map(|scope| &scope.provider)
        {
            Some(scopes::ScopeProvider::PluginScoped { scope_id, .. }) => scope_id.clone(),
            _ => resolved.scope_id.clone(),
        };
        let request = DynamicQueryRequest::new(
            plugin.package.id.clone(),
            resolved.scope_id.clone(),
            raw_scope_id,
            resolved.effective_query.clone(),
        );
        let preflight = dynamic_scope_preflight(
            &plugin.package,
            state.plugin_settings_cache.get(&plugin.package.id),
        );
        if let DynamicScopePreflight::Guidance(missing_required) = preflight {
            // ADR-0047: required settings are missing, so the host shows a
            // guidance row instead of querying, caching, debouncing or
            // starting a worker.
            dynamic_query_fields(state).cancel_pending();
            state.dynamic_plugin_scope_id = request.resolved_scope_id.clone();
            state.dynamic_plugin_query = request.query.clone();
            state.dynamic_plugin_items.clear();
            state.dynamic_plugin_error = None;
            state.plugin_query_generation = state.plugin_query_generation.wrapping_add(1);
            let icon = state.plugin_runtime.icon_for(&plugin.package.id);
            filtered.clear();
            filtered.push(guidance_result_for(
                plugin.as_ref(),
                &missing_required,
                icon,
            ));
        } else {
            let snapshot_matches = state.dynamic_plugin_scope_id == request.resolved_scope_id
                && state.dynamic_plugin_query == request.query;
            let pending_matches = state
                .dynamic_query_debounce
                .pending()
                .is_some_and(|pending| pending.request == request);
            let cached_items = if snapshot_matches {
                None
            } else {
                state
                    .dynamic_query_cache
                    .get(&request.cache_key(), Instant::now())
            };
            let decision = decide_dynamic_query(
                snapshot_matches,
                dynamic_query_mode,
                cached_items.is_some(),
                pending_matches,
            );
            match decision {
                DynamicQueryDecision::KeepCurrent => {}
                DynamicQueryDecision::UseCache => {
                    dynamic_query_fields(state).cancel_pending();
                    state.dynamic_plugin_scope_id = request.resolved_scope_id;
                    state.dynamic_plugin_query = request.query;
                    state.dynamic_plugin_items = cached_items.unwrap_or_default();
                    state.dynamic_plugin_error = None;
                    state.plugin_query_generation = state.plugin_query_generation.wrapping_add(1);
                }
                DynamicQueryDecision::ScheduleDebounce => {
                    state.dynamic_plugin_scope_id = request.resolved_scope_id.clone();
                    state.dynamic_plugin_query = request.query.clone();
                    state.dynamic_plugin_items.clear();
                    state.dynamic_plugin_error = None;
                    state.plugin_query_generation = state.plugin_query_generation.wrapping_add(1);
                    state.dynamic_query_debounce.schedule(request);
                }
                DynamicQueryDecision::SubmitNow => {
                    dynamic_query_fields(state).cancel_pending();
                    state.dynamic_plugin_scope_id = request.resolved_scope_id.clone();
                    state.dynamic_plugin_query = request.query.clone();
                    state.dynamic_plugin_items.clear();
                    state.dynamic_plugin_error = None;
                    submit_dynamic_plugin_query(
                        state,
                        &plugin,
                        request.raw_scope_id,
                        request.query,
                    );
                }
            }
            let icon = state.plugin_runtime.icon_for(&plugin.package.id);
            for (idx, item) in state.dynamic_plugin_items.iter().enumerate() {
                let action = match item.action_kind.as_str() {
                    "open_url" if pipit_protocol::plugin::is_safe_http_url(&item.action_value) => {
                        Action::OpenUri(item.action_value.clone())
                    }
                    "fill_query" => Action::FillQuery(item.action_value.clone()),
                    "notify" => Action::Notify {
                        title: plugin.package.name.clone(),
                        body: item.action_value.clone(),
                    },
                    "plugin_command" => Action::PluginCommand {
                        plugin_id: plugin.package.id.clone(),
                        command_id: item.action_value.clone(),
                        argument: item.action_argument.clone(),
                    },
                    _ => Action::CopyText(item.action_value.clone()),
                };
                let secondary_actions = map_dynamic_secondary_actions(&plugin.package, item);
                filtered.push(SearchResult {
                    item: LauncherItem {
                        id: dynamic_result_id(idx),
                        title: item.title.clone(),
                        subtitle: item.subtitle.clone(),
                        description: String::new(),
                        group: "插件".to_owned(),
                        icon_text: plugin
                            .package
                            .name
                            .chars()
                            .next()
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "W".to_owned()),
                        icon_kind: item.icon_kind.clone(),
                        accent: 4,
                        shortcut: "Enter".to_owned(),
                        is_header: false,
                        icon: icon.clone(),
                    },
                    action,
                    secondary_actions,
                    plugin_id: Some(plugin.package.id.clone()),
                    telemetry_id: Some(plugin.package.id.clone()),
                });
            }
        }
    } else if !state.dynamic_plugin_scope_id.is_empty()
        || state.dynamic_plugin_owner.is_some()
        || state.dynamic_query_debounce.pending().is_some()
    {
        dynamic_query_fields(state).reset_snapshot();
    }

    // Attach decoded ZIP `assets/icon.png` rasters to matching plugin results.
    for res in &mut filtered {
        if res.item.icon.is_none()
            && let Some(pid) = res.plugin_id.as_deref()
            && let Some(icon) = state.plugin_runtime.icon_for(pid)
        {
            res.item.icon = Some(icon);
        }
    }

    if !state.dynamic_plugin_scope_id.is_empty() {
        scoped_override = Some((resolved.scope_id.as_str(), filtered.len()));
    }
    let count_overrides = scope_count_overrides(state, base_query, scoped_override);
    let primary_chips = state.scope_registry.primary_chips_with_overrides(
        &base_results,
        &resolved.scope_id,
        &count_overrides,
        state.settings.hide_empty_tabs,
    );
    state.visible_primary_scope_ids = primary_chips.iter().map(|c| c.key.clone()).collect();
    let sub_chips = state.scope_registry.sub_scope_chips_with_overrides(
        &base_results,
        &resolved.scope_id,
        &count_overrides,
        state.settings.hide_empty_tabs,
    );
    state.visible_sub_scope_ids = sub_chips.iter().map(|c| c.key.clone()).collect();
    let scope_desc = state.scope_registry.get(&resolved.scope_id);
    let active_label = if resolved.scope_id != "all" {
        state.scope_registry.display_label(&resolved.scope_id)
    } else {
        String::new()
    };
    let scope_placeholder = scope_desc
        .map_or(scopes::DEFAULT_PLACEHOLDER, |s| s.placeholder.as_str())
        .to_owned();
    filtered.truncate(state.settings.results.limit);
    let active_tool = state.active_tool.is_some();
    let (rows, more_scopes, source_hints) = assemble_scoped_rows(
        &filtered,
        &state.settings,
        &state.scope_registry,
        resolved,
        active_tool,
        raw_query,
    );
    state.more_scopes = more_scopes;
    state.source_hints = source_hints;
    (
        rows,
        filtered,
        primary_chips,
        sub_chips,
        active_label,
        scope_placeholder,
    )
}

fn sync_tray_items(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let items = {
        let s = state.borrow();
        tray_menu::build_tray_quick_items(&s.settings, &s.installed_plugins)
    };
    view.set_tray_quick_items(&items);
}

fn ensure_idle_reap_timer(state: &Rc<RefCell<AppState>>) {
    let need_timer = {
        let s = state.borrow();
        s.idle_reap_timer.is_none()
    };
    if !need_timer {
        return;
    }
    let timer = Timer::default();
    let weak_state = Rc::downgrade(state);
    timer.start(TimerMode::Repeated, Duration::from_secs(30), move || {
        if let Some(state) = weak_state.upgrade() {
            state.borrow().plugin_service.reap_idle();
        }
    });
    state.borrow_mut().idle_reap_timer = Some(timer);
}

fn queue_plugin_command(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    plugin_id: &str,
    command_id: &str,
    argument: &str,
) {
    let s = state.borrow();
    let Some(plugin) = s
        .installed_plugins
        .iter()
        .find(|p| p.enabled && p.package.id == plugin_id)
        .cloned()
    else {
        drop(s);
        view.set_status("未找到对应插件或插件已停用");
        return;
    };
    s.plugin_service.execute(
        Arc::new(plugin),
        s.plugin_settings_cache.clone(),
        command_id.to_owned(),
        argument.to_owned(),
    );
    drop(s);
    view.set_status("插件正在执行…");
}

fn apply_action_panel_page(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    delta: isize,
) -> bool {
    let requested_page = {
        let state_ref = state.borrow();
        let Some(panel) = state_ref.action_panel.as_ref() else {
            return false;
        };
        if state_ref.selected_key != Some(panel.result_key) {
            return false;
        }
        let current_target = state_ref
            .current_results
            .iter()
            .find(|result| result.item.id == panel.result_key)
            .and_then(|result| host_context_target_for_state(&state_ref, result));
        if panel.target != current_target {
            return false;
        }
        if delta < 0 {
            panel.page.saturating_sub(1)
        } else {
            panel.page.saturating_add(1)
        }
    };
    let (page_options, plan) = {
        let state_ref = state.borrow();
        let Some(panel) = state_ref.action_panel.as_ref() else {
            return false;
        };
        paginated_action_options(&panel.all_options, requested_page)
    };
    let ui_actions = page_options
        .iter()
        .map(|option| option.ui.clone())
        .collect::<Vec<_>>();
    {
        let mut state_ref = state.borrow_mut();
        let Some(panel) = state_ref.action_panel.as_mut() else {
            return false;
        };
        panel.page = plan.page;
        state_ref.action_options = page_options;
    }
    if view.set_actions(ui_actions) {
        view.set_status("操作 · ↑↓ 选择 · Enter 执行 · Esc 返回");
        view.request_redraw();
        true
    } else {
        false
    }
}

fn execute_context_action(
    snapshot: &ContextActionSnapshot,
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
) {
    let prepared = {
        let state_ref = state.borrow();
        let current_key = state_ref.selected_key;
        let current_target = current_key
            .and_then(|key| {
                state_ref
                    .current_results
                    .iter()
                    .find(|result| result.item.id == key)
            })
            .and_then(|result| host_context_target_for_state(&state_ref, result));
        context_actions::validate_context_action_snapshot(
            snapshot,
            current_key,
            current_target.as_ref(),
            &state_ref.installed_plugins,
            context_actions::current_context_platform(),
        )
        .and_then(|plugin| {
            context_actions::build_context_action_argument(snapshot)
                .map(|argument| (plugin, argument))
        })
    };
    view.close_actions();
    {
        let mut state_ref = state.borrow_mut();
        clear_action_panel(&mut state_ref);
    }
    match prepared {
        Ok((plugin, argument)) => {
            {
                let state_ref = state.borrow();
                state_ref.plugin_service.execute(
                    Arc::new(plugin),
                    state_ref.plugin_settings_cache.clone(),
                    snapshot.command.clone(),
                    argument,
                );
            }
            view.set_status("插件正在执行…");
        }
        Err(_) => {
            view.set_status(CONTEXT_ACTION_STALE_MESSAGE);
        }
    }
    view.request_redraw();
}

fn apply_plugin_action_outcome(
    view: &LauncherWindow,
    res: pipit_protocol::rpc::DynamicActionOutcome,
) {
    if let Some(text) = res.copy_text
        && let Ok(mut cb) = arboard::Clipboard::new()
    {
        let _ = cb.set_text(text);
    }
    if let Some(url) = res.open_url
        && pipit_protocol::plugin::is_safe_http_url(&url)
    {
        let _ = pipit_platform_windows::shell_open(&url);
    }
    if res.notify_title.is_some() || res.notify_body.is_some() {
        let _ = pipit_platform_windows::show_notification(
            res.notify_title.as_deref().unwrap_or("Pipit 插件"),
            res.notify_body.as_deref().unwrap_or(""),
        );
    }
    let status = if res.status.is_empty() {
        "插件命令已执行".to_owned()
    } else {
        res.status
    };
    view.set_status(&status);
}

fn activate_tray_quick_item(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, id: &str) {
    view.show_and_focus();
    match id {
        "builtin.clipboard" => {
            let need_enable =
                !cfg!(target_os = "macos") && state.borrow().clipboard_watcher.is_none();
            if need_enable {
                enable_clipboard(view, state, false, true);
            }
            open_clipboard_page(view, state, 0);
        }
        "builtin.json" => open_json_page(view, state, 0),
        "builtin.diff" => open_diff_page(view, state, 0),
        "builtin.windows" => open_windows_page(view, state, 0),
        "builtin.settings" => {
            view.set_query_with_cursor("settings ", "settings ".len());
            handle_ui_event(
                &view.downgrade(),
                state,
                UiEvent::QueryEdited {
                    text: "settings ".to_owned(),
                    at: Instant::now(),
                },
            );
        }
        other if other.starts_with("plugin:") => {
            let rest = &other["plugin:".len()..];
            let Some((plugin_id, tray_id)) = rest.split_once(':') else {
                return;
            };
            let action = {
                let s = state.borrow();
                let Some(plugin) = s
                    .installed_plugins
                    .iter()
                    .find(|p| p.enabled && p.package.id == plugin_id)
                else {
                    return;
                };
                let Some(spec) = plugin.package.tray_items.iter().find(|t| t.id == tray_id) else {
                    return;
                };
                let settings_map = s
                    .plugin_settings_cache
                    .get(plugin_id)
                    .cloned()
                    .unwrap_or_default();
                match &spec.action {
                    pipit_protocol::plugin::PluginActionSpec::OpenUrl(tpl) => {
                        Action::OpenUri(pipit_protocol::plugin::expand_plugin_template(
                            tpl,
                            "",
                            &settings_map,
                            true,
                        ))
                    }
                    pipit_protocol::plugin::PluginActionSpec::CopyText(tpl) => {
                        Action::CopyText(pipit_protocol::plugin::expand_plugin_template(
                            tpl,
                            "",
                            &settings_map,
                            false,
                        ))
                    }
                    pipit_protocol::plugin::PluginActionSpec::FillQuery(tpl) => {
                        Action::FillQuery(pipit_protocol::plugin::expand_plugin_template(
                            tpl,
                            "",
                            &settings_map,
                            false,
                        ))
                    }
                    pipit_protocol::plugin::PluginActionSpec::OpenPage(page_id) => {
                        Action::OpenPluginPage {
                            plugin_id: plugin_id.to_owned(),
                            page_id: page_id.clone(),
                        }
                    }
                    pipit_protocol::plugin::PluginActionSpec::Notify(text) => Action::Notify {
                        title: spec.title.clone(),
                        body: pipit_protocol::plugin::expand_plugin_template(
                            text,
                            "",
                            &settings_map,
                            false,
                        ),
                    },
                    pipit_protocol::plugin::PluginActionSpec::PluginCommand(cmd) => {
                        Action::PluginCommand {
                            plugin_id: plugin_id.to_owned(),
                            command_id: cmd.clone(),
                            argument: String::new(),
                        }
                    }
                }
            };
            execute_action(action, view, state, 0);
        }
        _ => {}
    }
}

fn apply_current_theme(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let sys_light = pipit_platform_windows::system_uses_light_theme();
    let palette = {
        let mut state_ref = state.borrow_mut();
        let key = format!(
            "{}|{}|{}|{}|{}|{}",
            state_ref.settings.color_mode.as_str(),
            state_ref.settings.liquid_glass,
            state_ref.settings.frosted,
            state_ref.settings.shadow,
            state_ref.settings.active_theme,
            sys_light
        );
        if state_ref.last_theme_key == key {
            return;
        }
        state_ref.last_theme_key = key;
        theme::resolve_theme(
            state_ref.settings.color_mode,
            state_ref.settings.liquid_glass,
            state_ref.settings.frosted,
            state_ref.settings.shadow,
            &state_ref.settings.active_theme,
            &state_ref.installed_plugins,
            sys_light,
        )
    };
    view.apply_theme(&palette);
}

fn push_perf_snapshot(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let snapshot = {
        let mut state_ref = state.borrow_mut();
        let counts = match &state_ref.backend {
            SearchBackend::Commands(catalog) => catalog.inventory_counts(),
            SearchBackend::Demo(items) => (items.len(), 0, 0, 0, 0, 0),
        };
        state_ref.perf.capture_snapshot(counts)
    };
    view.update_perf_monitor(snapshot);
}

fn cycle_visible_scope(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    primary_only: bool,
    delta: i32,
) {
    if delta == 0 {
        return;
    }
    dismiss_active_tool(view, state);
    let next_scope = {
        let state_ref = state.borrow();
        let visible_ids = if primary_only || state_ref.visible_sub_scope_ids.is_empty() {
            &state_ref.visible_primary_scope_ids
        } else {
            &state_ref.visible_sub_scope_ids
        };
        state_ref.scope_registry.cycle_visible_scope(
            visible_ids,
            &state_ref.active_scope_id,
            delta as isize,
        )
    };
    {
        let mut state_ref = state.borrow_mut();
        state_ref.active_scope_id = next_scope.clone();
        state_ref.content_cancel.store(true, Ordering::Relaxed);
    }
    refresh_current_view_cached(view, state, true);
    ensure_content_scan_for_scope(view, state, &next_scope);
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScopeSelectionPlan {
    target_scope_id: String,
    replaced_query: bool,
    updated_query: String,
    needle: String,
}

fn plan_scope_selection(
    registry: &scopes::ScopeRegistry,
    active_scope_id: &str,
    query: &str,
    scope_key: &str,
) -> ScopeSelectionPlan {
    let target_scope_id = registry.normalize_scope_id(scope_key);
    let resolved = registry.parse_scoped_query(query, active_scope_id);
    let replaced_query = resolved.inline_triggered;
    let updated_query = if replaced_query {
        resolved.effective_query
    } else {
        query.to_owned()
    };
    let needle = updated_query.trim().to_owned();
    ScopeSelectionPlan {
        target_scope_id,
        replaced_query,
        updated_query,
        needle,
    }
}

fn select_scope(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, scope_key: &str) {
    dismiss_active_tool(view, state);
    let plan = {
        let state_ref = state.borrow();
        plan_scope_selection(
            &state_ref.scope_registry,
            &state_ref.active_scope_id,
            &state_ref.query,
            scope_key,
        )
    };
    {
        let mut state_ref = state.borrow_mut();
        if plan.replaced_query {
            state_ref.query = plan.updated_query.clone();
            state_ref.content_cancel.store(true, Ordering::Relaxed);
            state_ref.content_hit_count = 0;
            state_ref.content_hits.clear();
        }
        state_ref.active_scope_id = plan.target_scope_id.clone();
    }
    if plan.replaced_query {
        view.set_query(&plan.needle);
    } else {
        view.focus_search();
    }
    refresh_current_view_cached(view, state, true);
    ensure_content_scan_for_scope(view, state, &plan.target_scope_id);
}

fn ensure_content_scan_for_scope(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    scope_id: &str,
) {
    if !scope_needs_content_scan(scope_id) {
        return;
    }
    let needle = {
        let state_ref = state.borrow();
        if !state_ref.settings.plugins.files || !state_ref.content_hits.is_empty() {
            return;
        }
        state_ref
            .scope_registry
            .parse_scoped_query(&state_ref.query, scope_id)
            .effective_query
    };
    if needle.chars().count() < 2 {
        return;
    }
    let mut state_ref = state.borrow_mut();
    let next_gen = state_ref.content_generation.fetch_add(1, Ordering::Relaxed) + 1;
    let cancel_flag = Arc::new(AtomicBool::new(false));
    state_ref.content_cancel = Arc::clone(&cancel_flag);
    spawn_content_search_worker(view.files_handle(), next_gen, cancel_flag, needle);
}

fn scope_needs_content_scan(scope_id: &str) -> bool {
    scope_id == "files" || scope_id == "files:content"
}

fn refresh_current_view(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    refresh_current_view_cached(view, state, false);
}

fn refresh_current_view_cached(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    reuse_cached_base: bool,
) {
    refresh_current_view_with_mode(view, state, reuse_cached_base, DynamicQueryMode::Immediate);
}

fn refresh_current_view_with_mode(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    reuse_cached_base: bool,
    dynamic_query_mode: DynamicQueryMode,
) {
    let (rows, selected, hint, primary_chips, sub_chips, active_label, scope_placeholder) = {
        let mut state = state.borrow_mut();
        invalidate_action_panel(Some(view), &mut state);
        let query = state.query.clone();
        let resolved = if state.active_tool.is_some() {
            scopes::ResolvedQuery {
                scope_id: "all".to_owned(),
                effective_query: query.clone(),
                inline_triggered: false,
            }
        } else {
            state
                .scope_registry
                .parse_scoped_query(&query, &state.active_scope_id)
        };
        let show_home = query.trim().is_empty() && state.active_scope_id == "all";
        let (rows, results, primary_chips, sub_chips, active_label, scope_placeholder) =
            compute_scoped_view(
                &mut state,
                &query,
                &resolved,
                show_home,
                reuse_cached_base,
                dynamic_query_mode,
            );
        let selected = if query.trim().is_empty() {
            default_selection_for_rows(&rows, &state.source_hints)
        } else {
            state
                .selected_key
                .filter(|id| rows.iter().any(|row| !row.is_header && row.id == *id))
                .or_else(|| default_selection_for_rows(&rows, &state.source_hints))
        };
        state.selected_key = selected;
        state.current_results = results;
        (
            rows,
            selected,
            status_for_state(&state),
            primary_chips,
            sub_chips,
            active_label,
            scope_placeholder,
        )
    };
    view.set_scope_state(&active_label, &scope_placeholder, primary_chips, sub_chips);
    view.set_rows(rows, selected);
    view.set_status(&hint);
    view.request_redraw();
}

fn launch_policy_for_program(
    program: &str,
    settings: &AppSettings,
) -> (LaunchBehavior, Vec<String>) {
    let stem = program
        .trim()
        .to_ascii_lowercase()
        .strip_suffix(".exe")
        .unwrap_or(program)
        .to_owned();
    (settings.default_launch_behavior, vec![stem])
}

fn launch_policy_for_path(
    path: &std::path::Path,
    results: &[SearchResult],
    key: u64,
    settings: &AppSettings,
) -> (LaunchBehavior, Vec<String>) {
    let result_item = results
        .iter()
        .find(|result| result.item.id == key)
        .map(|result| &result.item);
    let is_app = result_item.is_some_and(|item| item.group == "应用");
    if !is_app {
        return (LaunchBehavior::OpenNew, Vec::new());
    }

    let path_lower = path.to_string_lossy().to_ascii_lowercase();
    let title_lower = result_item
        .map(|item| item.title.to_lowercase())
        .unwrap_or_default();
    if title_lower.contains("微信")
        || title_lower.contains("wechat")
        || title_lower.contains("weixin")
        || path_lower.contains("wechat")
        || path_lower.contains("weixin")
    {
        return (
            settings.wechat_launch_behavior,
            vec!["Weixin".to_owned(), "WeChat".to_owned()],
        );
    }
    if title_lower == "qq"
        || title_lower.contains("tencent qq")
        || title_lower == "tim"
        || path_lower.contains("\\qq\\")
        || path_lower.contains("qq.lnk")
        || path_lower.contains("\\tim\\")
    {
        return (
            settings.qq_launch_behavior,
            vec!["QQ".to_owned(), "TIM".to_owned()],
        );
    }

    let mut candidates = Vec::new();
    if let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned())
        && !stem.trim().is_empty()
    {
        candidates.push(stem);
    }
    if let Some(item) = result_item
        && !item.title.trim().is_empty()
    {
        candidates.push(item.title.clone());
    }
    (settings.default_launch_behavior, candidates)
}

fn open_settings_window(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    state.borrow_mut().active_page = None;
    if view.is_page_open() {
        view.close_page();
    }
    let snapshot = build_settings_snapshot(&state.borrow());
    if let Err(error) = view.show_settings(snapshot) {
        show_action_error(view, format!("无法打开设置窗口：{error}"));
    }
}

fn hotkey_snapshot_for(
    platform: HotkeyPlatform,
    spec: HotkeySpec,
    registered: bool,
    warning: Option<&str>,
    recording: bool,
) -> SettingsHotkeySnapshot {
    let warning_text = warning.unwrap_or_default().to_owned();
    let status_text = if registered {
        "当前已注册".to_owned()
    } else if warning_text.is_empty() {
        "当前未注册".to_owned()
    } else {
        "当前未注册 · 热键不可用".to_owned()
    };
    let presets = hotkey_presets_for(platform)
        .into_iter()
        .map(|preset| SettingsHotkeyPreset {
            spec: preset.spec.canonical(),
            label: preset.label,
        })
        .collect();
    SettingsHotkeySnapshot {
        canonical: spec.canonical(),
        registered,
        status_text,
        warning: warning_text,
        presets,
        recording,
    }
}

fn build_settings_snapshot(state: &AppSettingsView<'_>) -> SettingsSnapshot {
    let quicklinks = match &state.backend {
        SearchBackend::Commands(catalog) => catalog
            .quicklinks()
            .entries()
            .iter()
            .map(|link| SettingsQuickLinkItem {
                keyword: link.keyword.clone(),
                title: link.title.clone(),
                url_template: link.url_template.clone(),
            })
            .collect(),
        SearchBackend::Demo(_) => Vec::new(),
    };
    let plugins = builtin_plugins()
        .iter()
        .map(|descriptor| SettingsPluginItem {
            id: descriptor.id.as_str().to_owned(),
            name: descriptor.name.to_owned(),
            description: descriptor.description.to_owned(),
            runtime: descriptor.runtime_label.to_owned(),
            keywords: descriptor.keywords_label.to_owned(),
            enabled: state.settings.plugins.is_enabled(descriptor.id),
            icon_kind: descriptor.icon_kind.to_owned(),
            icon_text: descriptor.icon_text.to_owned(),
            accent: descriptor.accent,
        })
        .collect();
    let raw_installed = state.installed_plugins.clone();
    let mut themes: Vec<SettingsThemeItem> = theme::builtin_themes()
        .iter()
        .map(|t| SettingsThemeItem {
            id: t.id.to_owned(),
            name: t.name.to_owned(),
            description: t.description.to_owned(),
            source: "内置".to_owned(),
            accent: t.accent,
            preview_bg: t.preview_bg,
            is_light: t.base == plugin_packages::ThemeBase::Light,
            active: state.settings.active_theme == t.id,
            icon_kind: t.icon_kind.to_owned(),
            icon_text: t.icon_text.to_owned(),
        })
        .collect();
    for p in &raw_installed {
        if let Some(t) = &p.package.theme {
            let (icon_kind, icon_text, _) = plugin_packages::plugin_visual(&p.package);
            let is_light = t.base == plugin_packages::ThemeBase::Light;
            let accent = t
                .accent
                .as_deref()
                .and_then(theme::parse_hex_argb)
                .unwrap_or(0xFF4C8DFF);
            let preview_bg = t
                .panel_bg
                .as_deref()
                .and_then(theme::parse_hex_argb)
                .unwrap_or(if is_light { 0xFFF8FAFC } else { 0xFF1B1B1F });
            themes.push(SettingsThemeItem {
                id: p.package.id.clone(),
                name: p.package.name.clone(),
                description: p.package.description.clone(),
                source: "插件".to_owned(),
                accent,
                preview_bg,
                is_light,
                active: state.settings.active_theme == p.package.id,
                icon_kind,
                icon_text,
            });
        }
    }
    let mut plugin_settings = Vec::new();
    let installed_plugins: Vec<_> = raw_installed
        .into_iter()
        .map(|installed| {
            let (icon_kind, icon_text, accent) = plugin_packages::plugin_visual(&installed.package);
            let bundled = installed.bundled;
            let bundled_optional =
                installed.bundled_policy == Some(bundled_plugins::BundledPolicy::Optional);
            let pkg = installed.package;
            let saved = state
                .plugin_settings_cache
                .get(&pkg.id)
                .cloned()
                .unwrap_or_else(|| plugin_packages::load_plugin_settings(&pkg.id));
            let secret_keys = state
                .plugin_runtime
                .secret_keys
                .get(&pkg.id)
                .cloned()
                .unwrap_or_else(|| plugin_packages::load_plugin_secret_keys(&pkg.id));
            let icon = state.plugin_runtime.icon_for(&pkg.id);
            for spec in &pkg.settings {
                let has_secret = spec.secret && secret_keys.contains(&spec.key);
                // Never echo decrypted secret values back into the Settings UI model.
                let value = if spec.secret {
                    String::new()
                } else {
                    saved
                        .get(&spec.key)
                        .cloned()
                        .unwrap_or_else(|| spec.default_value.clone())
                };
                plugin_settings.push(SettingsPluginSettingItem {
                    plugin_id: pkg.id.clone(),
                    key: spec.key.clone(),
                    label: spec.label.clone(),
                    description: spec.description.clone(),
                    setting_type: spec.setting_type.label().to_owned(),
                    value,
                    options: spec.setting_type.options(),
                    placeholder: spec.placeholder.clone(),
                    secret: spec.secret,
                    has_secret,
                });
            }
            let commands_summary = pkg
                .commands
                .iter()
                .map(|c| {
                    let sec_note = if c.secondary_actions.is_empty() {
                        String::new()
                    } else {
                        format!(" +{} 动作", c.secondary_actions.len())
                    };
                    if let Some(p) = &c.prefix {
                        format!("{p} · {} ({}){sec_note}", c.title, c.action.kind_label())
                    } else {
                        format!("{} ({}){sec_note}", c.title, c.action.kind_label())
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            let scopes_summary = pkg
                .scopes
                .iter()
                .map(|s| s.label.clone())
                .collect::<Vec<_>>()
                .join(" · ");
            let pages_summary = pkg
                .pages
                .iter()
                .map(|p| format!("{} ({})", p.title, p.kind.label()))
                .collect::<Vec<_>>()
                .join(" · ");
            let host_api = pkg.host_api.unwrap_or_default();
            let permissions_summary = pkg.permissions.summary();
            SettingsInstalledPluginItem {
                id: pkg.id,
                name: pkg.name,
                version: pkg.version,
                author: pkg.author,
                description: pkg.description,
                kind: pkg.kind.label().to_owned(),
                kind_label: pkg.kind.display_label().to_owned(),
                runtime: pkg.runtime.label().to_owned(),
                host_api,
                permissions_summary,
                commands_summary,
                scopes_summary,
                pages_summary,
                has_theme: pkg.theme.is_some(),
                enabled: installed.enabled,
                bundled,
                bundled_optional,
                icon_kind,
                icon_text,
                accent,
                icon,
            }
        })
        .collect();
    let restorable_bundled_plugins: Vec<SettingsRestorableBundledPlugin> =
        bundled_plugins::restorable_optional_packages()
            .into_iter()
            .map(|package| SettingsRestorableBundledPlugin {
                id: package.id,
                name: package.name,
                version: package.version,
            })
            .collect();
    let functional_plugins_count = installed_plugins
        .iter()
        .filter(|p| p.kind != "theme")
        .count();
    let hotkey = state.settings.hotkey;
    let platform = HotkeyPlatform::current();
    SettingsSnapshot {
        base: BaseSettingsSnapshot {
            compact_mode: state.settings.display_mode == DisplayMode::Compact,
            color_mode: state.settings.color_mode.as_str().to_owned(),
            liquid_glass: state.settings.liquid_glass,
            frosted: state.settings.frosted,
            shadow: state.settings.shadow,
            active_theme: state.settings.active_theme.clone(),
            themes,
            suggestions: SettingsSuggestionsState {
                installed_apps: state.settings.suggestions.installed_apps,
                builtin_tools: state.settings.suggestions.builtin_tools,
                system_commands: state.settings.suggestions.system_commands,
                folders: state.settings.suggestions.folders,
                pipit_commands: state.settings.suggestions.pipit_commands,
                recent_files: state.settings.suggestions.recent_files,
                clipboard: state.settings.suggestions.clipboard,
                limit: state.settings.suggestions.limit,
            },
            result_limit: state.settings.results.limit,
            section_limit: state.settings.results.section_limit,
            match_priority: state
                .settings
                .match_priority
                .iter()
                .map(|rule| SettingsPriorityItem {
                    id: rule.as_str().to_owned(),
                    label: rule.label().to_owned(),
                    description: rule.description().to_owned(),
                })
                .collect(),
            single_click_open: state.settings.single_click_open,
            hide_on_focus_lost: state.settings.hide_on_focus_lost,
            preserve_session: state.settings.preserve_session,
            auto_start: pipit_platform_windows::is_auto_start_enabled(),
            tray_items: tray_menu::build_tray_quick_items(
                &state.settings,
                &state.installed_plugins,
            ),
            search_history_enabled: state.settings.search_history_enabled,
            search_history_count: state.search_history.len(),
            builtin_extensions_count: 6,
            functional_plugins_count,
            wechat_focus_existing: state.settings.wechat_launch_behavior
                == LaunchBehavior::FocusExisting,
            qq_focus_existing: state.settings.qq_launch_behavior == LaunchBehavior::FocusExisting,
            default_focus_existing: state.settings.default_launch_behavior
                == LaunchBehavior::FocusExisting,
            apps_enabled: state.settings.plugins.apps,
            files_enabled: state.settings.plugins.files,
            web_search: SettingsWebSearchState {
                enabled: state.settings.plugins.web_search,
                show_in_results: state.settings.web_search.show_in_results,
                edge_bing: state.settings.web_search.edge_bing,
                google: state.settings.web_search.google,
                baidu: state.settings.web_search.baidu,
                github: state.settings.web_search.github,
                wiki: state.settings.web_search.wiki,
            },
            current_hotkey: hotkey_label_for(platform, hotkey),
            plugins,
            installed_plugins,
            restorable_bundled_plugins,
            plugin_settings,
            clipboard_enabled: state.clipboard_watcher.is_some(),
            clipboard_persist: state.clipboard_persist,
            clipboard_page: state.settings.plugins.clipboard_page,
            transforms_enabled: state.settings.plugins.transforms,
            calculator_enabled: state.settings.plugins.calculator,
            units_enabled: state.settings.plugins.units,
            windows_enabled: state.settings.plugins.windows,
            processes_enabled: state.settings.plugins.processes,
            system_enabled: state.settings.plugins.system,
            system_settings_enabled: state.settings.plugins.system_settings,
            system_settings_plugin_id: pipit_system_settings::active()
                .map_or_else(String::new, |spec| spec.id.to_owned()),
            folders: file_index::list_custom_folders(),
            hide_empty_tabs: state.settings.hide_empty_tabs,
            source_hints: state.settings.source_hints,
            scopes: state
                .scope_registry
                .configurable_primary_scopes()
                .into_iter()
                .map(|sc| SettingsScopeItem {
                    id: sc.id.clone(),
                    label: sc.label.clone(),
                    source_label: sc.source.display_label().to_owned(),
                    keywords: sc.keywords.join(" / "),
                    icon_kind: sc.icon_kind.clone(),
                    icon_accent: sc.icon_accent,
                    pinned: sc.pinned,
                    hotkey: state
                        .settings
                        .scope_hotkeys
                        .get(&sc.id)
                        .map_or_else(String::new, |spec| hotkey_label_for(platform, *spec)),
                })
                .collect(),
            quicklinks,
            keyword_conflicts_summary: state.scope_registry.keyword_conflicts_summary(),
        },
        hotkey: hotkey_snapshot_for(
            platform,
            hotkey,
            state.hotkey_guard.is_some(),
            state.hotkey_warning.as_deref(),
            state.hotkey_capture.is_some(),
        ),
        bundled_warning: state.bundled_warning.clone().unwrap_or_default(),
    }
}

fn plugin_subcommand_triggers_sync(subcmd: &PluginSubcommand) -> bool {
    !matches!(
        subcmd,
        PluginSubcommand::Validate(_)
            | PluginSubcommand::Pack { .. }
            | PluginSubcommand::Init { .. }
    )
}

fn format_plugin_list_entry(item: &plugin_packages::InstalledPlugin) -> String {
    let status = if item.enabled { "enabled" } else { "disabled" };
    let source = if item.bundled { "bundled" } else { "user" };
    let bundled_policy = match item.bundled_policy {
        Some(bundled_plugins::BundledPolicy::Required) => "required",
        Some(bundled_plugins::BundledPolicy::Optional) => "optional",
        None => "none",
    };
    format!(
        "{}\t{}\t{}\t{}\t{}\t{} commands\tbundled={}\tsource={}",
        item.package.id,
        item.package.version,
        status,
        item.package.kind.label(),
        item.package.runtime.label(),
        item.package.commands.len(),
        bundled_policy,
        source
    )
}

fn warn_bundled_sync(report: &bundled_plugins::BundledSyncReport) {
    if let Some(warning) = report.warning_message() {
        eprintln!("pipit: {warning}");
    }
}

fn optional_uninstall_confirmation_message(name: &str) -> String {
    format!(
        "确定卸载内置插件「{name}」吗？\n\n卸载后，该插件的入口与搜索来源会立即消失，且不会再随应用启动自动安装；本机已保存的 AppKey/AppSecret、设置与缓存数据会一并清除。\n\n之后可在插件中心底部的「已卸载的内置插件」中恢复，恢复后需要重新配置。"
    )
}

fn run_plugin_cli(subcmd: PluginSubcommand) -> Result<(), String> {
    let bundled_dir = pipit_platform_windows::bundled_plugin_packages_dir();
    let installed_dir = plugin_packages::installed_plugins_dir()
        .ok_or_else(|| "找不到 Pipit 插件目录".to_owned())?;
    let worker_dir = plugin_packages::plugin_worker_dir()
        .ok_or_else(|| "找不到 Pipit 插件 worker 目录".to_owned())?;
    let data_dir = pipit_platform_windows::paths::current().map(|paths| paths.plugin_data_dir());
    run_plugin_cli_with_paths(
        subcmd,
        bundled_dir.as_deref(),
        &installed_dir,
        &worker_dir,
        data_dir.as_deref(),
    )
}

fn run_plugin_cli_with_paths(
    subcmd: PluginSubcommand,
    bundled_dir: Option<&Path>,
    installed_dir: &Path,
    worker_dir: &Path,
    data_dir: Option<&Path>,
) -> Result<(), String> {
    if plugin_subcommand_triggers_sync(&subcmd) {
        let report = bundled_plugins::sync_bundled_plugins_in_with_data(
            bundled_dir,
            installed_dir,
            worker_dir,
            data_dir,
        );
        warn_bundled_sync(&report);
    }
    match subcmd {
        PluginSubcommand::Validate(path) => {
            let (pkg, _) = plugin_packages::validate_package_file(&path)?;
            println!(
                "VALID {} v{} ({}, {} commands, {} scopes, {} pages, permissions: {})",
                pkg.id,
                pkg.version,
                pkg.runtime.label(),
                pkg.commands.len(),
                pkg.scopes.len(),
                pkg.pages.len(),
                pkg.permissions.summary()
            );
            Ok(())
        }
        PluginSubcommand::Install(path) => {
            let bundled_ids = bundled_plugins::trusted_bundled_ids_in(bundled_dir);
            let pkg = bundled_plugins::install_package_with_bundled_policy(
                &path,
                installed_dir,
                worker_dir,
                &bundled_ids,
            )?;
            println!(
                "INSTALLED {} ({} v{}, {} commands)",
                pkg.id,
                pkg.name,
                pkg.version,
                pkg.commands.len()
            );
            Ok(())
        }
        PluginSubcommand::Pack { dir, out } => {
            let (out_path, pkg) = plugin_packages::pack_plugin_directory(&dir, out.as_deref())?;
            println!(
                "PACKED {} -> {} (v{}, runtime={})",
                pkg.id,
                out_path.display(),
                pkg.version,
                pkg.runtime.label()
            );
            Ok(())
        }
        PluginSubcommand::Init { dir, wasm } => {
            let manifest_path = plugin_packages::init_plugin_directory(&dir, wasm)?;
            println!(
                "INITIALIZED {} (runtime={})",
                manifest_path.display(),
                if wasm { "wasm" } else { "declarative" }
            );
            Ok(())
        }
        PluginSubcommand::List => {
            let installed = bundled_plugins::load_installed_with_bundled_dir(
                bundled_dir,
                installed_dir,
                worker_dir,
            );
            if installed.is_empty() {
                println!("No plugins installed.");
                return Ok(());
            }
            for item in installed {
                println!("{}", format_plugin_list_entry(&item));
            }
            Ok(())
        }
        PluginSubcommand::Smoke {
            id,
            scope,
            query,
            limit,
        } => {
            let plugin = bundled_plugins::load_installed_with_bundled_dir(
                bundled_dir,
                installed_dir,
                worker_dir,
            )
            .into_iter()
            .find(|item| item.enabled && item.package.id == id)
            .ok_or_else(|| format!("enabled plugin `{id}` is not installed"))?;
            let items = plugin_runtime::smoke_query(&plugin, &scope, &query, limit)?;
            println!("QUERIED {id} scope={scope} count={}", items.len());
            for item in items {
                println!(
                    "{}\t{}\t{}\t{}\t{}",
                    item.id, item.title, item.subtitle, item.action_kind, item.action_value
                );
            }
            Ok(())
        }
        PluginSubcommand::Enable(id) => {
            plugin_packages::set_plugin_enabled_in(installed_dir, &id, true)?;
            println!("ENABLED {id}");
            Ok(())
        }
        PluginSubcommand::Disable(id) => {
            plugin_packages::set_plugin_enabled_in(installed_dir, &id, false)?;
            println!("DISABLED {id}");
            Ok(())
        }
        PluginSubcommand::Uninstall(id) => {
            let bundled_ids = bundled_plugins::trusted_bundled_ids_in(bundled_dir);
            bundled_plugins::uninstall_plugin_with_bundled_policy(
                &id,
                installed_dir,
                worker_dir,
                data_dir,
                &bundled_ids,
            )?;
            println!("UNINSTALLED {id}");
            Ok(())
        }
    }
}

type AppSettingsView<'a> = std::cell::Ref<'a, AppState>;

fn save_settings_with_feedback(view: &LauncherWindow, settings: &AppSettings, ok_message: &str) {
    match settings.save() {
        Ok(()) => view.set_settings_feedback(ok_message, false),
        Err(error) => view.set_settings_feedback(&error, true),
    }
}

fn persist_hotkey_migration(state: &Rc<RefCell<AppState>>) {
    let candidate = {
        let state_ref = state.borrow();
        if !state_ref.settings.hotkey_needs_migration() {
            return;
        }
        let mut candidate = state_ref.settings.clone();
        candidate.mark_hotkey_migrated();
        candidate
    };
    match candidate.save() {
        Ok(()) => state.borrow_mut().settings = candidate,
        Err(error) => eprintln!("pipit: unable to persist migrated hotkey: {error}"),
    }
}

fn release_hotkey_capture<C>(capture: &mut Option<C>) -> bool {
    capture.take().is_some()
}

fn cancel_hotkey_recording(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let had_capture = release_hotkey_capture(&mut state.borrow_mut().hotkey_capture);
    if had_capture {
        view.update_settings(build_settings_snapshot(&state.borrow()));
    }
}

fn handle_hotkey_capture_event(
    weak_view: &LauncherHandle,
    weak_state: &std::rc::Weak<RefCell<AppState>>,
    event: HotkeyCaptureEvent,
) {
    let (Some(view), Some(state)) = (weak_view.upgrade(), weak_state.upgrade()) else {
        return;
    };
    let capture = state.borrow_mut().hotkey_capture.take();
    drop(capture);
    match event {
        HotkeyCaptureEvent::Captured(spec) => apply_hotkey_spec(&view, &state, spec),
        HotkeyCaptureEvent::Cancelled => {
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
    }
}

fn start_hotkey_recording(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    if state.borrow().hotkey_capture.is_some() {
        return;
    }
    let weak_view = view.downgrade();
    let weak_state = Rc::downgrade(state);
    match start_hotkey_capture(move |event| {
        handle_hotkey_capture_event(&weak_view, &weak_state, event);
    }) {
        Ok(capture) => {
            state.borrow_mut().hotkey_capture = Some(capture);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
        Err(error) => {
            view.set_settings_feedback(&format!("无法开始录制快捷键：{error}"), true);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
    }
}

fn hotkey_parse_feedback(error: &str) -> String {
    if error == "快捷键至少需要一个修饰键" {
        format!("{error}（{}）", hotkey_modifier_hint())
    } else {
        error.to_owned()
    }
}

fn register_startup_hotkey<G>(
    desired: HotkeySpec,
    register: impl FnOnce(HotkeySpec) -> Result<G, HotkeyRegistrationError>,
) -> Result<G, HotkeyRegistrationError> {
    register(desired)
}

enum HotkeyRebindError {
    Register(HotkeyRegistrationError),
    Save(String),
}

struct HotkeyRebindSuccess<G> {
    spec: HotkeySpec,
    guard: G,
    changed: bool,
}

struct HotkeyRebindFailure<G> {
    spec: HotkeySpec,
    guard: Option<G>,
    error: HotkeyRebindError,
}

fn transactional_rebind_hotkey<G>(
    current_spec: HotkeySpec,
    current_guard: Option<G>,
    guard_spec: impl Fn(&G) -> HotkeySpec,
    new_spec: HotkeySpec,
    register: impl FnOnce(HotkeySpec) -> Result<G, HotkeyRegistrationError>,
    save: impl FnOnce(HotkeySpec) -> Result<(), String>,
) -> Result<HotkeyRebindSuccess<G>, HotkeyRebindFailure<G>> {
    if current_guard
        .as_ref()
        .is_some_and(|guard| guard_spec(guard) == new_spec)
    {
        return Ok(HotkeyRebindSuccess {
            spec: current_spec,
            guard: current_guard.expect("guard checked above"),
            changed: false,
        });
    }
    let new_guard = match register(new_spec) {
        Ok(guard) => guard,
        Err(error) => {
            return Err(HotkeyRebindFailure {
                spec: current_spec,
                guard: current_guard,
                error: HotkeyRebindError::Register(error),
            });
        }
    };
    if let Err(error) = save(new_spec) {
        drop(new_guard);
        return Err(HotkeyRebindFailure {
            spec: current_spec,
            guard: current_guard,
            error: HotkeyRebindError::Save(error),
        });
    }
    drop(current_guard);
    Ok(HotkeyRebindSuccess {
        spec: new_spec,
        guard: new_guard,
        changed: true,
    })
}

fn apply_hotkey_setting(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, spec_text: &str) {
    let new_spec = match HotkeySpec::parse(crate::settings::current_hotkey_platform(), spec_text) {
        Ok(spec) if spec.is_valid() => spec,
        Ok(_) => {
            view.set_settings_feedback(
                &format!("快捷键至少需要一个修饰键（{}）", hotkey_modifier_hint()),
                true,
            );
            return;
        }
        Err(error) => {
            view.set_settings_feedback(&hotkey_parse_feedback(&error), true);
            return;
        }
    };
    apply_hotkey_spec(view, state, new_spec);
}

fn apply_hotkey_spec(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, new_spec: HotkeySpec) {
    if new_spec.platform() != crate::settings::current_hotkey_platform() {
        view.set_settings_feedback("快捷键平台与当前系统不匹配", true);
        return;
    }
    let platform = HotkeyPlatform::current();
    let requested_label = hotkey_label_for(platform, new_spec);
    let (current_spec, current_guard, activation) = {
        let mut state_ref = state.borrow_mut();
        (
            state_ref.settings.hotkey,
            state_ref.hotkey_guard.take(),
            state_ref.activation_handle.clone(),
        )
    };
    let result = transactional_rebind_hotkey(
        current_spec,
        current_guard,
        |guard| guard.spec(),
        new_spec,
        |spec| {
            let activation = activation.clone();
            pipit_platform_windows::register_spec(spec, move || activation.toggle())
        },
        |spec| {
            let mut updated = state.borrow().settings.clone();
            updated.set_hotkey(spec);
            updated.save()
        },
    );
    match result {
        Ok(success) => {
            let HotkeyRebindSuccess {
                spec,
                guard,
                changed,
            } = success;
            let label = hotkey_label_for(platform, spec);
            let status = format!("{label} 唤起 · Esc 隐藏");
            {
                let mut state_ref = state.borrow_mut();
                state_ref.settings.set_hotkey(spec);
                state_ref.hotkey_guard = Some(guard);
                state_ref.hotkey_warning = None;
                state_ref.status_hint = status.clone();
            }
            view.set_status(&status);
            let message = if changed {
                format!("热键已更新为 {label}")
            } else {
                format!("热键已是 {label}")
            };
            view.set_settings_feedback(&message, false);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
        Err(failure) => {
            let HotkeyRebindFailure {
                spec: active_spec,
                guard: active_guard,
                error,
            } = failure;
            let active_label = hotkey_label_for(platform, active_spec);
            let message = match error {
                HotkeyRebindError::Register(error) => {
                    error.user_message(platform, &requested_label)
                }
                HotkeyRebindError::Save(error) => {
                    format!("无法保存热键设置：{error}；已保留原热键 {active_label}")
                }
            };
            {
                let mut state_ref = state.borrow_mut();
                state_ref.hotkey_guard = active_guard;
                state_ref.settings.hotkey = active_spec;
                state_ref.hotkey_warning = Some(message.clone());
            }
            view.set_settings_feedback(&message, true);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
    }
}

fn toggle_plugin_setting(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    id: &str,
    enabled: bool,
) {
    let Some(plugin_id) = BuiltinPluginId::parse(id) else {
        view.set_settings_feedback("未知插件标识", true);
        return;
    };
    if plugin_id == BuiltinPluginId::Clipboard {
        if enabled {
            let persist = state.borrow().settings.plugins.clipboard_persist;
            enable_clipboard(view, state, persist, false);
            if state.borrow().clipboard_watcher.is_some() {
                view.set_settings_feedback("已开启剪贴板历史", false);
            } else {
                view.set_settings_feedback("未能开启剪贴板历史，请检查粘贴板访问权限", true);
            }
        } else {
            disable_clipboard(view, state);
            view.set_settings_feedback("已关闭并清空剪贴板历史", false);
        }
        view.update_settings(build_settings_snapshot(&state.borrow()));
        return;
    }
    let (close_page, reload_files, reload_apps) = {
        let mut state_ref = state.borrow_mut();
        state_ref.settings.plugins.set_enabled(plugin_id, enabled);
        let mut reload_files = false;
        let mut reload_apps = false;
        if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
            match plugin_id {
                BuiltinPluginId::Windows if !enabled => catalog.clear_windows(),
                BuiltinPluginId::Processes if !enabled => catalog.clear_processes(),
                BuiltinPluginId::Files => {
                    if enabled {
                        reload_files = true;
                    } else {
                        catalog.clear_files();
                    }
                }
                BuiltinPluginId::Apps => {
                    if enabled {
                        reload_apps = true;
                    } else {
                        catalog.clear_apps();
                    }
                }
                _ => {}
            }
        }
        let active_plugin_page = match plugin_id {
            BuiltinPluginId::Transforms => matches!(
                state_ref.active_page,
                Some(ActivePage::Json { .. } | ActivePage::Diff { .. })
            ),
            BuiltinPluginId::Windows => {
                matches!(state_ref.active_page, Some(ActivePage::Windows { .. }))
            }
            _ => false,
        };
        let close_page = !enabled && active_plugin_page;
        if close_page {
            state_ref.active_page = None;
        }
        save_settings_with_feedback(
            view,
            &state_ref.settings,
            if enabled {
                "插件已启用"
            } else {
                "插件已停用"
            },
        );
        (close_page, reload_files, reload_apps)
    };
    if close_page {
        view.close_page();
    }
    sync_tray_items(view, state);
    if reload_files {
        start_file_index_refresh(view);
    }
    if reload_apps {
        let files_handle = view.files_handle();
        let _ = std::thread::Builder::new()
            .name("pipit-apps-reload".to_owned())
            .spawn(move || {
                let apps = pipit_platform_windows::scan_installed_apps(2_000)
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, app)| {
                        let parsed = app
                            .key
                            .strip_prefix("app-")
                            .and_then(|hex| u64::from_str_radix(hex, 16).ok())?;
                        let key = parsed | (1_u64 << 63);
                        Some(pipit_ui::FileHit {
                            id: key,
                            name: app.name,
                            path: app.path.to_string_lossy().into_owned(),
                            group: app.group,
                            is_directory: false,
                            is_app: true,
                            icon: (index < if cfg!(target_os = "macos") { 512 } else { 64 })
                                .then(|| icon_from_path(&app.path, key))
                                .flatten(),
                        })
                    })
                    .collect::<Vec<_>>();
                files_handle.report(apps);
                files_handle.report_finished();
            });
    }
    refresh_current_view(view, state);
    view.update_settings(build_settings_snapshot(&state.borrow()));
}

fn toggle_clipboard_persist_setting(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    enabled: bool,
) {
    {
        let mut state_ref = state.borrow_mut();

        if enabled {
            if state_ref.clipboard_watcher.is_some() {
                let stored = state_ref
                    .clipboard_entries
                    .iter()
                    .map(|entry| pipit_platform_windows::StoredClipboardEntry {
                        text: entry.text.clone(),
                        captured_at: pipit_platform_windows::clipboard_store::now_unix(),
                    })
                    .collect::<Vec<_>>();
                if let Err(e) = pipit_platform_windows::persist_clipboard_store(&stored) {
                    view.set_settings_feedback(&format!("未开启加密保存：{e}"), true);
                    drop(state_ref);
                    view.update_settings(build_settings_snapshot(&state.borrow()));
                    return;
                }
                state_ref.status_hint = "剪贴板历史已开启 · 加密保存".to_owned();
            }
        } else {
            if let Err(e) = pipit_platform_windows::clear_clipboard_store() {
                view.set_settings_feedback(&format!("无法删除密文：{e}"), true);
                drop(state_ref);
                view.update_settings(build_settings_snapshot(&state.borrow()));
                return;
            }
            if state_ref.clipboard_watcher.is_some() {
                state_ref.status_hint = "剪贴板历史已开启 · 仅内存 · 退出清空".to_owned();
            }
        }
        state_ref.clipboard_persist = enabled;
        state_ref.settings.plugins.clipboard_persist = enabled;
        save_settings_with_feedback(
            view,
            &state_ref.settings,
            if enabled {
                "已开启加密保存"
            } else {
                "已关闭加密保存并删除本地密文"
            },
        );
    }
    refresh_current_view(view, state);
    view.update_settings(build_settings_snapshot(&state.borrow()));
}

fn start_file_index_refresh(view: &LauncherWindow) -> bool {
    let files_handle = view.files_handle();
    std::thread::Builder::new()
        .name("pipit-file-refresh".to_owned())
        .spawn(move || {
            let files = file_index::scan_common_files(6_000)
                .into_iter()
                .enumerate()
                .map(|(index, file)| pipit_ui::FileHit {
                    id: file.id,
                    name: file.name,
                    path: file.path.to_string_lossy().into_owned(),
                    group: file.group,
                    is_directory: file.is_directory,
                    is_app: false,
                    icon: (index < 80)
                        .then(|| icon_from_path(&file.path, file.id))
                        .flatten(),
                })
                .collect::<Vec<_>>();
            files_handle.report(files);
            files_handle.report_finished();
        })
        .is_ok()
}

fn record_success(state: &Rc<RefCell<AppState>>, key: u64) {
    let mut state = state.borrow_mut();
    state.frecency.record(key);
    // 只记成功执行过的查询：只输入没回车的不记，剪贴板类查询由
    // search_history::normalize 拦掉，避免把剪贴板内容写进磁盘。
    if !state.settings.search_history_enabled {
        return;
    }
    let query = state.query.clone();
    let meta = state
        .current_results
        .iter()
        .find(|result| result.item.id == key)
        .and_then(history_meta_for_result);
    state.search_history.record_with_meta(&query, meta);
}

fn history_meta_for_result(result: &SearchResult) -> Option<search_history::HistoryMeta> {
    let item = &result.item;
    let kind_label = match item.group.as_str() {
        "应用" => "应用",
        "文件" => "文件",
        "文件夹" => "文件夹",
        "文件内容" | "路径" => {
            if matches!(&result.action, Action::OpenPath(path) if path.is_dir()) {
                "文件夹"
            } else {
                "文件"
            }
        }
        "网页" | "快捷链接" => "网页",
        "插件" => "插件",
        "开发工具" | "转换" => "工具",
        "计算" => "计算",
        "换算" => "换算",
        "窗口" | "窗口管理" => "窗口",
        "剪贴板" => "剪贴板",
        "进程" => "进程",
        "系统设置" => "系统设置",
        "Pipit" => "软件设置",
        _ => "命令",
    };
    let target_path = match &result.action {
        Action::OpenPath(path)
        | Action::OpenPathNewInstance(path)
        | Action::OpenPathAsAdmin(path)
        | Action::OpenPathInTerminal(path)
        | Action::RevealPath(path) => {
            let text = path.to_string_lossy().into_owned();
            (path.is_absolute() && !text.chars().any(char::is_control)).then_some(text)
        }
        _ => None,
    };
    let icon_kind = if item.icon_kind.trim().is_empty() {
        "history"
    } else {
        item.icon_kind.as_str()
    };
    let icon_text = if item.icon_text.trim().is_empty() {
        item.title
            .chars()
            .next()
            .map(|character| character.to_uppercase().collect::<String>())
            .unwrap_or_else(|| "史".to_owned())
    } else {
        item.icon_text.clone()
    };
    Some(search_history::HistoryMeta {
        kind_label: kind_label.to_owned(),
        icon_kind: icon_kind.to_owned(),
        icon_text,
        accent: item.accent,
        group_label: item.group.clone(),
        target_path,
    })
}

fn save_quicklink(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, link: QuickLink) {
    let result = {
        let mut state = state.borrow_mut();
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            catalog.save_quicklink(link)
        } else {
            Ok(())
        }
    };
    match result {
        Ok(()) => {
            apply_plain_query(view, state, "");
            refresh_current_view(view, state);
            view.set_status("快捷链接已保存");
        }
        Err(error) => show_action_error(view, error),
    }
}

fn remove_quicklink(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, keyword: &str) {
    let result = {
        let mut state = state.borrow_mut();
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            catalog.delete_quicklink(keyword)
        } else {
            Ok(false)
        }
    };
    match result {
        Ok(true) => {
            apply_plain_query(view, state, "");
            refresh_current_view(view, state);
            view.set_status("快捷链接已删除");
        }
        Ok(false) => show_action_error(view, "未找到要删除的快捷链接".to_owned()),
        Err(error) => show_action_error(view, error),
    }
}

fn execute_window_layout(view: &LauncherWindow, hwnd: isize, layout: WindowLayout) {
    match apply_window_layout_result(hwnd, layout) {
        Ok(()) => {
            let _ = view.hide();
        }
        Err(error) => show_action_error(view, format!("无法调整窗口：{error}")),
    }
}

fn missing_shortcut_target(path: &Path, shortcut_exists: bool, error: &str) -> bool {
    if !shortcut_exists {
        return false;
    }
    let is_shortcut = path.extension().is_some_and(|extension| {
        matches!(
            extension.to_string_lossy().to_ascii_lowercase().as_str(),
            "lnk" | "url"
        )
    });
    if !is_shortcut {
        return false;
    }
    let lower = error.to_ascii_lowercase();
    lower.contains("path does not exist")
        || lower.contains("shortcut target does not exist")
        || lower.contains("(code 2)")
        || lower.contains("(code 3)")
        || pipit_platform_windows::shortcut_target_missing(path)
}

fn handle_open_path_failure(
    view: &LauncherWindow,
    state: &Rc<RefCell<AppState>>,
    path_text: &str,
    error: &str,
) {
    let path = Path::new(path_text);
    let shortcut_exists = path.is_file();
    let display_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path_text.to_owned());
    if missing_shortcut_target(path, shortcut_exists, error) {
        let message = format!(
            "快捷方式「{display_name}」指向的目标已不存在或已被移动，无法打开。\n\n是否只把快捷方式本身移到回收站？\n不会删除目标文件、应用或其他快捷方式。"
        );
        if pipit_platform_windows::confirm("Pipit", &message) {
            match pipit_platform_windows::move_to_recycle_bin(path) {
                Ok(()) => {
                    {
                        let mut state_ref = state.borrow_mut();
                        if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                            catalog.remove_app_path(path);
                        }
                    }
                    refresh_current_view(view, state);
                    let _ = view.show();
                    view.set_status(&format!("已将失效快捷方式「{display_name}」移到回收站"));
                    view.request_redraw();
                }
                Err(remove_error) => {
                    let _ = view.show();
                    view.set_status(&format!("无法移除失效快捷方式：{remove_error}"));
                    view.request_redraw();
                }
            }
        } else {
            let _ = view.show();
            view.set_status("快捷方式指向的目标已不存在，未做任何删除");
            view.request_redraw();
        }
        return;
    }
    let _ = view.show();
    view.set_status(&format!("无法打开「{display_name}」：{error}"));
    view.request_redraw();
}

fn show_action_error(view: &LauncherWindow, message: String) {
    view.set_status(&message);
    view.request_redraw();
}

fn duration_micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

fn invalid_input(message: String) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message)
}

fn icon_from_path(path: &std::path::Path, key: u64) -> Option<pipit_ui::IconImage> {
    pipit_platform_windows::load_or_extract_icon_raster(path, key)
        .ok()
        .filter(|icon| icon.width > 0 && icon.height > 0)
        .map(|icon| pipit_ui::IconImage {
            width: icon.width,
            height: icon.height,
            rgba: Arc::from(icon.rgba),
        })
}

#[cfg(test)]
mod tests {
    use super::{
        ActionKind, ActivePage, CONTEXT_ACTION_STALE_MESSAGE, DynamicQueryFieldsMut,
        DynamicScopePreflight, HotkeyRebindError, PluginQueryAcceptContext, RowActivationTarget,
        RowClickedTarget, ScopeHotkeyEdit, ScopeHotkeyEditError, accept_and_cache_plugin_query,
        accept_plugin_query_result, action_options_for, action_options_for_panel,
        apply_scope_hotkey_edit, context_action_option, detail_action_index, detail_action_key,
        detail_copyable_block, dynamic_detail_page, dynamic_enter_scope_target, dynamic_result_id,
        dynamic_result_index, dynamic_scope_preflight, format_plugin_list_entry,
        guidance_result_for, host_action_options_for, hotkey_snapshot_for, map_dynamic_action_spec,
        map_dynamic_secondary_actions, missing_required_settings,
        optional_uninstall_confirmation_message, page_closes_on_plugin_reload,
        paginated_action_options, plan_scope_selection, plugin_settings_route_allowed,
        plugin_subcommand_triggers_sync, push_clipboard_entry, register_startup_hotkey,
        release_hotkey_capture, restore_selection_after_page_close, row_activation_target,
        row_clicked_target, run_plugin_cli_with_paths, scope_hotkey_conflicts_with_main,
        scope_hotkey_edit_feedback, scope_hotkey_failure_feedback, search_history_rows,
        select_result_key, should_close_action_overlay, sync_scope_hotkeys, tool_prefix_label,
        transactional_rebind_hotkey,
    };
    use crate::cli::PluginSubcommand;
    use crate::commands::{Action, ClipboardEntry, SearchResult};
    use crate::context_actions::{
        ContextActionChoice, ContextActionSnapshot, HostContextKind, HostContextTarget,
    };
    use crate::dynamic_query::{
        DYNAMIC_QUERY_CACHE_MAX_BYTES, DYNAMIC_QUERY_CACHE_TTL, DynamicQueryCache,
        DynamicQueryCacheKey, DynamicQueryDebounce, DynamicQueryDecision, DynamicQueryMode,
        DynamicQueryRequest, decide_dynamic_query,
    };
    use crate::plugin_packages::{
        ContextActionPlatform, ContextActionTargetKind, PluginContextActionSpec, PluginPermissions,
    };
    use crate::search_history::SearchHistory;
    use crate::settings::AppSettings;
    use pipit_platform_windows::{HotkeyPlatform, HotkeyRegistrationError, HotkeySpec};
    use pipit_protocol::detail::{
        DetailBlock, DynamicActionSpec, DynamicDetail, DynamicDetailAction, NoticeTone,
    };
    use pipit_protocol::hotkey::HotkeyPlatform as HotkeySpecPlatform;
    use pipit_ui::{LauncherItem, UiAction};
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
        rc::Rc,
    };

    fn windows_spec(text: &str) -> HotkeySpec {
        HotkeySpec::parse(HotkeySpecPlatform::Windows, text).unwrap()
    }

    fn macos_spec(text: &str) -> HotkeySpec {
        HotkeySpec::parse(HotkeySpecPlatform::MacOs, text).unwrap()
    }

    fn result(action: Action, title: &str) -> SearchResult {
        SearchResult {
            item: LauncherItem {
                id: 1,
                title: title.into(),
                subtitle: String::new(),
                description: String::new(),
                group: String::new(),
                icon_text: "T".into(),
                icon_kind: "file".into(),
                accent: 0,
                shortcut: String::new(),
                icon: None,
                is_header: false,
            },
            action,
            plugin_id: None,
            telemetry_id: None,
            secondary_actions: Vec::new(),
        }
    }

    #[test]
    fn accepted_plugin_query_keeps_results_for_the_resolved_scope_cache() {
        let resolved_scope_id = "com.pipit.agent-sessions:agent-sessions".to_owned();
        let mut cached_query = "pipit".to_owned();
        let mut cached_items = Vec::new();
        let mut cached_error = None;
        let items = vec![pipit_protocol::rpc::DynamicPluginItem {
            id: "codex:session".into(),
            title: "Pipit".into(),
            subtitle: "Codex".into(),
            icon_kind: "code".into(),
            action_kind: "plugin_command".into(),
            action_value: "open".into(),
            action_argument: "{}".into(),
            secondary_actions: Vec::new(),
            detail: None,
        }];

        let accepted = accept_plugin_query_result(
            7,
            7,
            &mut cached_query,
            &mut cached_items,
            &mut cached_error,
            super::PluginQueryResponse {
                query: "pipit".into(),
                items,
                error: None,
            },
        );

        assert!(accepted);
        assert_eq!(resolved_scope_id, "com.pipit.agent-sessions:agent-sessions");
        assert_eq!(cached_query, "pipit");
        assert_eq!(cached_items.len(), 1);
        assert!(cached_error.is_none());
        assert!(!accept_plugin_query_result(
            8,
            7,
            &mut cached_query,
            &mut cached_items,
            &mut cached_error,
            super::PluginQueryResponse {
                query: "stale".into(),
                items: Vec::new(),
                error: Some("stale".into()),
            },
        ));
        assert_eq!(cached_items.len(), 1);
    }

    fn dynamic_item(id: &str, title: &str) -> pipit_protocol::rpc::DynamicPluginItem {
        pipit_protocol::rpc::DynamicPluginItem {
            id: id.into(),
            title: title.into(),
            subtitle: String::new(),
            icon_kind: "text".into(),
            action_kind: "copy_text".into(),
            action_value: title.into(),
            action_argument: String::new(),
            secondary_actions: Vec::new(),
            detail: None,
        }
    }

    fn v5_detail_package() -> crate::plugin_packages::PluginPackage {
        crate::plugin_packages::parse_package(
            "\
PIPIT-PLUGIN-V5
[plugin]
id = com.pipit.translate
name = 翻译
version = 0.1.0
runtime = native
host_api = ^3
query_timeout_ms = 3000
[permissions]
network = openapi.youdao.com
secrets = true
[setting.appkey]
label = AppKey
type = string
required = true
[setting.appsecret]
label = AppSecret
type = secret
required = true
[scope.translate]
label = 翻译
keywords = fy
surfaces = suggest
[scope.to-zh]
label = 译为中文
[command.ping]
title = Ping
action = copy_text
value = pong
",
        )
        .expect("valid v5 dynamic detail package")
    }

    fn v5_detail_plugin(enabled: bool) -> crate::plugin_packages::InstalledPlugin {
        crate::plugin_packages::InstalledPlugin {
            package: v5_detail_package(),
            enabled,
            bundled: false,
            bundled_policy: None,
        }
    }

    fn detail_spec(label: &str, kind: &str, value: &str, argument: &str) -> DynamicActionSpec {
        DynamicActionSpec {
            label: label.into(),
            action_kind: kind.into(),
            action_value: value.into(),
            action_argument: argument.into(),
        }
    }

    fn sample_dynamic_detail() -> DynamicDetail {
        DynamicDetail {
            title: "你好 → Hello".into(),
            subtitle: "有道翻译".into(),
            blocks: vec![
                DetailBlock::Heading {
                    text: "译文".into(),
                },
                DetailBlock::Paragraph {
                    text: "Hello\nworld".into(),
                },
                DetailBlock::KeyValue {
                    key: "源语言".into(),
                    value: "中文".into(),
                    copyable: false,
                },
                DetailBlock::List {
                    title: Some("语种".into()),
                    items: vec!["英语".into(), "日语".into()],
                },
                DetailBlock::Copyable {
                    label: "译文".into(),
                    text: "Hello".into(),
                },
                DetailBlock::Notice {
                    tone: NoticeTone::Warning,
                    text: "提示".into(),
                },
            ],
            actions: vec![
                DynamicDetailAction {
                    spec: detail_spec("复制译文", "copy_text", "Hello", ""),
                    primary: true,
                },
                DynamicDetailAction {
                    spec: detail_spec("译为中文", "enter_scope", "to-zh", ""),
                    primary: false,
                },
                DynamicDetailAction {
                    spec: detail_spec("重试", "retry_query", "", ""),
                    primary: false,
                },
            ],
        }
    }

    #[test]
    fn row_clicked_routes_hints_scopes_plain_and_detail_results() {
        let mut hints = HashMap::new();
        hints.insert(900, "com.pipit.translate:translate".to_owned());
        let mut more_scopes = HashMap::new();
        more_scopes.insert(901, "files".to_owned());

        let mut detail_result = result(Action::CopyText("Hello".into()), "你好");
        detail_result.item.id = dynamic_result_id(0);
        detail_result.plugin_id = Some("com.pipit.translate".into());
        let mut plain_result = result(Action::CopyText("plain".into()), "plain");
        plain_result.item.id = dynamic_result_id(1);
        plain_result.plugin_id = Some("com.pipit.translate".into());
        let host_result = result(Action::CopyText("host".into()), "host");

        let mut detail_item = dynamic_item("r1", "你好");
        detail_item.detail = Some(sample_dynamic_detail());
        let items = vec![detail_item, dynamic_item("r2", "plain")];
        let current_results = vec![
            detail_result.clone(),
            plain_result.clone(),
            host_result.clone(),
        ];

        assert_eq!(
            row_clicked_target(
                900,
                &hints,
                &more_scopes,
                &current_results,
                Some("com.pipit.translate"),
                &items,
            ),
            RowClickedTarget::SourceHint("com.pipit.translate:translate".into())
        );
        let mut colliding_hints = hints.clone();
        colliding_hints.insert(
            detail_result.item.id,
            "com.pipit.translate:translate".into(),
        );
        assert_eq!(
            row_clicked_target(
                detail_result.item.id,
                &colliding_hints,
                &more_scopes,
                &current_results,
                Some("com.pipit.translate"),
                &items,
            ),
            RowClickedTarget::SourceHint("com.pipit.translate:translate".into())
        );
        assert_eq!(
            row_clicked_target(
                901,
                &hints,
                &more_scopes,
                &current_results,
                Some("com.pipit.translate"),
                &items,
            ),
            RowClickedTarget::BrowseScope("files".into())
        );
        assert_eq!(
            row_clicked_target(
                detail_result.item.id,
                &HashMap::new(),
                &HashMap::new(),
                &current_results,
                Some("com.pipit.translate"),
                &items,
            ),
            RowClickedTarget::DynamicDetail
        );
        // RowActivated stays on the plain activation path for the same key.
        assert_eq!(
            row_activation_target(detail_result.item.id, &HashMap::new(), &HashMap::new()),
            RowActivationTarget::Result
        );
        // Results without detail (including host results) activate normally.
        for key in [
            plain_result.item.id,
            host_result.item.id,
            detail_result.item.id,
        ] {
            let owner = (key != host_result.item.id).then_some("com.pipit.translate");
            if key == detail_result.item.id {
                // wrong owner must not open the detail
                assert_eq!(
                    row_clicked_target(
                        key,
                        &HashMap::new(),
                        &HashMap::new(),
                        &current_results,
                        Some("com.other.plugin"),
                        &items,
                    ),
                    RowClickedTarget::ActivateResult
                );
            } else {
                assert_eq!(
                    row_clicked_target(
                        key,
                        &HashMap::new(),
                        &HashMap::new(),
                        &current_results,
                        owner,
                        &items,
                    ),
                    RowClickedTarget::ActivateResult
                );
            }
        }
        assert_eq!(dynamic_result_index(dynamic_result_id(4)), Some(4));
        assert_eq!(dynamic_result_index(42), None);
    }

    #[test]
    fn dynamic_action_specs_map_whitelist_and_reject_invalid_payloads() {
        let package = v5_detail_package();
        let map = |kind: &str, value: &str, argument: &str| {
            map_dynamic_action_spec(&package, &detail_spec("label", kind, value, argument))
        };
        assert_eq!(
            map("copy_text", "Hello", ""),
            Ok(Action::CopyText("Hello".into()))
        );
        assert_eq!(
            map("open_url", "https://example.com/a", ""),
            Ok(Action::OpenUri("https://example.com/a".into()))
        );
        assert!(map("open_url", "file:///C:/secret.txt", "").is_err());
        assert!(map("open_url", "javascript:alert(1)", "").is_err());
        assert_eq!(
            map("notify", "hello", ""),
            Ok(Action::Notify {
                title: "翻译".into(),
                body: "hello".into(),
            })
        );
        assert_eq!(
            map("enter_scope", "to-zh", ""),
            Ok(Action::DynamicEnterScope {
                plugin_id: "com.pipit.translate".into(),
                scope_id: "to-zh".into(),
            })
        );
        assert!(map("enter_scope", "missing", "").is_err());
        assert!(map("enter_scope", "com.other:to-zh", "").is_err());
        assert!(map("enter_scope", "to-zh\nother", "").is_err());
        assert_eq!(
            map("retry_query", "", ""),
            Ok(Action::DynamicRetryQuery {
                plugin_id: "com.pipit.translate".into(),
            })
        );
        assert_eq!(
            map("open_plugin_settings", "", ""),
            Ok(Action::OpenPluginSettings {
                plugin_id: "com.pipit.translate".into(),
            })
        );
        assert_eq!(
            map("plugin_command", "ping", "arg"),
            Ok(Action::PluginCommand {
                plugin_id: "com.pipit.translate".into(),
                command_id: "ping".into(),
                argument: "arg".into(),
            })
        );
        assert!(map("plugin_command", "missing", "").is_err());
        assert!(map("unknown_kind", "x", "").is_err());
        assert!(map("fill_query", "x", "").is_err());

        let mut declarative = package.clone();
        declarative.runtime = crate::plugin_packages::PluginRuntime::Declarative;
        assert!(
            map_dynamic_action_spec(
                &declarative,
                &detail_spec("ping", "plugin_command", "ping", "")
            )
            .is_err()
        );
    }

    #[test]
    fn dynamic_secondary_actions_keep_order_skip_invalid_and_cap_at_six() {
        let package = v5_detail_package();
        let mut item = dynamic_item("r", "title");
        item.secondary_actions = vec![
            detail_spec("Copy", "copy_text", "a", ""),
            detail_spec("Bad URL", "open_url", "javascript:1", ""),
            detail_spec("Scope", "enter_scope", "to-zh", ""),
            detail_spec("Retry", "retry_query", "", ""),
            detail_spec("Settings", "open_plugin_settings", "", ""),
            detail_spec("Ping", "plugin_command", "ping", "arg"),
            detail_spec("Notify", "notify", "hi", ""),
            detail_spec("Unknown", "bogus", "", ""),
        ];
        let mapped = map_dynamic_secondary_actions(&package, &item);
        let labels: Vec<&str> = mapped.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(
            labels,
            ["Copy", "Scope", "Retry", "Settings", "Ping", "Notify"]
        );
        assert!(matches!(mapped[0].1, Action::CopyText(_)));
        assert!(matches!(mapped[1].1, Action::DynamicEnterScope { .. }));
        assert!(matches!(mapped[2].1, Action::DynamicRetryQuery { .. }));
        assert!(matches!(mapped[3].1, Action::OpenPluginSettings { .. }));
        assert!(matches!(mapped[4].1, Action::PluginCommand { .. }));
        assert!(matches!(mapped[5].1, Action::Notify { .. }));

        let mut all_valid = dynamic_item("r", "title");
        all_valid.secondary_actions = (0..7)
            .map(|index| detail_spec(&format!("Action {index}"), "notify", "x", ""))
            .collect();
        let mapped = map_dynamic_secondary_actions(&package, &all_valid);
        assert_eq!(mapped.len(), 6);
        assert_eq!(mapped[5].0, "Action 5");
    }

    #[test]
    fn action_panel_places_view_detail_before_dynamic_secondary_actions() {
        let mut res = result(Action::CopyText("Hello".into()), "你好");
        res.item.id = dynamic_result_id(0);
        res.plugin_id = Some("com.pipit.translate".into());
        res.secondary_actions = vec![
            (
                "译为中文".into(),
                Action::DynamicEnterScope {
                    plugin_id: "com.pipit.translate".into(),
                    scope_id: "to-zh".into(),
                },
            ),
            (
                "重试".into(),
                Action::DynamicRetryQuery {
                    plugin_id: "com.pipit.translate".into(),
                },
            ),
        ];
        let host = host_action_options_for(&res);
        let panel = action_options_for_panel(&res, &[], true);
        assert_eq!(panel.len(), host.len() + 1 + 2);
        assert_eq!(panel[host.len()].ui.title, "查看详情");
        assert!(matches!(
            &panel[host.len()].kind,
            ActionKind::Primary(Action::OpenDynamicDetail { plugin_id, result_key })
                if plugin_id == "com.pipit.translate" && *result_key == res.item.id
        ));
        assert_eq!(panel[host.len() + 1].ui.title, "译为中文");
        assert_eq!(panel[host.len() + 2].ui.title, "重试");

        let without_detail = action_options_for_panel(&res, &[], false);
        assert_eq!(without_detail.len(), host.len() + 2);
        assert!(
            without_detail
                .iter()
                .all(|option| option.ui.title != "查看详情")
        );
    }

    #[test]
    fn dynamic_detail_page_maps_blocks_actions_and_title_fallbacks() {
        let detail = sample_dynamic_detail();
        let actions = detail.actions.clone();
        let page = dynamic_detail_page("翻译", "翻译", &detail, &actions, "翻译 · Esc 返回");
        assert_eq!(page.kind, "plugin_dynamic_detail");
        assert_eq!(page.title, "你好 → Hello");
        assert_eq!(page.subtitle, "有道翻译");
        assert_eq!(page.status, "翻译 · Esc 返回");
        assert_eq!(page.blocks.len(), 6);
        assert_eq!(
            (page.blocks[0].kind.as_str(), page.blocks[0].text.as_str()),
            ("heading", "译文")
        );
        assert_eq!(
            (page.blocks[1].kind.as_str(), page.blocks[1].text.as_str()),
            ("paragraph", "Hello\nworld")
        );
        assert_eq!(
            (
                page.blocks[2].kind.as_str(),
                page.blocks[2].label.as_str(),
                page.blocks[2].text.as_str(),
                page.blocks[2].copyable
            ),
            ("key_value", "源语言", "中文", false)
        );
        assert_eq!(
            (
                page.blocks[3].kind.as_str(),
                page.blocks[3].title.as_str(),
                page.blocks[3].items.as_slice()
            ),
            ("list", "语种", &["英语".to_owned(), "日语".to_owned()][..])
        );
        assert_eq!(
            (
                page.blocks[4].kind.as_str(),
                page.blocks[4].label.as_str(),
                page.blocks[4].text.as_str(),
                page.blocks[4].copyable
            ),
            ("copyable", "译文", "Hello", true)
        );
        assert_eq!(
            (
                page.blocks[5].kind.as_str(),
                page.blocks[5].tone.as_str(),
                page.blocks[5].text.as_str()
            ),
            ("notice", "warning", "提示")
        );
        assert_eq!(page.actions.len(), 3);
        assert_eq!(page.actions[0].key, "detail-action-0");
        assert_eq!(page.actions[0].label, "复制译文");
        assert!(page.actions[0].primary);
        assert_eq!(page.actions[1].key, "detail-action-1");
        assert_eq!(page.actions[1].label, "译为中文");
        assert!(!page.actions[1].primary);
        assert_eq!(page.primary_key, "detail-action-0");

        let mut empty = detail.clone();
        empty.title = "   ".into();
        empty.subtitle = String::new();
        let page = dynamic_detail_page("翻译", "翻译", &empty, &[], "");
        assert_eq!(page.title, "翻译");
        assert_eq!(page.subtitle, "翻译");
        assert!(page.primary_key.is_empty());
        let page = dynamic_detail_page("翻译", "", &empty, &[], "");
        assert_eq!(page.title, "翻译");
        let mut subtitle_only = detail.clone();
        subtitle_only.title = String::new();
        subtitle_only.subtitle = "自定副标题".into();
        let page = dynamic_detail_page("翻译", "译为中文", &subtitle_only, &[], "");
        assert_eq!(page.title, "译为中文");
        assert_eq!(page.subtitle, "自定副标题");
    }

    #[test]
    fn copyable_block_lookup_and_detail_action_keys_are_bounded() {
        let detail = sample_dynamic_detail();
        assert_eq!(detail_copyable_block(&detail, 4), Some(("译文", "Hello")));
        assert_eq!(detail_copyable_block(&detail, 0), None);
        assert_eq!(detail_copyable_block(&detail, 99), None);
        assert_eq!(
            format!("已复制{}", detail_copyable_block(&detail, 4).unwrap().0),
            "已复制译文"
        );
        assert_eq!(detail_action_index(&detail_action_key(2)), Some(2));
        assert_eq!(detail_action_index("detail-action-x"), None);
        assert_eq!(detail_action_index("0"), None);
    }

    #[test]
    fn dynamic_enter_scope_and_settings_routes_reject_cross_or_missing_plugin() {
        let plugin = v5_detail_plugin(true);
        let installed = vec![plugin];
        let registry = crate::scopes::ScopeRegistry::build(&installed, &AppSettings::default());
        let current = Some("com.pipit.translate");
        assert_eq!(
            dynamic_enter_scope_target(
                current,
                &installed,
                &registry,
                "com.pipit.translate",
                "to-zh"
            ),
            Ok("com.pipit.translate:to-zh".to_owned())
        );
        assert!(
            dynamic_enter_scope_target(
                current,
                &installed,
                &registry,
                "com.pipit.translate",
                "missing"
            )
            .is_err()
        );
        assert!(
            dynamic_enter_scope_target(
                Some("com.other.plugin"),
                &installed,
                &registry,
                "com.pipit.translate",
                "to-zh"
            )
            .is_err()
        );
        let plan = plan_scope_selection(
            &registry,
            "com.pipit.translate:translate",
            "你好",
            "com.pipit.translate:to-zh",
        );
        assert_eq!(plan.target_scope_id, "com.pipit.translate:to-zh");
        assert!(!plan.replaced_query);
        assert_eq!(plan.updated_query, "你好");
        assert_eq!(plan.needle, "你好");

        assert!(plugin_settings_route_allowed(
            current,
            &installed,
            "com.pipit.translate"
        ));
        assert!(!plugin_settings_route_allowed(
            current,
            &installed,
            "com.other.plugin"
        ));
        assert!(!plugin_settings_route_allowed(
            Some("com.other.plugin"),
            &installed,
            "com.pipit.translate"
        ));
        let disabled = vec![v5_detail_plugin(false)];
        assert!(!plugin_settings_route_allowed(
            current,
            &disabled,
            "com.pipit.translate"
        ));
    }

    #[test]
    fn required_settings_guidance_lists_missing_labels_and_opens_plugin_settings() {
        let package = v5_detail_package();
        let none = missing_required_settings(&package, None);
        assert_eq!(none, ["AppKey".to_owned(), "AppSecret".to_owned()]);
        let empty = HashMap::new();
        assert_eq!(
            missing_required_settings(&package, Some(&empty)),
            ["AppKey".to_owned(), "AppSecret".to_owned()]
        );
        let mut only_key = HashMap::new();
        only_key.insert("appkey".to_owned(), " key-value ".to_owned());
        assert_eq!(
            missing_required_settings(&package, Some(&only_key)),
            ["AppSecret".to_owned()]
        );
        let mut blank_key = HashMap::new();
        blank_key.insert("appkey".to_owned(), "   ".to_owned());
        blank_key.insert("appsecret".to_owned(), "s3cr3t-value".to_owned());
        assert_eq!(
            missing_required_settings(&package, Some(&blank_key)),
            ["AppKey".to_owned()]
        );
        let mut all = HashMap::new();
        all.insert("appkey".to_owned(), "key-value".to_owned());
        all.insert("appsecret".to_owned(), "s3cr3t-value".to_owned());
        assert!(missing_required_settings(&package, Some(&all)).is_empty());

        let plugin = v5_detail_plugin(true);
        let guidance = guidance_result_for(&plugin, &none, None);
        assert_eq!(guidance.item.title, "「翻译」需要配置：AppKey / AppSecret");
        assert_eq!(guidance.item.subtitle, "前往 设置 → 插件 → 翻译 填写");
        assert_eq!(guidance.item.group, "插件");
        assert_eq!(guidance.item.id, super::GUIDANCE_RESULT_ID);
        assert_eq!(
            guidance.action,
            Action::OpenPluginSettings {
                plugin_id: "com.pipit.translate".into(),
            }
        );
        assert_eq!(guidance.plugin_id.as_deref(), Some("com.pipit.translate"));
        assert!(!guidance.item.title.contains("s3cr3t-value"));
        assert!(!guidance.item.subtitle.contains("s3cr3t-value"));
        assert!(!guidance.item.description.contains("s3cr3t-value"));

        // Preflight short-circuits to the guidance outcome when required
        // values are missing, and allows normal queries only when all exist.
        assert_eq!(
            dynamic_scope_preflight(&package, Some(&empty)),
            DynamicScopePreflight::Guidance(vec!["AppKey".to_owned(), "AppSecret".to_owned()])
        );
        assert_eq!(
            dynamic_scope_preflight(&package, Some(&all)),
            DynamicScopePreflight::Query
        );
    }

    #[test]
    fn prepare_retry_removes_cache_bypasses_hits_and_recaches_the_new_result() {
        let now = std::time::Instant::now();
        let mut fixture = DynamicQueryFixture::new();
        fixture.error = Some("old error".into());
        let request = DynamicQueryRequest::new(
            "com.pipit.translate",
            "com.pipit.translate:translate",
            "translate",
            "你好",
        );
        let entry_key = DynamicQueryCacheKey::new("com.pipit.translate", "translate", "你好");
        assert!(
            fixture
                .cache
                .insert(entry_key.clone(), vec![dynamic_item("r1", "旧译文")], now)
        );
        let token = fixture.debounce.schedule(request.clone());
        {
            let mut fields = fixture.fields();
            fields.prepare_retry(&request);
        }
        assert!(fixture.cache.get(&entry_key, now).is_none());
        assert_eq!(fixture.cache.len(), 0);
        assert_eq!(fixture.debounce.pending_token(), None);
        assert_eq!(fixture.debounce.take_if_current(token, &request), None);
        assert!(fixture.items.is_empty());
        assert!(fixture.error.is_none());
        assert_eq!(fixture.generation, 8);
        assert_eq!(fixture.resolved_scope_id, request.resolved_scope_id);
        assert_eq!(fixture.query, request.query);

        // Retry mode ignores matching snapshots and cached results.
        assert_eq!(
            decide_dynamic_query(true, DynamicQueryMode::Retry, true, false),
            DynamicQueryDecision::SubmitNow
        );
        assert_eq!(
            decide_dynamic_query(false, DynamicQueryMode::Retry, false, false),
            DynamicQueryDecision::SubmitNow
        );

        let accepted = accept_and_cache_plugin_query(
            &mut fixture.cache,
            &mut fixture.query,
            &mut fixture.items,
            &mut fixture.error,
            PluginQueryAcceptContext {
                current_generation: fixture.generation,
                request_id: fixture.generation,
                owner_matches: true,
                current_resolved_scope_id: "com.pipit.translate:translate",
                event_plugin_id: "com.pipit.translate",
                event_raw_scope_id: "translate",
                event_query: "你好",
                event_items: vec![dynamic_item("r2", "新译文")],
                event_error: None,
            },
            now,
        );
        assert!(accepted);
        assert_eq!(fixture.cache.len(), 1);
        assert_eq!(
            fixture.cache.get(&entry_key, now).expect("re-cached")[0].title,
            "新译文"
        );
    }

    #[test]
    fn reload_closes_dynamic_detail_and_closing_restores_selected_result() {
        let detail = sample_dynamic_detail();
        let active = Some(ActivePage::DynamicDetail {
            plugin_id: "com.pipit.translate".into(),
            plugin_name: "翻译".into(),
            result_key: dynamic_result_id(0),
            resolved_scope_id: "com.pipit.translate:translate".into(),
            raw_scope_id: "translate".into(),
            query: "你好".into(),
            detail,
            actions: Vec::new(),
            status: "翻译 · Esc 返回".into(),
        });
        assert!(page_closes_on_plugin_reload(&active));
        assert!(!page_closes_on_plugin_reload(&Some(ActivePage::Json {
            status: String::new(),
            output_is_error: false,
        })));
        assert!(!page_closes_on_plugin_reload(&None));

        let mut selected = Some(123);
        restore_selection_after_page_close(&active, &mut selected);
        assert_eq!(selected, Some(dynamic_result_id(0)));
        let mut other_selected = Some(99);
        restore_selection_after_page_close(
            &Some(ActivePage::Json {
                status: String::new(),
                output_is_error: false,
            }),
            &mut other_selected,
        );
        assert_eq!(other_selected, Some(99));
    }

    #[test]
    fn plugin_query_finished_caches_success_and_rejects_stale_or_error_results() {
        let now = std::time::Instant::now();
        let mut cache = DynamicQueryCache::new();
        let mut cached_query = "hello".to_owned();
        let mut cached_items = Vec::new();
        let mut cached_error = None;
        let success_items = vec![dynamic_item("r1", "你好")];

        let accepted = accept_and_cache_plugin_query(
            &mut cache,
            &mut cached_query,
            &mut cached_items,
            &mut cached_error,
            PluginQueryAcceptContext {
                current_generation: 5,
                request_id: 5,
                owner_matches: true,
                current_resolved_scope_id: "com.pipit.translate:translate",
                event_plugin_id: "com.pipit.translate",
                event_raw_scope_id: "translate",
                event_query: "hello",
                event_items: success_items.clone(),
                event_error: None,
            },
            now,
        );
        assert!(accepted);
        assert_eq!(cached_items, success_items);
        assert_eq!(cache.len(), 1);
        let request = DynamicQueryRequest::new(
            "com.pipit.translate",
            "com.pipit.translate:translate",
            "translate",
            "hello",
        );
        assert_eq!(
            cache.get(&request.cache_key(), now),
            Some(success_items.clone())
        );

        // Error results are accepted into the UI state but never cached.
        cached_query = "bad".to_owned();
        let accepted = accept_and_cache_plugin_query(
            &mut cache,
            &mut cached_query,
            &mut cached_items,
            &mut cached_error,
            PluginQueryAcceptContext {
                current_generation: 5,
                request_id: 5,
                owner_matches: true,
                current_resolved_scope_id: "com.pipit.translate:translate",
                event_plugin_id: "com.pipit.translate",
                event_raw_scope_id: "translate",
                event_query: "bad",
                event_items: Vec::new(),
                event_error: Some("network failed".to_owned()),
            },
            now,
        );
        assert!(accepted);
        assert_eq!(cached_error.as_deref(), Some("network failed"));
        assert_eq!(cache.len(), 1);

        // A generation bump on keyboard edit rejects the in-flight response.
        cached_query = "stale".to_owned();
        let accepted = accept_and_cache_plugin_query(
            &mut cache,
            &mut cached_query,
            &mut cached_items,
            &mut cached_error,
            PluginQueryAcceptContext {
                current_generation: 4_u64.wrapping_add(1),
                request_id: 4,
                owner_matches: true,
                current_resolved_scope_id: "com.pipit.translate:translate",
                event_plugin_id: "com.pipit.translate",
                event_raw_scope_id: "translate",
                event_query: "stale",
                event_items: vec![dynamic_item("r2", "stale")],
                event_error: None,
            },
            now,
        );
        assert!(!accepted);
        assert_eq!(cache.len(), 1);
        assert_eq!(cached_query, "stale");

        // Accepted results for a snapshot that already moved on (scope/query or
        // owner mismatch) are not cached either.
        let mismatched: [(&str, bool, &str, &str); 3] = [
            ("com.pipit.translate", true, "other:translate", "hello"),
            (
                "com.pipit.translate",
                false,
                "com.pipit.translate:translate",
                "hello",
            ),
            (
                "com.pipit.translate",
                true,
                "com.pipit.translate:translate",
                "other",
            ),
        ];
        for (index, (owner, owner_matches, resolved, current_query)) in
            mismatched.into_iter().enumerate()
        {
            let generation = 10 + index as u64;
            let mut query = current_query.to_owned();
            let mut items = Vec::new();
            let mut error = None;
            let accepted = accept_and_cache_plugin_query(
                &mut cache,
                &mut query,
                &mut items,
                &mut error,
                PluginQueryAcceptContext {
                    current_generation: generation,
                    request_id: generation,
                    owner_matches,
                    current_resolved_scope_id: resolved,
                    event_plugin_id: owner,
                    event_raw_scope_id: "translate",
                    event_query: "hello",
                    event_items: vec![dynamic_item("r3", "mismatch")],
                    event_error: None,
                },
                now,
            );
            assert!(accepted);
            assert_eq!(cache.len(), 1, "case {index} must not write the cache");
        }
    }

    struct DynamicQueryFixture {
        owner: Option<std::sync::Arc<crate::plugin_packages::InstalledPlugin>>,
        resolved_scope_id: String,
        query: String,
        items: Vec<pipit_protocol::rpc::DynamicPluginItem>,
        error: Option<String>,
        generation: u64,
        debounce: DynamicQueryDebounce,
        cache: DynamicQueryCache,
        timer: Option<super::Timer>,
    }

    impl DynamicQueryFixture {
        fn new() -> Self {
            Self {
                owner: None,
                resolved_scope_id: "com.pipit.translate:translate".into(),
                query: "你好".into(),
                items: vec![dynamic_item("r1", "你好")],
                error: None,
                generation: 7,
                debounce: DynamicQueryDebounce::default(),
                cache: DynamicQueryCache::new(),
                timer: None,
            }
        }

        fn fields(&mut self) -> DynamicQueryFieldsMut<'_> {
            DynamicQueryFieldsMut {
                owner: &mut self.owner,
                resolved_scope_id: &mut self.resolved_scope_id,
                query: &mut self.query,
                items: &mut self.items,
                error: &mut self.error,
                generation: &mut self.generation,
                debounce: &mut self.debounce,
                cache: &mut self.cache,
                timer: &self.timer,
            }
        }
    }

    #[test]
    fn dynamic_query_cleanup_cancels_pending_and_clears_cache_only_for_session_clear() {
        let now = std::time::Instant::now();
        let mut fixture = DynamicQueryFixture::new();
        fixture.error = Some("old error".into());
        let request = DynamicQueryRequest::new(
            "com.pipit.translate",
            "com.pipit.translate:translate",
            "translate",
            "你好",
        );
        let entry_key = DynamicQueryCacheKey::new("com.pipit.translate", "translate", "你好");
        assert!(
            fixture
                .cache
                .insert(entry_key.clone(), vec![dynamic_item("r1", "你好")], now,)
        );
        let token = fixture.debounce.schedule(request.clone());

        // Hiding with preserve_session cancels pending and resets the snapshot
        // but keeps the session cache for the next show.
        {
            let mut fields = fixture.fields();
            assert!(fields.cancel_pending().is_some());
            fields.reset_snapshot();
        }
        assert_eq!(fixture.debounce.pending_token(), None);
        assert_eq!(fixture.debounce.take_if_current(token, &request), None);
        assert!(fixture.owner.is_none());
        assert!(fixture.resolved_scope_id.is_empty());
        assert!(fixture.query.is_empty());
        assert!(fixture.items.is_empty());
        assert!(fixture.error.is_none());
        assert_eq!(fixture.generation, 8);
        assert_eq!(fixture.cache.len(), 1);
        assert!(fixture.cache.get(&entry_key, now).is_some());

        // Reload / hide without preserve_session / settings save clear the
        // session cache as well as the snapshot and pending debounce.
        fixture.query = "你好".into();
        fixture.items = vec![dynamic_item("r1", "你好")];
        fixture.debounce.schedule(request);
        fixture.fields().clear_session();
        assert!(fixture.debounce.pending().is_none());
        assert!(fixture.cache.is_empty());
        assert_eq!(fixture.generation, 9);
        assert!(fixture.items.is_empty());
        assert!(fixture.resolved_scope_id.is_empty());

        // Sanity-check the cache constants remain within ADR-0049 bounds.
        assert!((250..=300).contains(&super::DYNAMIC_QUERY_DEBOUNCE.as_millis()));
        assert_eq!(
            super::DYNAMIC_QUERY_DEBOUNCE,
            std::time::Duration::from_millis(300)
        );
        assert_eq!(super::dynamic_query::DYNAMIC_QUERY_CACHE_MAX_ENTRIES, 8);
        assert_eq!(DYNAMIC_QUERY_CACHE_MAX_BYTES, 256 * 1024);
        assert_eq!(DYNAMIC_QUERY_CACHE_TTL, std::time::Duration::from_secs(60));
    }

    #[test]
    fn file_actions_offer_open_reveal_and_copy_path() {
        let options = action_options_for(&result(
            Action::OpenPath("C:\\docs\\report.pdf".into()),
            "report",
        ));
        let titles = options
            .iter()
            .map(|option| option.ui.title.as_str())
            .collect::<Vec<_>>();

        assert!(titles.contains(&"打开"));
        assert!(titles.contains(&if cfg!(target_os = "macos") {
            "在访达中显示"
        } else {
            "在资源管理器中显示"
        }));
        assert!(titles.contains(&"复制路径"));
        assert!(matches!(options[0].kind, ActionKind::Primary(_)));
    }

    #[test]
    fn clipboard_entries_deduplicate_and_move_the_latest_text_to_front() {
        let mut entries = Vec::new();
        push_clipboard_entry(
            &mut entries,
            ClipboardEntry {
                sequence: 1,
                text: "first".into(),
            },
        );
        push_clipboard_entry(
            &mut entries,
            ClipboardEntry {
                sequence: 2,
                text: "second".into(),
            },
        );
        push_clipboard_entry(
            &mut entries,
            ClipboardEntry {
                sequence: 3,
                text: "first".into(),
            },
        );

        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].text, "first");
        assert_eq!(entries[0].sequence, 3);
        assert_eq!(entries[1].text, "second");
    }

    #[test]
    fn clipboard_entries_stay_bounded_by_count_and_bytes() {
        let mut entries = Vec::new();
        for index in 0..150 {
            push_clipboard_entry(
                &mut entries,
                ClipboardEntry {
                    sequence: index,
                    text: format!("value-{index:04}"),
                },
            );
        }
        assert_eq!(entries.len(), 100);
        assert_eq!(entries[0].sequence, 149);

        let mut entries = Vec::new();
        for index in 0..20 {
            push_clipboard_entry(
                &mut entries,
                ClipboardEntry {
                    sequence: index,
                    text: format!("{index:02}{}", "x".repeat(64 * 1024 - 2)),
                },
            );
        }
        assert_eq!(entries.len(), 8);
        assert!(entries.iter().map(|entry| entry.text.len()).sum::<usize>() <= 512 * 1024);
    }

    #[test]
    fn fill_query_prefixes_with_trailing_whitespace_become_tool_tokens() {
        assert_eq!(tool_prefix_label("base64 "), Some("base64"));
        assert_eq!(tool_prefix_label("b64d "), Some("b64d"));
        assert_eq!(
            tool_prefix_label("opencode search "),
            Some("opencode search")
        );
        assert_eq!(tool_prefix_label("uuid"), None);
        assert_eq!(tool_prefix_label("   "), None);
    }

    #[test]
    fn history_rows_have_unique_ids_and_fill_without_trailing_space() {
        let mut history = SearchHistory::default();
        for index in 0..5 {
            let query = format!("z{index}");
            history.record(&query);
            history.record(&query);
        }
        for index in 0..5 {
            history.record(&format!("a{index}"));
        }

        let rows = search_history_rows(&history);
        assert_eq!(rows.len(), 10);
        let mut ids = std::collections::HashSet::new();
        for row in &rows {
            assert!(
                ids.insert(row.item.id),
                "duplicate history id: {}",
                row.item.id
            );
            match &row.action {
                Action::FillSearchQuery(query) => assert_eq!(query, &row.item.title),
                other => panic!("unexpected history action: {other:?}"),
            }
        }
        assert!(rows.iter().any(|row| row.item.group == "建议"));
        assert!(rows.iter().any(|row| row.item.group == "最近"));
    }

    #[test]
    fn history_actions_offer_delete_for_the_selected_record() {
        let history = SearchHistory::default();
        let record = crate::search_history::HistoryRecord {
            query: "pi".into(),
            count: 1,
            last_used: 1,
            meta: None,
        };
        let selected = super::search_history_result(&record, "最近", 42, &history);
        let options = action_options_for(&selected);
        assert!(options.iter().any(|option| matches!(
            &option.kind,
            ActionKind::Primary(Action::DeleteSearchHistory(query)) if query == "pi"
        )));
    }

    #[test]
    fn home_rows_are_compact_and_label_primary_actions() {
        let catalog = crate::commands::Catalog::new();
        let results = catalog.search("");

        let home = super::rows_for_results(&results, "", 10);
        assert_eq!(home.len(), 10);

        let searched = super::rows_for_results(&results, "calc", 10);
        assert!(searched.iter().any(|row| row.is_header));
        assert_eq!(
            searched.iter().filter(|row| !row.is_header).count(),
            results.len()
        );
    }

    #[test]
    fn history_rows_show_kind_label_and_keep_file_icon_metadata() {
        let history = SearchHistory::default();
        let record = crate::search_history::HistoryRecord {
            query: "report".into(),
            count: 3,
            last_used: 10,
            meta: Some(crate::search_history::HistoryMeta {
                kind_label: "文件".into(),
                icon_kind: "file".into(),
                icon_text: "报".into(),
                accent: 3,
                group_label: "文件".into(),
                target_path: Some(r"C:\docs\report.pdf".into()),
            }),
        };
        let row = super::search_history_result(&record, "最近", 42, &history);
        assert_eq!(row.item.title, "report");
        assert_eq!(row.item.subtitle, "最近 · 文件");
        assert_eq!(row.item.icon_kind, "file");
        assert_eq!(row.item.icon_text, "报");
        assert_eq!(row.item.accent, 3);

        let legacy = crate::search_history::HistoryRecord {
            query: "base64".into(),
            count: 1,
            last_used: 10,
            meta: None,
        };
        let legacy_row = super::search_history_result(&legacy, "建议", 43, &history);
        assert_eq!(legacy_row.item.subtitle, "建议 · 搜索记录");
        assert_eq!(legacy_row.item.icon_kind, "history");
    }

    #[test]
    fn history_meta_maps_groups_and_records_local_target_paths() {
        let local_path = if cfg!(windows) {
            r"C:\docs\report.pdf"
        } else {
            "/docs/report.pdf"
        };
        let mut file = result(
            Action::OpenPath(std::path::PathBuf::from(local_path)),
            "report.pdf",
        );
        file.item.group = "文件".into();
        file.item.icon_kind = "file".into();
        file.item.icon_text = "R".into();
        file.item.accent = 3;
        let meta = super::history_meta_for_result(&file).unwrap();
        assert_eq!(meta.kind_label, "文件");
        assert_eq!(meta.icon_kind, "file");
        assert_eq!(meta.icon_text, "R");
        assert_eq!(meta.accent, 3);
        assert_eq!(meta.group_label, "文件");
        assert_eq!(meta.target_path.as_deref(), Some(local_path));

        let mut settings = result(Action::OpenSettings, "Pipit 设置");
        settings.item.group = "Pipit".into();
        let settings_meta = super::history_meta_for_result(&settings).unwrap();
        assert_eq!(settings_meta.kind_label, "软件设置");
        assert_eq!(settings_meta.target_path, None);

        let mut converted = result(Action::CopyText("1".into()), "转换结果");
        converted.item.group = "转换".into();
        assert_eq!(
            super::history_meta_for_result(&converted)
                .unwrap()
                .kind_label,
            "工具"
        );
    }

    #[test]
    fn missing_shortcut_target_requires_shortcut_extension_and_missing_error() {
        let shortcut = std::path::Path::new(r"C:\Users\Yang\Desktop\Ghost.lnk");
        assert!(super::missing_shortcut_target(
            shortcut,
            true,
            "ShellExecuteW failed to run path (code 2)"
        ));
        assert!(super::missing_shortcut_target(
            shortcut,
            true,
            "shortcut target does not exist"
        ));
        assert!(!super::missing_shortcut_target(
            shortcut,
            false,
            "shortcut target does not exist"
        ));
        assert!(!super::missing_shortcut_target(
            std::path::Path::new(r"C:\docs\report.pdf"),
            true,
            "path does not exist"
        ));
        assert!(!super::missing_shortcut_target(
            shortcut,
            true,
            "access denied (code 5)"
        ));
    }

    #[test]
    fn rows_for_results_places_software_settings_last() {
        let mut app = result(Action::Launch("zed.exe"), "Zed");
        app.item.group = "应用".into();
        let mut command = result(Action::Launch("notepad.exe"), "打开记事本");
        command.item.group = "命令".into();
        let mut pipit = result(Action::OpenSettings, "Pipit 设置");
        pipit.item.group = "Pipit".into();

        let rows = super::rows_for_results(&[app, command, pipit], "设置", 10);
        let header_index = rows
            .iter()
            .rposition(|row| row.is_header)
            .expect("grouped rows include section headers");
        assert_eq!(rows[header_index].title, "软件设置");
        assert_eq!(rows.len() - header_index - 1, 1);
        assert_eq!(rows[header_index + 1].title, "Pipit 设置");
    }

    #[test]
    fn grouped_results_preview_each_file_section_and_add_navigation_rows() {
        let mut results = Vec::new();
        for (id, group, prefix) in [
            (100u64, "文件夹", "folder"),
            (200u64, "文件", "name"),
            (300u64, "应用", "app"),
        ] {
            let count = if group == "应用" { 4 } else { 7 };
            for index in 0..count {
                let mut result = result(Action::Launch("demo.exe"), &format!("{prefix}-{index}"));
                result.item.id = id + index as u64;
                result.item.group = group.to_owned();
                results.push(result);
            }
        }
        let mut settings = crate::settings::AppSettings::default();
        settings.results.section_limit = 3;
        let registry = crate::scopes::ScopeRegistry::default();
        let (rows, more) = super::rows_for_search_results(&results, &settings, &registry, "all");

        assert_eq!(more.len(), 3);
        assert!(more.values().any(|scope| scope == "files:folders"));
        assert!(more.values().any(|scope| scope == "files:names"));
        assert!(more.values().any(|scope| scope == "apps"));
        let more_rows: Vec<_> = rows
            .iter()
            .filter(|row| more.contains_key(&row.id))
            .collect();
        assert_eq!(more_rows.len(), 3);
        assert!(
            more_rows
                .iter()
                .all(|row| row.title.starts_with("查看全部"))
        );
        assert!(
            rows.iter()
                .any(|row| row.is_header && row.title == "文件名称")
        );

        let focused: Vec<_> = results
            .iter()
            .filter(|result| result.item.group == "文件")
            .cloned()
            .collect();
        let (rows, more) =
            super::rows_for_search_results(&focused, &settings, &registry, "files:names");
        assert!(more.is_empty());
        assert_eq!(rows.iter().filter(|row| !row.is_header).count(), 7);
        assert!(rows.iter().all(|row| !row.is_header));
    }

    fn v5_translate_registry(enabled: bool) -> crate::scopes::ScopeRegistry {
        let pkg = crate::plugin_packages::parse_package(
            "\
PIPIT-PLUGIN-V5
[plugin]
id = com.pipit.translate
name = 翻译
version = 0.1.0
runtime = native
[scope.translate]
label = 翻译
keywords = fy, translate
surfaces = suggest
suggest_label = 翻译 “{query}”
suggest_priority = 80
",
        )
        .expect("valid v5 translate package");
        crate::scopes::ScopeRegistry::build(
            &[crate::plugin_packages::InstalledPlugin {
                package: pkg,
                enabled,
                bundled: false,
                bundled_policy: None,
            }],
            &AppSettings::default(),
        )
    }

    fn local_results(count: u64) -> Vec<SearchResult> {
        (0..count)
            .map(|index| {
                let mut item = result(Action::CopyText("x".into()), &format!("本地结果 {index}"));
                item.item.id = 100 + index;
                item.item.group = "应用".into();
                item
            })
            .collect()
    }

    fn all_resolved(query: &str) -> crate::scopes::ResolvedQuery {
        crate::scopes::ResolvedQuery {
            scope_id: "all".into(),
            effective_query: query.trim().to_owned(),
            inline_triggered: false,
        }
    }

    #[test]
    fn source_hints_append_after_local_results_without_using_result_limit() {
        let registry = v5_translate_registry(true);
        let mut settings = AppSettings::default();
        settings.results.limit = 2;
        settings.hide_empty_tabs = false;
        let mut filtered = local_results(4);
        filtered.truncate(settings.results.limit);
        let resolved = all_resolved("你好");

        let (rows, more_scopes, hints) =
            super::assemble_scoped_rows(&filtered, &settings, &registry, &resolved, false, "你好");

        assert_eq!(filtered.len(), 2);
        assert_eq!(hints.len(), 1);
        assert!(more_scopes.is_empty());
        let header_index = rows
            .iter()
            .position(|row| row.is_header && row.title == "在其他来源")
            .expect("source hints header");
        let hint_index = rows
            .iter()
            .position(|row| hints.contains_key(&row.id))
            .expect("source hint row");
        assert!(hint_index > header_index);
        assert!(
            rows[..header_index]
                .iter()
                .any(|row| row.id == filtered[0].item.id)
        );
        assert!(
            rows[..header_index]
                .iter()
                .all(|row| !hints.contains_key(&row.id)),
            "hint rows must be appended after local results"
        );
        let hint_row = &rows[hint_index];
        assert_eq!(hint_row.title, "翻译 “你好”");
        assert_eq!(hint_row.subtitle, "Enter 进入「翻译」");
        assert_eq!(hint_row.group, "翻译");
        assert!(!hint_row.is_header);
        assert!(
            filtered
                .iter()
                .all(|result| !hints.contains_key(&result.item.id)),
            "hint rows must not be written into current_results"
        );
        assert_eq!(
            hints.values().next().map(String::as_str),
            Some("com.pipit.translate:translate")
        );
    }

    #[test]
    fn default_selection_prefers_local_results_then_hint_rows() {
        let registry = v5_translate_registry(true);
        let settings = AppSettings::default();
        let resolved = all_resolved("你好");

        let local = local_results(2);
        let (rows, _more, hints) =
            super::assemble_scoped_rows(&local, &settings, &registry, &resolved, false, "你好");
        assert_eq!(local.len(), 2);
        assert_eq!(
            super::default_selection_for_rows(&rows, &hints),
            Some(local[0].item.id)
        );

        let (rows, _more, hints) =
            super::assemble_scoped_rows(&[], &settings, &registry, &resolved, false, "你好");
        assert_eq!(hints.len(), 1);
        let hint_key = *hints.keys().next().unwrap();
        assert_eq!(
            rows.first().map(|row| (row.title.as_str(), row.is_header)),
            Some(("在其他来源", true))
        );
        assert_eq!(
            super::default_selection_for_rows(&rows, &hints),
            Some(hint_key)
        );

        let mut disabled = settings.clone();
        disabled.source_hints = false;
        let local = local_results(1);
        let (rows, _more, hints) =
            super::assemble_scoped_rows(&local, &disabled, &registry, &resolved, false, "你好");
        assert!(hints.is_empty());
        assert!(
            rows.iter()
                .all(|row| !(row.is_header && row.title == "在其他来源"))
        );
        assert_eq!(
            super::default_selection_for_rows(&rows, &hints),
            Some(local[0].item.id)
        );
    }

    #[test]
    fn source_hint_activation_targets_plugin_scope_and_preserves_query() {
        let registry = v5_translate_registry(true);
        let settings = AppSettings::default();
        let resolved = all_resolved("你好");
        let local = local_results(1);
        let (rows, more_scopes, hints) =
            super::assemble_scoped_rows(&local, &settings, &registry, &resolved, false, "你好");
        let hint_key = *hints.keys().next().expect("hint row key");
        let target_scope = hints.get(&hint_key).cloned().unwrap();
        assert!(
            !local.iter().any(|result| result.item.id == hint_key),
            "hint key is not a local result"
        );
        assert!(rows.iter().any(|row| row.id == hint_key));

        let activation = super::row_activation_target(hint_key, &hints, &more_scopes);
        assert_eq!(
            activation,
            super::RowActivationTarget::SourceHint(target_scope.clone())
        );
        let mut colliding_more = more_scopes.clone();
        colliding_more.insert(hint_key, "files".into());
        assert_eq!(
            super::row_activation_target(hint_key, &hints, &colliding_more),
            super::RowActivationTarget::SourceHint(target_scope.clone())
        );

        let plan = super::plan_scope_selection(&registry, "all", "你好", &target_scope);
        assert_eq!(plan.target_scope_id, "com.pipit.translate:translate");
        assert!(!plan.replaced_query);
        assert_eq!(plan.updated_query, "你好");
        assert_eq!(plan.needle, "你好");

        let long_query = format!("{} 完整的查询", "长".repeat(60));
        let plan = super::plan_scope_selection(&registry, "all", &long_query, &target_scope);
        assert_eq!(plan.updated_query, long_query);
        assert_eq!(plan.needle, long_query);

        let spaced = format!("  {}  ", "长".repeat(60));
        let plan = super::plan_scope_selection(&registry, "all", &spaced, &target_scope);
        assert_eq!(plan.updated_query, spaced);
        assert_eq!(plan.needle, "长".repeat(60));

        assert_eq!(
            super::row_activation_target(local[0].item.id, &hints, &more_scopes),
            super::RowActivationTarget::Result
        );
    }

    #[test]
    fn source_hint_rows_ignore_secondary_activation() {
        let registry = v5_translate_registry(true);
        let settings = AppSettings::default();
        let resolved = all_resolved("你好");
        let local = local_results(1);
        let (_rows, _more_scopes, hints) =
            super::assemble_scoped_rows(&local, &settings, &registry, &resolved, false, "你好");
        let hint_key = *hints.keys().next().unwrap();
        assert_eq!(
            super::secondary_activation_target(&local, &hints, hint_key),
            super::SecondaryActivationTarget::SourceHint
        );
        assert!(matches!(
            super::secondary_activation_target(&local, &hints, local[0].item.id),
            super::SecondaryActivationTarget::Result(Some(_))
        ));
    }

    #[test]
    fn source_hints_suppressed_by_disabled_setting_inline_scope_and_tool() {
        let registry = v5_translate_registry(true);
        let mut settings = AppSettings::default();
        settings.source_hints = false;
        let resolved = all_resolved("你好");
        let (_rows, _more, hints) =
            super::assemble_scoped_rows(&[], &settings, &registry, &resolved, false, "你好");
        assert!(hints.is_empty());

        let settings = AppSettings::default();
        let inline = registry.parse_scoped_query("fy 你好", "all");
        assert_eq!(inline.scope_id, "com.pipit.translate:translate");
        assert!(inline.inline_triggered);
        let (rows, _more, hints) =
            super::assemble_scoped_rows(&[], &settings, &registry, &inline, false, "fy 你好");
        assert!(hints.is_empty());
        assert!(rows.iter().all(|row| !row.is_header));

        let locked = registry.parse_scoped_query("你好", "com.pipit.translate:translate");
        let (_rows, _more, hints) =
            super::assemble_scoped_rows(&[], &settings, &registry, &locked, false, "你好");
        assert!(hints.is_empty());

        let all = all_resolved("你好");
        let (_rows, _more, hints) =
            super::assemble_scoped_rows(&[], &settings, &registry, &all, true, "你好");
        assert!(hints.is_empty());
        let (_rows, _more, hints) = super::assemble_scoped_rows(
            &[],
            &settings,
            &registry,
            &all_resolved("   "),
            false,
            "   ",
        );
        assert!(hints.is_empty());

        let no_plugin = crate::scopes::ScopeRegistry::default();
        let (_rows, _more, hints) =
            super::assemble_scoped_rows(&[], &settings, &no_plugin, &all, false, "你好");
        assert!(hints.is_empty());
    }

    #[test]
    fn escape_from_plugin_scope_back_to_all_regenerates_source_hints() {
        let registry = v5_translate_registry(true);
        let settings = AppSettings::default();
        let target_scope = "com.pipit.translate:translate";

        let inline = registry.parse_scoped_query("fy 你好", "all");
        let (_rows, _more, hints) =
            super::assemble_scoped_rows(&[], &settings, &registry, &inline, false, "fy 你好");
        assert!(hints.is_empty(), "inline keyword entry shows no hints");

        let plugin_resolved = registry.parse_scoped_query("你好", target_scope);
        assert_eq!(plugin_resolved.scope_id, target_scope);
        assert!(!plugin_resolved.inline_triggered);
        let (_rows, _more, plugin_hints) =
            super::assemble_scoped_rows(&[], &settings, &registry, &plugin_resolved, false, "你好");
        assert!(plugin_hints.is_empty());

        let all_resolved = registry.parse_scoped_query("你好", "all");
        assert_eq!(all_resolved.scope_id, "all");
        assert!(!all_resolved.inline_triggered);
        let (rows, more_scopes, hints) =
            super::assemble_scoped_rows(&[], &settings, &registry, &all_resolved, false, "你好");
        assert_eq!(hints.len(), 1);
        assert_eq!(
            more_scopes.get(&super::SOURCE_HINTS_HEADER_ID),
            None,
            "hint header is not a navigation row"
        );
        let hint_key = *hints.keys().next().unwrap();
        assert_eq!(
            super::default_selection_for_rows(&rows, &hints),
            Some(hint_key)
        );
        assert!(
            rows.iter()
                .any(|row| row.is_header && row.title == "在其他来源")
        );
    }

    #[test]
    fn empty_query_scope_browsing_lists_complete_software_settings_scope() {
        let backend = super::SearchBackend::Commands(Box::new(crate::commands::Catalog::new()));
        let frecency = crate::frecency::Frecency::default();
        let history = SearchHistory::default();
        let settings = crate::settings::AppSettings::default();
        let (rows, results) =
            super::search_backend_with_home(&backend, &frecency, &history, &settings, "", false);
        let registry = crate::scopes::ScopeRegistry::default();
        let filtered = registry.filter_results(&results, "system");
        let pipit_items: Vec<_> = filtered
            .iter()
            .filter(|result| result.item.group == "Pipit")
            .collect();

        assert!(!pipit_items.is_empty());
        assert!(
            pipit_items
                .iter()
                .any(|result| result.action == Action::OpenSettings)
        );
        assert!(
            rows.iter()
                .any(|row| row.is_header && row.title == "软件设置")
        );
    }

    fn context_choice(
        plugin_id: &str,
        plugin_name: &str,
        action_id: &str,
        label: &str,
        priority: u8,
        result_key: u64,
    ) -> ContextActionChoice {
        let target = HostContextTarget {
            result_key,
            path: std::env::temp_dir()
                .join("pipit-panel-context-target")
                .to_string_lossy()
                .into_owned(),
            kind: HostContextKind::Folder,
            source: "host.files".to_owned(),
        };
        ContextActionChoice {
            snapshot: ContextActionSnapshot {
                result_key,
                target,
                plugin_id: plugin_id.to_owned(),
                plugin_name: plugin_name.to_owned(),
                plugin_version: "1.0.0".to_owned(),
                plugin_permissions: PluginPermissions::default(),
                action: PluginContextActionSpec {
                    id: action_id.to_owned(),
                    label: label.to_owned(),
                    command: "open".to_owned(),
                    targets: vec![ContextActionTargetKind::Folder],
                    platforms: vec![ContextActionPlatform::Windows],
                    priority,
                },
                command: "open".to_owned(),
            },
            icon_kind: "plugin".to_owned(),
            icon_text: plugin_name
                .chars()
                .next()
                .map(|character| character.to_uppercase().collect::<String>())
                .unwrap_or_else(|| "P".to_owned()),
            accent: 2,
        }
    }

    fn synthetic_action_options(count: usize) -> Vec<super::ActionOption> {
        (0..count)
            .map(|index| super::ActionOption {
                ui: UiAction {
                    title: format!("动作 {index}"),
                    subtitle: String::new(),
                    icon_text: "T".to_owned(),
                    icon_kind: "plugin".to_owned(),
                    accent: 0,
                },
                kind: ActionKind::Primary(Action::CopyText(format!("value-{index}"))),
            })
            .collect()
    }

    #[test]
    fn action_panel_orders_host_context_and_secondary_actions() {
        let mut file = result(
            Action::OpenPath(std::path::PathBuf::from(r"C:\docs\report.pdf")),
            "report.pdf",
        );
        file.item.group = "文件".into();
        file.secondary_actions = vec![("Secondary Action".into(), Action::CopyText("s".into()))];
        let choices = vec![
            context_choice(
                "com.example.ide",
                "IDE Plugin",
                "open_vscode",
                "Open in VS Code",
                99,
                1,
            ),
            context_choice(
                "com.example.ide",
                "IDE Plugin",
                "open_idea",
                "Open in IDEA",
                1,
                1,
            ),
        ];
        let panel = action_options_for_panel(&file, &choices, false);
        let host = host_action_options_for(&file);
        assert!(host.len() >= 4);
        assert_eq!(panel.len(), host.len() + choices.len() + 1);
        assert_eq!(panel[0].ui.title, "打开");
        assert!(panel[..host.len()].iter().all(|option| !matches!(
            option.kind,
            ActionKind::Context(_) | ActionKind::PageNext | ActionKind::PageBack
        )));
        for (offset, choice) in choices.iter().enumerate() {
            let option = &panel[host.len() + offset];
            assert_eq!(option.ui.title, choice.snapshot.action.label);
            assert_eq!(option.ui.subtitle, "IDE Plugin");
            assert_eq!(option.ui.icon_kind, "plugin");
            assert_eq!(option.ui.icon_text, "I");
            assert_eq!(option.ui.accent, 2);
            assert!(
                matches!(&option.kind, ActionKind::Context(snapshot) if snapshot.as_ref() == &choice.snapshot)
            );
        }
        let secondary = panel.last().unwrap();
        assert_eq!(secondary.ui.title, "Secondary Action");
        assert!(matches!(
            secondary.kind,
            ActionKind::Primary(Action::CopyText(_))
        ));

        let built = context_action_option(&choices[0]);
        assert_eq!(built.ui.title, "Open in VS Code");
        assert_eq!(built.ui.subtitle, "IDE Plugin");
        assert_eq!(built.ui.icon_kind, "plugin");
        assert_eq!(built.ui.icon_text, "I");
        assert_eq!(built.ui.accent, 2);
    }

    #[test]
    fn action_panel_pagination_is_bounded_and_labels_more_and_back() {
        for total in [0usize, 1, 7, 8, 9] {
            let all = synthetic_action_options(total);
            let (page, plan) = paginated_action_options(&all, 0);
            assert_eq!(page.len(), total);
            assert_eq!((plan.page, plan.total_pages), (0, 1));
            assert!(
                page.iter()
                    .all(|option| matches!(option.kind, ActionKind::Primary(Action::CopyText(_))))
            );
            for (index, option) in page.iter().enumerate() {
                assert_eq!(option.ui.title, format!("动作 {index}"));
            }
        }

        let all = synthetic_action_options(24);
        let mut actual_titles = Vec::new();
        for page_index in 0..3 {
            let (page, plan) = paginated_action_options(&all, page_index);
            assert_eq!(plan.page, page_index);
            let actual: Vec<_> = page
                .iter()
                .filter(|option| matches!(option.kind, ActionKind::Primary(_)))
                .collect();
            assert_eq!(actual.len(), 8);
            actual_titles.extend(actual.iter().map(|option| option.ui.title.clone()));
            match page_index {
                0 => {
                    assert_eq!(page.len(), 9);
                    assert_eq!(page[8].ui.title, "更多操作（16）…");
                    assert!(matches!(page[8].kind, ActionKind::PageNext));
                    assert!(page.iter().all(|option| option.ui.title != "返回"));
                }
                1 => {
                    assert_eq!(page.len(), 10);
                    assert_eq!(page[8].ui.title, "更多操作（8）…");
                    assert!(matches!(page[8].kind, ActionKind::PageNext));
                    assert_eq!(page[9].ui.title, "返回");
                    assert!(matches!(page[9].kind, ActionKind::PageBack));
                }
                _ => {
                    assert_eq!(page.len(), 9);
                    assert_eq!(page[8].ui.title, "返回");
                    assert!(matches!(page[8].kind, ActionKind::PageBack));
                    assert!(
                        page.iter()
                            .all(|option| !matches!(option.kind, ActionKind::PageNext))
                    );
                }
            }
        }
        assert_eq!(actual_titles.len(), 24);
        for (index, title) in actual_titles.iter().enumerate() {
            assert_eq!(title, &format!("动作 {index}"));
        }
        let (page, plan) = paginated_action_options(&all, 99);
        assert_eq!(plan.page, 2);
        assert_eq!(page[8].ui.title, "返回");
    }

    #[test]
    fn host_actions_stay_first_and_all_layers_remain_reachable() {
        let mut file = result(
            Action::OpenPath(std::path::PathBuf::from(r"C:\docs\report.pdf")),
            "report.pdf",
        );
        file.item.group = "文件".into();
        file.secondary_actions = vec![
            ("Secondary A".into(), Action::CopyText("a".into())),
            ("Secondary B".into(), Action::CopyText("b".into())),
        ];
        let choices: Vec<_> = (0..24)
            .map(|index| {
                context_choice(
                    "com.example.ide",
                    "IDE Plugin",
                    &format!("action_{index:02}"),
                    &format!("Context Action {index}"),
                    50,
                    1,
                )
            })
            .collect();
        let host_titles: Vec<_> = host_action_options_for(&file)
            .into_iter()
            .map(|option| option.ui.title)
            .collect();
        let all = action_options_for_panel(&file, &choices, false);
        assert!(all.len() > 24);
        assert_eq!(all.len(), host_titles.len() + 24 + 2);

        let mut reachable = Vec::new();
        let total_pages = crate::context_actions::action_page_plan(all.len(), 0).total_pages;
        assert!(total_pages >= 4);
        for page_index in 0..total_pages {
            let (page, _) = paginated_action_options(&all, page_index);
            for option in page {
                if matches!(option.kind, ActionKind::PageNext | ActionKind::PageBack) {
                    continue;
                }
                reachable.push(option.ui.title.clone());
            }
        }
        assert_eq!(reachable.len(), all.len());
        assert_eq!(&reachable[..host_titles.len()], host_titles.as_slice());
        for (index, choice) in choices.iter().enumerate() {
            assert_eq!(
                reachable[host_titles.len() + index],
                choice.snapshot.action.label
            );
        }
        assert_eq!(
            &reachable[host_titles.len() + 24..],
            ["Secondary A", "Secondary B"]
        );
        let unique: std::collections::HashSet<_> = reachable.iter().cloned().collect();
        assert_eq!(unique.len(), reachable.len());
    }

    #[test]
    fn context_action_stale_message_is_stable() {
        assert_eq!(CONTEXT_ACTION_STALE_MESSAGE, "目标或插件已变化，请重试");
    }

    #[test]
    fn row_selection_change_clears_host_panel_and_only_closes_existing_overlay() {
        let mut selected_key = Some(7);
        let mut action_options = synthetic_action_options(3);
        let mut action_panel = Some(super::ActionPanelState {
            result_key: 7,
            target: None,
            all_options: synthetic_action_options(2),
            page: 0,
        });
        assert!(select_result_key(
            &mut selected_key,
            &mut action_options,
            &mut action_panel,
            42,
        ));
        assert_eq!(selected_key, Some(42));
        assert!(action_options.is_empty());
        assert!(action_panel.is_none());
        assert!(should_close_action_overlay(true, true));
        assert!(!should_close_action_overlay(false, true));
        assert!(!should_close_action_overlay(true, false));

        assert!(!select_result_key(
            &mut selected_key,
            &mut action_options,
            &mut action_panel,
            43,
        ));
        assert_eq!(selected_key, Some(43));
        assert!(action_options.is_empty());
        assert!(action_panel.is_none());
    }

    struct FakeHotkeyGuard {
        spec: HotkeySpec,
        dropped: Rc<Cell<bool>>,
    }

    impl FakeHotkeyGuard {
        fn new(spec: HotkeySpec) -> Self {
            Self {
                spec,
                dropped: Rc::new(Cell::new(false)),
            }
        }
    }

    impl Drop for FakeHotkeyGuard {
        fn drop(&mut self) {
            self.dropped.set(true);
        }
    }

    #[test]
    fn startup_hotkey_failure_does_not_try_a_fallback_or_rewrite_settings() {
        let saved = windows_spec("Alt+Space");
        let settings_hotkey = saved;
        let attempts = Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = Rc::clone(&attempts);
        let result = register_startup_hotkey(saved, move |spec| -> Result<FakeHotkeyGuard, _> {
            log.borrow_mut().push(spec.canonical());
            Err(HotkeyRegistrationError::Conflict)
        });
        assert!(matches!(result, Err(HotkeyRegistrationError::Conflict)));
        assert_eq!(attempts.borrow().as_slice(), ["Alt+Space"]);
        assert_eq!(settings_hotkey, HotkeySpec::default_windows());
    }

    #[test]
    fn transactional_rebind_keeps_old_guard_and_settings_when_register_fails() {
        let old_spec = windows_spec("Alt+Space");
        let new_spec = windows_spec("Ctrl+Alt+Q");
        let old_guard = FakeHotkeyGuard::new(old_spec);
        let old_dropped = Rc::clone(&old_guard.dropped);
        let saves = Rc::new(Cell::new(0));
        let save_counter = Rc::clone(&saves);
        let result = transactional_rebind_hotkey(
            old_spec,
            Some(old_guard),
            |guard| guard.spec,
            new_spec,
            |spec| {
                assert_eq!(spec, new_spec);
                assert!(!old_dropped.get());
                Err(HotkeyRegistrationError::Conflict)
            },
            |_| {
                save_counter.set(save_counter.get() + 1);
                Ok(())
            },
        );
        let failure = match result {
            Ok(_) => panic!("registration must fail"),
            Err(failure) => failure,
        };
        assert!(matches!(
            failure.error,
            HotkeyRebindError::Register(HotkeyRegistrationError::Conflict)
        ));
        assert_eq!(failure.spec, old_spec);
        let guard = failure.guard.expect("old guard must remain active");
        assert_eq!(guard.spec, old_spec);
        assert!(!old_dropped.get());
        assert_eq!(saves.get(), 0);
    }

    #[test]
    fn transactional_rebind_keeps_old_guard_when_save_fails() {
        let old_spec = windows_spec("Alt+Space");
        let new_spec = windows_spec("Alt+Q");
        let old_guard = FakeHotkeyGuard::new(old_spec);
        let old_dropped = Rc::clone(&old_guard.dropped);
        let new_dropped = Rc::new(Cell::new(false));
        let new_dropped_in_register = Rc::clone(&new_dropped);
        let result = transactional_rebind_hotkey(
            old_spec,
            Some(old_guard),
            |guard| guard.spec,
            new_spec,
            move |spec| {
                Ok(FakeHotkeyGuard {
                    spec,
                    dropped: new_dropped_in_register,
                })
            },
            |spec| {
                assert_eq!(spec, new_spec);
                assert!(!old_dropped.get());
                Err("disk full".to_owned())
            },
        );
        let failure = match result {
            Ok(_) => panic!("saving must fail"),
            Err(failure) => failure,
        };
        assert!(matches!(
            failure.error,
            HotkeyRebindError::Save(ref message) if message == "disk full"
        ));
        assert_eq!(failure.spec, old_spec);
        let guard = failure.guard.expect("old guard must remain active");
        assert_eq!(guard.spec, old_spec);
        assert!(!old_dropped.get());
        assert!(new_dropped.get());
    }

    #[test]
    fn transactional_rebind_same_active_spec_is_idempotent() {
        let spec = windows_spec("Win+Space");
        let guard = FakeHotkeyGuard::new(spec);
        let dropped = Rc::clone(&guard.dropped);
        let register_called = Rc::new(Cell::new(false));
        let register_flag = Rc::clone(&register_called);
        let save_called = Rc::new(Cell::new(false));
        let save_flag = Rc::clone(&save_called);
        let result = transactional_rebind_hotkey(
            spec,
            Some(guard),
            |guard| guard.spec,
            spec,
            move |_| -> Result<FakeHotkeyGuard, _> {
                register_flag.set(true);
                Err(HotkeyRegistrationError::Conflict)
            },
            |_| {
                save_flag.set(true);
                Ok(())
            },
        );
        let success = match result {
            Ok(success) => success,
            Err(_) => panic!("same active spec must succeed"),
        };
        assert!(!success.changed);
        assert_eq!(success.spec, spec);
        assert_eq!(success.guard.spec, spec);
        assert!(!register_called.get());
        assert!(!save_called.get());
        assert!(!dropped.get());
        drop(success.guard);
        assert!(dropped.get());
    }

    #[test]
    fn transactional_rebind_replaces_guard_only_after_save_succeeds() {
        let old_spec = windows_spec("Alt+Space");
        let new_spec = windows_spec("Alt+Q");
        let old_guard = FakeHotkeyGuard::new(old_spec);
        let old_dropped = Rc::clone(&old_guard.dropped);
        let old_dropped_for_register = Rc::clone(&old_dropped);
        let new_dropped = Rc::new(Cell::new(false));
        let new_dropped_in_register = Rc::clone(&new_dropped);
        let result = transactional_rebind_hotkey(
            old_spec,
            Some(old_guard),
            |guard| guard.spec,
            new_spec,
            move |spec| {
                assert!(!old_dropped_for_register.get());
                Ok(FakeHotkeyGuard {
                    spec,
                    dropped: new_dropped_in_register,
                })
            },
            |spec| {
                assert_eq!(spec, new_spec);
                assert!(!old_dropped.get());
                assert!(!new_dropped.get());
                Ok(())
            },
        );
        let success = match result {
            Ok(success) => success,
            Err(_) => panic!("valid rebind must succeed"),
        };
        assert!(success.changed);
        assert_eq!(success.spec, new_spec);
        assert_eq!(success.guard.spec, new_spec);
        assert!(old_dropped.get());
        assert!(!new_dropped.get());
    }

    #[test]
    fn preset_application_releases_capture_first_and_repeated_cancel_is_idempotent() {
        let mut capture = Some(());
        let order = Rc::new(RefCell::new(Vec::new()));
        if release_hotkey_capture(&mut capture) {
            order.borrow_mut().push("cancel");
        }
        order.borrow_mut().push("apply");
        assert_eq!(order.borrow().as_slice(), ["cancel", "apply"]);
        assert!(capture.is_none());
        assert!(!release_hotkey_capture(&mut capture));
        let snapshot = hotkey_snapshot_for(
            HotkeyPlatform::Windows,
            HotkeySpec::default_for(HotkeySpecPlatform::Windows),
            true,
            None,
            capture.is_some(),
        );
        assert!(!snapshot.recording);
    }

    #[test]
    fn hotkey_snapshot_uses_platform_labels_presets_and_warning() {
        let mac_spec = macos_spec("Command+Space");
        let warning =
            HotkeyRegistrationError::Conflict.user_message(HotkeyPlatform::MacOs, "Command+Space");
        let mac = hotkey_snapshot_for(
            HotkeyPlatform::MacOs,
            mac_spec,
            false,
            Some(warning.as_str()),
            true,
        );
        assert_eq!(mac.canonical, "Command+Space");
        assert!(mac.recording);
        assert!(!mac.registered);
        assert!(mac.status_text.contains("未注册"));
        assert!(mac.warning.contains("Command+Space"));
        assert!(mac.warning.contains("Spotlight"));
        assert!(mac.warning.contains("系统设置 → 键盘 → 键盘快捷键 → 聚焦"));
        let mac_presets: Vec<_> = mac
            .presets
            .iter()
            .map(|preset| (preset.spec.as_str(), preset.label.as_str()))
            .collect();
        assert_eq!(
            mac_presets,
            [
                ("Option+Space", "Option+Space"),
                ("Control+Option+Space", "Control+Option+Space"),
                ("Option+Q", "Option+Q"),
                ("Control+Option+Q", "Control+Option+Q"),
            ]
        );
        assert!(
            mac.presets
                .iter()
                .all(|preset| !preset.label.contains("Win") && !preset.label.contains("Ctrl"))
        );

        let windows = hotkey_snapshot_for(
            HotkeyPlatform::Windows,
            HotkeySpec::default_for(HotkeySpecPlatform::Windows),
            true,
            None,
            false,
        );
        assert_eq!(windows.canonical, "Alt+Space");
        assert!(!windows.recording);
        assert!(windows.registered);
        assert_eq!(windows.status_text, "当前已注册");
        assert!(windows.warning.is_empty());
        let windows_presets: Vec<_> = windows
            .presets
            .iter()
            .map(|preset| (preset.spec.as_str(), preset.label.as_str()))
            .collect();
        assert_eq!(
            windows_presets,
            [
                ("Alt+Space", "Alt+Space"),
                ("Ctrl+Space", "Ctrl+Space"),
                ("Ctrl+Alt+Space", "Ctrl+Alt+Space"),
                ("Alt+Q", "Alt+Q"),
            ]
        );
    }

    #[derive(Default)]
    struct FakeHotkeyBackend {
        active: HashMap<String, String>,
        dropped: usize,
    }

    struct FakeScopeGuard {
        scope_id: String,
        spec: HotkeySpec,
        backend: Rc<RefCell<FakeHotkeyBackend>>,
    }

    impl FakeScopeGuard {
        fn spec(&self) -> HotkeySpec {
            self.spec
        }
    }

    impl Drop for FakeScopeGuard {
        fn drop(&mut self) {
            let mut backend = self.backend.borrow_mut();
            let key = self.spec.canonical();
            if backend.active.get(&key) == Some(&self.scope_id) {
                backend.active.remove(&key);
            }
            backend.dropped += 1;
        }
    }

    fn fake_scope_registrar(
        backend: &Rc<RefCell<FakeHotkeyBackend>>,
    ) -> impl Fn(&str, HotkeySpec) -> Result<FakeScopeGuard, HotkeyRegistrationError> {
        let backend_rc = Rc::clone(backend);
        move |scope_id, spec| {
            let guard_backend = Rc::clone(&backend_rc);
            let key = spec.canonical();
            let mut backend = backend_rc.borrow_mut();
            if backend.active.contains_key(&key) {
                return Err(HotkeyRegistrationError::Conflict);
            }
            backend.active.insert(key, scope_id.to_owned());
            Ok(FakeScopeGuard {
                scope_id: scope_id.to_owned(),
                spec,
                backend: guard_backend,
            })
        }
    }

    fn settings_with_scope(scope_id: &str, spec: &str) -> AppSettings {
        let mut settings = AppSettings::default();
        settings
            .scope_hotkeys
            .insert(scope_id.to_owned(), windows_spec(spec));
        settings
    }

    #[test]
    fn scope_hotkey_cross_scope_conflict_keeps_old_guard_and_settings() {
        let files_spec = windows_spec("Alt+F");
        let mut settings = settings_with_scope("files", "Alt+F");
        let before = settings.clone();
        let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
        let mut guards = HashMap::new();
        guards.insert(
            "files".to_owned(),
            fake_scope_registrar(&backend)("files", files_spec).unwrap(),
        );
        let save_called = Rc::new(Cell::new(false));
        let save_flag = Rc::clone(&save_called);
        let result = apply_scope_hotkey_edit(
            &mut settings,
            &mut guards,
            |guard| guard.spec(),
            ScopeHotkeyEdit::Set {
                scope_id: "apps".to_owned(),
                spec: files_spec,
            },
            fake_scope_registrar(&backend),
            |_| {
                save_flag.set(true);
                Ok(())
            },
        );
        let failure = match result {
            Ok(_) => panic!("cross-scope conflict must be rejected"),
            Err(failure) => failure,
        };
        assert!(matches!(
            failure.error,
            ScopeHotkeyEditError::Register(HotkeyRegistrationError::Conflict)
        ));
        let message = scope_hotkey_failure_feedback(HotkeyPlatform::Windows, &failure);
        assert!(message.contains("作用域 apps"));
        assert!(message.contains("Alt+F"));
        assert!(!message.contains("已绑定"));
        assert_eq!(settings, before);
        assert_eq!(settings.scope_hotkeys.get("files"), Some(&files_spec));
        assert!(!settings.scope_hotkeys.contains_key("apps"));
        assert!(guards.contains_key("files"));
        assert_eq!(guards.len(), 1);
        assert!(!save_called.get());
        let backend = backend.borrow();
        assert_eq!(
            backend.active.get("Alt+F").map(String::as_str),
            Some("files")
        );
        assert_eq!(backend.active.len(), 1);
        assert_eq!(backend.dropped, 0);
    }

    #[test]
    fn scope_hotkey_save_failure_releases_new_guard_and_keeps_old_state() {
        let mut settings = settings_with_scope("files", "Alt+F");
        let before = settings.clone();
        let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
        let mut guards = HashMap::new();
        guards.insert(
            "files".to_owned(),
            fake_scope_registrar(&backend)("files", windows_spec("Alt+F")).unwrap(),
        );
        let new_spec = windows_spec("Alt+Q");
        let candidate_checked = Rc::new(Cell::new(false));
        let checked = Rc::clone(&candidate_checked);
        let result = apply_scope_hotkey_edit(
            &mut settings,
            &mut guards,
            |guard| guard.spec(),
            ScopeHotkeyEdit::Set {
                scope_id: "apps".to_owned(),
                spec: new_spec,
            },
            fake_scope_registrar(&backend),
            |candidate| {
                checked.set(candidate.scope_hotkeys.get("apps") == Some(&new_spec));
                Err("disk full".to_owned())
            },
        );
        let failure = match result {
            Ok(_) => panic!("save failure must be reported"),
            Err(failure) => failure,
        };
        assert!(matches!(
            failure.error,
            ScopeHotkeyEditError::Save(ref message) if message == "disk full"
        ));
        let message = scope_hotkey_failure_feedback(HotkeyPlatform::Windows, &failure);
        assert!(message.contains("disk full"));
        assert!(message.contains("保留"));
        assert!(candidate_checked.get());
        assert_eq!(settings, before);
        assert_eq!(
            settings
                .scope_hotkeys
                .get("files")
                .map(|spec| spec.canonical()),
            Some("Alt+F".to_owned())
        );
        assert!(!settings.scope_hotkeys.contains_key("apps"));
        assert!(guards.contains_key("files"));
        assert_eq!(guards.len(), 1);
        let backend = backend.borrow();
        assert_eq!(
            backend.active.get("Alt+F").map(String::as_str),
            Some("files")
        );
        assert!(!backend.active.contains_key("Alt+Q"));
        assert_eq!(backend.active.len(), 1);
        assert_eq!(backend.dropped, 1);
    }

    #[test]
    fn scope_hotkey_rebind_success_replaces_old_guard_and_saves() {
        let old_spec = windows_spec("Alt+F");
        let new_spec = windows_spec("Alt+Q");
        let mut settings = settings_with_scope("files", "Alt+F");
        let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
        let mut guards = HashMap::new();
        guards.insert(
            "files".to_owned(),
            fake_scope_registrar(&backend)("files", old_spec).unwrap(),
        );
        let saved = Rc::new(RefCell::new(None));
        let saved_candidate = Rc::clone(&saved);
        let result = apply_scope_hotkey_edit(
            &mut settings,
            &mut guards,
            |guard| guard.spec(),
            ScopeHotkeyEdit::Set {
                scope_id: "files".to_owned(),
                spec: new_spec,
            },
            fake_scope_registrar(&backend),
            |candidate| {
                *saved_candidate.borrow_mut() = Some(candidate.clone());
                Ok(())
            },
        );
        let success = match result {
            Ok(success) => success,
            Err(_) => panic!("valid rebind must succeed"),
        };
        assert!(success.changed);
        assert_eq!(success.spec, Some(new_spec));
        let message = scope_hotkey_edit_feedback(HotkeyPlatform::Windows, &success);
        assert!(message.contains("已绑定作用域热键 Alt+Q"));
        assert_eq!(settings.scope_hotkeys.get("files"), Some(&new_spec));
        assert_eq!(saved_candidate.borrow().as_ref(), Some(&settings));
        assert_eq!(
            guards.get("files").map(FakeScopeGuard::spec),
            Some(new_spec)
        );
        assert_eq!(guards.len(), 1);
        let backend = backend.borrow();
        assert_eq!(
            backend.active.get("Alt+Q").map(String::as_str),
            Some("files")
        );
        assert!(!backend.active.contains_key("Alt+F"));
        assert_eq!(backend.active.len(), 1);
        assert_eq!(backend.dropped, 1);
    }

    #[test]
    fn scope_hotkey_clear_save_failure_keeps_old_guard_active() {
        let files_spec = windows_spec("Alt+F");
        let mut settings = settings_with_scope("files", "Alt+F");
        let before = settings.clone();
        let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
        let mut guards = HashMap::new();
        guards.insert(
            "files".to_owned(),
            fake_scope_registrar(&backend)("files", files_spec).unwrap(),
        );
        let result = apply_scope_hotkey_edit(
            &mut settings,
            &mut guards,
            |guard| guard.spec(),
            ScopeHotkeyEdit::Clear {
                scope_id: "files".to_owned(),
            },
            fake_scope_registrar(&backend),
            |_| Err("read-only".to_owned()),
        );
        let failure = match result {
            Ok(_) => panic!("clear save failure must be reported"),
            Err(failure) => failure,
        };
        assert!(matches!(
            failure.error,
            ScopeHotkeyEditError::Save(ref message) if message == "read-only"
        ));
        assert_eq!(settings, before);
        assert_eq!(settings.scope_hotkeys.get("files"), Some(&files_spec));
        assert!(guards.contains_key("files"));
        let backend = backend.borrow();
        assert_eq!(
            backend.active.get("Alt+F").map(String::as_str),
            Some("files")
        );
        assert_eq!(backend.active.len(), 1);
        assert_eq!(backend.dropped, 0);
    }

    #[test]
    fn scope_hotkey_clear_success_releases_old_guard() {
        let files_spec = windows_spec("Alt+F");
        let mut settings = settings_with_scope("files", "Alt+F");
        let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
        let mut guards = HashMap::new();
        guards.insert(
            "files".to_owned(),
            fake_scope_registrar(&backend)("files", files_spec).unwrap(),
        );
        let saved_empty = Rc::new(Cell::new(false));
        let saved_flag = Rc::clone(&saved_empty);
        let result = apply_scope_hotkey_edit(
            &mut settings,
            &mut guards,
            |guard| guard.spec(),
            ScopeHotkeyEdit::Clear {
                scope_id: "files".to_owned(),
            },
            fake_scope_registrar(&backend),
            |candidate| {
                saved_flag.set(candidate.scope_hotkeys.is_empty());
                Ok(())
            },
        );
        let success = match result {
            Ok(success) => success,
            Err(_) => panic!("clear must succeed"),
        };
        assert!(success.changed);
        assert_eq!(success.spec, None);
        assert_eq!(
            scope_hotkey_edit_feedback(HotkeyPlatform::Windows, &success),
            "已清除作用域热键"
        );
        assert!(saved_empty.get());
        assert!(settings.scope_hotkeys.is_empty());
        assert!(guards.is_empty());
        let backend = backend.borrow();
        assert!(backend.active.is_empty());
        assert_eq!(backend.dropped, 1);
    }

    #[test]
    fn scope_hotkey_same_spec_is_idempotent_without_reregister_or_save() {
        let files_spec = windows_spec("Alt+F");
        let mut settings = settings_with_scope("files", "Alt+F");
        let before = settings.clone();
        let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
        let mut guards = HashMap::new();
        guards.insert(
            "files".to_owned(),
            fake_scope_registrar(&backend)("files", files_spec).unwrap(),
        );
        let result = apply_scope_hotkey_edit(
            &mut settings,
            &mut guards,
            |guard| guard.spec(),
            ScopeHotkeyEdit::Set {
                scope_id: "files".to_owned(),
                spec: files_spec,
            },
            |_, _| -> Result<FakeScopeGuard, HotkeyRegistrationError> {
                panic!("idempotent set must not re-register")
            },
            |_| -> Result<(), String> { panic!("idempotent set must not save") },
        );
        let success = match result {
            Ok(success) => success,
            Err(_) => panic!("same spec must be idempotent"),
        };
        assert!(!success.changed);
        assert_eq!(success.spec, Some(files_spec));
        let message = scope_hotkey_edit_feedback(HotkeyPlatform::Windows, &success);
        assert!(message.contains("已是"));
        assert_eq!(settings, before);
        assert!(guards.contains_key("files"));
        let backend = backend.borrow();
        assert_eq!(
            backend.active.get("Alt+F").map(String::as_str),
            Some("files")
        );
        assert_eq!(backend.active.len(), 1);
        assert_eq!(backend.dropped, 0);
    }

    #[test]
    fn scope_hotkey_main_conflict_and_rebuild_warnings_are_visible() {
        let mut settings = AppSettings::default();
        settings.hotkey = macos_spec("Command+Space");
        assert!(scope_hotkey_conflicts_with_main(
            &settings,
            macos_spec("Command+Space")
        ));
        assert!(!scope_hotkey_conflicts_with_main(
            &settings,
            macos_spec("Option+Space")
        ));

        let files_spec = windows_spec("Alt+F");
        let backend = Rc::new(RefCell::new(FakeHotkeyBackend::default()));
        let mut old_guards = HashMap::new();
        old_guards.insert(
            "files".to_owned(),
            fake_scope_registrar(&backend)("files", files_spec).unwrap(),
        );
        let (new_guards, warnings) = sync_scope_hotkeys(
            old_guards,
            vec![
                ("apps".to_owned(), files_spec),
                ("files".to_owned(), files_spec),
            ],
            |guard| guard.spec(),
            fake_scope_registrar(&backend),
            HotkeyPlatform::Windows,
        );
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].0, "apps");
        assert!(warnings[0].1.contains("作用域 apps"));
        assert!(warnings[0].1.contains("Alt+F"));
        assert!(new_guards.contains_key("files"));
        assert!(!new_guards.contains_key("apps"));
        let backend = backend.borrow();
        assert_eq!(
            backend.active.get("Alt+F").map(String::as_str),
            Some("files")
        );
        assert_eq!(backend.active.len(), 1);
        assert_eq!(backend.dropped, 0);
    }

    fn cli_temp_root(label: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let root =
            std::env::temp_dir().join(format!("pipit-cli-{label}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn cli_package_bytes(id: &str, version: &str) -> Vec<u8> {
        let manifest = format!(
            "PIPIT-PLUGIN-V3\n[plugin]\nid = {id}\nname = {id}\nversion = {version}\nauthor = Pipit\nruntime = declarative\n\n[command.run]\ntitle = Run\nkeywords = run\naction = copy_text\nvalue = ok\n"
        );
        crate::plugin_packages::create_stored_zip(&[("manifest.pipit", manifest.as_bytes())])
    }

    fn cli_write_package(
        dir: &std::path::Path,
        name: &str,
        id: &str,
        version: &str,
    ) -> std::path::PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join(format!("{name}.pipitpkg"));
        std::fs::write(&path, cli_package_bytes(id, version)).unwrap();
        path
    }

    #[test]
    fn plugin_cli_syncs_bundled_plugins_and_enforces_policies() {
        let root = cli_temp_root("bundled");
        let bundled = root.join("bundled");
        let installed = root.join("installed");
        let workers = root.join("workers");
        let data = root.join("data");
        let id = "com.pipit.agent-sessions";
        let bundled_path = cli_write_package(&bundled, id, id, "1.0.0");

        assert!(!plugin_subcommand_triggers_sync(
            &PluginSubcommand::Validate(bundled_path.clone())
        ));
        let pack_dir = root.join("pack-dir");
        std::fs::create_dir_all(&pack_dir).unwrap();
        assert!(!plugin_subcommand_triggers_sync(&PluginSubcommand::Pack {
            dir: pack_dir,
            out: None,
        }));
        assert!(!plugin_subcommand_triggers_sync(&PluginSubcommand::Init {
            dir: root.join("init-dir"),
            wasm: false,
        }));
        assert!(plugin_subcommand_triggers_sync(&PluginSubcommand::List));
        assert!(plugin_subcommand_triggers_sync(&PluginSubcommand::Smoke {
            id: id.to_owned(),
            scope: "agent-sessions".to_owned(),
            query: String::new(),
            limit: 5,
        }));
        assert!(plugin_subcommand_triggers_sync(&PluginSubcommand::Enable(
            id.to_owned()
        )));
        assert!(plugin_subcommand_triggers_sync(&PluginSubcommand::Disable(
            id.to_owned()
        )));
        assert!(plugin_subcommand_triggers_sync(&PluginSubcommand::Install(
            bundled_path.clone()
        )));
        assert!(plugin_subcommand_triggers_sync(
            &PluginSubcommand::Uninstall(id.to_owned())
        ));

        run_plugin_cli_with_paths(
            PluginSubcommand::Validate(bundled_path),
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();
        assert!(!installed.exists(), "validate must not trigger sync");
        run_plugin_cli_with_paths(
            PluginSubcommand::Init {
                dir: root.join("init-dir"),
                wasm: false,
            },
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();
        assert!(!installed.exists(), "init must not trigger sync");

        run_plugin_cli_with_paths(
            PluginSubcommand::List,
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();
        let installed_file = installed.join(format!("{id}.pipitpkg"));
        assert!(installed_file.exists());
        let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
            Some(&bundled),
            &installed,
            &workers,
        );
        assert_eq!(loaded.len(), 1);
        assert!(loaded[0].enabled);
        assert!(loaded[0].bundled);
        let list_line = format_plugin_list_entry(&loaded[0]);
        assert!(list_line.ends_with("\tsource=bundled"));
        assert!(list_line.contains("\t1.0.0\tenabled\t"));

        run_plugin_cli_with_paths(
            PluginSubcommand::Disable(id.to_owned()),
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();
        let disabled = crate::bundled_plugins::load_installed_with_bundled_dir(
            Some(&bundled),
            &installed,
            &workers,
        );
        assert!(!disabled[0].enabled);
        assert!(disabled[0].bundled);
        run_plugin_cli_with_paths(
            PluginSubcommand::List,
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();
        assert!(
            !crate::bundled_plugins::load_installed_with_bundled_dir(
                Some(&bundled),
                &installed,
                &workers
            )[0]
            .enabled
        );
        assert!(
            std::fs::read_to_string(installed.join("state.conf"))
                .unwrap()
                .contains("com.pipit.agent-sessions=disabled")
        );

        let worker_count = std::fs::read_dir(&workers)
            .map(|entries| entries.count())
            .unwrap_or(0);
        let error = run_plugin_cli_with_paths(
            PluginSubcommand::Uninstall(id.to_owned()),
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap_err();
        assert!(error.contains("不能卸载"));
        assert!(installed_file.exists());
        assert_eq!(
            std::fs::read_dir(&workers)
                .map(|entries| entries.count())
                .unwrap_or(0),
            worker_count
        );
        let error = run_plugin_cli_with_paths(
            PluginSubcommand::Smoke {
                id: id.to_owned(),
                scope: "agent-sessions".to_owned(),
                query: String::new(),
                limit: 5,
            },
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap_err();
        assert!(error.contains("enabled plugin"));
        run_plugin_cli_with_paths(
            PluginSubcommand::Enable(id.to_owned()),
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();
        assert!(
            crate::bundled_plugins::load_installed_with_bundled_dir(
                Some(&bundled),
                &installed,
                &workers
            )[0]
            .enabled
        );
        run_plugin_cli_with_paths(
            PluginSubcommand::Disable(id.to_owned()),
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();

        let higher = cli_write_package(&root, "higher", id, "2.0.0");
        run_plugin_cli_with_paths(
            PluginSubcommand::Install(higher),
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();
        let updated = crate::bundled_plugins::load_installed_with_bundled_dir(
            Some(&bundled),
            &installed,
            &workers,
        );
        assert_eq!(updated[0].package.version, "2.0.0");
        assert!(updated[0].bundled);
        assert!(
            !updated[0].enabled,
            "explicit bundled update keeps disabled state"
        );
        for (name, version) in [("low", "1.0.0"), ("equal", "2.0.0")] {
            let candidate = cli_write_package(&root, name, id, version);
            let error = run_plugin_cli_with_paths(
                PluginSubcommand::Install(candidate),
                Some(&bundled),
                &installed,
                &workers,
                Some(&data),
            )
            .unwrap_err();
            assert!(error.contains("拒绝安装随附插件"), "{error}");
            assert_eq!(
                crate::bundled_plugins::load_installed_with_bundled_dir(
                    Some(&bundled),
                    &installed,
                    &workers
                )[0]
                .package
                .version,
                "2.0.0"
            );
        }

        let user_id = "com.example.user";
        let user_package = cli_write_package(&root, "user", user_id, "1.0.0");
        run_plugin_cli_with_paths(
            PluginSubcommand::Install(user_package.clone()),
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();
        run_plugin_cli_with_paths(
            PluginSubcommand::Disable(user_id.to_owned()),
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();
        run_plugin_cli_with_paths(
            PluginSubcommand::Install(user_package),
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();
        let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
            Some(&bundled),
            &installed,
            &workers,
        );
        let user = loaded
            .iter()
            .find(|plugin| plugin.package.id == user_id)
            .expect("user plugin");
        assert!(!user.bundled);
        assert!(user.bundled_policy.is_none());
        assert!(!user.enabled, "reinstall preserves disabled state");
        assert!(
            format_plugin_list_entry(user).ends_with("\tbundled=none\tsource=user"),
            "user plugin list columns"
        );
        assert_eq!(
            format_plugin_list_entry(
                &crate::bundled_plugins::load_installed_with_bundled_dir(
                    Some(&bundled),
                    &installed,
                    &workers
                )
                .into_iter()
                .find(|plugin| plugin.package.id == id)
                .expect("required plugin")
            ),
            format!(
                "{id}\t2.0.0\tdisabled\tcommand\tdeclarative\t1 commands\tbundled=required\tsource=bundled"
            )
        );
        assert!(
            std::fs::read_to_string(installed.join("state.conf"))
                .unwrap()
                .contains("com.pipit.agent-sessions=disabled")
        );
        run_plugin_cli_with_paths(
            PluginSubcommand::Uninstall(user_id.to_owned()),
            Some(&bundled),
            &installed,
            &workers,
            Some(&data),
        )
        .unwrap();
        assert!(!installed.join(format!("{user_id}.pipitpkg")).exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn plugin_cli_optional_bundled_lifecycle_list_columns_and_restore() {
        let root = cli_temp_root("optional");
        let bundled = root.join("bundled");
        let installed = root.join("installed");
        let workers = root.join("workers");
        let data = root.join("data");
        let required_id = "com.pipit.agent-sessions";
        let optional_id = "com.pipit.translate";
        cli_write_package(&bundled, required_id, required_id, "1.0.0");
        let optional_bundled_path = cli_write_package(&bundled, optional_id, optional_id, "0.1.0");

        let run = |subcmd: PluginSubcommand| {
            run_plugin_cli_with_paths(subcmd, Some(&bundled), &installed, &workers, Some(&data))
        };

        run(PluginSubcommand::List).unwrap();
        let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
            Some(&bundled),
            &installed,
            &workers,
        );
        assert_eq!(loaded.len(), 2);
        let required = loaded
            .iter()
            .find(|plugin| plugin.package.id == required_id)
            .unwrap();
        let optional = loaded
            .iter()
            .find(|plugin| plugin.package.id == optional_id)
            .unwrap();
        assert!(optional.enabled);
        assert!(optional.bundled);
        assert_eq!(
            format_plugin_list_entry(required),
            format!(
                "{required_id}\t1.0.0\tenabled\tcommand\tdeclarative\t1 commands\tbundled=required\tsource=bundled"
            )
        );
        assert_eq!(
            format_plugin_list_entry(optional),
            format!(
                "{optional_id}\t0.1.0\tenabled\tcommand\tdeclarative\t1 commands\tbundled=optional\tsource=bundled"
            )
        );

        run(PluginSubcommand::Disable(optional_id.to_owned())).unwrap();
        let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
            Some(&bundled),
            &installed,
            &workers,
        );
        let optional = loaded
            .iter()
            .find(|plugin| plugin.package.id == optional_id)
            .unwrap();
        assert!(!optional.enabled);

        run(PluginSubcommand::Uninstall(optional_id.to_owned())).unwrap();
        assert!(!installed.join(format!("{optional_id}.pipitpkg")).exists());
        let state = std::fs::read_to_string(installed.join("state.conf")).unwrap();
        assert!(state.contains("com.pipit.translate=uninstalled"));
        assert!(!state.contains("com.pipit.translate=disabled"));

        // A later list runs sync again and must not reinstall the tombstoned package.
        run(PluginSubcommand::List).unwrap();
        assert!(!installed.join(format!("{optional_id}.pipitpkg")).exists());
        let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
            Some(&bundled),
            &installed,
            &workers,
        );
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].package.id, required_id);
        assert!(
            std::fs::read_to_string(installed.join("state.conf"))
                .unwrap()
                .contains("com.pipit.translate=uninstalled")
        );

        let error = run(PluginSubcommand::Smoke {
            id: optional_id.to_owned(),
            scope: "translate".to_owned(),
            query: String::new(),
            limit: 5,
        })
        .unwrap_err();
        assert!(error.contains("enabled plugin"));
        assert!(error.contains("is not installed"));

        // Explicit install of the bundled optional package restores and enables it.
        run(PluginSubcommand::Install(optional_bundled_path.clone())).unwrap();
        assert!(installed.join(format!("{optional_id}.pipitpkg")).exists());
        let state = std::fs::read_to_string(installed.join("state.conf")).unwrap();
        assert!(!state.contains("=uninstalled"));
        let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
            Some(&bundled),
            &installed,
            &workers,
        );
        let optional = loaded
            .iter()
            .find(|plugin| plugin.package.id == optional_id)
            .unwrap();
        assert!(optional.enabled);
        assert!(optional.bundled);
        assert!(format_plugin_list_entry(optional).ends_with("\tbundled=optional\tsource=bundled"));

        // Optional accepts same/lower versions; disabled is preserved unless tombstoned.
        run(PluginSubcommand::Install(optional_bundled_path.clone())).unwrap();
        run(PluginSubcommand::Disable(optional_id.to_owned())).unwrap();
        let lower = cli_write_package(&root, "lower-optional", optional_id, "0.0.9");
        run(PluginSubcommand::Install(lower)).unwrap();
        let loaded = crate::bundled_plugins::load_installed_with_bundled_dir(
            Some(&bundled),
            &installed,
            &workers,
        );
        let optional = loaded
            .iter()
            .find(|plugin| plugin.package.id == optional_id)
            .unwrap();
        assert_eq!(optional.package.version, "0.0.9");
        assert!(
            !optional.enabled,
            "disabled optional plugin stays disabled across explicit install"
        );

        // Required uninstall remains rejected without touching files.
        let error = run(PluginSubcommand::Uninstall(required_id.to_owned())).unwrap_err();
        assert!(error.contains("不能卸载"));
        assert!(installed.join(format!("{required_id}.pipitpkg")).exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn optional_uninstall_confirmation_message_lists_consequences() {
        let message = optional_uninstall_confirmation_message("翻译");
        for needle in [
            "翻译",
            "入口",
            "搜索来源",
            "不会再随应用启动自动安装",
            "AppKey/AppSecret",
            "设置",
            "缓存",
            "已卸载的内置插件",
            "恢复",
        ] {
            assert!(message.contains(needle), "missing {needle}: {message}");
        }
    }
}
