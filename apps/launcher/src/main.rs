mod benchmark;
mod calculator;
mod cli;
mod commands;
mod content_search;
mod demo_data;
mod file_index;
mod frecency;
mod ime_log;
mod perf_monitor;
mod plugin_packages;
mod plugins;
mod qrcode_view;
mod quicklinks;
mod scopes;
mod search_history;
mod search_text;
mod settings;
mod theme;
mod transform_tools;
mod units;
mod windows_metrics;

use std::{
    cell::RefCell,
    env,
    error::Error,
    path::PathBuf,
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
use frecency::Frecency;
use ime_log::{ImeCommitLog, ImeCommitRecord};
use pipit_platform_windows::{GlobalHotkey, GlobalHotkeySet, HotkeySpec};
use pipit_ui::{
    LauncherActivationHandle, LauncherHandle, LauncherItem, LauncherWindow,
    SettingsInstalledPluginItem, SettingsPluginItem, SettingsPluginSettingItem,
    SettingsQuickLinkItem, SettingsScopeItem, SettingsSnapshot, SettingsSuggestionsState,
    SettingsThemeItem, SettingsWebSearchState, UiAction, UiEvent,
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
    action_options: Vec<ActionOption>,
    query: String,
    active_tool: Option<ToolQueryContext>,
    selected_key: Option<u64>,
    status_hint: String,
    frecency: Frecency,
    search_history: search_history::SearchHistory,
    settings: AppSettings,
    perf: perf_monitor::PerfMonitor,
    hotkey_guard: Option<GlobalHotkey>,
    scope_hotkeys_guard: Option<GlobalHotkeySet>,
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
    let frecency = Frecency::load();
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
    view.set_single_click_open(settings.single_click_open);
    view.set_hide_on_focus_lost(settings.hide_on_focus_lost);
    view.set_compact_mode(settings.display_mode == DisplayMode::Compact);
    {
        let installed = plugin_packages::load_installed();
        let palette = theme::resolve_theme(
            settings.color_mode,
            settings.liquid_glass,
            &settings.active_theme,
            &installed,
            pipit_platform_windows::system_uses_light_theme(),
        );
        view.apply_theme(&palette);
    }
    record_startup(&recorder, "component_created", main_started_at);
    record_memory(&recorder, "after_component_created")?;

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
        catalog.set_installed_plugins(plugin_packages::load_installed());
        let results = catalog.home_suggestions_with_settings(&frecency, &settings);
        let rows = rows_for_results(&results, "", settings.suggestions.limit);
        (
            SearchBackend::Commands(Box::new(catalog)),
            rows,
            results,
            format!("{} 唤起 · Esc 隐藏", settings.hotkey.label()),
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
    let initial_scopes =
        scopes::ScopeRegistry::build(&plugin_packages::load_installed(), &settings);
    let state = Rc::new(RefCell::new(AppState {
        backend,
        current_results: current_results.clone(),
        full_results: current_results,
        scope_registry: initial_scopes,
        active_scope_id: "all".to_owned(),
        action_options: Vec::new(),
        query: initial_query,
        active_tool: None,
        selected_key: initial_selection,
        status_hint: initial_status,
        frecency,
        search_history,
        settings,
        perf: perf_monitor::PerfMonitor::new(),
        hotkey_guard: None,
        scope_hotkeys_guard: None,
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
    }));

    let weak_view = view.downgrade();
    let handler_state = Rc::clone(&state);
    view.set_event_handler(move |event| {
        handle_ui_event(&weak_view, &handler_state, event);
    });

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
        let has_store = !pipit_platform_windows::load_clipboard_store().is_empty();
        if want_clipboard || has_store {
            let persist = want_persist || has_store;
            state.borrow_mut().settings.plugins.clipboard = true;
            state.borrow_mut().settings.plugins.clipboard_persist = persist;
            enable_clipboard(&view, &state, persist, false);
        }
    }

    if !demo_mode && cli.auto_close_ms.is_none() && cli.initial_query.is_none() {
        let desired_hotkey = state.borrow().settings.hotkey;
        let activation = view.activation_handle();
        let registration =
            pipit_platform_windows::register_spec(desired_hotkey, move || activation.toggle())
                .or_else(|first_err| {
                    if desired_hotkey == HotkeySpec::default_alt_space() {
                        let activation = view.activation_handle();
                        pipit_platform_windows::register_spec(
                            HotkeySpec::fallback_ctrl_alt_space(),
                            move || activation.toggle(),
                        )
                    } else {
                        Err(first_err)
                    }
                });
        match registration {
            Ok(hotkey) => {
                let status = format!("{} 唤起 · Esc 隐藏", hotkey.shortcut());
                let mut state_ref = state.borrow_mut();
                state_ref.settings.hotkey = hotkey.spec();
                state_ref.status_hint = status.clone();
                state_ref.hotkey_guard = Some(hotkey);
                drop(state_ref);
                view.set_status(&status);
            }
            Err(error) => {
                eprintln!("pipit: global hotkey unavailable: {error}");
                let status = "热键不可用 · 仅窗口模式".to_owned();
                state.borrow_mut().status_hint = status.clone();
                view.set_status(&status);
            }
        }
        for (id, warn) in rebuild_scopes_and_hotkeys(&state, true) {
            eprintln!("pipit: scope hotkey `{id}` warning: {warn}");
        }
    }

    if !demo_mode {
        state.borrow_mut().status_hint = "启动中 · 正在载入应用和文件".to_owned();
        view.set_status("启动中 · 正在载入应用和文件");
    }

    if !demo_mode {
        let files_handle = view.files_handle();
        if let Err(error) = std::thread::Builder::new()
            .name("pipit-file-index".to_owned())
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
                            icon: (index < 120)
                                .then(|| icon_from_path(&app.path, key))
                                .flatten(),
                        })
                    })
                    .collect::<Vec<_>>();
                files_handle.report(apps);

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
                        icon: (index < 80)
                            .then(|| icon_from_path(&file.path, file.id))
                            .flatten(),
                    })
                    .collect::<Vec<_>>();
                files_handle.report(files);
                files_handle.report_finished();
                let windows = pipit_platform_windows::list_windows(500)
                    .into_iter()
                    .map(|window| pipit_ui::WindowHit {
                        hwnd: window.hwnd,
                        title: window.title,
                        process_name: window.process_name,
                    })
                    .collect::<Vec<_>>();
                files_handle.report_windows(windows);
                let processes = pipit_processes::list(300)
                    .into_iter()
                    .map(|process| pipit_ui::ProcessHit {
                        pid: process.pid,
                        name: process.name,
                    })
                    .collect::<Vec<_>>();
                files_handle.report_processes(processes);
            })
        {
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
        s.scope_hotkeys_guard.take();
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
            let mut state = state.borrow_mut();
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
            let is_content = explicit_content.is_some() || resolved.scope_id == "content";
            if is_content {
                let needle = explicit_content.unwrap_or_else(|| resolved.effective_query.clone());
                let next_gen = state.content_generation.fetch_add(1, Ordering::Relaxed) + 1;
                let cancel_flag = Arc::new(AtomicBool::new(false));
                state.content_cancel = Arc::clone(&cancel_flag);
                let placeholder = content_search_placeholder(&needle);
                let rows = vec![placeholder.item.clone()];
                let selected_key = Some(placeholder.item.id);
                state.selected_key = selected_key;
                state.current_results = vec![placeholder];
                let primary_chips = state
                    .scope_registry
                    .primary_chips(&state.full_results, "content");
                let sub_chips = state
                    .scope_registry
                    .sub_scope_chips(&state.full_results, "content");
                let scope_placeholder = state
                    .scope_registry
                    .get("content")
                    .map_or(scopes::DEFAULT_PLACEHOLDER, |s| s.placeholder.as_str())
                    .to_owned();
                let active_label =
                    if state.active_scope_id == "content" || resolved.inline_triggered {
                        "文件内容".to_owned()
                    } else {
                        String::new()
                    };
                let too_short = needle.chars().count() < 2;
                let files_handle = view.files_handle();
                if !too_short {
                    let needle_owned = needle.clone();
                    let _ = std::thread::Builder::new()
                        .name("pipit-content-search".to_owned())
                        .spawn(move || {
                            let hits = content_search::search_content(&needle_owned, &cancel_flag)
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
            let backend_query = if resolved.scope_id == "clipboard" {
                format!("clip {}", resolved.effective_query)
            } else if resolved.scope_id == "processes" {
                format!("kill {}", resolved.effective_query)
            } else if resolved.inline_triggered {
                resolved.effective_query.clone()
            } else {
                text.clone()
            };
            let (all_rows, all_results) = search_backend(
                &state.backend,
                &state.frecency,
                &state.search_history,
                &state.settings,
                &backend_query,
            );
            let show_home = text.trim().is_empty() && state.active_scope_id == "all";
            let (rows, current_results, primary_chips, sub_chips, active_label, scope_placeholder) =
                if show_home {
                    (
                        all_rows,
                        all_results.clone(),
                        Vec::new(),
                        Vec::new(),
                        String::new(),
                        scopes::DEFAULT_PLACEHOLDER.to_owned(),
                    )
                } else {
                    let mut filtered = state
                        .scope_registry
                        .filter_results(&all_results, &resolved.scope_id);
                    let plugin_scoped = state
                        .scope_registry
                        .build_plugin_scope_results(&resolved.scope_id, &resolved.effective_query);
                    for (idx, mut res) in plugin_scoped.into_iter().enumerate() {
                        res.item.id = u64::MAX - 200 - idx as u64;
                        filtered.push(res);
                    }
                    let primary_chips = state
                        .scope_registry
                        .primary_chips(&all_results, &resolved.scope_id);
                    let sub_chips = state
                        .scope_registry
                        .sub_scope_chips(&all_results, &resolved.scope_id);
                    let scope_desc = state.scope_registry.get(&resolved.scope_id);
                    let active_label = if resolved.scope_id != "all" {
                        scope_desc.map_or_else(String::new, |s| s.label.clone())
                    } else {
                        String::new()
                    };
                    let scope_placeholder = scope_desc
                        .map_or(scopes::DEFAULT_PLACEHOLDER, |s| s.placeholder.as_str())
                        .to_owned();
                    let rows = rows_for_results(
                        &filtered,
                        &resolved.effective_query,
                        state.settings.suggestions.limit,
                    );
                    (
                        rows,
                        filtered,
                        primary_chips,
                        sub_chips,
                        active_label,
                        scope_placeholder,
                    )
                };
            let matched_rows = rows.iter().filter(|row| !row.is_header).count();
            // Always default selection to the first item when query changes so Enter opens it directly.
            let selected_key = first_selectable_key(&rows);
            state.selected_key = selected_key;
            state.full_results = all_results;
            state.current_results = current_results;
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
            state.borrow_mut().selected_key = Some(key);
        }
        UiEvent::RowActivated(key) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let (action, plugin_id, telemetry_id, tripped) = {
                let mut state = state.borrow_mut();
                state.selected_key = Some(key);
                let found = state
                    .current_results
                    .iter()
                    .find(|result| result.item.id == key)
                    .map(|result| {
                        (
                            result.action.clone(),
                            result.plugin_id.clone(),
                            result.telemetry_id.clone(),
                        )
                    });
                match found {
                    Some((act, pid, tid)) => {
                        let tripped = pid
                            .as_deref()
                            .is_some_and(|id| state.perf.is_plugin_tripped(id));
                        (Some(act), pid, tid, tripped)
                    }
                    None => (None, None, None, false),
                }
            };

            if tripped {
                view.set_status("该插件已触发熔断保护 · 请在「性能监控」中重置后重试");
                view.request_redraw();
                return;
            }

            if let Some(action) = action {
                let started = Instant::now();
                execute_action(action, &view, state, key);
                let elapsed = duration_micros(started.elapsed());
                // 第三方插件按 plugin_id 记；内置能力没有 plugin_id，
                // 按 telemetry_id 归类，否则性能面板里它们永远是 0。
                let telemetry_key = plugin_id.or(telemetry_id);
                if let Some(id) = telemetry_key {
                    state
                        .borrow_mut()
                        .perf
                        .record_plugin_call(&id, elapsed, true);
                }
            } else {
                view.set_status("演示数据项 · 不执行真实动作");
                view.request_redraw();
            }
        }
        UiEvent::ScopeSelected(scope_key) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            dismiss_active_tool(&view, state);
            let normalized = {
                let mut state_ref = state.borrow_mut();
                let target = state_ref.scope_registry.normalize_scope_id(&scope_key);
                // If an inline keyword triggered a scope and user clicked a chip, strip the keyword.
                let resolved = state_ref
                    .scope_registry
                    .parse_scoped_query(&state_ref.query, &state_ref.active_scope_id);
                if resolved.inline_triggered {
                    state_ref.query = resolved.effective_query;
                }
                state_ref.active_scope_id = target.clone();
                target
            };
            if normalized == "content" {
                let query = state.borrow().query.clone();
                handle_ui_event(
                    weak_view,
                    state,
                    UiEvent::QueryEdited {
                        text: query,
                        at: Instant::now(),
                    },
                );
            } else {
                state.borrow().content_cancel.store(true, Ordering::Relaxed);
                let query = state.borrow().query.clone();
                view.set_query(&query);
                refresh_current_view(&view, state);
            }
        }
        UiEvent::CycleScope(delta) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            dismiss_active_tool(&view, state);
            let next_scope = {
                let mut state_ref = state.borrow_mut();
                let next = state_ref
                    .scope_registry
                    .cycle_primary_scope(&state_ref.active_scope_id, delta as isize);
                state_ref.active_scope_id = next.clone();
                next
            };
            if next_scope == "content" {
                let query = state.borrow().query.clone();
                handle_ui_event(
                    weak_view,
                    state,
                    UiEvent::QueryEdited {
                        text: query,
                        at: Instant::now(),
                    },
                );
            } else {
                state.borrow().content_cancel.store(true, Ordering::Relaxed);
                refresh_current_view(&view, state);
            }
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
            let action = {
                let mut state = state.borrow_mut();
                state.selected_key = Some(key);
                state
                    .current_results
                    .iter()
                    .find(|result| result.item.id == key)
                    .map(|result| result.action.clone())
            };
            if let Some(action) = action {
                execute_secondary_action(action, &view, state, key);
            } else {
                view.set_status("此结果没有辅助动作");
                view.request_redraw();
            }
        }
        UiEvent::ActionsRequested => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let options = {
                let state = state.borrow();
                state
                    .selected_key
                    .and_then(|key| {
                        state
                            .current_results
                            .iter()
                            .find(|result| result.item.id == key)
                    })
                    .map(action_options_for)
                    .unwrap_or_default()
            };
            if options.is_empty() {
                view.set_status("当前条目没有可用操作");
                view.request_redraw();
                return;
            }
            let ui_actions = options.iter().map(|option| option.ui.clone()).collect();
            state.borrow_mut().action_options = options;
            if view.set_actions(ui_actions) {
                view.set_status("操作 · ↑↓ 选择 · Enter 执行 · Esc 返回");
                view.request_redraw();
            }
        }
        UiEvent::ActionsDismissed => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            state.borrow_mut().action_options.clear();
            let hint = status_for_state(&state.borrow());
            view.set_status(&hint);
            view.request_redraw();
        }
        UiEvent::ActionSelected(_) => {}
        UiEvent::ActionActivated(index) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let option = { state.borrow_mut().action_options.get(index).cloned() };
            let Some(option) = option else {
                return;
            };
            view.close_actions();
            {
                let mut state = state.borrow_mut();
                state.action_options.clear();
            }
            let (key, hint) = {
                let state = state.borrow();
                (state.selected_key.unwrap_or(0), status_for_state(&state))
            };
            view.set_status(&hint);
            match option.kind {
                ActionKind::Primary(action) => execute_action(action, &view, state, key),
                ActionKind::Secondary(action) => {
                    execute_secondary_action(action, &view, state, key)
                }
            }
        }
        UiEvent::ClipboardCaptured(text) => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            if text.is_empty() {
                return;
            }
            let mut state = state.borrow_mut();
            if state.clipboard_watcher.is_none() {
                return;
            }
            state.clipboard_sequence = state.clipboard_sequence.saturating_add(1);
            let sequence = state.clipboard_sequence;
            push_clipboard_entry(
                &mut state.clipboard_entries,
                ClipboardEntry { sequence, text },
            );
            if state.clipboard_persist {
                let stored = state
                    .clipboard_entries
                    .iter()
                    .map(|entry| pipit_platform_windows::StoredClipboardEntry {
                        text: entry.text.clone(),
                        captured_at: pipit_platform_windows::clipboard_store::now_unix(),
                    })
                    .collect::<Vec<_>>();
                let _ = pipit_platform_windows::persist_clipboard_store(&stored);
            }
            let entries = state.clipboard_entries.clone();
            if let SearchBackend::Commands(catalog) = &mut state.backend {
                catalog.set_clipboard_entries(entries);
            }
            let query = state.query.clone();
            let (rows, results) = search_backend(
                &state.backend,
                &state.frecency,
                &state.search_history,
                &state.settings,
                &query,
            );
            let selected = demo_data::selected_key(&rows, state.selected_key);
            state.selected_key = selected;
            state.current_results = results;
            let hint = status_for_state(&state);
            drop(state);

            view.set_rows(rows, selected);
            view.set_status(&hint);
            view.request_redraw();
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
                        (Some(_), true) => "剪贴板历史已开启 · DPAPI 加密保存".to_owned(),
                        (Some(_), false) => "剪贴板历史已开启 · 仅内存 · 退出清空".to_owned(),
                        (None, _) => format!("{} 唤起 · Esc 隐藏", state.settings.hotkey.label()),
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
            refresh_current_view(&view, state);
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
            {
                let mut state = state.borrow_mut();
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    catalog.set_windows(entries);
                }
            }
            refresh_current_view(&view, state);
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
                if let SearchBackend::Commands(catalog) = &mut state.backend {
                    catalog.set_processes(entries);
                }
            }
            refresh_current_view(&view, state);
        }
        UiEvent::ContentHitsReady { generation, hits } => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let current_gen = state.borrow().content_generation.load(Ordering::Relaxed);
            if generation != current_gen {
                return;
            }
            let (rows, selected_key, status) = {
                let mut state_ref = state.borrow_mut();
                let resolved = state_ref
                    .scope_registry
                    .parse_scoped_query(&state_ref.query, &state_ref.active_scope_id);
                if content_search::parse_content_query(&state_ref.query).is_none()
                    && resolved.scope_id != "content"
                {
                    return;
                }
                if hits.is_empty() {
                    let item = LauncherItem {
                        id: u64::MAX - 61,
                        title: "未找到匹配的文本内容".to_owned(),
                        subtitle: "仅扫描常用及自定义目录中的文本/代码文件（≤512 KiB）".to_owned(),
                        description: String::new(),
                        group: "文件内容".to_owned(),
                        icon_text: "文".to_owned(),
                        icon_kind: "content".to_owned(),
                        accent: 0,
                        shortcut: String::new(),
                        icon: None,
                        is_header: false,
                    };
                    let placeholder = SearchResult {
                        item: item.clone(),
                        action: Action::OpenSearchFoldersFile,
                        plugin_id: None,
                        telemetry_id: None,
                    };
                    state_ref.current_results = vec![placeholder];
                    state_ref.selected_key = Some(item.id);
                    (
                        vec![item],
                        Some(u64::MAX - 61),
                        "文件内容搜索 · 0 条匹配".to_owned(),
                    )
                } else {
                    let count = hits.len();
                    let results = hits
                        .into_iter()
                        .map(|hit| {
                            let path_buf = PathBuf::from(&hit.path);
                            SearchResult {
                                item: LauncherItem {
                                    id: hit.id,
                                    title: hit.name,
                                    subtitle: format!(
                                        "第 {} 行 · {}",
                                        hit.line_number, hit.snippet
                                    ),
                                    description: format!(
                                        "{}（第 {} 行）",
                                        hit.path, hit.line_number
                                    ),
                                    group: "文件内容".to_owned(),
                                    icon_text: "文".to_owned(),
                                    icon_kind: "content".to_owned(),
                                    accent: 0,
                                    shortcut: "打开".to_owned(),
                                    icon: None,
                                    is_header: false,
                                },
                                action: Action::OpenPath(path_buf),
                                plugin_id: None,
                                telemetry_id: None,
                            }
                        })
                        .collect::<Vec<_>>();
                    let rows = rows_for_results(&results, &state_ref.query, 10);
                    let selected = first_selectable_key(&rows);
                    state_ref.current_results = results;
                    state_ref.selected_key = selected;
                    (
                        rows,
                        selected,
                        format!("文件内容搜索 · 找到 {count} 个文件"),
                    )
                }
            };
            view.set_rows(rows, selected_key);
            view.set_status(&status);
            view.request_redraw();
        }
        UiEvent::LauncherShown => {
            let Some(view) = weak_view.upgrade() else {
                return;
            };
            let had_active_tool = {
                let mut state_ref = state.borrow_mut();
                let had_active_tool = state_ref.active_tool.take().is_some();
                if had_active_tool {
                    state_ref.query.clear();
                }
                state_ref.active_scope_id = "all".to_owned();
                if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                    catalog.set_installed_plugins(plugin_packages::load_installed());
                }
                had_active_tool
            };
            if had_active_tool {
                view.set_active_tool("", "");
                view.set_query_with_cursor("", 0);
            }
            let _ = rebuild_scopes_and_hotkeys(state, false);
            apply_current_theme(&view, state);
            refresh_current_view(&view, state);
            let target_hwnd = pipit_platform_windows::last_foreground_window();
            let files_handle = view.files_handle();
            if let Err(error) = std::thread::Builder::new()
                .name("pipit-visible-refresh".to_owned())
                .spawn(move || {
                    let files = file_index::scan_common_files(3_000)
                        .into_iter()
                        .take(300)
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
                    files_handle.report_appended(files);
                    let mut windows = pipit_platform_windows::list_windows(500);
                    if let Some(position) =
                        windows.iter().position(|window| window.hwnd == target_hwnd)
                    {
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
                    let processes = pipit_processes::list(300)
                        .into_iter()
                        .map(|process| pipit_ui::ProcessHit {
                            pid: process.pid,
                            name: process.name,
                        })
                        .collect::<Vec<_>>();
                    files_handle.report_processes(processes);
                })
            {
                eprintln!("pipit: unable to refresh visible workspace: {error}");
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
        UiEvent::SettingsSelectTheme(theme_id) => {
            if let Some(view) = weak_view.upgrade() {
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
                apply_hotkey_setting(&view, state, &spec_text);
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
                state_ref.active_tool = None;
                state_ref.query.clear();
                let target = state_ref.scope_registry.normalize_scope_id(&scope_id);
                state_ref.active_scope_id = target.clone();
                if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                    catalog.set_installed_plugins(plugin_packages::load_installed());
                }
                target
            };
            let _ = rebuild_scopes_and_hotkeys(state, false);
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
                match plugin_packages::install_package_file(std::path::Path::new(trimmed)) {
                    Ok(pkg) => {
                        {
                            let mut state_ref = state.borrow_mut();
                            if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                                catalog.set_installed_plugins(plugin_packages::load_installed());
                            }
                        }
                        view.clear_settings_inputs(false, false, true);
                        let _ = rebuild_scopes_and_hotkeys(state, true);
                        apply_current_theme(&view, state);
                        refresh_current_view(&view, state);
                        view.update_settings(build_settings_snapshot(&state.borrow()));
                        view.set_settings_feedback(
                            &format!("已安装插件 {} v{}", pkg.name, pkg.version),
                            false,
                        );
                    }
                    Err(error) => view.set_settings_feedback(&error, true),
                }
            }
        }
        UiEvent::SettingsToggleThirdPartyPlugin { id, enabled } => {
            if let Some(view) = weak_view.upgrade() {
                match plugin_packages::set_plugin_enabled(&id, enabled) {
                    Ok(()) => {
                        {
                            let mut state_ref = state.borrow_mut();
                            if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                                catalog.set_installed_plugins(plugin_packages::load_installed());
                            }
                        }
                        let _ = rebuild_scopes_and_hotkeys(state, true);
                        apply_current_theme(&view, state);
                        refresh_current_view(&view, state);
                        view.update_settings(build_settings_snapshot(&state.borrow()));
                        view.set_settings_feedback(
                            if enabled {
                                "已启用插件"
                            } else {
                                "已停用插件"
                            },
                            false,
                        );
                    }
                    Err(error) => view.set_settings_feedback(&error, true),
                }
            }
        }
        UiEvent::SettingsUninstallThirdPartyPlugin(id) => {
            if let Some(view) = weak_view.upgrade() {
                match plugin_packages::uninstall_package(&id) {
                    Ok(()) => {
                        {
                            let mut state_ref = state.borrow_mut();
                            if state_ref.settings.active_theme == id {
                                state_ref.settings.active_theme = "builtin.default".to_owned();
                                let _ = state_ref.settings.save();
                            }
                            if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                                catalog.set_installed_plugins(plugin_packages::load_installed());
                            }
                        }
                        let _ = rebuild_scopes_and_hotkeys(state, true);
                        apply_current_theme(&view, state);
                        refresh_current_view(&view, state);
                        view.update_settings(build_settings_snapshot(&state.borrow()));
                        view.set_settings_feedback("插件已卸载", false);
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
                match plugin_packages::save_plugin_setting(&plugin_id, &key, &value) {
                    Ok(()) => {
                        {
                            let mut state_ref = state.borrow_mut();
                            if let SearchBackend::Commands(catalog) = &mut state_ref.backend {
                                catalog.set_installed_plugins(plugin_packages::load_installed());
                            }
                        }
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
        UiEvent::SettingsResetPluginBreaker(id) => {
            if let Some(view) = weak_view.upgrade() {
                state.borrow_mut().perf.reset_plugin_breaker(&id);
                push_perf_snapshot(&view, state);
                view.set_settings_feedback("已重置插件熔断状态", false);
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
                            "已固定到快捷搜索栏"
                        } else {
                            "已从快捷搜索栏取消固定"
                        },
                    );
                }
                let _ = rebuild_scopes_and_hotkeys(state, false);
                refresh_current_view(&view, state);
                view.update_settings(build_settings_snapshot(&state.borrow()));
            }
        }
        UiEvent::SettingsSetScopeHotkey { id, spec } => {
            if let Some(view) = weak_view.upgrade() {
                let trimmed = spec.trim();
                if trimmed.is_empty() {
                    {
                        let mut state_ref = state.borrow_mut();
                        state_ref.settings.scope_hotkeys.remove(&id);
                        save_settings_with_feedback(&view, &state_ref.settings, "已清除作用域热键");
                    }
                    let _ = rebuild_scopes_and_hotkeys(state, true);
                    view.update_settings(build_settings_snapshot(&state.borrow()));
                    return;
                }
                let parsed = match HotkeySpec::parse(trimmed) {
                    Ok(s) if s.is_valid() => s,
                    Ok(_) => {
                        view.set_settings_feedback(
                            "快捷键至少需要一个修饰键（Ctrl / Alt / Shift / Win）",
                            true,
                        );
                        return;
                    }
                    Err(e) => {
                        view.set_settings_feedback(&e, true);
                        return;
                    }
                };
                if parsed == state.borrow().settings.hotkey {
                    view.set_settings_feedback("该热键已被主唤起快捷键占用", true);
                    return;
                }
                let old = {
                    let mut state_ref = state.borrow_mut();
                    state_ref.settings.scope_hotkeys.insert(id.clone(), parsed)
                };
                let warnings = rebuild_scopes_and_hotkeys(state, true);
                if let Some((_, err)) = warnings.iter().find(|(wid, _)| wid == &id) {
                    {
                        let mut state_ref = state.borrow_mut();
                        match old {
                            Some(prev) => {
                                state_ref.settings.scope_hotkeys.insert(id, prev);
                            }
                            None => {
                                state_ref.settings.scope_hotkeys.remove(&id);
                            }
                        }
                    }
                    let _ = rebuild_scopes_and_hotkeys(state, true);
                    view.set_settings_feedback(&format!("作用域热键冲突：{err}"), true);
                } else {
                    let state_ref = state.borrow();
                    save_settings_with_feedback(
                        &view,
                        &state_ref.settings,
                        &format!("已绑定作用域热键 {}", parsed.label()),
                    );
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
        UiEvent::SettingsResetFrecency => {
            if let Some(view) = weak_view.upgrade()
                && pipit_platform_windows::confirm(
                    "Pipit",
                    "确定清空所有使用频率记录和搜索历史吗？",
                )
            {
                {
                    let mut state_ref = state.borrow_mut();
                    state_ref.frecency.clear();
                    state_ref.search_history.clear();
                }
                refresh_current_view(&view, state);
                view.set_settings_feedback("已重置常用度记录与搜索历史", false);
            }
        }
        UiEvent::SettingsOpenAbout => {
            if let Some(view) = weak_view.upgrade()
                && let Err(error) = view.show_about()
            {
                view.set_settings_feedback(&format!("无法打开关于窗口：{error}"), true);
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

    let suggested = history.most_used(PER_GROUP);
    let mut rows = Vec::with_capacity(PER_GROUP * 2);
    for (index, query) in suggested.iter().enumerate() {
        rows.push(search_history_result(
            query,
            "建议",
            SUGGESTED_ID_BASE - index as u64,
        ));
    }
    let mut recent_index = 0u64;
    for query in history.recent(PER_GROUP * 2) {
        if suggested.iter().any(|item| item == &query) {
            continue;
        }
        if recent_index >= PER_GROUP as u64 {
            break;
        }
        rows.push(search_history_result(
            &query,
            "最近",
            RECENT_ID_BASE - recent_index,
        ));
        recent_index += 1;
    }
    rows
}

fn search_history_result(query: &str, group: &str, id: u64) -> SearchResult {
    SearchResult {
        item: LauncherItem {
            id,
            title: query.to_owned(),
            subtitle: format!("{group} · 右键删除"),
            description: "你之前执行过的搜索词；回车填入搜索框，右键或 Ctrl+K 可删除这条记录。"
                .to_owned(),
            group: group.to_owned(),
            icon_text: "史".to_owned(),
            icon_kind: "search".to_owned(),
            accent: 4,
            shortcut: String::new(),
            icon: None,
            is_header: false,
        },
        action: Action::FillSearchQuery(query.to_owned()),
        plugin_id: None,
        telemetry_id: None,
    }
}

fn search_backend(
    backend: &SearchBackend,
    frecency: &Frecency,
    search_history: &search_history::SearchHistory,
    settings: &AppSettings,
    query: &str,
) -> (Vec<LauncherItem>, Vec<SearchResult>) {
    match backend {
        SearchBackend::Demo(items) => (demo_data::filter(items, query), Vec::new()),
        SearchBackend::Commands(catalog) => {
            let (mut results, is_home) = if query.trim().is_empty() {
                (
                    catalog.home_suggestions_with_settings(frecency, settings),
                    true,
                )
            } else {
                (
                    catalog.search_with_settings(query, frecency, settings),
                    false,
                )
            };
            // 首页空查询时把历史查询前置：「建议」= 最常用，「最近」= 最近用过。
            // 回车填充该查询词到输入框，复用已有的 FillQuery 动作。
            if is_home {
                let mut history = search_history_rows(search_history);
                if !history.is_empty() {
                    history.extend(results);
                    results = history;
                }
            }
            let rows = rows_for_results(&results, query, settings.suggestions.limit);
            (rows, results)
        }
    }
}

fn rows_for_results(results: &[SearchResult], query: &str, home_limit: usize) -> Vec<LauncherItem> {
    if query.trim().is_empty() {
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

fn section_index_for_group(group: &str) -> usize {
    match group {
        "计算" | "换算" | "转换" => 0,
        "开发工具" => 1,
        "应用" => 2,
        "插件" => 3,
        "文件夹" => 4,
        "文件" | "路径" => 5,
        "文件内容" => 6,
        "系统" | "系统设置" | "电源" | "Pipit" => 7,
        "窗口" | "窗口管理" | "进程" => 8,
        "剪贴板" => 9,
        _ => 10,
    }
}

fn rebuild_scopes_and_hotkeys(
    state: &Rc<RefCell<AppState>>,
    reregister_hotkeys: bool,
) -> Vec<(String, String)> {
    let installed = plugin_packages::load_installed();
    let (bindings, activation, old_guard) = {
        let mut state_ref = state.borrow_mut();
        let reg = scopes::ScopeRegistry::build(&installed, &state_ref.settings);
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
            state_ref.scope_hotkeys_guard.take()
        } else {
            None
        };
        state_ref.scope_registry = reg;
        (bindings, state_ref.activation_handle.clone(), old)
    };
    drop(old_guard);

    let Some(bindings) = bindings else {
        return Vec::new();
    };
    if bindings.is_empty() {
        return Vec::new();
    }
    match pipit_platform_windows::register_bindings(bindings, move |scope_id| {
        activation.show_with_scope(scope_id.to_owned());
    }) {
        Ok((guard, warnings)) => {
            state.borrow_mut().scope_hotkeys_guard = Some(guard);
            warnings
        }
        Err(err) => vec![("*".to_owned(), err)],
    }
}

fn first_selectable_key(rows: &[LauncherItem]) -> Option<u64> {
    rows.iter().find(|row| !row.is_header).map(|row| row.id)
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
        "在资源管理器中显示" => "folder",
        "在终端中打开所在位置" => "command",
        "以管理员身份运行" => "settings",
        "移到回收站" | "删除这一条" | "结束进程" => "power",
        "生成二维码" => "qr",
        "切换到窗口" | "最大化窗口" | "最小化窗口" | "左半屏" | "右半屏" => {
            "window"
        }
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

fn action_options_for(result: &SearchResult) -> Vec<ActionOption> {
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
                "在资源管理器中显示",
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
            if item.group == "应用" {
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
                (
                    "最小化窗口",
                    "收起到任务栏",
                    "小",
                    3,
                    WindowLayout::Minimize,
                ),
                ("左半屏", "贴靠到屏幕左侧", "左", 2, WindowLayout::Left),
                ("右半屏", "贴靠到屏幕右侧", "右", 2, WindowLayout::Right),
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
                    "在资源管理器中显示",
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
    options.truncate(7);
    options
}

fn execute_action(action: Action, view: &LauncherWindow, state: &Rc<RefCell<AppState>>, key: u64) {
    match action {
        Action::EnableClipboard => enable_clipboard(view, state, false, true),
        Action::EnableClipboardPersistent => enable_clipboard(view, state, true, true),
        Action::DisableClipboard => disable_clipboard(view, state),
        Action::ClearClipboard => clear_clipboard(view, state),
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
                    let _ = pipit_platform_windows::open_path(&path);
                });
        }
        Action::OpenPathNewInstance(path) => {
            record_success(state, key);
            let _ = view.hide();
            let _ = std::thread::Builder::new()
                .name("pipit-open-path-new".to_owned())
                .spawn(move || {
                    let _ = pipit_platform_windows::open_path(&path);
                });
        }
        Action::OpenPathAsAdmin(path) => {
            record_success(state, key);
            let _ = view.hide();
            let _ = std::thread::Builder::new()
                .name("pipit-open-admin".to_owned())
                .spawn(move || {
                    let _ = pipit_platform_windows::open_path_as_admin(&path);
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
                    let _ = pipit_platform_windows::persist_clipboard_store(&stored);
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
            let _ = view.hide_without_restore();
            let snapshot = build_settings_snapshot(&state.borrow());
            if let Err(error) = view.show_settings_tab(snapshot, 5) {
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
                "剪贴板历史已开启 · DPAPI 加密保存".to_owned()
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
    let watcher = {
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
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            catalog.set_clipboard_enabled(false);
        }
        watcher
    };
    drop(watcher);
    let _ = pipit_platform_windows::clear_clipboard_store();
    apply_plain_query(view, state, "");
    refresh_current_view(view, state);
    view.set_status("剪贴板历史已关闭并清空");
}

fn clear_clipboard(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    {
        let mut state = state.borrow_mut();
        state.clipboard_entries.clear();
        state.clipboard_sequence = 0;
        state.status_hint = "剪贴板历史已清空".to_owned();
        state.active_tool = None;
        state.query.clear();
        if let SearchBackend::Commands(catalog) = &mut state.backend {
            catalog.set_clipboard_entries(Vec::new());
        }
    }
    let _ = pipit_platform_windows::clear_clipboard_store();
    apply_plain_query(view, state, "");
    refresh_current_view(view, state);
    view.set_status("剪贴板历史已清空");
}

fn apply_current_theme(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let installed = plugin_packages::load_installed();
    let sys_light = pipit_platform_windows::system_uses_light_theme();
    let palette = {
        let state_ref = state.borrow();
        theme::resolve_theme(
            state_ref.settings.color_mode,
            state_ref.settings.liquid_glass,
            &state_ref.settings.active_theme,
            &installed,
            sys_light,
        )
    };
    view.apply_theme(&palette);
}

fn push_perf_snapshot(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let installed = plugin_packages::load_installed();
    let mut plugin_meta: Vec<(String, String, String, bool)> = installed
        .into_iter()
        .map(|p| {
            (
                p.package.id,
                p.package.name,
                p.package.kind.display_label().to_owned(),
                p.enabled,
            )
        })
        .collect();
    // 内置能力不是 `.pipitpkg` 包，不在 load_installed() 里；
    // 补上它们，否则面板里看不到任何内置能力的耗时。
    plugin_meta.extend(commands::builtin_telemetry_meta());
    let snapshot = {
        let mut state_ref = state.borrow_mut();
        let counts = match &state_ref.backend {
            SearchBackend::Commands(catalog) => catalog.inventory_counts(),
            SearchBackend::Demo(items) => (items.len(), 0, 0, 0, 0, 0),
        };
        state_ref.perf.capture_snapshot(counts, &plugin_meta)
    };
    view.update_perf_monitor(snapshot);
}

fn refresh_current_view(view: &LauncherWindow, state: &Rc<RefCell<AppState>>) {
    let (rows, selected, hint, primary_chips, sub_chips, active_label, scope_placeholder) = {
        let mut state = state.borrow_mut();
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
        let backend_query = if resolved.scope_id == "clipboard" {
            format!("clip {}", resolved.effective_query)
        } else if resolved.scope_id == "processes" {
            format!("kill {}", resolved.effective_query)
        } else if resolved.inline_triggered {
            resolved.effective_query.clone()
        } else {
            query.clone()
        };
        let (all_rows, all_results) = search_backend(
            &state.backend,
            &state.frecency,
            &state.search_history,
            &state.settings,
            &backend_query,
        );
        let show_home = query.trim().is_empty() && state.active_scope_id == "all";
        let (rows, results, primary_chips, sub_chips, active_label, scope_placeholder) =
            if show_home {
                (
                    all_rows,
                    all_results.clone(),
                    Vec::new(),
                    Vec::new(),
                    String::new(),
                    scopes::DEFAULT_PLACEHOLDER.to_owned(),
                )
            } else {
                let mut filtered = state
                    .scope_registry
                    .filter_results(&all_results, &resolved.scope_id);
                let plugin_scoped = state
                    .scope_registry
                    .build_plugin_scope_results(&resolved.scope_id, &resolved.effective_query);
                for (idx, mut res) in plugin_scoped.into_iter().enumerate() {
                    res.item.id = u64::MAX - 200 - idx as u64;
                    filtered.push(res);
                }
                let primary_chips = state
                    .scope_registry
                    .primary_chips(&all_results, &resolved.scope_id);
                let sub_chips = state
                    .scope_registry
                    .sub_scope_chips(&all_results, &resolved.scope_id);
                let scope_desc = state.scope_registry.get(&resolved.scope_id);
                let active_label = if resolved.scope_id != "all" {
                    scope_desc.map_or_else(String::new, |s| s.label.clone())
                } else {
                    String::new()
                };
                let scope_placeholder = scope_desc
                    .map_or(scopes::DEFAULT_PLACEHOLDER, |s| s.placeholder.as_str())
                    .to_owned();
                let rows = rows_for_results(
                    &filtered,
                    &resolved.effective_query,
                    state.settings.suggestions.limit,
                );
                (
                    rows,
                    filtered,
                    primary_chips,
                    sub_chips,
                    active_label,
                    scope_placeholder,
                )
            };
        let selected = if query.trim().is_empty() {
            first_selectable_key(&rows)
        } else {
            state
                .selected_key
                .filter(|id| rows.iter().any(|row| !row.is_header && row.id == *id))
                .or_else(|| first_selectable_key(&rows))
        };
        state.selected_key = selected;
        state.full_results = all_results;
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
    let _ = view.hide_without_restore();
    let snapshot = build_settings_snapshot(&state.borrow());
    if let Err(error) = view.show_settings(snapshot) {
        show_action_error(view, format!("无法打开设置窗口：{error}"));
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
        })
        .collect();
    let raw_installed = plugin_packages::load_installed();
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
        })
        .collect();
    for p in &raw_installed {
        if let Some(t) = &p.package.theme {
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
            });
        }
    }
    let mut plugin_settings = Vec::new();
    let installed_plugins = raw_installed
        .into_iter()
        .map(|installed| {
            let pkg = installed.package;
            let saved = plugin_packages::load_plugin_settings(&pkg.id);
            for spec in &pkg.settings {
                let value = saved
                    .get(&spec.key)
                    .cloned()
                    .unwrap_or_else(|| spec.default_value.clone());
                plugin_settings.push(SettingsPluginSettingItem {
                    plugin_id: pkg.id.clone(),
                    key: spec.key.clone(),
                    label: spec.label.clone(),
                    value,
                    secret: spec.secret,
                });
            }
            let commands_summary = pkg
                .commands
                .iter()
                .map(|c| {
                    if let Some(p) = &c.prefix {
                        format!("{p} · {} ({})", c.title, c.action.kind_label())
                    } else {
                        format!("{} ({})", c.title, c.action.kind_label())
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            SettingsInstalledPluginItem {
                id: pkg.id,
                name: pkg.name,
                version: pkg.version,
                author: pkg.author,
                description: pkg.description,
                kind: pkg.kind.label().to_owned(),
                kind_label: pkg.kind.display_label().to_owned(),
                runtime: pkg.runtime.label().to_owned(),
                commands_summary,
                has_theme: pkg.theme.is_some(),
                enabled: installed.enabled,
            }
        })
        .collect();
    let hotkey = state.settings.hotkey;
    SettingsSnapshot {
        compact_mode: state.settings.display_mode == DisplayMode::Compact,
        color_mode: state.settings.color_mode.as_str().to_owned(),
        liquid_glass: state.settings.liquid_glass,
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
        single_click_open: state.settings.single_click_open,
        hide_on_focus_lost: state.settings.hide_on_focus_lost,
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
        current_hotkey: hotkey.label(),
        mod_ctrl: hotkey.ctrl,
        mod_alt: hotkey.alt,
        mod_shift: hotkey.shift,
        mod_win: hotkey.win,
        hotkey_key: hotkey.key.label(),
        plugins,
        installed_plugins,
        plugin_settings,
        clipboard_enabled: state.clipboard_watcher.is_some(),
        clipboard_persist: state.clipboard_persist,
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
        scopes: state
            .scope_registry
            .all_scopes()
            .iter()
            .map(|sc| SettingsScopeItem {
                id: sc.id.clone(),
                label: if sc.parent_id.is_some() {
                    format!("↳ {}", sc.label)
                } else {
                    sc.label.clone()
                },
                source_label: sc.source.display_label().to_owned(),
                keywords: sc.keywords.join(" / "),
                pinned: sc.pinned,
                hotkey: state
                    .settings
                    .scope_hotkeys
                    .get(&sc.id)
                    .map_or_else(String::new, HotkeySpec::label),
            })
            .collect(),
        quicklinks,
    }
}

fn run_plugin_cli(subcmd: PluginSubcommand) -> Result<(), String> {
    match subcmd {
        PluginSubcommand::Validate(path) => {
            let (pkg, _) = plugin_packages::validate_package_file(&path)?;
            println!(
                "VALID {} v{} ({}, {} commands)",
                pkg.id,
                pkg.version,
                pkg.runtime.label(),
                pkg.commands.len()
            );
            Ok(())
        }
        PluginSubcommand::Install(path) => {
            let pkg = plugin_packages::install_package_file(&path)?;
            println!(
                "INSTALLED {} ({} v{}, {} commands)",
                pkg.id,
                pkg.name,
                pkg.version,
                pkg.commands.len()
            );
            Ok(())
        }
        PluginSubcommand::List => {
            let installed = plugin_packages::load_installed();
            if installed.is_empty() {
                println!("No third-party plugins installed.");
                return Ok(());
            }
            for item in installed {
                let status = if item.enabled { "enabled" } else { "disabled" };
                println!(
                    "{}\t{}\t{}\t{}\t{}\t{} commands",
                    item.package.id,
                    item.package.version,
                    status,
                    item.package.kind.label(),
                    item.package.runtime.label(),
                    item.package.commands.len()
                );
            }
            Ok(())
        }
        PluginSubcommand::Enable(id) => {
            plugin_packages::set_plugin_enabled(&id, true)?;
            println!("ENABLED {id}");
            Ok(())
        }
        PluginSubcommand::Disable(id) => {
            plugin_packages::set_plugin_enabled(&id, false)?;
            println!("DISABLED {id}");
            Ok(())
        }
        PluginSubcommand::Uninstall(id) => {
            plugin_packages::uninstall_package(&id)?;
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

fn apply_hotkey_setting(view: &LauncherWindow, state: &Rc<RefCell<AppState>>, spec_text: &str) {
    let new_spec = match HotkeySpec::parse(spec_text) {
        Ok(spec) => spec,
        Err(error) => {
            view.set_settings_feedback(&error, true);
            return;
        }
    };

    let (old_spec, old_guard, activation) = {
        let mut state_ref = state.borrow_mut();
        (
            state_ref.settings.hotkey,
            state_ref.hotkey_guard.take(),
            state_ref.activation_handle.clone(),
        )
    };
    drop(old_guard);

    let activation_new = activation.clone();
    match pipit_platform_windows::register_spec(new_spec, move || activation_new.toggle()) {
        Ok(guard) => {
            let label = guard.shortcut().to_owned();
            let status = format!("{label} 唤起 · Esc 隐藏");
            {
                let mut state_ref = state.borrow_mut();
                state_ref.settings.hotkey = new_spec;
                state_ref.hotkey_guard = Some(guard);
                state_ref.status_hint = status.clone();
                save_settings_with_feedback(
                    view,
                    &state_ref.settings,
                    &format!("热键已更新为 {label}"),
                );
            }
            view.set_status(&status);
            view.update_settings(build_settings_snapshot(&state.borrow()));
        }
        Err(error) => {
            if let Ok(restored) =
                pipit_platform_windows::register_spec(old_spec, move || activation.toggle())
            {
                state.borrow_mut().hotkey_guard = Some(restored);
            }
            view.set_settings_feedback(
                &format!(
                    "无法注册 {}（可能与其他软件冲突）：{error}",
                    new_spec.label()
                ),
                true,
            );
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
            view.set_settings_feedback("已开启剪贴板历史", false);
        } else {
            disable_clipboard(view, state);
            view.set_settings_feedback("已关闭并清空剪贴板历史", false);
        }
        view.update_settings(build_settings_snapshot(&state.borrow()));
        return;
    }
    {
        let mut state_ref = state.borrow_mut();
        state_ref.settings.plugins.set_enabled(plugin_id, enabled);
        save_settings_with_feedback(
            view,
            &state_ref.settings,
            if enabled {
                "插件已启用"
            } else {
                "插件已停用"
            },
        );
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
        state_ref.clipboard_persist = enabled;
        state_ref.settings.plugins.clipboard_persist = enabled;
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
                let _ = pipit_platform_windows::persist_clipboard_store(&stored);
                state_ref.status_hint = "剪贴板历史已开启 · DPAPI 加密保存".to_owned();
            }
        } else {
            let _ = pipit_platform_windows::clear_clipboard_store();
            if state_ref.clipboard_watcher.is_some() {
                state_ref.status_hint = "剪贴板历史已开启 · 仅内存 · 退出清空".to_owned();
            }
        }
        save_settings_with_feedback(
            view,
            &state_ref.settings,
            if enabled {
                "已开启 DPAPI 加密保存"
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
    let query = state.query.clone();
    state.search_history.record(&query);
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
    let result = match layout {
        WindowLayout::Maximize => pipit_platform_windows::maximize_window(hwnd),
        WindowLayout::Minimize => pipit_platform_windows::minimize_window(hwnd),
        WindowLayout::Restore => pipit_platform_windows::restore_window(hwnd),
        WindowLayout::Left => pipit_platform_windows::snap_window_left(hwnd),
        WindowLayout::Right => pipit_platform_windows::snap_window_right(hwnd),
        WindowLayout::TopLeft => pipit_platform_windows::snap_window_top_left(hwnd),
        WindowLayout::TopRight => pipit_platform_windows::snap_window_top_right(hwnd),
        WindowLayout::Center => pipit_platform_windows::center_window_on_monitor(hwnd),
    };
    match result {
        Ok(()) => {
            let _ = view.hide();
        }
        Err(error) => show_action_error(view, format!("无法调整窗口：{error}")),
    }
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
            rgba: icon.rgba,
        })
}

#[cfg(test)]
mod tests {
    use super::{
        ActionKind, action_options_for, push_clipboard_entry, search_history_rows,
        tool_prefix_label,
    };
    use crate::commands::{Action, ClipboardEntry, SearchResult};
    use crate::search_history::SearchHistory;
    use pipit_ui::LauncherItem;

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
        }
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
        assert!(titles.contains(&"在资源管理器中显示"));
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
        let selected = super::search_history_result("pi", "最近", 42);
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
}
