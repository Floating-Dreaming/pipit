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
mod kernel;
mod perf_monitor;
mod plugin_packages;
mod plugin_pages;
mod plugin_runtime;
mod plugins;
mod qrcode_view;
mod quicklinks;
mod scopes;
mod search_history;
mod shell;
mod source_hints;
pub use pipit_catalog::search_text;
mod session;
mod settings;
mod theme;
mod tray_menu;
mod windows_metrics;

use pipit_devtools_core::{calculator, transform_tools, units};

use std::{
    cell::RefCell,
    collections::HashMap,
    env,
    error::Error,
    process::ExitCode,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use benchmark::Recorder;
use cli::{Cli, ParseOutcome};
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
    hotkey_label_for,
};
use pipit_ui::{LauncherActivationHandle, LauncherHandle, LauncherWindow, UiEvent};
use settings::{AppSettings, DisplayMode};
use shell::adapters::*;
use slint::{Timer, TimerMode};

#[cfg(test)]
use context_actions::CONTEXT_ACTION_STALE_MESSAGE;
#[cfg(test)]
use kernel::actions::*;
#[cfg(test)]
use kernel::clipboard::*;
#[cfg(test)]
use kernel::navigation::*;
#[cfg(test)]
use kernel::plugin_cli::*;
#[cfg(test)]
use kernel::plugins::*;
#[cfg(test)]
use kernel::state::{ActionKind, ActionPanelState, ActivePage};

const SLINT_VERSION: &str = "1.19.1";

struct BenchmarkProgress {
    target_samples: u32,
    completed_samples: u32,
    pending_injection_at: Option<Instant>,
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
    last_theme_key: String,
    idle_reap_timer: Option<Timer>,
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
        }),
        dynamic_query_timer: None,
        last_theme_key: String::new(),
        idle_reap_timer: None,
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
            full_results_query: initial_query_key,
            content_hit_count: 0,
            content_hits: Vec::new(),
            last_file_refresh: None,
            file_refresh_in_flight: Arc::new(AtomicBool::new(false)),
            volatile_refresh_in_flight: Arc::new(AtomicBool::new(false)),
        },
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
    shell::events::handle_ui_event(weak_view, state, event);
}

#[cfg(test)]
use dynamic_query::DYNAMIC_QUERY_DEBOUNCE;
#[cfg(test)]
use kernel::history::history_meta_for_result;
#[cfg(test)]
use kernel::settings::hotkey_snapshot_for;
#[cfg(test)]
use kernel::state::ActionOption;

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
