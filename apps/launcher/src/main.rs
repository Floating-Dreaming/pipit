#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

extern crate pipit_platform as pipit_platform_windows;

mod benchmark;
mod crash_log;
mod devtools;
pub use pipit_kernel::{
    bundled_plugins, cli, commands, content_search, context_actions, demo_data, dynamic_query,
    file_index, kernel, perf_monitor, plugin_packages, plugin_runtime, plugins, quicklinks, scopes,
    search_history, settings, source_hints, theme, tray_menu, update,
};
pub use pipit_kernel::{frecency, search_text};
mod ime_log;
mod plugin_pages;
mod qrcode_view;
mod session;
mod shell;
mod windows_metrics;

use std::{
    cell::RefCell,
    collections::HashMap,
    env,
    error::Error,
    process::ExitCode,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};

use benchmark::Recorder;
use cli::{Cli, LogsSubcommand, ParseOutcome, UpdateSubcommand};
use commands::Catalog;
use dynamic_query::{DynamicQueryCache, DynamicQueryDebounce};
use frecency::Frecency;
use ime_log::ImeCommitLog;
use kernel::helpers::*;
use kernel::hotkeys::*;
use kernel::query::*;
use kernel::state::{KernelState, SearchBackend};
use pipit_platform_windows::{
    GlobalHotkey, HotkeyCapture, HotkeyPlatform, HotkeyRegistrationError, hotkey_label,
    hotkey_label_for, index_cache,
};
use pipit_ui::{LauncherActivationHandle, LauncherHandle, LauncherWindow, UiEvent};
use settings::{AppSettings, DisplayMode};
use shell::adapters::*;
use slint::{Timer, TimerMode};

const SLINT_VERSION: &str = "1.19.1";
const STARTUP_APP_SCAN_LIMIT: usize = 2_000;
const STARTUP_FILE_SCAN_LIMIT: usize = 3_000;

/// Converts cache-restored app entries to UI hits. Icons stay empty so cached
/// results appear immediately; the fresh scan supplies icons afterwards.
fn cached_app_hits(apps: Vec<index_cache::CachedApp>) -> Vec<pipit_ui::FileHit> {
    apps.into_iter()
        .filter_map(|app| {
            let parsed = app
                .key
                .strip_prefix("app-")
                .and_then(|hex| u64::from_str_radix(hex, 16).ok())?;
            let key = parsed | (1_u64 << 63);
            Some(pipit_ui::FileHit {
                id: key,
                name: app.name,
                path: app.path,
                group: app.group,
                is_directory: false,
                is_app: true,
                icon: None,
            })
        })
        .collect()
}

/// Converts cache-restored file entries to UI hits (icons stay empty).
fn cached_file_hits(files: Vec<index_cache::CachedFile>) -> Vec<pipit_ui::FileHit> {
    files
        .into_iter()
        .map(|file| pipit_ui::FileHit {
            id: file.id,
            name: file.name,
            path: file.path,
            group: file.group,
            is_directory: file.is_directory,
            is_app: false,
            icon: None,
        })
        .collect()
}

struct BenchmarkProgress {
    target_samples: u32,
    completed_samples: u32,
    pending_injection_at: Option<Instant>,
    queries: Vec<&'static str>,
}

/// Shell state: runtime handles plus kernel domain state.
///
/// Handles (Slint view/activation handles, timers, global hotkeys, clipboard
/// watcher, benchmark/IME plumbing) stay in the shell. Domain fields live in
/// [`KernelState`]; `Deref`/`DerefMut` keep existing `state.<field>` access
/// working while kernel functions only ever receive `&KernelState` /
/// `&mut KernelState`.
pub(crate) struct AppState {
    core: KernelState,
    hotkey_guard: Option<GlobalHotkey>,
    hotkey_capture: Option<HotkeyCapture>,
    scope_hotkeys_guards: HashMap<String, GlobalHotkey>,
    activation_handle: LauncherActivationHandle,
    clipboard_watcher: Option<pipit_platform_windows::ClipboardWatcher>,
    started_at: Instant,
    ime_log: Option<ImeCommitLog>,
    ime_sequence: u64,
    recorder: Option<Rc<RefCell<Recorder>>>,
    benchmark: Option<BenchmarkProgress>,
    dynamic_query_timer: Option<Timer>,
    content_scan_timer: Option<Timer>,
    content_scan_pending: Option<(u64, String)>,
    last_theme_key: String,
    idle_reap_timer: Option<Timer>,
    update_phase: update::UpdatePhase,
    instance_guard: Option<pipit_platform_windows::PrimaryInstance>,
    #[cfg(target_os = "macos")]
    activation_observer: Option<pipit_platform_windows::ActivationObserver>,
}

impl std::ops::Deref for AppState {
    type Target = KernelState;

    fn deref(&self) -> &KernelState {
        &self.core
    }
}

impl std::ops::DerefMut for AppState {
    fn deref_mut(&mut self) -> &mut KernelState {
        &mut self.core
    }
}

/// Holds the activation handle once the UI exists. A second-instance wake
/// signal that arrives before the handle is stored is remembered as a pending
/// show request and delivered as soon as the handle becomes available.
struct ActivationSlot {
    handle: Option<LauncherActivationHandle>,
    pending_show: bool,
}

type SharedActivationSlot = Arc<Mutex<ActivationSlot>>;

fn acquire_primary_instance(
    activation_slot: &SharedActivationSlot,
) -> Result<pipit_platform_windows::InstanceAcquisition, String> {
    let slot = Arc::clone(activation_slot);
    pipit_platform_windows::acquire_single_instance(move || {
        let mut slot = match slot.lock() {
            Ok(slot) => slot,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(activation) = slot.handle.clone() {
            drop(slot);
            activation.show();
        } else {
            slot.pending_show = true;
        }
    })
}

fn main() -> ExitCode {
    // CLI-only subcommands install the panic hook but never record a launch,
    // so `pipit logs export` cannot modify the logs directory.
    let cli_only = matches!(
        env::args_os()
            .nth(1)
            .as_deref()
            .and_then(|argument| argument.to_str()),
        Some("logs" | "plugin" | "update")
    );
    crash_log::install(!cli_only);
    let main_started_at = Instant::now();
    match run(main_started_at) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if let Some(code) = update_cli_exit_code(error.as_ref()) {
                return ExitCode::from(code);
            }
            eprintln!("pipit: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(main_started_at: Instant) -> Result<(), Box<dyn Error>> {
    shell::host::install();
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
        ParseOutcome::Update(subcmd) => {
            return run_update_cli(subcmd);
        }
        ParseOutcome::Logs(subcmd) => {
            return run_logs_cli(subcmd);
        }
        ParseOutcome::Run(cli) => cli,
    };

    crash_log::log_event(
        "start",
        &format!(
            "version={} os={} arch={} pid={}",
            env!("CARGO_PKG_VERSION"),
            env::consts::OS,
            env::consts::ARCH,
            std::process::id()
        ),
    );

    let recorder = create_recorder(&cli)?;
    let benchmark_queries = recorder
        .as_ref()
        .map(|_| benchmark::benchmark_queries(cli.real_catalog_benchmark));
    if let (Some(recorder), Some(queries)) = (&recorder, &benchmark_queries) {
        recorder.borrow_mut().set_query_schedule(queries);
    }
    let demo_mode = cli.items > 0 || cli.benchmark_dir.is_some();

    // Acquire the single-instance guard before creating the UI so a staged
    // update can be applied and relaunched without racing a running instance.
    let wants_single_instance =
        !demo_mode && cli.auto_close_ms.is_none() && cli.initial_query.is_none();
    let activation_slot: SharedActivationSlot = Arc::new(Mutex::new(ActivationSlot {
        handle: None,
        pending_show: false,
    }));
    let mut instance_guard = if wants_single_instance {
        match acquire_primary_instance(&activation_slot) {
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
        quicklinks::QuickLinks::load().ensure_file_exists();
        let _ = file_index::ensure_folders_file();
        shell::events::update::cleanup_startup_backups();
    }

    if instance_guard.is_some()
        && !demo_mode
        && recorder.is_none()
        && cli.auto_close_ms.is_none()
        && cli.initial_query.is_none()
        && !cli.real_catalog_benchmark
        && update::updates_enabled()
    {
        match shell::events::update::apply_startup_update() {
            Ok(Some(_)) => {
                // The staged files are installed. Relaunch the replaced
                // executable after releasing the guard so the new version
                // becomes the primary instance.
                instance_guard = None;
                match shell::events::update::relaunch_current_exe() {
                    Ok(()) => return Ok(()),
                    Err(error) => {
                        // The update is installed on disk; keep starting this
                        // process if the replacement cannot be launched.
                        match acquire_primary_instance(&activation_slot) {
                            Ok(pipit_platform_windows::InstanceAcquisition::Primary(guard)) => {
                                instance_guard = Some(guard);
                            }
                            Ok(pipit_platform_windows::InstanceAcquisition::AlreadyRunning) => {
                                if let Err(error) =
                                    pipit_platform_windows::signal_existing_instance()
                                {
                                    eprintln!("pipit: unable to wake existing instance: {error}");
                                }
                                return Ok(());
                            }
                            Err(error) => {
                                eprintln!("pipit: single-instance guard unavailable: {error}");
                            }
                        }
                        eprintln!("pipit: update installed but relaunch failed: {error}");
                    }
                }
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("pipit: unable to apply staged update: {error}");
            }
        }
    }

    // Only the primary GUI instance clears staged clipboard images left by a
    // previous run; CLI, demo, benchmark, and second-instance runs must never
    // delete files a running instance is still showing.
    if instance_guard.is_some() {
        shell::adapters::spawn_clipboard_image_cleanup();
    }

    let initial_update_phase = update::UpdatePhase::initial();
    let frecency = Frecency::load_from(
        pipit_platform_windows::paths::current().map(|paths| paths.frecency_file()),
    );
    let search_history = search_history::SearchHistory::load();
    let settings = if demo_mode {
        AppSettings::default()
    } else {
        AppSettings::load()
    };
    record_memory(&recorder, "before_backend")?;

    let view = if demo_mode {
        LauncherWindow::new()?
    } else {
        LauncherWindow::new_product()?
    };
    {
        let activation = view.activation_handle();
        let mut slot = match activation_slot.lock() {
            Ok(slot) => slot,
            Err(poisoned) => poisoned.into_inner(),
        };
        slot.handle = Some(activation.clone());
        if slot.pending_show {
            slot.pending_show = false;
            drop(slot);
            activation.show();
        }
    }
    view.set_app_version(env!("CARGO_PKG_VERSION"));
    view.apply_update_state(&initial_update_phase.ui_snapshot());
    let bundled_warning = if demo_mode {
        None
    } else {
        let report = bundled_plugins::sync_bundled_plugins_with_settings(&settings);
        let warning = report.warning_message();
        if let Some(warning) = &warning {
            eprintln!("pipit: {warning}");
        }
        warning
    };
    let mut installed_plugins = if demo_mode {
        Vec::new()
    } else {
        plugin_packages::load_installed()
    };
    if !demo_mode {
        for (id, _name, issues) in
            plugin_packages::disable_plugins_missing_permissions(&mut installed_plugins)
        {
            eprintln!(
                "pipit: plugin {id} disabled for missing permission: {}",
                issues.join("; ")
            );
        }
    }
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
    let (backend, mut rows, mut current_results, initial_status) = if cli.real_catalog_benchmark {
        let dataset_started_at = Instant::now();
        let target = cli.catalog_items.unwrap_or(benchmark::REAL_CATALOG_TARGET);
        let (catalog, summary) = benchmark::build_real_catalog(target);
        record_startup(&recorder, "catalog_dataset_loaded", dataset_started_at);
        if let Some(recorder) = &recorder {
            recorder.borrow_mut().set_dataset_summary(summary);
        }
        let status = format!(
            "{} 条真实目录基准数据 · {} 窗口",
            summary.total, summary.real_windows
        );
        let results = catalog.home_suggestions_with_settings(&frecency, &settings);
        let rows = rows_for_results(&results, "", settings.suggestions.limit);
        (
            SearchBackend::Commands(Box::new(catalog)),
            rows,
            results,
            status,
        )
    } else if demo_mode {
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
        hotkey_guard: None,
        hotkey_capture: None,
        scope_hotkeys_guards: HashMap::new(),
        activation_handle,
        clipboard_watcher: None,
        started_at: main_started_at,
        ime_log,
        ime_sequence: 0,
        recorder: recorder.clone(),
        benchmark: recorder.as_ref().map(|_| BenchmarkProgress {
            target_samples: cli.samples,
            completed_samples: 0,
            pending_injection_at: None,
            queries: benchmark_queries.clone().unwrap_or_default(),
        }),
        dynamic_query_timer: None,
        content_scan_timer: None,
        content_scan_pending: None,
        last_theme_key: String::new(),
        idle_reap_timer: None,
        update_phase: initial_update_phase,
        instance_guard: None,
        #[cfg(target_os = "macos")]
        activation_observer: None,
        core: KernelState {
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
            hotkey_warning: None,
            content_generation: Arc::new(AtomicU64::new(0)),
            content_cancel: Arc::new(AtomicBool::new(false)),
            clipboard_entries: Vec::new(),
            clipboard_sequence: 0,
            clipboard_persist: false,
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
            inline_query: Default::default(),
            full_results_query: initial_query_key,
            full_results_scope: String::new(),
            content_hit_count: 0,
            content_hits: Vec::new(),
            last_file_refresh: None,
            file_refresh_in_flight: Arc::new(AtomicBool::new(false)),
            last_app_refresh: None,
            app_refresh_in_flight: Arc::new(AtomicBool::new(false)),
            volatile_refresh_in_flight: Arc::new(AtomicBool::new(false)),
        },
    }));

    let weak_view = view.downgrade();
    let handler_state = Rc::clone(&state);
    view.set_event_handler(move |event| {
        handle_ui_event(&weak_view, &handler_state, event);
    });
    ensure_idle_reap_timer(&state);

    state.borrow_mut().instance_guard = instance_guard;

    // On macOS, clicking the Dock icon or reopening the bundle sends an
    // activation/reopen event that winit does not forward. Reveal a hidden
    // launcher instead of leaving an unreachable resident process. The first
    // launch activation is ignored for `--hidden` starts so autostart stays
    // hidden until the user actually activates the app again.
    #[cfg(target_os = "macos")]
    if wants_single_instance {
        let armed = Arc::new(AtomicBool::new(!cli.hidden));
        let slot = Arc::clone(&activation_slot);
        let callback_armed = Arc::clone(&armed);
        match pipit_platform_windows::observe_app_activation(move || {
            if !callback_armed.load(Ordering::Relaxed) {
                return;
            }
            let slot = match slot.lock() {
                Ok(slot) => slot,
                Err(poisoned) => poisoned.into_inner(),
            };
            if let Some(activation) = slot.handle.clone() {
                drop(slot);
                activation.show_if_hidden();
            }
        }) {
            Ok(observer) => state.borrow_mut().activation_observer = Some(observer),
            Err(error) => {
                eprintln!("pipit: unable to observe app activation: {error}")
            }
        }
        if cli.hidden {
            let armed = Arc::clone(&armed);
            slint::Timer::single_shot(Duration::from_millis(800), move || {
                armed.store(true, Ordering::Relaxed);
            });
        }
    }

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

    let mut hotkey_unavailable = false;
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
                #[cfg(target_os = "macos")]
                view.set_tray_tooltip(&format!("Pipit · {}", hotkey.shortcut()));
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
                crash_log::log_event(
                    "hotkey.register_failed",
                    &format!("code={}", crash_log::hotkey_error_code(&error)),
                );
                let message = error.user_message(platform, &desired_label);
                hotkey_unavailable = true;
                eprintln!("pipit: global hotkey unavailable: {message}");
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.hotkey_guard = None;
                    state_ref.hotkey_warning = Some(message);
                    state_ref.status_hint = "热键不可用 · 仅窗口模式".to_owned();
                }
                view.set_status("热键不可用 · 仅窗口模式");
                #[cfg(target_os = "macos")]
                view.set_tray_tooltip("Pipit · 热键不可用 · 仅窗口模式");
            }
        }
        let _ = rebuild_scopes_and_hotkeys(&state, true);
    }

    if !demo_mode {
        let status = if cfg!(target_os = "macos") && hotkey_unavailable {
            "热键不可用 · 仅窗口模式".to_owned()
        } else {
            "启动中 · 正在载入应用和文件".to_owned()
        };
        state.borrow_mut().status_hint = status.clone();
        view.set_status(&status);
    }

    if !demo_mode {
        let (scan_apps, scan_files, file_in_flight, app_in_flight) = {
            let mut s = state.borrow_mut();
            // Only scan hot sources at startup. Deep sources (files/content,
            // processes, plugin scans) stay unloaded until their tab or an
            // explicit query needs them.
            let scan_apps = s.settings.plugins.apps
                && s.settings
                    .default_search_enabled(crate::settings::DEFAULT_SEARCH_SOURCE_APPS);
            let scan_files = s.settings.plugins.files
                && s.settings
                    .default_search_enabled(crate::settings::DEFAULT_SEARCH_SOURCE_FILES);
            let now = Instant::now();
            if scan_apps {
                s.last_app_refresh = Some(now);
                s.app_refresh_in_flight.store(true, Ordering::Relaxed);
            }
            if scan_files {
                s.last_file_refresh = Some(now);
                s.file_refresh_in_flight.store(true, Ordering::Relaxed);
            }
            (
                scan_apps,
                scan_files,
                Arc::clone(&s.file_refresh_in_flight),
                Arc::clone(&s.app_refresh_in_flight),
            )
        };
        let files_handle = view.files_handle();
        if let Err(error) = std::thread::Builder::new()
            .name("pipit-file-index".to_owned())
            .spawn(move || {
                // Keep a stray panic in app/file/icon scanning from taking the
                // launcher down and always finish the UI refresh instead of
                // leaving the app index stuck in "loading".
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    // Bounded, short-TTL index cache: report a fresh cached
                    // snapshot first so results appear immediately, then run
                    // the real scans and refresh the cache on success.
                    let now = SystemTime::now();
                    let cache = index_cache::IndexCache::current();
                    let home = file_index::profile_dir();
                    let apps_key =
                        index_cache::invalidation_key(home.as_deref(), &[], STARTUP_APP_SCAN_LIMIT);
                    let files_key = index_cache::invalidation_key(
                        home.as_deref(),
                        &file_index::search_roots(),
                        STARTUP_FILE_SCAN_LIMIT,
                    );
                    if scan_apps
                        && let Some(cached) = cache
                            .as_ref()
                            .and_then(|cache| cache.load_apps(&apps_key, now))
                    {
                        files_handle.report(cached_app_hits(cached));
                    }
                    if scan_files
                        && let Some(cached) = cache
                            .as_ref()
                            .and_then(|cache| cache.load_files(&files_key, now))
                    {
                        files_handle.report(cached_file_hits(cached));
                    }

                    if scan_apps {
                        let mut cache_entries = Vec::new();
                        let apps =
                            pipit_platform_windows::scan_installed_apps(STARTUP_APP_SCAN_LIMIT)
                                .into_iter()
                                .enumerate()
                                .filter_map(|(index, app)| {
                                    let parsed = app
                                        .key
                                        .strip_prefix("app-")
                                        .and_then(|hex| u64::from_str_radix(hex, 16).ok())?;
                                    let key = parsed | (1_u64 << 63);
                                    let path = app.path.to_string_lossy().into_owned();
                                    cache_entries.push(index_cache::CachedApp {
                                        key: app.key.clone(),
                                        name: app.name.clone(),
                                        path: path.clone(),
                                        group: app.group.clone(),
                                    });
                                    Some(pipit_ui::FileHit {
                                        id: key,
                                        name: app.name,
                                        path,
                                        group: app.group,
                                        is_directory: false,
                                        is_app: true,
                                        icon: (index
                                            < if cfg!(target_os = "macos") { 512 } else { 64 })
                                        .then(|| icon_from_path(&app.path, key))
                                        .flatten(),
                                    })
                                })
                                .collect::<Vec<_>>();
                        if !cache_entries.is_empty()
                            && let Some(cache) = &cache
                        {
                            let _ = cache.store_apps(&apps_key, &cache_entries, SystemTime::now());
                        }
                        files_handle.report(apps);
                    }

                    if scan_files {
                        let scanned = file_index::scan_common_files(STARTUP_FILE_SCAN_LIMIT);
                        if let Some(cache) = &cache {
                            let entries = scanned
                                .iter()
                                .map(|file| index_cache::CachedFile {
                                    id: file.id,
                                    name: file.name.clone(),
                                    path: file.path.to_string_lossy().into_owned(),
                                    group: file.group.clone(),
                                    is_directory: file.is_directory,
                                })
                                .collect::<Vec<_>>();
                            if !entries.is_empty() {
                                let _ = cache.store_files(&files_key, &entries, SystemTime::now());
                            }
                        }
                        let files = scanned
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
                    }
                }));
                if outcome.is_err() {
                    eprintln!("pipit: background file index failed");
                }
                file_in_flight.store(false, Ordering::Relaxed);
                app_in_flight.store(false, Ordering::Relaxed);
                files_handle.report_finished();
            })
        {
            let s = state.borrow();
            s.file_refresh_in_flight.store(false, Ordering::Relaxed);
            s.app_refresh_in_flight.store(false, Ordering::Relaxed);
            eprintln!("pipit: unable to start background file index: {error}");
        }
    }

    // A hidden autostart with no working global hotkey would leave no way back
    // into the launcher; reveal the window instead of staying unreachable.
    let reveal_hotkey_fallback = cfg!(target_os = "macos") && hotkey_unavailable;
    if cli.hidden && !demo_mode && !reveal_hotkey_fallback {
        record_memory(&recorder, "before_hidden_loop")?;
    } else {
        record_memory(&recorder, "before_show")?;
        if reveal_hotkey_fallback {
            view.show()?;
            view.show_and_focus();
        } else {
            view.show()?;
        }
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

    if !demo_mode
        && recorder.is_none()
        && cli.auto_close_ms.is_none()
        && cli.initial_query.is_none()
        && !cli.real_catalog_benchmark
        && update::update_check_enabled()
    {
        shell::events::update::maybe_start_auto_check(&view.downgrade(), &state);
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
        s.flush_debounced_state();
        s.hotkey_guard.take();
        s.scope_hotkeys_guards.clear();
        s.idle_reap_timer.take();
        s.plugin_service.shutdown();
    }
    // Clipboard images are session-only: clear the staged directory on exit.
    pipit_platform_windows::clipboard_image::clear_staged_images();

    if let Some(recorder) = &recorder {
        recorder.borrow_mut().record_memory("after_event_loop")?;
    }
    let runtime_error = state.borrow_mut().runtime_error.take();

    let exit_reason = if runtime_error.is_some() {
        "error"
    } else if crash_log::confirmed_quit() {
        "confirm_quit"
    } else {
        "tray_quit"
    };
    crash_log::log_event("exit", &format!("reason={exit_reason}"));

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

/// Marker error used by `pipit update check` to exit with code 2 when a newer
/// release is available. It prints no extra message.
#[derive(Debug)]
struct UpdateAvailableExit;

impl std::fmt::Display for UpdateAvailableExit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("update available")
    }
}

impl Error for UpdateAvailableExit {}

/// `pipit update check` signals "update available" with exit code 2 without
/// printing an error line; all other errors keep exit code 1.
fn update_cli_exit_code(error: &(dyn Error + 'static)) -> Option<u8> {
    error.downcast_ref::<UpdateAvailableExit>().map(|_| 2)
}

const UPDATE_INSTALL_BUSY_MESSAGE: &str =
    "检测到 Pipit 正在运行，请先退出 Pipit 后再执行 `pipit update install`。";

fn update_install_guard_from_acquisition(
    result: Result<pipit_platform_windows::InstanceAcquisition, String>,
) -> Result<pipit_platform_windows::PrimaryInstance, String> {
    match result {
        Ok(pipit_platform_windows::InstanceAcquisition::Primary(guard)) => Ok(guard),
        Ok(pipit_platform_windows::InstanceAcquisition::AlreadyRunning) => {
            Err(UPDATE_INSTALL_BUSY_MESSAGE.to_owned())
        }
        Err(error) => Err(format!(
            "无法确认 Pipit 是否正在运行（{error}），请先退出 Pipit 后再执行 `pipit update install`。"
        )),
    }
}

/// `pipit update install` replaces the running executables on disk, so it must
/// not run while the GUI owns the single-instance guard.
fn acquire_update_install_guard() -> Result<pipit_platform_windows::PrimaryInstance, String> {
    update_install_guard_from_acquisition(pipit_platform_windows::acquire_single_instance(|| {}))
}

fn run_update_cli(subcmd: UpdateSubcommand) -> Result<(), Box<dyn Error>> {
    if !update::update_check_enabled() {
        return Err(invalid_input(
            "自动更新暂不可用，请到 GitHub Releases 下载安装程序".to_owned(),
        )
        .into());
    }
    if matches!(subcmd, UpdateSubcommand::Install) && !update::updates_enabled() {
        return Err(invalid_input(
            "macOS 暂不支持应用内自动安装更新，请到 GitHub Releases 下载 DMG 安装包".to_owned(),
        )
        .into());
    }
    let install_dir = env::current_exe()
        .ok()
        .and_then(|executable| executable.parent().map(std::path::Path::to_path_buf))
        .ok_or_else(|| invalid_input("无法确定 Pipit 安装目录".to_owned()))?;
    // Hold the single-instance guard for the whole install so a GUI cannot
    // start concurrently, and refuse when a GUI instance already exists.
    let _instance_guard = if matches!(subcmd, UpdateSubcommand::Install) {
        Some(acquire_update_install_guard().map_err(invalid_input)?)
    } else {
        None
    };
    match update::run_update_cli(subcmd, &install_dir, env!("CARGO_PKG_VERSION"))
        .map_err(invalid_input)?
    {
        update::UpdateCommandOutcome::UpdateAvailable => Err(Box::new(UpdateAvailableExit)),
        update::UpdateCommandOutcome::UpToDate | update::UpdateCommandOutcome::Installed => Ok(()),
    }
}

fn run_logs_cli(subcmd: LogsSubcommand) -> Result<(), Box<dyn Error>> {
    match subcmd {
        LogsSubcommand::Export { out } => run_logs_export(out.as_deref()),
    }
}

/// `pipit logs export [--out <PATH>]`: packs the whitelisted text logs under
/// `logs_dir()` into one text file. Never reads the OS crash-dump directory and
/// never modifies or removes anything inside the logs directory.
fn run_logs_export(out: Option<&str>) -> Result<(), Box<dyn Error>> {
    let logs_dir = pipit_platform_windows::paths::current()
        .map(|paths| paths.logs_dir())
        .ok_or_else(|| invalid_input("无法确定 Pipit 日志目录".to_owned()))?;
    let cwd =
        env::current_dir().map_err(|error| invalid_input(format!("无法确定当前目录：{error}")))?;
    let now = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let offset = pipit_platform_windows::local_utc_offset_minutes();
    let dest = pipit_platform_windows::logs::resolve_export_destination(
        out,
        &cwd,
        &pipit_platform_windows::logs::file_stamp(now, offset),
    )
    .map_err(invalid_input)?;
    let header = format!(
        "pipit logs export {} {}",
        env!("CARGO_PKG_VERSION"),
        pipit_platform_windows::logs::format_timestamp(now, offset)
    );
    let summary =
        pipit_platform_windows::logs::export(&logs_dir, &dest, &header).map_err(invalid_input)?;
    println!(
        "{} ({} files, {} bytes)",
        dest.display(),
        summary.files,
        summary.bytes
    );
    Ok(())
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
    _hidden: Rc<Timer>,
}

#[derive(Clone, Copy)]
struct BenchmarkDelays {
    idle_ms: u64,
    hidden_idle_ms: u64,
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
    let hidden_timer = Rc::new(Timer::default());

    let weak_view = view.downgrade();
    let visible_state = Rc::clone(state);
    let visible_recorder = Rc::clone(&recorder);
    let warmup_for_visible = Rc::clone(&warmup_timer);
    let idle_for_visible = Rc::clone(&idle_timer);
    let update_for_idle = Rc::clone(&update_timer);
    let hidden_for_visible = Rc::clone(&hidden_timer);
    let delays = BenchmarkDelays {
        idle_ms: cli.idle_ms,
        hidden_idle_ms: cli.hidden_idle_ms,
    };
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
                    Rc::clone(&hidden_for_visible),
                    delays,
                ),
            );
        },
    );

    BenchmarkTimers {
        _visible: visible_timer,
        _warmup: warmup_timer,
        _idle: idle_timer,
        _update: update_timer,
        _hidden: hidden_timer,
    }
}

fn warmup_callback(
    weak_view: LauncherHandle,
    state: Rc<RefCell<AppState>>,
    recorder: Rc<RefCell<Recorder>>,
    update_timer: Rc<Timer>,
    idle_timer: Rc<Timer>,
    hidden_timer: Rc<Timer>,
    delays: BenchmarkDelays,
) -> impl FnMut() + 'static {
    let mut payload = Some((
        weak_view,
        state,
        recorder,
        update_timer,
        idle_timer,
        hidden_timer,
        delays,
    ));
    move || {
        let Some((weak_view, state, recorder, update_timer, idle_timer, hidden_timer, delays)) =
            payload.take()
        else {
            return;
        };
        if let Err(error) = recorder.borrow_mut().record_memory("visible_warm") {
            state.borrow_mut().runtime_error = Some(error);
            let _ = slint::quit_event_loop();
            return;
        }
        idle_timer.start(
            TimerMode::SingleShot,
            Duration::from_millis(delays.idle_ms.max(1)),
            idle_callback(
                weak_view,
                state,
                recorder,
                update_timer,
                hidden_timer,
                delays,
            ),
        );
    }
}

fn idle_callback(
    weak_view: LauncherHandle,
    state: Rc<RefCell<AppState>>,
    recorder: Rc<RefCell<Recorder>>,
    update_timer: Rc<Timer>,
    hidden_timer: Rc<Timer>,
    delays: BenchmarkDelays,
) -> impl FnMut() + 'static {
    let mut payload = Some((
        weak_view,
        state,
        recorder,
        update_timer,
        hidden_timer,
        delays,
    ));
    move || {
        let Some((weak_view, state, recorder, update_timer, hidden_timer, delays)) = payload.take()
        else {
            return;
        };
        if let Err(error) = recorder.borrow_mut().record_memory("visible_idle_end") {
            state.borrow_mut().runtime_error = Some(error);
            let _ = slint::quit_event_loop();
            return;
        }
        start_query_sweep(
            weak_view,
            state,
            recorder,
            update_timer,
            hidden_timer,
            delays,
        );
    }
}

fn start_query_sweep(
    weak_view: LauncherHandle,
    state: Rc<RefCell<AppState>>,
    recorder: Rc<RefCell<Recorder>>,
    update_timer: Rc<Timer>,
    hidden_timer: Rc<Timer>,
    delays: BenchmarkDelays,
) {
    let weak_update_timer = Rc::downgrade(&update_timer);
    let timer_view = weak_view.clone();
    let timer_state = Rc::clone(&state);
    let timer_recorder = Rc::clone(&recorder);
    let timer_hidden = Rc::clone(&hidden_timer);

    update_timer.start(TimerMode::Repeated, Duration::from_millis(4), move || {
        let Some(view) = timer_view.upgrade() else {
            return;
        };
        let (query, target) = {
            let mut state = timer_state.borrow_mut();
            let Some(progress) = state.benchmark.as_mut() else {
                return;
            };
            if progress.completed_samples >= progress.target_samples || progress.queries.is_empty()
            {
                (None, progress.target_samples)
            } else {
                let query =
                    progress.queries[progress.completed_samples as usize % progress.queries.len()];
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
        if delays.hidden_idle_ms == 0 {
            let _ = slint::quit_event_loop();
            return;
        }
        let hidden_recorder = Rc::clone(&timer_recorder);
        let hidden_state = Rc::clone(&timer_state);
        timer_hidden.start(
            TimerMode::SingleShot,
            Duration::from_millis(delays.hidden_idle_ms),
            move || {
                if let Err(error) = hidden_recorder
                    .borrow_mut()
                    .record_memory("hidden_idle_end")
                {
                    hidden_state.borrow_mut().runtime_error = Some(error);
                }
                let _ = slint::quit_event_loop();
            },
        );
    });
}

fn handle_ui_event(weak_view: &LauncherHandle, state: &Rc<RefCell<AppState>>, event: UiEvent) {
    shell::events::handle_ui_event(weak_view, state, event);
}

#[cfg(test)]
mod tests {
    use super::{
        UpdateAvailableExit, cached_app_hits, cached_file_hits, index_cache, update_cli_exit_code,
        update_install_guard_from_acquisition,
    };
    use crate::kernel::helpers::invalid_input;

    #[test]
    fn cached_index_entries_map_to_ui_hits() {
        let apps = cached_app_hits(vec![
            index_cache::CachedApp {
                key: "app-1a2b".to_owned(),
                name: "Notes".to_owned(),
                path: "C:\\Tools\\notes.exe".to_owned(),
                group: "应用".to_owned(),
            },
            index_cache::CachedApp {
                key: "not-an-app-key".to_owned(),
                name: "Bad".to_owned(),
                path: "C:\\bad.exe".to_owned(),
                group: "应用".to_owned(),
            },
        ]);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].id, 0x1a2b | (1_u64 << 63));
        assert!(apps[0].is_app && apps[0].icon.is_none());
        assert_eq!(apps[0].path, "C:\\Tools\\notes.exe");

        let files = cached_file_hits(vec![index_cache::CachedFile {
            id: 7,
            name: "Report".to_owned(),
            path: "C:\\Docs\\Report.pdf".to_owned(),
            group: "Documents".to_owned(),
            is_directory: false,
        }]);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].id, 7);
        assert!(!files[0].is_app && files[0].icon.is_none());
        assert_eq!(files[0].path, "C:\\Docs\\Report.pdf");
    }

    #[test]
    fn update_check_exit_code_is_isolated_from_regular_errors() {
        let available: Box<dyn std::error::Error> = Box::new(UpdateAvailableExit);
        assert_eq!(update_cli_exit_code(available.as_ref()), Some(2));
        let other: Box<dyn std::error::Error> = Box::new(invalid_input("bad".to_owned()));
        assert_eq!(update_cli_exit_code(other.as_ref()), None);
    }

    #[test]
    fn update_install_refuses_when_an_instance_is_running() {
        let error = match update_install_guard_from_acquisition(Ok(
            pipit_platform_windows::InstanceAcquisition::AlreadyRunning,
        )) {
            Ok(_) => panic!("install must be refused while a GUI instance is running"),
            Err(error) => error,
        };
        assert!(
            error.contains("正在运行") && error.contains("退出 Pipit"),
            "{error}"
        );

        let error = match update_install_guard_from_acquisition(Err("mutex".to_owned())) {
            Ok(_) => panic!("install must be refused when the guard cannot be acquired"),
            Err(error) => error,
        };
        assert!(error.contains("退出 Pipit"), "{error}");
    }
}
