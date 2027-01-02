use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

#[cfg(windows)]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{
    CloseRequestResponse, ComponentHandle, Model, ModelRc, SharedString, VecModel,
    winit_030::{EventResult, WinitWindowAccessor, winit},
};

slint::include_modules!();

pub use pipit_protocol::view::SettingsUiSnapshot as SettingsSnapshot;
pub use pipit_protocol::view::*;

/// Compatibility facade for the off-screen settings preview example. The
/// production launcher uses the embedded settings page inside `LauncherUi`;
/// this wrapper exposes the same preview setters over that single window.
pub struct PipitSettings {
    ui: LauncherUi,
}

impl std::ops::Deref for PipitSettings {
    type Target = LauncherUi;

    fn deref(&self) -> &Self::Target {
        &self.ui
    }
}

impl PipitSettings {
    pub fn new() -> Result<Self, slint::PlatformError> {
        let ui = LauncherUi::new()?;
        ui.set_app_page(1);
        ui.set_app_version(env!("CARGO_PKG_VERSION").into());
        Ok(Self { ui })
    }

    pub fn show(&self) -> Result<(), slint::PlatformError> {
        self.ui.show()
    }

    pub fn set_active_tab(&self, value: i32) {
        self.ui.set_settings_active_tab(value);
    }

    pub fn set_general_section(&self, value: i32) {
        self.ui.set_settings_general_section(value);
    }

    pub fn set_search_section(&self, value: i32) {
        self.ui.set_settings_search_section(value);
    }

    pub fn set_selected_extension(&self, value: SharedString) {
        self.ui.set_settings_selected_extension(value);
    }

    pub fn set_selected_plugin_id(&self, value: SharedString) {
        self.ui.set_settings_selected_plugin_id(value);
    }

    pub fn set_color_mode(&self, value: SharedString) {
        self.ui.set_settings_color_mode(value);
    }

    pub fn set_themes(&self, value: ModelRc<SettingsThemeRow>) {
        self.ui.set_settings_themes(value);
    }

    pub fn set_search_history_enabled(&self, value: bool) {
        self.ui.set_settings_search_history_enabled(value);
    }

    pub fn set_search_history_count(&self, value: i32) {
        self.ui.set_settings_search_history_count(value);
    }

    pub fn set_builtin_extensions_count(&self, value: i32) {
        self.ui.set_settings_builtin_extensions_count(value);
    }

    pub fn set_functional_plugins_count(&self, value: i32) {
        self.ui.set_settings_functional_plugins_count(value);
    }

    pub fn set_feedback_text(&self, value: SharedString) {
        self.ui.set_settings_feedback_text(value);
    }

    pub fn set_current_hotkey(&self, value: SharedString) {
        self.ui.set_settings_current_hotkey(value);
    }

    pub fn set_installed_plugins(&self, value: ModelRc<SettingsInstalledPluginRow>) {
        self.ui.set_settings_installed_plugins(value);
    }

    pub fn set_restorable_bundled_plugins(
        &self,
        value: ModelRc<SettingsRestorableBundledPluginRow>,
    ) {
        self.ui.set_settings_restorable_bundled_plugins(value);
    }

    pub fn set_plugin_settings(&self, value: ModelRc<SettingsPluginSettingRow>) {
        self.ui.set_settings_plugin_settings(value);
    }

    pub fn set_plugins(&self, value: ModelRc<SettingsPluginRow>) {
        self.ui.set_settings_plugins(value);
    }

    pub fn set_folders(&self, value: ModelRc<SettingsFolderRow>) {
        self.ui.set_settings_folders(value);
    }

    pub fn set_hide_empty_tabs(&self, value: bool) {
        self.ui.set_settings_hide_empty_tabs(value);
    }

    pub fn set_scope_tabs_min_results(&self, value: i32) {
        self.ui.set_settings_scope_tabs_min_results(value);
    }

    pub fn set_source_hints(&self, value: bool) {
        self.ui.set_settings_source_hints(value);
    }

    pub fn set_scopes(&self, value: ModelRc<SettingsScopeRow>) {
        self.ui.set_settings_scopes(value);
    }

    pub fn set_default_search_sources(&self, value: ModelRc<SettingsDefaultSourceRow>) {
        self.ui.set_settings_default_search_sources(value);
    }

    pub fn set_quicklinks(&self, value: ModelRc<SettingsQuickLinkRow>) {
        self.ui.set_settings_quicklinks(value);
    }

    pub fn set_perf_private_ws(&self, value: SharedString) {
        self.ui.set_settings_perf_private_ws(value);
    }

    pub fn set_perf_private_ok(&self, value: bool) {
        self.ui.set_settings_perf_private_ok(value);
    }

    pub fn set_perf_tree_ws(&self, value: SharedString) {
        self.ui.set_settings_perf_tree_ws(value);
    }

    pub fn set_perf_tree_ok(&self, value: bool) {
        self.ui.set_settings_perf_tree_ok(value);
    }

    pub fn set_perf_query_p95(&self, value: SharedString) {
        self.ui.set_settings_perf_query_p95(value);
    }

    pub fn set_perf_query_ok(&self, value: bool) {
        self.ui.set_settings_perf_query_ok(value);
    }

    pub fn set_perf_cpu(&self, value: SharedString) {
        self.ui.set_settings_perf_cpu(value);
    }

    pub fn set_perf_handles(&self, value: SharedString) {
        self.ui.set_settings_perf_handles(value);
    }

    pub fn set_perf_uptime(&self, value: SharedString) {
        self.ui.set_settings_perf_uptime(value);
    }

    pub fn set_perf_query_detail(&self, value: SharedString) {
        self.ui.set_settings_perf_query_detail(value);
    }

    pub fn set_perf_inventory(&self, value: SharedString) {
        self.ui.set_settings_perf_inventory(value);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiEvent {
    QueryEdited {
        text: String,
        at: Instant,
    },
    RowSelected(u64),
    RowActivated(u64),
    RowClicked(u64),
    RowSecondaryActivated(u64),
    ScopeSelected(String),
    CycleScope(i32),
    CyclePrimaryScope(i32),
    ToolTokenDismissed,
    EscapePressed,
    ActionsRequested,
    ActionsDismissed,
    ActionSelected(usize),
    ActionActivated(usize),
    ClipboardCaptured(String),
    ClipboardImageCaptured(pipit_protocol::view::ClipboardImageInfo),
    ClipboardImageSkipped(pipit_protocol::view::ClipboardSkipReason),
    ClipboardImageCopied {
        error: Option<String>,
    },
    FilesReady {
        files: Vec<FileHit>,
        finished: bool,
    },
    FilesAppended(Vec<FileHit>),
    WindowsReady(Vec<WindowHit>),
    ProcessesReady(Vec<ProcessHit>),
    ContentHitsReady {
        generation: u64,
        hits: Vec<ContentHit>,
    },
    PluginQueryFinished {
        request_id: u64,
        plugin_id: String,
        scope_id: String,
        query: String,
        items: Vec<pipit_protocol::rpc::DynamicPluginItem>,
        error: Option<String>,
    },
    PluginActionFinished {
        request_id: u64,
        plugin_id: String,
        outcome: Option<pipit_protocol::rpc::DynamicActionOutcome>,
        error: Option<String>,
    },
    LauncherShown,
    LauncherShownWithScope(String),
    LauncherHidden,
    SettingsRequested,
    SettingsToggleSuggestion {
        key: String,
        enabled: bool,
    },
    SettingsSetSuggestionLimit(usize),
    SettingsSetResultLimit(usize),
    SettingsSetSectionLimit(usize),
    SettingsSetScopeTabsMinResults(usize),
    SettingsToggleBehavior {
        key: String,
        enabled: bool,
    },
    SettingsSetDisplayMode(String),
    SettingsSetColorMode(String),
    SettingsToggleLiquidGlass(bool),
    SettingsToggleFrosted(bool),
    SettingsToggleShadow(bool),
    SettingsToggleAutoStart(bool),
    SettingsToggleTrayItem {
        id: String,
        enabled: bool,
    },
    TrayQuickItemActivated(String),
    SettingsSelectTheme(String),
    SettingsSetLaunchBehavior {
        target: String,
        behavior: String,
    },
    SettingsApplyHotkey(String),
    SettingsStartHotkeyRecording,
    SettingsCancelHotkeyRecording,
    SettingsTogglePlugin {
        id: String,
        enabled: bool,
    },
    SettingsToggleClipboardPersist(bool),
    SettingsToggleClipboardPage(bool),
    SettingsClearClipboard,
    SettingsToggleWebEngine {
        key: String,
        enabled: bool,
    },
    SettingsPickPluginPackage,
    SettingsInstallPluginPackage(String),
    SettingsToggleThirdPartyPlugin {
        id: String,
        enabled: bool,
    },
    SettingsUninstallThirdPartyPlugin(String),
    SettingsRestoreBundledPlugin {
        id: String,
    },
    SettingsSavePluginSetting {
        plugin_id: String,
        key: String,
        value: String,
    },
    SettingsPerfRefresh,
    SettingsPerfReset,
    SettingsPerfReleaseIdleCaches,
    PerfMonitorTick,
    SettingsAddFolder(String),
    SettingsRemoveFolder(String),
    SettingsRefreshFileIndex,
    SettingsToggleScopePinned {
        id: String,
        pinned: bool,
    },
    SettingsToggleHideEmptyTabs(bool),
    SettingsToggleDefaultSearchSource {
        key: String,
        enabled: bool,
    },
    SettingsToggleSourceHints(bool),
    SettingsToggleUpdateAutoCheck(bool),
    SettingsCheckUpdate,
    SettingsInstallUpdate,
    SettingsOpenUpdateDownload,
    SettingsRestartToUpdate,
    UpdateCheckFinished(Result<UpdateCheckSummary, String>),
    UpdateInstallFinished(Result<UpdateInstallSummary, String>),
    SettingsMoveScope {
        id: String,
        delta: i32,
    },
    SettingsMoveMatchPriority {
        id: String,
        delta: i32,
    },
    SettingsSetScopeHotkey {
        id: String,
        spec: String,
    },
    SettingsAddQuickLink {
        keyword: String,
        title: String,
        url_template: String,
    },
    SettingsRemoveQuickLink(String),
    SettingsClearSearchHistory,
    SettingsResetFrecency,
    SettingsOpenAbout,
    PageAction {
        key: String,
    },
    PageFilterEdited(String),
    PageRowSelected(usize),
    PageRowActivated(usize),
    PageRowSecondaryActivated(usize),
    PageMoveSelection(i32),
    PageDetailScroll {
        direction: i32,
        page: bool,
    },
    PageBlockCopy(usize),
    PageClosed,
    ClipboardTabAction(String),
    ClipboardTabPreviewRequested(usize),
    ClipboardTabRowSecondary(usize),
    OpenPathFailed {
        path: String,
        error: String,
    },
}

type EventCallback = Rc<dyn Fn(UiEvent)>;
type PendingContentHits = Arc<Mutex<Option<(u64, Vec<ContentHit>)>>>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum SettingsNested {
    Extension(String),
    Plugin(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppRoute {
    Search,
    SettingsRoot { tab: i32 },
    SettingsNested(SettingsNested),
    About,
}

impl AppRoute {
    fn is_search(&self) -> bool {
        matches!(self, Self::Search)
    }
}

#[derive(Debug)]
struct RouteState {
    stack: Vec<AppRoute>,
    last_settings_tab: i32,
}

impl RouteState {
    fn new() -> Self {
        Self {
            stack: vec![AppRoute::Search],
            last_settings_tab: 0,
        }
    }

    fn current(&self) -> &AppRoute {
        self.stack.last().unwrap_or(&AppRoute::Search)
    }

    fn is_search(&self) -> bool {
        self.current().is_search()
    }

    fn is_settings(&self) -> bool {
        matches!(
            self.current(),
            AppRoute::SettingsRoot { .. } | AppRoute::SettingsNested(_)
        )
    }

    fn is_about(&self) -> bool {
        matches!(self.current(), AppRoute::About)
    }

    fn settings_props(&self) -> Option<(i32, String, String)> {
        match self.current() {
            AppRoute::SettingsRoot { tab } => Some((*tab, String::new(), String::new())),
            AppRoute::SettingsNested(SettingsNested::Extension(id)) => {
                Some((3, id.clone(), String::new()))
            }
            AppRoute::SettingsNested(SettingsNested::Plugin(id)) => {
                Some((3, String::new(), id.clone()))
            }
            _ => None,
        }
    }

    fn settings_tab(&self) -> Option<i32> {
        match self.current() {
            AppRoute::SettingsRoot { tab } => Some(*tab),
            AppRoute::SettingsNested(_) => Some(3),
            _ => None,
        }
    }

    fn open_settings(&mut self, tab: Option<i32>) {
        if let Some(tab) = tab {
            self.last_settings_tab = tab;
            self.stack.clear();
            self.stack.push(AppRoute::Search);
            self.stack.push(AppRoute::SettingsRoot { tab });
            return;
        }
        match self.current() {
            AppRoute::Search => self.stack.push(AppRoute::SettingsRoot {
                tab: self.last_settings_tab,
            }),
            AppRoute::About => {
                let below_is_settings = self.stack.len() >= 2
                    && matches!(
                        self.stack[self.stack.len() - 2],
                        AppRoute::SettingsRoot { .. } | AppRoute::SettingsNested(_)
                    );
                if below_is_settings {
                    self.stack.pop();
                } else {
                    self.stack.clear();
                    self.stack.push(AppRoute::Search);
                    self.stack.push(AppRoute::SettingsRoot {
                        tab: self.last_settings_tab,
                    });
                }
            }
            AppRoute::SettingsRoot { .. } => {}
            AppRoute::SettingsNested(_) => {
                self.stack.clear();
                self.stack.push(AppRoute::Search);
                self.stack.push(AppRoute::SettingsRoot {
                    tab: self.last_settings_tab,
                });
            }
        }
    }

    fn set_settings_tab(&mut self, tab: i32) {
        self.last_settings_tab = tab;
        self.stack.clear();
        self.stack.push(AppRoute::Search);
        self.stack.push(AppRoute::SettingsRoot { tab });
    }

    fn open_nested(&mut self, nested: SettingsNested) {
        match self.current() {
            AppRoute::SettingsRoot { .. } => self.stack.push(AppRoute::SettingsNested(nested)),
            AppRoute::SettingsNested(_) => {
                if let Some(last) = self.stack.last_mut() {
                    *last = AppRoute::SettingsNested(nested);
                }
            }
            _ => {}
        }
    }

    fn open_about(&mut self) {
        if !self.is_about() {
            self.stack.push(AppRoute::About);
        }
    }

    fn back(&mut self) -> bool {
        if self.stack.len() > 1 {
            self.stack.pop();
            true
        } else {
            false
        }
    }

    fn reset_search(&mut self) {
        self.stack.clear();
        self.stack.push(AppRoute::Search);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FocusSuppression {
    NativeDialog,
    ForegroundHandoff,
}

#[derive(Debug, Default)]
struct FocusHideState {
    armed: bool,
    suppressions: HashMap<FocusSuppression, usize>,
    reset_scroll_pending: bool,
}

impl FocusHideState {
    fn suppress(&mut self, reason: FocusSuppression) {
        *self.suppressions.entry(reason).or_insert(0) += 1;
        self.armed = false;
    }

    fn release(&mut self, reason: FocusSuppression) {
        if let Some(count) = self.suppressions.get_mut(&reason) {
            if *count <= 1 {
                self.suppressions.remove(&reason);
            } else {
                *count -= 1;
            }
        }
    }

    fn consume(&mut self, reason: FocusSuppression) -> bool {
        if let Some(count) = self.suppressions.get_mut(&reason) {
            if *count <= 1 {
                self.suppressions.remove(&reason);
            } else {
                *count -= 1;
            }
            true
        } else {
            false
        }
    }

    fn is_suppressed(&self) -> bool {
        !self.suppressions.is_empty()
    }

    fn request_scroll_reset(&mut self) {
        self.reset_scroll_pending = true;
    }

    fn take_scroll_reset(&mut self) -> bool {
        std::mem::take(&mut self.reset_scroll_pending)
    }
}

/// Native confirmation dialogs opened through `ShellHost::confirm` (plugin
/// system actions) have no `LauncherWindow` handle; this counter lets the
/// launcher's focus-loss auto-hide stay out of their way while they are open.
static EXTERNAL_NATIVE_DIALOGS: AtomicUsize = AtomicUsize::new(0);

/// Marks the start of a native dialog opened outside `LauncherWindow` methods.
pub fn begin_external_native_dialog() {
    EXTERNAL_NATIVE_DIALOGS.fetch_add(1, Ordering::SeqCst);
}

/// Marks the end of a native dialog opened outside `LauncherWindow` methods.
pub fn end_external_native_dialog() {
    let _ = EXTERNAL_NATIVE_DIALOGS.try_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
        Some(count.saturating_sub(1))
    });
}

fn external_native_dialog_active() -> bool {
    EXTERNAL_NATIVE_DIALOGS.load(Ordering::SeqCst) > 0
}

struct LauncherState {
    rows: RefCell<RowStore>,
    actions: RefCell<Vec<UiAction>>,
    selected_action: RefCell<Option<usize>>,
    event_handler: RefCell<Option<EventCallback>>,
    pending_files: Arc<Mutex<Vec<FileHit>>>,
    pending_appended_files: Arc<Mutex<Vec<FileHit>>>,
    files_finished: Arc<Mutex<bool>>,
    pending_windows: Arc<Mutex<Vec<WindowHit>>>,
    pending_processes: Arc<Mutex<Vec<ProcessHit>>>,
    pending_content_hits: PendingContentHits,
    pending_plugin_events: Arc<Mutex<Vec<UiEvent>>>,
    pending_open_failures: Arc<Mutex<Vec<(String, String)>>>,
    perf_timer: slint::Timer,
    route: RefCell<RouteState>,
    focus: RefCell<FocusHideState>,
}

impl LauncherState {
    fn new() -> Self {
        Self {
            rows: RefCell::new(RowStore::new()),
            actions: RefCell::new(Vec::new()),
            selected_action: RefCell::new(None),
            event_handler: RefCell::new(None),
            pending_files: Arc::new(Mutex::new(Vec::new())),
            pending_appended_files: Arc::new(Mutex::new(Vec::new())),
            files_finished: Arc::new(Mutex::new(false)),
            pending_windows: Arc::new(Mutex::new(Vec::new())),
            pending_processes: Arc::new(Mutex::new(Vec::new())),
            pending_content_hits: Arc::new(Mutex::new(None)),
            pending_plugin_events: Arc::new(Mutex::new(Vec::new())),
            pending_open_failures: Arc::new(Mutex::new(Vec::new())),
            perf_timer: slint::Timer::default(),
            route: RefCell::new(RouteState::new()),
            focus: RefCell::new(FocusHideState::default()),
        }
    }

    fn set_event_handler(&self, handler: impl Fn(UiEvent) + 'static) {
        *self.event_handler.borrow_mut() = Some(Rc::new(handler));
    }

    fn emit(&self, event: UiEvent) {
        let handler = self.event_handler.borrow().clone();
        if let Some(handler) = handler {
            handler(event);
        }
    }
}

struct RowStore {
    items: Vec<LauncherItem>,
    icons: Vec<Option<slint::Image>>,
    selected_index: Option<usize>,
    model: Rc<VecModel<LauncherRow>>,
}

impl RowStore {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            icons: Vec::new(),
            selected_index: None,
            model: Rc::new(VecModel::from(Vec::new())),
        }
    }

    fn replace(&mut self, items: Vec<LauncherItem>, selected_id: Option<u64>) {
        let new_selected_index = selected_id
            .and_then(|selected_id| {
                items
                    .iter()
                    .position(|item| !item.is_header && item.id == selected_id)
            })
            .or_else(|| items.iter().position(|item| !item.is_header));
        let old_selected_id = self
            .selected_index
            .and_then(|index| self.items.get(index))
            .map(|item| item.id);
        let old_icons = self
            .items
            .iter()
            .zip(self.icons.iter())
            .filter_map(|(item, icon)| icon.clone().map(|icon| (item.id, icon)))
            .collect::<HashMap<_, _>>();
        let new_icons = items
            .iter()
            .map(|item| {
                old_icons
                    .get(&item.id)
                    .cloned()
                    .or_else(|| item.icon.as_ref().map(icon_to_slint_image))
            })
            .collect::<Vec<_>>();

        let shrank = ordered_subsequence_indices(&items, &self.items).filter(|mapping| {
            mapping
                .iter()
                .enumerate()
                .all(|(new_index, old_index)| items[new_index] == self.items[*old_index])
        });
        let grew = ordered_subsequence_indices(&self.items, &items).filter(|mapping| {
            mapping
                .iter()
                .enumerate()
                .all(|(old_index, new_index)| self.items[old_index] == items[*new_index])
        });

        if let Some(new_to_old) = shrank {
            let mut retained = vec![false; self.items.len()];
            for old_index in new_to_old {
                retained[old_index] = true;
            }
            for index in (0..retained.len()).rev() {
                if !retained[index] {
                    self.model.remove(index);
                    self.items.remove(index);
                }
            }
            self.items = items;
        } else if let Some(old_to_new) = grew {
            let mut old_cursor = 0;
            let old_items = std::mem::take(&mut self.items);
            for (new_index, item) in items.iter().enumerate() {
                if old_to_new.get(old_cursor) == Some(&new_index) {
                    debug_assert_eq!(old_items[old_cursor].id, item.id);
                    old_cursor += 1;
                } else {
                    self.model.insert(
                        new_index,
                        row_for(item, false, new_icons[new_index].as_ref()),
                    );
                }
            }
            self.items = items;
        } else {
            self.model.clear();
            self.items = items;
            self.selected_index = new_selected_index;
            for (index, item) in self.items.iter().enumerate() {
                self.model.push(row_for(
                    item,
                    new_selected_index == Some(index),
                    new_icons[index].as_ref(),
                ));
            }
        }
        self.icons = new_icons;

        let old_selected_index_now =
            old_selected_id.and_then(|id| self.items.iter().position(|item| item.id == id));
        self.selected_index = new_selected_index;

        if let Some(index) = old_selected_index_now
            && Some(index) != new_selected_index
        {
            self.model.set_row_data(
                index,
                row_for(&self.items[index], false, self.icons[index].as_ref()),
            );
        }
        if let Some(index) = new_selected_index
            && Some(index) != old_selected_index_now
        {
            self.model.set_row_data(
                index,
                row_for(&self.items[index], true, self.icons[index].as_ref()),
            );
        }
    }

    fn presentation_model(&self) -> ModelRc<LauncherRow> {
        ModelRc::new(self.model.clone())
    }

    fn select_index(&mut self, index: usize) -> Option<LauncherItem> {
        if index >= self.items.len() || self.items[index].is_header {
            return None;
        }

        if self.selected_index != Some(index) {
            if let Some(previous_index) = self.selected_index {
                self.model.set_row_data(
                    previous_index,
                    row_for(
                        &self.items[previous_index],
                        false,
                        self.icons[previous_index].as_ref(),
                    ),
                );
            }

            self.selected_index = Some(index);
            self.model.set_row_data(
                index,
                row_for(&self.items[index], true, self.icons[index].as_ref()),
            );
        }

        self.items.get(index).cloned()
    }

    fn select_delta(&mut self, delta: i32) -> Option<LauncherItem> {
        let selectable = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| (!item.is_header).then_some(idx))
            .collect::<Vec<_>>();
        if selectable.is_empty() {
            return None;
        }
        let current_pos = self
            .selected_index
            .and_then(|idx| selectable.iter().position(|&s| s == idx))
            .unwrap_or(0) as isize;
        let next_pos =
            (current_pos + delta as isize).rem_euclid(selectable.len() as isize) as usize;
        self.select_index(selectable[next_pos])
    }

    fn selected_item(&self) -> Option<&LauncherItem> {
        self.selected_index
            .and_then(|index| self.items.get(index))
            .filter(|item| !item.is_header)
    }

    fn selected_offset_y(&self) -> f32 {
        let Some(selected) = self.selected_index else {
            return 0.0;
        };
        self.items
            .iter()
            .take(selected)
            .map(|item| if item.is_header { 24.0 } else { 42.0 })
            .sum()
    }
}

fn row_for(item: &LauncherItem, selected: bool, icon: Option<&slint::Image>) -> LauncherRow {
    let has_icon = !item.is_header && icon.is_some();
    LauncherRow {
        title: SharedString::from(item.title.as_str()),
        subtitle: SharedString::from(item.subtitle.as_str()),
        description: SharedString::from(item.description.as_str()),
        group: SharedString::from(item.group.as_str()),
        icon_text: SharedString::from(item.icon_text.as_str()),
        icon_kind: SharedString::from(item.icon_kind.as_str()),
        icon: icon.cloned().unwrap_or_default(),
        has_icon,
        accent: i32::from(item.accent),
        shortcut: SharedString::from(item.shortcut.as_str()),
        selected: selected && !item.is_header,
        is_header: item.is_header,
    }
}

fn icon_to_slint_image(icon: &IconImage) -> slint::Image {
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(icon.width, icon.height);
    let destination = buffer.make_mut_bytes();
    let copy_len = destination.len().min(icon.rgba.len());
    destination[..copy_len].copy_from_slice(&icon.rgba[..copy_len]);
    slint::Image::from_rgba8(buffer)
}

fn ordered_subsequence_indices<T>(needle: &[T], haystack: &[T]) -> Option<Vec<usize>>
where
    T: PartialEq,
{
    let mut positions = Vec::with_capacity(needle.len());
    let mut cursor = 0;
    for item in needle {
        let relative = haystack[cursor..]
            .iter()
            .position(|candidate| candidate == item)?;
        let position = cursor + relative;
        positions.push(position);
        cursor = position + 1;
    }
    Some(positions)
}

fn selected_row_event(store: &mut RowStore, index: usize) -> Option<UiEvent> {
    store
        .select_index(index)
        .map(|item| UiEvent::RowSelected(item.id))
}

fn moved_row_event(store: &mut RowStore, delta: i32) -> Option<UiEvent> {
    store
        .select_delta(delta)
        .map(|item| UiEvent::RowSelected(item.id))
}

fn activated_row_event(store: &RowStore) -> Option<UiEvent> {
    store
        .selected_item()
        .or_else(|| store.items.iter().find(|item| !item.is_header))
        .map(|item| UiEvent::RowActivated(item.id))
}

fn clicked_row_event(store: &RowStore) -> Option<UiEvent> {
    store
        .selected_item()
        .or_else(|| store.items.iter().find(|item| !item.is_header))
        .map(|item| UiEvent::RowClicked(item.id))
}

fn secondary_row_event(store: &RowStore) -> Option<UiEvent> {
    store
        .selected_item()
        .or_else(|| store.items.iter().find(|item| !item.is_header))
        .map(|item| UiEvent::RowSecondaryActivated(item.id))
}

fn query_edited_event(text: SharedString) -> UiEvent {
    UiEvent::QueryEdited {
        text: text.to_string(),
        at: Instant::now(),
    }
}

#[derive(Clone)]
pub struct LauncherHandle {
    ui: slint::Weak<LauncherUi>,
    state: std::rc::Weak<LauncherState>,
    tray: std::rc::Weak<RefCell<Option<Rc<PipitTray>>>>,
    current_theme: std::rc::Weak<RefCell<Option<UiThemePalette>>>,
}

impl LauncherHandle {
    pub fn upgrade(&self) -> Option<LauncherWindow> {
        Some(LauncherWindow {
            ui: self.ui.upgrade()?,
            state: self.state.upgrade()?,
            tray: self.tray.upgrade()?,
            current_theme: self.current_theme.upgrade()?,
        })
    }
}

const ACTIVATION_TOGGLE: i32 = 0;
const ACTIVATION_SHOW: i32 = 1;
const ACTIVATION_SHOW_WITH_SCOPE: i32 = 2;
/// Reveals a hidden launcher without toggling a visible one off. Used by the
/// macOS app activation/reopen bridge and other re-display signals.
const ACTIVATION_SHOW_IF_HIDDEN: i32 = 3;

#[derive(Clone)]
pub struct LauncherActivationHandle {
    ui: slint::Weak<LauncherUi>,
}

impl LauncherActivationHandle {
    /// Posts an activation request to the event loop. The UI callback owns the
    /// window state, so this handle stays `Send` without a process-global slot.
    fn request(&self, action: i32, scope_id: String) {
        let ui = self.ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_activation_requested(action, scope_id.into());
            }
        });
    }

    pub fn toggle(&self) {
        self.request(ACTIVATION_TOGGLE, String::new());
    }

    pub fn show(&self) {
        self.request(ACTIVATION_SHOW, String::new());
    }

    pub fn show_with_scope(&self, scope_id: String) {
        self.request(ACTIVATION_SHOW_WITH_SCOPE, scope_id);
    }

    /// Shows the launcher only when it is hidden; a visible launcher is left
    /// untouched so app-activation signals never toggle the window away.
    pub fn show_if_hidden(&self) {
        self.request(ACTIVATION_SHOW_IF_HIDDEN, String::new());
    }
}

#[derive(Clone)]
pub struct LauncherClipboardHandle {
    ui: slint::Weak<LauncherUi>,
    pending: Arc<Mutex<Vec<UiEvent>>>,
}

impl LauncherClipboardHandle {
    pub fn report(&self, text: String) {
        let ui = self.ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_clipboard_captured(text.into());
            }
        });
    }

    pub fn report_image(&self, image: pipit_protocol::view::ClipboardImageInfo) {
        self.report_event(UiEvent::ClipboardImageCaptured(image));
    }

    pub fn report_image_skipped(&self, reason: pipit_protocol::view::ClipboardSkipReason) {
        self.report_event(UiEvent::ClipboardImageSkipped(reason));
    }

    /// Reports the outcome of an asynchronous paste-back of a clipboard image.
    pub fn report_image_copied(&self, error: Option<String>) {
        self.report_event(UiEvent::ClipboardImageCopied { error });
    }

    fn report_event(&self, event: UiEvent) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.push(event);
        }
        let ui = self.ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_files_ready();
            }
        });
    }
}

#[derive(Clone)]
pub struct SettingsPickerHandle {
    ui: Option<slint::Weak<LauncherUi>>,
}

impl SettingsPickerHandle {
    pub fn set_install_pkg_path(&self, path: String) {
        let Some(ui) = self.ui.clone() else {
            return;
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                ui.set_settings_install_pkg_path(path.into());
                ui.window().request_redraw();
            }
        });
    }
}

#[derive(Clone)]
pub struct LauncherFilesHandle {
    ui: slint::Weak<LauncherUi>,
    pending: Arc<Mutex<Vec<FileHit>>>,
    pending_appended: Arc<Mutex<Vec<FileHit>>>,
    finished: Arc<Mutex<bool>>,
    pending_windows: Arc<Mutex<Vec<WindowHit>>>,
    pending_processes: Arc<Mutex<Vec<ProcessHit>>>,
    pending_content_hits: PendingContentHits,
    pending_open_failures: Arc<Mutex<Vec<(String, String)>>>,
}

#[derive(Clone)]
pub struct LauncherPluginHandle {
    ui: slint::Weak<LauncherUi>,
    pending: Arc<Mutex<Vec<UiEvent>>>,
}

impl LauncherPluginHandle {
    pub fn report(&self, event: UiEvent) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.push(event);
        }
        let ui = self.ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_files_ready();
            }
        });
    }
}

impl LauncherFilesHandle {
    pub fn report(&self, files: Vec<FileHit>) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.extend(files);
        }
        let ui = self.ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_files_ready();
            }
        });
    }

    pub fn report_appended(&self, files: Vec<FileHit>) {
        if files.is_empty() {
            return;
        }
        if let Ok(mut pending) = self.pending_appended.lock() {
            pending.extend(files);
        }
        let ui = self.ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_files_ready();
            }
        });
    }

    pub fn report_finished(&self) {
        if let Ok(mut finished) = self.finished.lock() {
            *finished = true;
        }
        let ui = self.ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_files_ready();
            }
        });
    }

    pub fn report_windows(&self, windows: Vec<WindowHit>) {
        if let Ok(mut pending) = self.pending_windows.lock() {
            pending.extend(windows);
        }
        let ui = self.ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_files_ready();
            }
        });
    }

    pub fn report_processes(&self, processes: Vec<ProcessHit>) {
        if let Ok(mut pending) = self.pending_processes.lock() {
            pending.extend(processes);
        }
        let ui = self.ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_files_ready();
            }
        });
    }

    pub fn report_content_hits(&self, generation: u64, hits: Vec<ContentHit>) {
        if let Ok(mut pending) = self.pending_content_hits.lock() {
            *pending = Some((generation, hits));
        }
        let ui = self.ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_files_ready();
            }
        });
    }

    pub fn report_open_failure(&self, path: String, error: String) {
        if let Ok(mut pending) = self.pending_open_failures.lock() {
            pending.push((path, error));
        }
        let ui = self.ui.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = ui.upgrade() {
                ui.invoke_files_ready();
            }
        });
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct UiOptions {
    hide_on_focus_lost: bool,
}

pub struct LauncherWindow {
    ui: LauncherUi,
    state: Rc<LauncherState>,
    tray: Rc<RefCell<Option<Rc<PipitTray>>>>,
    current_theme: Rc<RefCell<Option<UiThemePalette>>>,
}

/// K5: 该区默认选中的 chip 下标 = active chip，没有则第 0 个。
fn default_scope_chip_index(chips: &[SearchScopeChipItem]) -> i32 {
    chips
        .iter()
        .position(|chip| chip.active)
        .map_or(0, |index| index as i32)
}

fn scope_chip_item(chip: SearchScopeChipItem) -> SearchScopeChip {
    SearchScopeChip {
        key: chip.key.into(),
        label: chip.label.into(),
        count: chip.count as i32,
        active: chip.active,
        empty: chip.empty,
    }
}

impl LauncherWindow {
    pub fn new() -> Result<Self, slint::PlatformError> {
        Self::new_with_options(UiOptions::default())
    }

    pub fn new_product() -> Result<Self, slint::PlatformError> {
        Self::new_with_options(UiOptions {
            hide_on_focus_lost: true,
        })
    }

    fn new_with_options(options: UiOptions) -> Result<Self, slint::PlatformError> {
        select_backend()?;

        let ui = LauncherUi::new()?;
        ui.set_app_version(env!("CARGO_PKG_VERSION").into());
        let state = Rc::new(LauncherState::new());

        wire_activation_callback(&ui, &state);

        let close_state = Rc::downgrade(&state);
        ui.window().on_close_requested(move || {
            if let Some(state) = close_state.upgrade() {
                begin_launcher_hide(&state);
            }
            CloseRequestResponse::HideWindow
        });
        install_window_events(&ui, &state, options.hide_on_focus_lost);
        wire_settings_callbacks(&ui, &state);

        let query_state = Rc::downgrade(&state);
        ui.on_query_edited(move |text| {
            if let Some(state) = query_state.upgrade() {
                state.emit(query_edited_event(text));
            }
        });

        let clipboard_state = Rc::downgrade(&state);
        ui.on_clipboard_captured(move |text| {
            if let Some(state) = clipboard_state.upgrade() {
                state.emit(UiEvent::ClipboardCaptured(text.to_string()));
            }
        });

        let files_state = Rc::downgrade(&state);
        let pending_files = Arc::clone(&state.pending_files);
        let pending_plugin_events = Arc::clone(&state.pending_plugin_events);
        let pending_appended_files = Arc::clone(&state.pending_appended_files);
        let files_finished = Arc::clone(&state.files_finished);
        let pending_windows = Arc::clone(&state.pending_windows);
        let pending_processes = Arc::clone(&state.pending_processes);
        let pending_content_hits = Arc::clone(&state.pending_content_hits);
        let pending_open_failures = Arc::clone(&state.pending_open_failures);
        ui.on_files_ready(move || {
            let files = pending_files
                .lock()
                .ok()
                .map(|mut pending| std::mem::take(&mut *pending))
                .unwrap_or_default();
            let finished = files_finished
                .lock()
                .map(|finished| *finished)
                .unwrap_or(false);
            let appended_files = pending_appended_files
                .lock()
                .ok()
                .map(|mut pending| std::mem::take(&mut *pending))
                .unwrap_or_default();
            let windows = pending_windows
                .lock()
                .ok()
                .map(|mut pending| std::mem::take(&mut *pending))
                .unwrap_or_default();
            let processes = pending_processes
                .lock()
                .ok()
                .map(|mut pending| std::mem::take(&mut *pending))
                .unwrap_or_default();
            let content_hits = pending_content_hits
                .lock()
                .ok()
                .and_then(|mut pending| pending.take());
            let open_failures = pending_open_failures
                .lock()
                .ok()
                .map(|mut pending| std::mem::take(&mut *pending))
                .unwrap_or_default();
            let plugin_events = pending_plugin_events
                .lock()
                .ok()
                .map(|mut pending| std::mem::take(&mut *pending))
                .unwrap_or_default();
            if let Some(state) = files_state.upgrade() {
                state.emit(UiEvent::FilesReady { files, finished });
                if !appended_files.is_empty() {
                    state.emit(UiEvent::FilesAppended(appended_files));
                }
                if !windows.is_empty() {
                    state.emit(UiEvent::WindowsReady(windows));
                }
                if !processes.is_empty() {
                    state.emit(UiEvent::ProcessesReady(processes));
                }
                if let Some((generation, hits)) = content_hits {
                    state.emit(UiEvent::ContentHitsReady { generation, hits });
                }
                for (path, error) in open_failures {
                    state.emit(UiEvent::OpenPathFailed { path, error });
                }
                for event in plugin_events {
                    state.emit(event);
                }
            }
        });

        let shown_state = Rc::downgrade(&state);
        ui.on_launcher_shown(move || {
            if let Some(state) = shown_state.upgrade() {
                state.emit(UiEvent::LauncherShown);
            }
        });

        let hidden_state = Rc::downgrade(&state);
        ui.on_launcher_hidden(move || {
            if let Some(state) = hidden_state.upgrade() {
                state.emit(UiEvent::LauncherHidden);
            }
        });

        let shown_scope_state = Rc::downgrade(&state);
        ui.on_launcher_shown_with_scope(move |scope_id| {
            if let Some(state) = shown_scope_state.upgrade() {
                state.emit(UiEvent::LauncherShownWithScope(scope_id.to_string()));
            }
        });

        let selected_state = Rc::downgrade(&state);
        let selected_ui = ui.as_weak();
        ui.on_row_selected(move |index| {
            let Some(state) = selected_state.upgrade() else {
                return;
            };
            let event = {
                let mut rows = state.rows.borrow_mut();
                selected_row_event(&mut rows, index.max(0) as usize)
            };
            if let Some(ui) = selected_ui.upgrade() {
                close_actions_ui(&ui, &state);
                update_selected_preview(&ui, &state);
            }
            if let Some(event) = event {
                state.emit(event);
            }
        });

        let moved_state = Rc::downgrade(&state);
        let moved_ui = ui.as_weak();
        ui.on_move_selection(move |delta| {
            let Some(state) = moved_state.upgrade() else {
                return;
            };
            let event = {
                let mut rows = state.rows.borrow_mut();
                moved_row_event(&mut rows, delta)
            };
            if let Some(ui) = moved_ui.upgrade() {
                update_selected_preview(&ui, &state);
            }
            if let Some(event) = event {
                state.emit(event);
            }
        });

        let activated_state = Rc::downgrade(&state);
        ui.on_row_activated(move || {
            let Some(state) = activated_state.upgrade() else {
                return;
            };
            let event = activated_row_event(&state.rows.borrow());
            if let Some(event) = event {
                state.emit(event);
            }
        });

        wire_row_clicked_callback(&ui, &state);

        let secondary_state = Rc::downgrade(&state);
        ui.on_row_secondary_activated(move || {
            let Some(state) = secondary_state.upgrade() else {
                return;
            };
            let event = secondary_row_event(&state.rows.borrow());
            if let Some(event) = event {
                state.emit(event);
            }
        });

        let page_action_state = Rc::downgrade(&state);
        ui.on_page_action(move |key| {
            if let Some(state) = page_action_state.upgrade() {
                state.emit(UiEvent::PageAction {
                    key: key.to_string(),
                });
            }
        });

        let page_filter_state = Rc::downgrade(&state);
        ui.on_page_filter_edited(move |text| {
            if let Some(state) = page_filter_state.upgrade() {
                state.emit(UiEvent::PageFilterEdited(text.to_string()));
            }
        });

        let page_selected_state = Rc::downgrade(&state);
        ui.on_page_row_selected(move |index| {
            if let Some(state) = page_selected_state.upgrade() {
                state.emit(UiEvent::PageRowSelected(index.max(0) as usize));
            }
        });

        let page_activated_state = Rc::downgrade(&state);
        ui.on_page_row_activated(move |index| {
            if let Some(state) = page_activated_state.upgrade() {
                state.emit(UiEvent::PageRowActivated(index.max(0) as usize));
            }
        });

        let page_secondary_state = Rc::downgrade(&state);
        ui.on_page_row_secondary_activated(move |index| {
            if let Some(state) = page_secondary_state.upgrade() {
                state.emit(UiEvent::PageRowSecondaryActivated(index.max(0) as usize));
            }
        });

        let page_move_state = Rc::downgrade(&state);
        ui.on_page_move_selection(move |delta| {
            if let Some(state) = page_move_state.upgrade() {
                state.emit(UiEvent::PageMoveSelection(delta));
            }
        });

        let page_detail_scroll_state = Rc::downgrade(&state);
        ui.on_page_detail_scroll(move |direction, page| {
            if let Some(state) = page_detail_scroll_state.upgrade() {
                state.emit(UiEvent::PageDetailScroll { direction, page });
            }
        });

        wire_page_block_copy_callback(&ui, &state);

        let page_close_ui = ui.as_weak();
        let page_close_state = Rc::downgrade(&state);
        ui.on_page_close_requested(move || {
            if let Some(ui) = page_close_ui.upgrade() {
                clear_page_ui(&ui);
                ui.invoke_focus_search();
            }
            if let Some(state) = page_close_state.upgrade() {
                state.emit(UiEvent::PageClosed);
            }
        });

        let tab_action_state = Rc::downgrade(&state);
        ui.on_clipboard_tab_action(move |key| {
            if let Some(state) = tab_action_state.upgrade() {
                state.emit(UiEvent::ClipboardTabAction(key.to_string()));
            }
        });

        let tab_preview_state = Rc::downgrade(&state);
        ui.on_clipboard_tab_preview_requested(move |index| {
            if let Some(state) = tab_preview_state.upgrade() {
                state.emit(UiEvent::ClipboardTabPreviewRequested(index.max(0) as usize));
            }
        });

        let tab_secondary_state = Rc::downgrade(&state);
        ui.on_clipboard_tab_row_secondary(move |index| {
            if let Some(state) = tab_secondary_state.upgrade() {
                state.emit(UiEvent::ClipboardTabRowSecondary(index.max(0) as usize));
            }
        });

        let scope_state = Rc::downgrade(&state);
        ui.on_scope_selected(move |key| {
            if let Some(state) = scope_state.upgrade() {
                state.emit(UiEvent::ScopeSelected(key.to_string()));
            }
        });

        let cycle_scope_state = Rc::downgrade(&state);
        ui.on_cycle_scope(move |delta| {
            if let Some(state) = cycle_scope_state.upgrade() {
                state.emit(UiEvent::CycleScope(delta));
            }
        });

        let cycle_primary_scope_state = Rc::downgrade(&state);
        ui.on_cycle_primary_scope(move |delta| {
            if let Some(state) = cycle_primary_scope_state.upgrade() {
                state.emit(UiEvent::CyclePrimaryScope(delta));
            }
        });

        let horiz_scope_ui = ui.as_weak();
        let horiz_scope_state = Rc::downgrade(&state);
        ui.on_try_horizontal_scope_switch(move |delta| {
            let Some(ui) = horiz_scope_ui.upgrade() else {
                return false;
            };
            let text = ui.get_query_text();
            let cursor = ui.get_query_cursor_byte_offset().max(0) as usize;
            if horizontal_scope_switch_allowed(text.as_str(), cursor, delta) {
                if let Some(state) = horiz_scope_state.upgrade() {
                    state.emit(UiEvent::CycleScope(delta));
                }
                true
            } else {
                false
            }
        });

        let tool_token_state = Rc::downgrade(&state);
        ui.on_tool_token_dismissed(move || {
            if let Some(state) = tool_token_state.upgrade() {
                state.emit(UiEvent::ToolTokenDismissed);
            }
        });

        let escape_state = Rc::downgrade(&state);
        ui.on_escape_pressed(move || {
            if let Some(state) = escape_state.upgrade() {
                state.emit(UiEvent::EscapePressed);
            }
        });

        let requested_state = Rc::downgrade(&state);
        ui.on_actions_requested(move || {
            if let Some(state) = requested_state.upgrade() {
                state.emit(UiEvent::ActionsRequested);
            }
        });

        let dismissed_state = Rc::downgrade(&state);
        let dismissed_ui = ui.as_weak();
        ui.on_actions_dismissed(move || {
            let Some(state) = dismissed_state.upgrade() else {
                return;
            };
            if let Some(ui) = dismissed_ui.upgrade() {
                close_actions_ui(&ui, &state);
                ui.invoke_focus_search();
            }
            state.emit(UiEvent::ActionsDismissed);
        });

        let action_selected_state = Rc::downgrade(&state);
        let action_selected_ui = ui.as_weak();
        ui.on_action_selected(move |index| {
            let Some(state) = action_selected_state.upgrade() else {
                return;
            };
            let Some(ui) = action_selected_ui.upgrade() else {
                return;
            };
            select_action(&ui, &state, index.max(0) as usize);
        });

        let action_moved_state = Rc::downgrade(&state);
        let action_moved_ui = ui.as_weak();
        ui.on_move_action(move |delta| {
            let Some(state) = action_moved_state.upgrade() else {
                return;
            };
            let Some(ui) = action_moved_ui.upgrade() else {
                return;
            };
            move_action_selection(&ui, &state, delta);
        });

        let action_activated_state = Rc::downgrade(&state);
        ui.on_action_activated(move || {
            let Some(state) = action_activated_state.upgrade() else {
                return;
            };
            let index = *state.selected_action.borrow();
            if let Some(index) = index {
                state.emit(UiEvent::ActionActivated(index));
            }
        });

        let dismiss_ui = ui.as_weak();
        let dismiss_state = Rc::downgrade(&state);
        ui.on_dismiss_requested(move || {
            let (Some(ui), Some(state)) = (dismiss_ui.upgrade(), dismiss_state.upgrade()) else {
                return;
            };
            if foreground_is_lock_screen() {
                state
                    .focus
                    .borrow_mut()
                    .suppress(FocusSuppression::ForegroundHandoff);
            }
            let was_foreground = launcher_is_foreground(&ui);
            hide_launcher_ui(&ui, &state);
            restore_external_foreground(was_foreground);
        });

        let settings_requested_state = Rc::downgrade(&state);
        ui.on_settings_requested(move || {
            if let Some(state) = settings_requested_state.upgrade() {
                state.emit(UiEvent::SettingsRequested);
            }
        });

        let current_theme: Rc<RefCell<Option<UiThemePalette>>> = Rc::new(RefCell::new(None));
        let tray = if options.hide_on_focus_lost {
            let tray = Rc::new(PipitTray::new()?);
            let show_weak = ui.as_weak();
            let show_state = Rc::downgrade(&state);
            tray.on_show_requested(move || show_launcher_if_hidden(&show_weak, &show_state));
            let tray_quick_state = Rc::downgrade(&state);
            tray.on_quick_item_activated(move |id| {
                if let Some(state) = tray_quick_state.upgrade() {
                    state.emit(UiEvent::TrayQuickItemActivated(id.to_string()));
                }
            });
            let tray_settings_state = Rc::downgrade(&state);
            tray.on_settings_requested(move || {
                if let Some(state) = tray_settings_state.upgrade() {
                    state.emit(UiEvent::SettingsRequested);
                }
            });
            let tray_about_state = Rc::downgrade(&state);
            tray.on_about_requested(move || {
                if let Some(state) = tray_about_state.upgrade() {
                    state.emit(UiEvent::SettingsOpenAbout);
                }
            });
            tray.on_quit_requested(|| {
                let _ = slint::quit_event_loop();
            });
            tray.show()?;
            Some(tray)
        } else {
            None
        };

        sync_route_to_ui(&ui, &state);
        let window = Self {
            ui,
            state,
            tray: Rc::new(RefCell::new(tray)),
            current_theme,
        };
        window.refresh_rows();
        window.refresh_selected_preview();
        Ok(window)
    }

    pub fn set_rows(&self, rows: Vec<LauncherItem>, selected: Option<u64>) {
        // Switching scope resets both the selection and the scroll position so
        // the new list opens at its first row instead of jumping to whatever
        // old row index happened to stay selected.
        let reset_scroll = self.state.focus.borrow_mut().take_scroll_reset();
        let selected = if reset_scroll {
            rows.iter()
                .find(|item| !item.is_header)
                .map(|item| item.id)
                .or(selected)
        } else {
            selected
        };
        let previous_selected = self.state.rows.borrow().selected_item().map(|item| item.id);
        let next_selected = selected
            .filter(|id| rows.iter().any(|item| !item.is_header && item.id == *id))
            .or_else(|| rows.iter().find(|item| !item.is_header).map(|item| item.id));
        let keep_actions = self.ui.get_actions_open()
            && previous_selected == next_selected
            && !self.state.actions.borrow().is_empty();
        if !keep_actions {
            self.close_actions();
        }
        {
            let mut store = self.state.rows.borrow_mut();
            store.replace(rows, selected);
        }
        self.refresh_rows();
        self.refresh_selected_preview();
        if reset_scroll {
            self.ui.invoke_reset_rows_scroll();
        }
        sync_launcher_window_size(&self.ui);
    }

    pub fn set_tray_quick_items(&self, items: &[TrayQuickItem]) {
        if let Some(tray) = self.tray.borrow().as_ref() {
            let rows: Vec<TrayQuickMenuItem> = items
                .iter()
                .filter(|item| item.enabled)
                .map(|item| TrayQuickMenuItem {
                    id: item.id.clone().into(),
                    title: item.title.clone().into(),
                })
                .collect();
            tray.set_quick_items(ModelRc::new(VecModel::from(rows)));
        }
    }

    /// Updates the menu-bar/tray tooltip, e.g. to surface a hotkey warning.
    pub fn set_tray_tooltip(&self, tooltip: &str) {
        if let Some(tray) = self.tray.borrow().as_ref() {
            tray.set_tooltip_text(tooltip.into());
        }
    }

    pub fn show_and_focus(&self) {
        self.state.focus.borrow_mut().armed = false;
        if !self.ui.window().is_visible() {
            prepare_launcher_surface(&self.ui);
            let _ = self.ui.show();
        }
        sync_perf_timer(&self.ui, &self.state);
        center_and_activate(&self.ui);
        focus_after_show(&self.ui);
        self.ui.window().request_redraw();
        schedule_center_and_activate(self.ui.as_weak(), Rc::downgrade(&self.state));
    }

    pub fn set_status(&self, status: &str) {
        self.ui.set_status_text(status.into());
    }

    pub fn set_query(&self, query: &str) {
        self.set_query_with_cursor(query, query.len());
    }

    pub fn focus_search(&self) {
        self.ui.invoke_focus_search();
    }

    pub fn set_query_with_cursor(&self, query: &str, byte_offset: usize) {
        let byte_offset = query
            .char_indices()
            .map(|(index, _)| index)
            .chain(std::iter::once(query.len()))
            .take_while(|index| *index <= byte_offset)
            .last()
            .unwrap_or(0);
        self.ui
            .invoke_set_query_with_cursor(query.into(), byte_offset as i32);
        sync_launcher_window_size(&self.ui);
    }

    pub fn set_active_tool(&self, prefix: &str, label: &str) {
        self.ui.set_active_tool_prefix(prefix.into());
        self.ui.set_active_tool_label(label.into());
        sync_launcher_window_size(&self.ui);
    }

    /// K5: 该区默认选中的 chip 下标 = active chip，没有则第 0 个。
    pub fn set_scope_chips(&self, chips: Vec<SearchScopeChipItem>) {
        let nav_index = default_scope_chip_index(&chips);
        let rows: Vec<SearchScopeChip> = chips.into_iter().map(scope_chip_item).collect();
        self.ui.set_scope_chips(ModelRc::new(VecModel::from(rows)));
        self.ui.set_nav_primary_chip_index(nav_index);
    }

    pub fn set_scope_state(
        &self,
        active_id: &str,
        active_label: &str,
        placeholder: &str,
        primary_chips: Vec<SearchScopeChipItem>,
        sub_chips: Vec<SearchScopeChipItem>,
    ) {
        if self.ui.get_active_scope_label().as_str() != active_label {
            self.state.focus.borrow_mut().request_scroll_reset();
        }
        if self.ui.get_active_scope_id().as_str() != active_id {
            self.ui.set_clipboard_tab_preview_open(false);
        }
        self.ui.set_active_scope_id(active_id.into());
        self.ui.set_active_scope_label(active_label.into());
        self.ui.set_search_placeholder(placeholder.into());
        self.set_scope_chips(primary_chips);
        let nav_index = default_scope_chip_index(&sub_chips);
        let sub_rows: Vec<SearchScopeChip> = sub_chips.into_iter().map(scope_chip_item).collect();
        self.ui
            .set_sub_scope_chips(ModelRc::new(VecModel::from(sub_rows)));
        self.ui.set_nav_sub_chip_index(nav_index);
        // K5: a vanished zone (e.g. sub-scope bar emptied) must fall to the nearest
        // existing zone instead of stranding nav-zone on a region that no longer exists.
        self.ui.invoke_normalize_nav_zone();
        sync_launcher_window_size(&self.ui);
    }

    /// Applies the inline 剪贴板 scope tab model (rich rows, persistence
    /// state, context actions and summary) without opening a secondary page.
    pub fn set_clipboard_tab(
        &self,
        rows: Vec<PageRowItem>,
        selected_row: i32,
        persist_enabled: bool,
        actions: Vec<PageActionItem>,
        summary: &str,
        has_history: bool,
    ) {
        let rows: Vec<PageRow> = rows
            .iter()
            .map(|row| {
                let (icon, has_icon) = row
                    .icon
                    .as_ref()
                    .map(|icon| (icon_to_slint_image(icon), true))
                    .unwrap_or_default();
                PageRow {
                    id: row.id as i32,
                    title: row.title.as_str().into(),
                    subtitle: row.subtitle.as_str().into(),
                    icon_kind: row.icon_kind.as_str().into(),
                    icon_text: row.icon_text.as_str().into(),
                    accent: i32::from(row.accent),
                    selected: row.selected,
                    pinned: row.pinned,
                    previewable: row.previewable,
                    icon,
                    has_icon,
                }
            })
            .collect();
        let actions: Vec<PageAction> = actions
            .iter()
            .map(|action| PageAction {
                key: action.key.as_str().into(),
                label: action.label.as_str().into(),
                primary: action.primary,
                danger: action.danger,
                align_right: action.align_right,
            })
            .collect();
        self.ui
            .set_clipboard_tab_rows(ModelRc::new(VecModel::from(rows)));
        self.ui.set_clipboard_tab_selected_row(selected_row);
        self.ui.set_clipboard_tab_persist_enabled(persist_enabled);
        self.ui
            .set_clipboard_tab_actions(ModelRc::new(VecModel::from(actions)));
        self.ui.set_clipboard_tab_summary(summary.into());
        self.ui.set_clipboard_tab_has_history(has_history);
        self.ui.window().request_redraw();
    }

    pub fn set_clipboard_tab_selected_row(&self, index: i32) {
        self.ui.set_clipboard_tab_selected_row(index);
        self.ui.invoke_scroll_clipboard_tab_row(index);
    }

    /// Shows the clipboard preview dialog for the selected long-text / image
    /// entry and focuses its key scope.
    pub fn show_clipboard_tab_preview(
        &self,
        blocks: Vec<LauncherPageBlock>,
        preview_image: Option<IconImage>,
        has_preview_image: bool,
    ) {
        let blocks = page_blocks_to_slint(&blocks);
        let (preview_image, has_preview_image) = preview_image
            .as_ref()
            .map(|icon| (icon_to_slint_image(icon), has_preview_image))
            .unwrap_or((slint::Image::default(), false));
        self.ui
            .set_clipboard_tab_blocks(ModelRc::new(VecModel::from(blocks)));
        self.ui.set_clipboard_tab_preview_image(preview_image);
        self.ui
            .set_clipboard_tab_preview_has_image(has_preview_image);
        self.ui.invoke_open_clipboard_tab_preview();
        self.ui.window().request_redraw();
    }

    pub fn apply_theme(&self, palette: &UiThemePalette) {
        *self.current_theme.borrow_mut() = Some(palette.clone());
        apply_palette_to_global(self.ui.global::<Theme>(), palette);
        self.ui.window().request_redraw();
    }

    pub fn show_page(&self, page: LauncherPage) {
        self.close_actions();
        if !self.state.route.borrow().is_search() {
            apply_route_transition(&self.ui, &self.state, |route| route.reset_search());
        }
        apply_page_to_ui(&self.ui, &page, true);
        self.ui.invoke_set_page_detail_scroll_offset(0.0);
        self.ui.set_page_open(true);
        sync_launcher_window_size(&self.ui);
        self.ui.invoke_focus_page();
        self.ui.window().request_redraw();
    }

    pub fn update_page(&self, page: &LauncherPage) {
        apply_page_to_ui(&self.ui, page, true);
        sync_launcher_window_size(&self.ui);
        self.ui.window().request_redraw();
    }

    pub fn update_page_dynamic(&self, page: &LauncherPage) {
        apply_page_to_ui(&self.ui, page, false);
        sync_launcher_window_size(&self.ui);
        self.ui.window().request_redraw();
    }

    pub fn close_page(&self) {
        clear_page_ui(&self.ui);
        self.ui.invoke_set_page_detail_scroll_offset(0.0);
        sync_launcher_window_size(&self.ui);
        self.ui.invoke_focus_search();
        self.ui.window().request_redraw();
    }

    pub fn begin_native_dialog(&self) {
        self.state
            .focus
            .borrow_mut()
            .suppress(FocusSuppression::NativeDialog);
    }

    pub fn finish_native_dialog(&self) {
        self.state.focus.borrow_mut().armed = false;
        center_and_activate(&self.ui);
        focus_after_show(&self.ui);
        self.ui.window().request_redraw();
        let state = Rc::clone(&self.state);
        slint::Timer::single_shot(Duration::from_millis(250), move || {
            state
                .focus
                .borrow_mut()
                .release(FocusSuppression::NativeDialog);
        });
    }

    pub fn page_input_a(&self) -> String {
        self.ui.get_page_input_a().to_string()
    }

    pub fn page_input_b(&self) -> String {
        self.ui.get_page_input_b().to_string()
    }

    pub fn page_filter(&self) -> String {
        self.ui.get_page_filter().to_string()
    }

    pub fn page_output(&self) -> String {
        self.ui.get_page_output().to_string()
    }

    pub fn set_page_inputs(&self, input_a: &str, input_b: &str) {
        self.ui.set_page_input_a(input_a.into());
        self.ui.set_page_input_b(input_b.into());
    }

    pub fn set_page_input_a(&self, input_a: &str) {
        self.ui.set_page_input_a(input_a.into());
    }

    pub fn set_page_input_b(&self, input_b: &str) {
        self.ui.set_page_input_b(input_b.into());
    }

    pub fn set_page_filter(&self, filter: &str) {
        self.ui.set_page_filter(filter.into());
    }

    pub fn scroll_page_row(&self, index: i32) {
        self.ui.invoke_scroll_page_row(index);
    }

    /// Scroll the dynamic detail block list by one line (`page == false`) or
    /// one viewport page (`page == true`). `direction` is negative for up.
    pub fn scroll_page_detail(&self, direction: i32, page: bool) {
        let viewport = self.ui.get_page_detail_viewport_height();
        let delta = detail_scroll_delta(direction, page, viewport);
        let current = self.ui.get_page_detail_scroll_offset();
        let content = self.ui.get_page_detail_content_height();
        let next = detail_scroll_offset(current, content, viewport, delta);
        self.ui.invoke_set_page_detail_scroll_offset(next);
    }

    pub fn is_page_open(&self) -> bool {
        self.ui.get_page_open()
    }

    pub fn update_perf_monitor(&self, snapshot: PerfMonitorSnapshot) {
        let ui = &self.ui;
        ui.set_settings_perf_private_ws(format!("{:.1} MB", snapshot.private_ws_mb).into());
        ui.set_settings_perf_private_ok(snapshot.private_ws_mb <= 35.0);
        ui.set_settings_perf_tree_ws(format!("{:.1} MB", snapshot.tree_ws_mb).into());
        ui.set_settings_perf_tree_ok(snapshot.tree_ws_mb <= 65.0);
        ui.set_settings_perf_cpu(format!("{:.1}%", snapshot.cpu_percent).into());
        ui.set_settings_perf_handles(snapshot.handles.to_string().into());
        ui.set_settings_perf_uptime(snapshot.uptime_text.into());
        ui.set_settings_perf_query_p95(format!("{:.2} ms", snapshot.query_p95_ms).into());
        ui.set_settings_perf_query_ok(snapshot.query_p95_ms <= 16.0);
        ui.set_settings_perf_query_detail(
            format!(
                "最近 {:.2} ms · 平均 {:.2} ms · 共 {} 次 · 工作集 {:.1} MB / 提交 {:.1} MB",
                snapshot.query_last_ms,
                snapshot.query_avg_ms,
                snapshot.total_queries,
                snapshot.working_set_mb,
                snapshot.private_commit_mb
            )
            .into(),
        );
        ui.set_settings_perf_inventory(
            format!(
                "应用 {} · 文件 {} · 文件夹 {} · 命令 {} · 插件命令 {} · 剪贴板 {}",
                snapshot.apps_count,
                snapshot.files_count,
                snapshot.folders_count,
                snapshot.commands_count,
                snapshot.plugin_commands_count,
                snapshot.clipboard_count
            )
            .into(),
        );
        ui.window().request_redraw();
    }

    pub fn set_compact_mode(&self, compact: bool) {
        self.ui.set_compact_mode(compact);
        sync_launcher_window_size(&self.ui);
    }

    pub fn show(&self) -> Result<(), slint::PlatformError> {
        remember_external_foreground();
        prepare_launcher_surface(&self.ui);
        self.state.focus.borrow_mut().armed = false;
        self.ui.show()?;
        sync_perf_timer(&self.ui, &self.state);
        focus_after_show(&self.ui);
        self.ui.invoke_launcher_shown();
        self.ui.window().request_redraw();
        schedule_center_and_activate(self.ui.as_weak(), Rc::downgrade(&self.state));
        Ok(())
    }

    pub fn hide(&self) -> Result<(), slint::PlatformError> {
        hide_launcher_window(&self.ui, &self.state, false)
    }

    /// Hides the launcher and returns focus to the window that was foreground
    /// before Pipit opened. Focus is only restored when Pipit actually owned
    /// the foreground at hide time, so a window the user already switched to
    /// is never replaced by a stale remembered window.
    pub fn hide_and_restore_foreground(&self) -> Result<(), slint::PlatformError> {
        let was_foreground = launcher_is_foreground(&self.ui);
        let result = self.hide();
        restore_external_foreground(was_foreground);
        result
    }

    pub fn hide_without_restore(&self) -> Result<(), slint::PlatformError> {
        hide_launcher_window(&self.ui, &self.state, true)
    }

    pub fn set_single_click_open(&self, enabled: bool) {
        self.ui.set_single_click_open(enabled);
    }

    pub fn set_hide_on_focus_lost(&self, enabled: bool) {
        self.ui.set_hide_on_focus_lost(enabled);
    }

    pub fn set_preserve_session(&self, enabled: bool) {
        self.ui.set_preserve_session(enabled);
    }

    pub fn show_settings(&self, snapshot: SettingsSnapshot) -> Result<(), slint::PlatformError> {
        self.open_settings_route(None, Some(snapshot))
    }

    pub fn show_settings_tab(
        &self,
        snapshot: SettingsSnapshot,
        tab: i32,
    ) -> Result<(), slint::PlatformError> {
        self.open_settings_route(Some(tab), Some(snapshot))
    }

    /// Opens the embedded settings page directly on one plugin's detail view,
    /// keeping the search route underneath so Esc returns to the launcher with
    /// its query, scope and rows intact.
    pub fn show_settings_plugin(
        &self,
        snapshot: SettingsSnapshot,
        plugin_id: &str,
    ) -> Result<(), slint::PlatformError> {
        let was_visible = self.ui.window().is_visible();
        let plugin_id = plugin_id.to_owned();
        apply_route_transition(&self.ui, &self.state, |route| {
            route.open_settings(Some(3));
            route.open_nested(SettingsNested::Plugin(plugin_id));
        });
        apply_settings_snapshot(&self.ui, snapshot);
        self.ui.set_settings_feedback_text(SharedString::default());
        self.ui.set_settings_feedback_error(false);
        self.ui.window().request_redraw();
        if was_visible {
            self.ui.invoke_focus_current_page();
        } else {
            self.show()?;
        }
        Ok(())
    }

    fn open_settings_route(
        &self,
        tab: Option<i32>,
        snapshot: Option<SettingsSnapshot>,
    ) -> Result<(), slint::PlatformError> {
        let was_visible = self.ui.window().is_visible();
        apply_route_transition(&self.ui, &self.state, |route| route.open_settings(tab));
        if let Some(snapshot) = snapshot {
            apply_settings_snapshot(&self.ui, snapshot);
            self.ui.set_settings_feedback_text(SharedString::default());
            self.ui.set_settings_feedback_error(false);
        }
        self.ui.window().request_redraw();
        if was_visible {
            self.ui.invoke_focus_current_page();
        } else {
            self.show()?;
        }
        Ok(())
    }

    pub fn update_settings(&self, snapshot: SettingsSnapshot) {
        apply_settings_snapshot(&self.ui, snapshot);
        self.ui.window().request_redraw();
    }

    pub fn clear_settings_inputs(&self, folder: bool, quicklink: bool, plugin_pkg: bool) {
        if folder {
            self.ui
                .set_settings_new_folder_path(SharedString::default());
        }
        if quicklink {
            self.ui
                .set_settings_new_link_keyword(SharedString::default());
            self.ui.set_settings_new_link_title(SharedString::default());
            self.ui.set_settings_new_link_url(SharedString::default());
        }
        if plugin_pkg {
            self.ui
                .set_settings_install_pkg_path(SharedString::default());
        }
    }

    pub fn set_settings_feedback(&self, message: &str, is_error: bool) {
        self.ui.set_settings_feedback_text(message.into());
        self.ui.set_settings_feedback_error(is_error);
        self.ui.window().request_redraw();
    }

    pub fn request_redraw(&self) {
        self.ui.window().request_redraw();
    }

    pub fn is_visible(&self) -> bool {
        self.ui.window().is_visible()
    }

    pub fn set_event_handler(&self, handler: impl Fn(UiEvent) + 'static) {
        self.state.set_event_handler(handler);
    }

    pub fn set_actions(&self, actions: Vec<UiAction>) -> bool {
        set_actions_ui(&self.ui, &self.state, actions)
    }

    pub fn close_actions(&self) {
        close_actions_ui(&self.ui, &self.state);
    }

    pub fn open_actions_for_selection(&self) {
        self.ui.invoke_actions_requested();
    }

    pub fn move_action_selection(&self, delta: i32) {
        move_action_selection(&self.ui, &self.state, delta);
    }

    pub fn activate_action(&self) {
        self.ui.invoke_action_activated();
    }

    pub fn is_actions_open(&self) -> bool {
        self.ui.get_actions_open()
    }

    /// Sets the application version shown on the About page and in the
    /// settings sidebar footer.
    pub fn set_app_version(&self, version: &str) {
        self.ui.set_app_version(version.into());
    }

    /// Pushes the runtime updater state rendered on the About page.
    pub fn apply_update_state(&self, update: &UpdateUiSnapshot) {
        apply_update_snapshot(&self.ui, update);
        self.ui.window().request_redraw();
    }

    pub fn show_about(&self) -> Result<(), slint::PlatformError> {
        let was_visible = self.ui.window().is_visible();
        apply_route_transition(&self.ui, &self.state, |route| route.open_about());
        self.ui.window().request_redraw();
        if was_visible {
            self.ui.invoke_focus_current_page();
        } else {
            self.show()?;
        }
        Ok(())
    }

    pub fn run(&self) -> Result<(), slint::PlatformError> {
        slint::run_event_loop_until_quit()
    }

    pub fn commit_query_for_benchmark(&self, text: &str) {
        self.ui.invoke_commit_query_for_benchmark(text.into());
    }

    pub fn downgrade(&self) -> LauncherHandle {
        LauncherHandle {
            ui: self.ui.as_weak(),
            state: Rc::downgrade(&self.state),
            tray: Rc::downgrade(&self.tray),
            current_theme: Rc::downgrade(&self.current_theme),
        }
    }

    pub fn activation_handle(&self) -> LauncherActivationHandle {
        LauncherActivationHandle {
            ui: self.ui.as_weak(),
        }
    }

    pub fn clipboard_handle(&self) -> LauncherClipboardHandle {
        LauncherClipboardHandle {
            ui: self.ui.as_weak(),
            pending: Arc::clone(&self.state.pending_plugin_events),
        }
    }

    pub fn settings_picker_handle(&self) -> SettingsPickerHandle {
        SettingsPickerHandle {
            ui: Some(self.ui.as_weak()),
        }
    }

    pub fn files_handle(&self) -> LauncherFilesHandle {
        LauncherFilesHandle {
            ui: self.ui.as_weak(),
            pending: Arc::clone(&self.state.pending_files),
            pending_appended: Arc::clone(&self.state.pending_appended_files),
            finished: Arc::clone(&self.state.files_finished),
            pending_windows: Arc::clone(&self.state.pending_windows),
            pending_processes: Arc::clone(&self.state.pending_processes),
            pending_content_hits: Arc::clone(&self.state.pending_content_hits),
            pending_open_failures: Arc::clone(&self.state.pending_open_failures),
        }
    }

    pub fn plugin_handle(&self) -> LauncherPluginHandle {
        LauncherPluginHandle {
            ui: self.ui.as_weak(),
            pending: Arc::clone(&self.state.pending_plugin_events),
        }
    }

    fn refresh_rows(&self) {
        let model = self.state.rows.borrow().presentation_model();
        self.ui.set_rows(model);
    }

    fn refresh_selected_preview(&self) {
        update_selected_preview(&self.ui, &self.state);
    }
}

fn wire_row_clicked_callback(ui: &LauncherUi, state: &Rc<LauncherState>) {
    let clicked_state = Rc::downgrade(state);
    ui.on_row_clicked(move || {
        let Some(state) = clicked_state.upgrade() else {
            return;
        };
        let event = clicked_row_event(&state.rows.borrow());
        if let Some(event) = event {
            state.emit(event);
        }
    });
}

fn wire_page_block_copy_callback(ui: &LauncherUi, state: &Rc<LauncherState>) {
    let page_block_copy_state = Rc::downgrade(state);
    ui.on_page_block_copy(move |index| {
        if let Some(state) = page_block_copy_state.upgrade() {
            state.emit(UiEvent::PageBlockCopy(index.max(0) as usize));
        }
    });
}

fn close_actions_ui(ui: &LauncherUi, state: &LauncherState) {
    ui.set_actions_open(false);
    ui.set_actions(ModelRc::new(VecModel::from(Vec::<LauncherAction>::new())));
    ui.set_selected_action(-1);
    ui.invoke_set_action_scroll_offset(0.0);
    state.actions.borrow_mut().clear();
    *state.selected_action.borrow_mut() = None;
}

fn set_actions_ui(ui: &LauncherUi, state: &LauncherState, actions: Vec<UiAction>) -> bool {
    if actions.is_empty() {
        close_actions_ui(ui, state);
        return false;
    }
    *state.actions.borrow_mut() = actions;
    *state.selected_action.borrow_mut() = Some(0);
    ui.set_actions_open(true);
    ui.invoke_set_action_scroll_offset(0.0);
    refresh_action_rows(ui, state);
    true
}

fn page_blocks_to_slint(blocks: &[LauncherPageBlock]) -> Vec<PageBlock> {
    blocks
        .iter()
        .map(|block| PageBlock {
            kind: block.kind.as_str().into(),
            label: block.label.as_str().into(),
            title: block.title.as_str().into(),
            text: block.text.as_str().into(),
            tone: block.tone.as_str().into(),
            copyable: block.copyable,
            items: ModelRc::new(VecModel::from(
                block
                    .items
                    .iter()
                    .map(|item| SharedString::from(item.as_str()))
                    .collect::<Vec<_>>(),
            )),
        })
        .collect()
}

fn apply_page_to_ui(ui: &LauncherUi, page: &LauncherPage, include_inputs: bool) {
    if include_inputs {
        ui.set_page_kind(page.kind.as_str().into());
        ui.set_page_input_a(page.input_a.as_str().into());
        ui.set_page_input_b(page.input_b.as_str().into());
        ui.set_page_filter(page.filter.as_str().into());
        ui.set_page_placeholder_a(page.placeholder_a.as_str().into());
        ui.set_page_placeholder_b(page.placeholder_b.as_str().into());
        ui.set_page_placeholder_filter(page.placeholder_filter.as_str().into());
        ui.set_page_primary_key(page.primary_key.as_str().into());
    }
    // Title/subtitle are derived display text (e.g. clipboard counts and storage
    // mode), so dynamic refreshes keep them in sync with the current state.
    ui.set_page_title(page.title.as_str().into());
    ui.set_page_subtitle(page.subtitle.as_str().into());
    ui.set_page_output(page.output.as_str().into());
    ui.set_page_status(page.status.as_str().into());
    ui.set_page_note(page.note.as_str().into());
    ui.set_page_output_is_error(page.output_is_error);
    ui.set_page_selected_row(page.selected_row);

    let actions: Vec<PageAction> = page
        .actions
        .iter()
        .map(|action| PageAction {
            key: action.key.as_str().into(),
            label: action.label.as_str().into(),
            primary: action.primary,
            danger: action.danger,
            align_right: action.align_right,
        })
        .collect();
    ui.set_page_actions(ModelRc::new(VecModel::from(actions)));

    let rows: Vec<PageRow> = page
        .rows
        .iter()
        .map(|row| {
            let (icon, has_icon) = row
                .icon
                .as_ref()
                .map(|icon| (icon_to_slint_image(icon), true))
                .unwrap_or_default();
            PageRow {
                id: row.id as i32,
                title: row.title.as_str().into(),
                subtitle: row.subtitle.as_str().into(),
                icon_kind: row.icon_kind.as_str().into(),
                icon_text: row.icon_text.as_str().into(),
                accent: i32::from(row.accent),
                selected: row.selected,
                pinned: row.pinned,
                previewable: row.previewable,
                icon,
                has_icon,
            }
        })
        .collect();
    ui.set_page_rows(ModelRc::new(VecModel::from(rows)));

    let diff_lines: Vec<PageDiffLine> = page
        .diff_lines
        .iter()
        .map(|line| PageDiffLine {
            old_line: line.old_line.as_str().into(),
            new_line: line.new_line.as_str().into(),
            marker: line.marker.as_str().into(),
            text: line.text.as_str().into(),
            tone: line.tone.as_str().into(),
        })
        .collect();
    ui.set_page_diff_lines(ModelRc::new(VecModel::from(diff_lines)));
    let blocks = page_blocks_to_slint(&page.blocks);
    ui.set_page_blocks(ModelRc::new(VecModel::from(blocks)));
    let (preview_image, preview_has_image) = page
        .preview_image
        .as_ref()
        .map(|icon| (icon_to_slint_image(icon), true))
        .unwrap_or_default();
    ui.set_page_preview_image(preview_image);
    ui.set_page_preview_has_image(preview_has_image);
    ui.set_page_persist_enabled(page.persist_enabled);
    ui.set_page_diff_added(page.diff_added as i32);
    ui.set_page_diff_removed(page.diff_removed as i32);
}

fn clear_page_ui(ui: &LauncherUi) {
    if !ui.get_page_open() {
        return;
    }
    ui.set_page_open(false);
    ui.set_page_kind(SharedString::default());
    ui.set_page_title(SharedString::default());
    ui.set_page_subtitle(SharedString::default());
    ui.set_page_input_a(SharedString::default());
    ui.set_page_input_b(SharedString::default());
    ui.set_page_output(SharedString::default());
    ui.set_page_filter(SharedString::default());
    ui.set_page_status(SharedString::default());
    ui.set_page_note(SharedString::default());
    ui.set_page_actions(ModelRc::new(VecModel::from(Vec::<PageAction>::new())));
    ui.set_page_rows(ModelRc::new(VecModel::from(Vec::<PageRow>::new())));
    ui.set_page_diff_lines(ModelRc::new(VecModel::from(Vec::<PageDiffLine>::new())));
    ui.set_page_blocks(ModelRc::new(VecModel::from(Vec::<PageBlock>::new())));
    ui.set_page_preview_image(slint::Image::default());
    ui.set_page_preview_has_image(false);
    ui.set_page_persist_enabled(false);
    ui.set_page_diff_added(0);
    ui.set_page_diff_removed(0);
    ui.set_page_selected_row(-1);
    ui.set_page_output_is_error(false);
    sync_launcher_window_size(ui);
}

const ACTION_ROW_HEIGHT: f32 = 44.0;
const DETAIL_SCROLL_LINE: f32 = 48.0;

fn detail_scroll_delta(direction: i32, page: bool, viewport_height: f32) -> f32 {
    if direction == 0 || !viewport_height.is_finite() {
        return 0.0;
    }
    let step = if page {
        (viewport_height * 0.9).max(DETAIL_SCROLL_LINE)
    } else {
        DETAIL_SCROLL_LINE
    };
    if direction > 0 { step } else { -step }
}

fn detail_scroll_offset(
    current_offset: f32,
    content_height: f32,
    viewport_height: f32,
    delta: f32,
) -> f32 {
    if !current_offset.is_finite()
        || !content_height.is_finite()
        || !viewport_height.is_finite()
        || !delta.is_finite()
    {
        return 0.0;
    }
    if viewport_height <= 0.0 {
        return 0.0;
    }
    let max_offset = (content_height - viewport_height).max(0.0);
    if max_offset <= 0.0 {
        return 0.0;
    }
    (current_offset.clamp(0.0, max_offset) + delta).clamp(0.0, max_offset)
}

fn action_scroll_offset_for_index(
    index: usize,
    action_count: usize,
    current_offset: f32,
    viewport_height: f32,
    row_height: f32,
) -> f32 {
    if action_count == 0 || index >= action_count || viewport_height <= 0.0 || row_height <= 0.0 {
        return 0.0;
    }
    let content_height = action_count as f32 * row_height;
    let max_offset = (content_height - viewport_height).max(0.0);
    if max_offset <= 0.0 {
        return 0.0;
    }
    let current = if current_offset.is_finite() {
        current_offset.clamp(0.0, max_offset)
    } else {
        0.0
    };
    let row_top = index as f32 * row_height;
    let row_bottom = row_top + row_height;
    if row_top < current {
        row_top.clamp(0.0, max_offset)
    } else if row_bottom > current + viewport_height {
        (row_bottom - viewport_height).clamp(0.0, max_offset)
    } else {
        current
    }
}

fn scroll_action_into_view(ui: &LauncherUi, index: usize, action_count: usize) {
    let viewport_height = ui.get_action_list_viewport_height();
    let current_offset = ui.get_action_scroll_offset();
    let next_offset = action_scroll_offset_for_index(
        index,
        action_count,
        current_offset,
        viewport_height,
        ACTION_ROW_HEIGHT,
    );
    ui.invoke_set_action_scroll_offset(next_offset);
}

fn select_action(ui: &LauncherUi, state: &LauncherState, index: usize) {
    let count = state.actions.borrow().len();
    if index >= count {
        return;
    }
    *state.selected_action.borrow_mut() = Some(index);
    refresh_action_rows(ui, state);
}

fn move_action_selection(ui: &LauncherUi, state: &LauncherState, delta: i32) {
    let count = state.actions.borrow().len();
    if count == 0 {
        return;
    }
    let current = state.selected_action.borrow().unwrap_or(0) as isize;
    let next = (current + delta as isize).rem_euclid(count as isize) as usize;
    *state.selected_action.borrow_mut() = Some(next);
    refresh_action_rows(ui, state);
}

fn refresh_action_rows(ui: &LauncherUi, state: &LauncherState) {
    let selected = *state.selected_action.borrow();
    let actions = state.actions.borrow();
    let rows = actions
        .iter()
        .enumerate()
        .map(|(index, action)| LauncherAction {
            title: action.title.as_str().into(),
            subtitle: action.subtitle.as_str().into(),
            icon_text: action.icon_text.as_str().into(),
            icon_kind: action.icon_kind.as_str().into(),
            accent: i32::from(action.accent),
            selected: selected == Some(index),
        })
        .collect::<Vec<_>>();
    let row_count = rows.len();
    ui.set_actions(ModelRc::new(VecModel::from(rows)));
    ui.set_selected_action(
        selected
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(-1),
    );
    if let Some(index) = selected {
        scroll_action_into_view(ui, index, row_count);
    }
}

fn select_backend() -> Result<(), slint::PlatformError> {
    #[cfg(target_os = "macos")]
    let renderer_name = "skia";
    #[cfg(not(target_os = "macos"))]
    let renderer_name = "software";
    let selector = slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(renderer_name.into());

    #[cfg(windows)]
    let selector = {
        use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
        selector.with_winit_window_attributes_hook(|attributes| {
            attributes
                .with_transparent(true)
                .with_decorations(false)
                .with_skip_taskbar(true)
                .with_undecorated_shadow(false)
        })
    };

    #[cfg(target_os = "macos")]
    let selector = {
        use slint::winit_030::winit::platform::macos::WindowAttributesExtMacOS;
        selector.with_winit_window_attributes_hook(|attributes| {
            attributes
                .with_transparent(true)
                .with_decorations(false)
                .with_has_shadow(false)
        })
    };

    selector.select()
}

fn stop_perf_timer(state: &LauncherState) {
    state.perf_timer.stop();
}

fn begin_launcher_hide(state: &LauncherState) {
    state.focus.borrow_mut().armed = false;
    stop_perf_timer(state);
    state.emit(UiEvent::SettingsCancelHotkeyRecording);
}

fn hide_launcher_window(
    ui: &LauncherUi,
    state: &LauncherState,
    dismiss_actions: bool,
) -> Result<(), slint::PlatformError> {
    begin_launcher_hide(state);
    if dismiss_actions {
        ui.set_actions_open(false);
    }
    if !ui.get_preserve_session() {
        clear_page_ui(ui);
    }
    let result = ui.hide();
    ui.invoke_launcher_hidden();
    result
}

fn hide_launcher_ui(ui: &LauncherUi, state: &LauncherState) {
    let _ = hide_launcher_window(ui, state, true);
}

fn show_launcher_with_scope(ui: &LauncherUi, state: &Rc<LauncherState>, scope_id: String) {
    if !state.route.borrow().is_search() {
        apply_route_transition(ui, state, |route| route.reset_search());
    }
    if !ui.window().is_visible() {
        remember_external_foreground();
    }
    reset_query_ui(ui);
    ui.set_actions_open(false);
    clear_page_ui(ui);
    state.focus.borrow_mut().armed = false;
    ui.invoke_launcher_shown_with_scope(scope_id.into());
    sync_launcher_window_size(ui);
    if !ui.window().is_visible() {
        prepare_launcher_surface(ui);
        let _ = ui.show();
    }
    sync_perf_timer(ui, state);
    center_and_activate(ui);
    ui.invoke_focus_search();
    ui.window().request_redraw();
    schedule_center_and_activate(ui.as_weak(), Rc::downgrade(state));
}

fn focus_after_show(ui: &LauncherUi) {
    if ui.get_app_page() != 0 {
        ui.invoke_focus_current_page();
        return;
    }
    if ui.get_page_open() {
        ui.invoke_focus_page();
    } else if ui.get_preserve_session() && ui.get_active_tool_prefix().is_empty() {
        let len = ui.get_query_text().len();
        if len > 0 {
            ui.invoke_select_query_range(0, len as i32);
        } else {
            ui.invoke_focus_search();
        }
    } else {
        ui.invoke_focus_search();
    }
}

fn horizontal_scope_switch_allowed(text: &str, cursor_byte_offset: usize, delta: i32) -> bool {
    if delta == 0 {
        return false;
    }
    if text.is_empty() {
        return true;
    }
    let clamped = cursor_byte_offset.min(text.len());
    if delta < 0 {
        clamped == 0
    } else {
        clamped >= text.len()
    }
}

fn apply_route_transition(
    ui: &LauncherUi,
    state: &Rc<LauncherState>,
    mutate: impl FnOnce(&mut RouteState),
) {
    if ui.get_hotkey_recording() {
        state.emit(UiEvent::SettingsCancelHotkeyRecording);
        ui.set_settings_recording_hotkey(false);
    }
    let previous_page = ui.get_app_page();
    ui.invoke_clear_page_focus();
    mutate(&mut state.route.borrow_mut());
    sync_route_to_ui(ui, state);
    if ui.get_app_page() == 1 {
        ui.set_settings_feedback_text(SharedString::default());
        ui.set_settings_feedback_error(false);
    }
    if previous_page != ui.get_app_page() {
        sync_launcher_window_size(ui);
    }
    ui.window().request_redraw();
    ui.invoke_focus_current_page();
}

fn sync_route_to_ui(ui: &LauncherUi, state: &Rc<LauncherState>) {
    let (app_page, settings_props) = {
        let route = state.route.borrow();
        let app_page = if route.is_settings() {
            1
        } else if route.is_about() {
            2
        } else {
            0
        };
        (app_page, route.settings_props())
    };
    ui.set_app_page(app_page);
    if let Some((tab, extension, plugin_id)) = settings_props {
        ui.set_settings_active_tab(tab);
        ui.set_settings_selected_extension(extension.into());
        ui.set_settings_selected_plugin_id(plugin_id.into());
    }
    sync_perf_timer(ui, state);
}

fn can_auto_hide(ui: &LauncherUi, state: &LauncherState, allow_auto_hide: bool) -> bool {
    allow_auto_hide
        && ui.get_hide_on_focus_lost()
        && ui.get_app_page() == 0
        && !ui.get_actions_open()
        && !ui.get_page_open()
        && !ui.get_hotkey_recording()
        && !state.focus.borrow().is_suppressed()
        && !external_native_dialog_active()
}

fn wire_activation_callback(ui: &LauncherUi, state: &Rc<LauncherState>) {
    let activation_ui = ui.as_weak();
    let activation_state = Rc::downgrade(state);
    ui.on_activation_requested(move |action, scope_id| {
        let (Some(ui), Some(state)) = (activation_ui.upgrade(), activation_state.upgrade()) else {
            return;
        };
        match action {
            ACTIVATION_TOGGLE => toggle_launcher(&ui, &state),
            ACTIVATION_SHOW => {
                if ui.window().is_visible() {
                    center_and_activate(&ui);
                    focus_after_show(&ui);
                    ui.window().request_redraw();
                } else {
                    toggle_launcher(&ui, &state);
                }
            }
            ACTIVATION_SHOW_WITH_SCOPE => {
                show_launcher_with_scope(&ui, &state, scope_id.to_string());
            }
            ACTIVATION_SHOW_IF_HIDDEN if !ui.window().is_visible() => {
                toggle_launcher(&ui, &state);
            }
            _ => {}
        }
    });
}

fn install_window_events(ui: &LauncherUi, state: &Rc<LauncherState>, allow_auto_hide: bool) {
    let ui_weak = ui.as_weak();
    let state_weak = Rc::downgrade(state);
    ui.window().on_winit_window_event(move |window, event| {
        let (Some(ui), Some(state)) = (ui_weak.upgrade(), state_weak.upgrade()) else {
            return EventResult::Propagate;
        };
        match event {
            winit::event::WindowEvent::Focused(true) => {
                if state
                    .focus
                    .borrow_mut()
                    .consume(FocusSuppression::ForegroundHandoff)
                {
                    return EventResult::Propagate;
                }
                state.focus.borrow_mut().armed = true;
            }
            winit::event::WindowEvent::Focused(false) => {
                state.emit(UiEvent::SettingsCancelHotkeyRecording);
                if state.focus.borrow().armed && can_auto_hide(&ui, &state, allow_auto_hide) {
                    state.focus.borrow_mut().armed = false;
                    ui.set_actions_open(false);
                    if !ui.get_preserve_session() {
                        clear_page_ui(&ui);
                    }
                    let _ = window.hide();
                    stop_perf_timer(&state);
                    ui.invoke_launcher_hidden();
                }
            }
            event if window_event_cancels_hotkey_capture(event) => {
                state.focus.borrow_mut().armed = false;
                state.emit(UiEvent::SettingsCancelHotkeyRecording);
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

fn toggle_launcher(ui: &LauncherUi, state: &Rc<LauncherState>) {
    if ui.window().is_visible() {
        let was_foreground = launcher_is_foreground(ui);
        hide_launcher_ui(ui, state);
        restore_external_foreground(was_foreground);
        return;
    }

    remember_external_foreground();
    ui.set_actions_open(false);
    if !ui.get_preserve_session() {
        reset_query_ui(ui);
        clear_page_ui(ui);
        ui.invoke_query_edited(SharedString::default());
    }
    sync_launcher_window_size(ui);
    prepare_launcher_surface(ui);
    state.focus.borrow_mut().armed = false;
    if ui.show().is_ok() {
        sync_perf_timer(ui, state);
        focus_after_show(ui);
        ui.invoke_launcher_shown();
        ui.window().request_redraw();
        schedule_center_and_activate(ui.as_weak(), Rc::downgrade(state));
    }
}

fn reset_query_ui(ui: &LauncherUi) {
    ui.set_active_tool_prefix(SharedString::default());
    ui.set_active_tool_label(SharedString::default());
    ui.invoke_set_query_with_cursor(SharedString::default(), 0);
}

fn remember_external_foreground() {
    #[cfg(any(windows, target_os = "macos"))]
    pipit_platform::remember_foreground_window();
}

fn foreground_is_lock_screen() -> bool {
    #[cfg(windows)]
    {
        pipit_platform::foreground_is_lock_screen()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Focus should only return to the remembered window when Pipit itself owned
/// the foreground at hide time, the session is not on the lock screen, and the
/// remembered window still exists.
#[cfg_attr(not(windows), allow(dead_code))]
fn should_restore_external_foreground(
    pipit_was_foreground: bool,
    lock_screen: bool,
    target_hwnd: isize,
    target_exists: bool,
) -> bool {
    pipit_was_foreground && !lock_screen && target_hwnd != 0 && target_exists
}

fn restore_external_foreground(pipit_was_foreground: bool) {
    #[cfg(windows)]
    {
        if !pipit_was_foreground {
            return;
        }
        let lock_screen = pipit_platform::foreground_is_lock_screen();
        let hwnd = pipit_platform::last_foreground_window();
        let exists = pipit_platform::window_exists(hwnd);
        if should_restore_external_foreground(pipit_was_foreground, lock_screen, hwnd, exists) {
            pipit_platform::activate_window(hwnd);
        }
    }
    #[cfg(not(windows))]
    let _ = pipit_was_foreground;
}

#[cfg(windows)]
fn launcher_is_foreground(ui: &LauncherUi) -> bool {
    let mut foreground = false;
    ui.window().with_winit_window(|window| {
        if let Ok(handle) = window.window_handle()
            && let RawWindowHandle::Win32(win32) = handle.as_raw()
            && pipit_platform::is_foreground_window(win32.hwnd.get())
        {
            foreground = true;
        }
    });
    foreground
}

#[cfg(not(windows))]
fn launcher_is_foreground(_ui: &LauncherUi) -> bool {
    false
}

#[cfg(windows)]
fn launcher_hwnd(ui: &LauncherUi) -> isize {
    let mut hwnd = 0isize;
    ui.window().with_winit_window(|window| {
        if let Ok(handle) = window.window_handle()
            && let RawWindowHandle::Win32(win32) = handle.as_raw()
        {
            hwnd = win32.hwnd.get();
        }
    });
    hwnd
}

/// Moves the hidden launcher window onto the active virtual desktop before it
/// is shown so activation never switches the user's desktop.
fn prepare_launcher_surface(ui: &LauncherUi) {
    #[cfg(windows)]
    {
        let hwnd = launcher_hwnd(ui);
        if hwnd != 0 {
            pipit_platform::move_window_to_current_virtual_desktop(hwnd);
            pipit_platform::configure_frameless_window(hwnd);
        }
    }
    #[cfg(not(windows))]
    let _ = ui;
}

fn show_launcher_if_hidden(ui: &slint::Weak<LauncherUi>, state: &std::rc::Weak<LauncherState>) {
    if let (Some(ui), Some(state)) = (ui.upgrade(), state.upgrade())
        && !ui.window().is_visible()
    {
        toggle_launcher(&ui, &state);
    }
}

fn schedule_center_and_activate(ui: slint::Weak<LauncherUi>, state: std::rc::Weak<LauncherState>) {
    slint::Timer::single_shot(Duration::from_millis(1), move || {
        let (Some(ui), Some(state)) = (ui.upgrade(), state.upgrade()) else {
            return;
        };
        center_and_activate(&ui);
        state.focus.borrow_mut().armed = true;
        focus_after_show(&ui);
        ui.window().request_redraw();
    });
}

fn desired_launcher_logical_size(ui: &LauncherUi) -> (f64, f64) {
    match ui.get_app_page() {
        2 => (520.0, 360.0),
        1 => (780.0, 576.0),
        _ => {
            let logical_height = if ui.get_page_open() {
                640.0
            } else {
                let show_results = !ui.get_compact_mode()
                    || !ui.get_query_text().is_empty()
                    || !ui.get_active_scope_label().is_empty()
                    || !ui.get_active_tool_prefix().is_empty()
                    || ui.get_actions_open();
                if show_results { 490.0 } else { 78.0 }
            };
            (720.0, logical_height)
        }
    }
}

fn sync_launcher_window_size(ui: &LauncherUi) {
    let (logical_width, logical_height) = desired_launcher_logical_size(ui);
    ui.window().with_winit_window(|window| {
        let scale = window
            .current_monitor()
            .or_else(|| window.primary_monitor())
            .map_or(1.0, |m| m.scale_factor());
        let width = (logical_width * scale).round() as u32;
        let height = (logical_height * scale).round() as u32;
        let desired = winit::dpi::PhysicalSize::new(width, height);
        if window.outer_size() != desired {
            let _ = window.request_inner_size(desired);
        }
    });
}

type ScreenBounds = (i32, i32, i32, i32);

fn valid_screen_bounds(bounds: Option<ScreenBounds>) -> Option<ScreenBounds> {
    bounds.filter(|&(left, top, right, bottom)| right > left && bottom > top)
}

/// Picks the screen used to center the launcher: the monitor of the window
/// that was foreground when the launcher opened, then the cursor's monitor,
/// then the monitor reported by the windowing backend.
fn select_activation_bounds(
    remembered: Option<ScreenBounds>,
    cursor: Option<ScreenBounds>,
    fallback: Option<ScreenBounds>,
) -> Option<ScreenBounds> {
    valid_screen_bounds(remembered)
        .or_else(|| valid_screen_bounds(cursor))
        .or_else(|| valid_screen_bounds(fallback))
}

/// Chooses the scale factor of the winit monitor that overlaps `bounds` the
/// most, so DPI matches the chosen work area on mixed-DPI multi-monitor setups.
fn scale_for_bounds(monitors: &[(ScreenBounds, f64)], bounds: ScreenBounds) -> Option<f64> {
    monitors
        .iter()
        .filter(|(_, scale)| scale.is_finite() && *scale > 0.0)
        .filter_map(|&(rect, scale)| {
            let width = i64::from(rect.2.min(bounds.2)) - i64::from(rect.0.max(bounds.0));
            let height = i64::from(rect.3.min(bounds.3)) - i64::from(rect.1.max(bounds.1));
            if width <= 0 || height <= 0 {
                return None;
            }
            Some((width * height, scale))
        })
        .max_by_key(|&(area, _)| area)
        .map(|(_, scale)| scale)
}

fn center_and_activate(ui: &LauncherUi) {
    let (logical_width, logical_height) = desired_launcher_logical_size(ui);
    let app_page = ui.get_app_page();
    #[cfg(windows)]
    let remembered_bounds = pipit_platform::activation_monitor_bounds();
    #[cfg(windows)]
    let cursor_bounds = pipit_platform::cursor_monitor_bounds();
    ui.window().with_winit_window(|window| {
        window.set_decorations(false);
        #[cfg(windows)]
        {
            use slint::winit_030::winit::platform::windows::WindowExtWindows;
            window.set_skip_taskbar(true);
            window.set_undecorated_shadow(false);
        }

        let winit_monitors: Vec<(ScreenBounds, f64)> = window
            .available_monitors()
            .map(|monitor| {
                let position = monitor.position();
                let size = monitor.size();
                (
                    (
                        position.x,
                        position.y,
                        position.x.saturating_add(size.width as i32),
                        position.y.saturating_add(size.height as i32),
                    ),
                    monitor.scale_factor(),
                )
            })
            .collect();
        let fallback_monitor = window
            .current_monitor()
            .or_else(|| window.primary_monitor())
            .or_else(|| window.available_monitors().next());
        let fallback_bounds = fallback_monitor.as_ref().map(|monitor| {
            let position = monitor.position();
            let size = monitor.size();
            (
                position.x,
                position.y,
                position.x.saturating_add(size.width as i32),
                position.y.saturating_add(size.height as i32),
            )
        });
        let fallback_scale = fallback_monitor
            .as_ref()
            .map_or(1.0, |monitor| monitor.scale_factor());
        #[cfg(windows)]
        let work_area = select_activation_bounds(remembered_bounds, cursor_bounds, fallback_bounds);
        #[cfg(not(windows))]
        let work_area = select_activation_bounds(None, None, fallback_bounds);
        let scale = work_area
            .and_then(|bounds| scale_for_bounds(&winit_monitors, bounds))
            .unwrap_or(fallback_scale);

        if let Some((area_left, area_top, area_right, area_bottom)) = work_area {
            let area_width = (area_right - area_left).max(0) as u32;
            let area_height = (area_bottom - area_top).max(0) as u32;
            let window_width = (logical_width * scale).round() as u32;
            let window_height = (logical_height * scale).round() as u32;
            let expanded_height =
                (if app_page == 0 { 490.0 } else { logical_height } * scale).round() as u32;
            let desired = winit::dpi::PhysicalSize::new(window_width, window_height);
            if window.outer_size() != desired {
                let _ = window.request_inner_size(desired);
            }
            let horizontal_margin = (i64::from(area_width) - i64::from(window_width)).max(0) / 2;
            let vertical_margin = if app_page == 0 {
                // Anchor top edge using expanded height so compact bar expands smoothly downward.
                ((i64::from(area_height) - i64::from(expanded_height)).max(0) * 22 / 100).max(24)
            } else {
                (i64::from(area_height) - i64::from(window_height)).max(0) / 2
            };
            let position = winit::dpi::PhysicalPosition::new(
                area_left + horizontal_margin as i32,
                area_top + vertical_margin as i32,
            );
            window.set_outer_position(position);
        }

        window.focus_window();
        activate_native_window(window);
    });
}

fn activate_native_window(window: &winit::window::Window) {
    #[cfg(windows)]
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(win32) = handle.as_raw()
    {
        let hwnd = win32.hwnd.get();
        pipit_platform::move_window_to_current_virtual_desktop(hwnd);
        pipit_platform::configure_frameless_window(hwnd);
        pipit_platform::activate_window(hwnd);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = window;
        pipit_platform::activate_window(0);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = window;
}

fn sync_perf_timer(ui: &LauncherUi, state: &Rc<LauncherState>) {
    let active = ui.window().is_visible() && state.route.borrow().settings_tab() == Some(4);
    set_perf_timer_active(state, active);
}

fn set_perf_timer_active(state: &Rc<LauncherState>, active: bool) {
    if active {
        if state.perf_timer.running() {
            return;
        }
        let weak = Rc::downgrade(state);
        state.perf_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(1),
            move || {
                if let Some(state) = weak.upgrade() {
                    state.emit(UiEvent::PerfMonitorTick);
                }
            },
        );
        state.emit(UiEvent::PerfMonitorTick);
    } else {
        stop_perf_timer(state);
    }
}

fn color_from_argb(argb: u32) -> slint::Color {
    slint::Color::from_argb_u8(
        ((argb >> 24) & 0xFF) as u8,
        ((argb >> 16) & 0xFF) as u8,
        ((argb >> 8) & 0xFF) as u8,
        (argb & 0xFF) as u8,
    )
}

fn apply_palette_to_global(theme: Theme<'_>, p: &UiThemePalette) {
    theme.set_is_light(p.is_light);
    theme.set_liquid_glass(p.liquid_glass);
    theme.set_frosted(p.frosted);
    theme.set_shadow_enabled(p.shadow);
    theme.set_panel_bg(color_from_argb(p.panel_bg));
    theme.set_panel_bg_bottom(color_from_argb(p.panel_bg_bottom));
    theme.set_sidebar_bg(color_from_argb(p.sidebar_bg));
    theme.set_header_bg(color_from_argb(p.header_bg));
    theme.set_footer_bg(color_from_argb(p.footer_bg));
    theme.set_card_bg(color_from_argb(p.card_bg));
    theme.set_card_hover(color_from_argb(p.card_hover));
    theme.set_card_border(color_from_argb(p.card_border));
    theme.set_input_bg(color_from_argb(p.input_bg));
    theme.set_input_border(color_from_argb(p.input_border));
    theme.set_row_selected(color_from_argb(p.row_selected));
    theme.set_row_hover(color_from_argb(p.row_hover));
    theme.set_pill_bg(color_from_argb(p.pill_bg));
    theme.set_pill_active_bg(color_from_argb(p.pill_active_bg));
    theme.set_pill_active_border(color_from_argb(p.pill_active_border));
    theme.set_popup_bg(color_from_argb(p.popup_bg));
    theme.set_panel_border(color_from_argb(p.panel_border));
    theme.set_divider(color_from_argb(p.divider));
    theme.set_glass_sheen(color_from_argb(p.glass_sheen));
    theme.set_shadow_color(color_from_argb(p.shadow_color));
    theme.set_text_primary(color_from_argb(p.text_primary));
    theme.set_text_secondary(color_from_argb(p.text_secondary));
    theme.set_text_muted(color_from_argb(p.text_muted));
    theme.set_accent(color_from_argb(p.accent));
    theme.set_accent_hover(color_from_argb(p.accent_hover));
    theme.set_accent_text(color_from_argb(p.accent_text));
    theme.set_accent_soft(color_from_argb(p.accent_soft));
    theme.set_danger_bg(color_from_argb(p.danger_bg));
    theme.set_danger_hover(color_from_argb(p.danger_hover));
    theme.set_danger_border(color_from_argb(p.danger_border));
    theme.set_danger_text(color_from_argb(p.danger_text));
    theme.set_success_text(color_from_argb(p.success_text));
    theme.set_warning_text(color_from_argb(p.warning_text));
    theme.set_panel_radius(p.panel_radius);
    theme.set_row_radius(p.row_radius);
}

fn window_event_cancels_hotkey_capture(event: &winit::event::WindowEvent) -> bool {
    matches!(
        event,
        winit::event::WindowEvent::Focused(false)
            | winit::event::WindowEvent::CloseRequested
            | winit::event::WindowEvent::Occluded(true)
    )
}

fn wire_settings_callbacks(ui: &LauncherUi, state: &Rc<LauncherState>) {
    let back_ui = ui.as_weak();
    let back_state = Rc::downgrade(state);
    ui.on_app_back_requested(move || {
        let (Some(ui), Some(state)) = (back_ui.upgrade(), back_state.upgrade()) else {
            return;
        };
        apply_route_transition(&ui, &state, |route| {
            route.back();
        });
    });

    let tab_ui = ui.as_weak();
    let tab_state = Rc::downgrade(state);
    ui.on_settings_tab_changed(move |tab| {
        let (Some(ui), Some(state)) = (tab_ui.upgrade(), tab_state.upgrade()) else {
            return;
        };
        apply_route_transition(&ui, &state, |route| route.set_settings_tab(tab));
    });

    let extension_ui = ui.as_weak();
    let extension_state = Rc::downgrade(state);
    ui.on_settings_open_extension(move |id| {
        let (Some(ui), Some(state)) = (extension_ui.upgrade(), extension_state.upgrade()) else {
            return;
        };
        apply_route_transition(&ui, &state, |route| {
            route.open_nested(SettingsNested::Extension(id.to_string()));
        });
    });

    let plugin_ui = ui.as_weak();
    let plugin_state = Rc::downgrade(state);
    ui.on_settings_open_plugin(move |id| {
        let (Some(ui), Some(state)) = (plugin_ui.upgrade(), plugin_state.upgrade()) else {
            return;
        };
        apply_route_transition(&ui, &state, |route| {
            route.open_nested(SettingsNested::Plugin(id.to_string()));
        });
    });

    macro_rules! emit_event {
        ($state:expr, || $body:expr) => {{
            let weak = Rc::downgrade($state);
            move || {
                if let Some(state) = weak.upgrade() {
                    state.emit($body);
                }
            }
        }};
        ($state:expr, |$($arg:ident),*| $body:expr) => {{
            let weak = Rc::downgrade($state);
            move |$($arg),*| {
                if let Some(state) = weak.upgrade() {
                    state.emit($body);
                }
            }
        }};
    }

    ui.on_settings_set_color_mode(emit_event!(state, |mode| {
        UiEvent::SettingsSetColorMode(mode.to_string())
    }));
    ui.on_settings_toggle_liquid_glass(emit_event!(state, |enabled| {
        UiEvent::SettingsToggleLiquidGlass(enabled)
    }));
    ui.on_settings_toggle_frosted(emit_event!(state, |enabled| {
        UiEvent::SettingsToggleFrosted(enabled)
    }));
    ui.on_settings_toggle_shadow(emit_event!(state, |enabled| {
        UiEvent::SettingsToggleShadow(enabled)
    }));
    ui.on_settings_select_theme(emit_event!(state, |id| {
        UiEvent::SettingsSelectTheme(id.to_string())
    }));
    ui.on_settings_toggle_suggestion(emit_event!(state, |key, enabled| {
        UiEvent::SettingsToggleSuggestion {
            key: key.to_string(),
            enabled,
        }
    }));
    ui.on_settings_set_suggestion_limit(emit_event!(state, |limit| {
        UiEvent::SettingsSetSuggestionLimit(limit.max(1) as usize)
    }));
    ui.on_settings_set_result_limit(emit_event!(state, |limit| {
        UiEvent::SettingsSetResultLimit(limit.max(1) as usize)
    }));
    ui.on_settings_set_section_limit(emit_event!(state, |limit| {
        UiEvent::SettingsSetSectionLimit(limit.max(1) as usize)
    }));
    ui.on_settings_set_scope_tabs_min_results(emit_event!(state, |limit| {
        UiEvent::SettingsSetScopeTabsMinResults(limit.max(1) as usize)
    }));
    ui.on_settings_toggle_behavior(emit_event!(state, |key, enabled| {
        UiEvent::SettingsToggleBehavior {
            key: key.to_string(),
            enabled,
        }
    }));
    ui.on_settings_toggle_auto_start(emit_event!(state, |enabled| {
        UiEvent::SettingsToggleAutoStart(enabled)
    }));
    ui.on_settings_toggle_tray_item(emit_event!(state, |id, enabled| {
        UiEvent::SettingsToggleTrayItem {
            id: id.to_string(),
            enabled,
        }
    }));
    ui.on_settings_set_display_mode(emit_event!(state, |mode| {
        UiEvent::SettingsSetDisplayMode(mode.to_string())
    }));
    ui.on_settings_set_launch_behavior(emit_event!(state, |target, behavior| {
        UiEvent::SettingsSetLaunchBehavior {
            target: target.to_string(),
            behavior: behavior.to_string(),
        }
    }));
    ui.on_settings_apply_hotkey(emit_event!(state, |spec| {
        UiEvent::SettingsApplyHotkey(spec.to_string())
    }));
    ui.on_settings_start_hotkey_recording(emit_event!(state, || {
        UiEvent::SettingsStartHotkeyRecording
    }));
    ui.on_settings_cancel_hotkey_recording(emit_event!(state, || {
        UiEvent::SettingsCancelHotkeyRecording
    }));
    ui.on_settings_toggle_plugin(emit_event!(state, |id, enabled| {
        UiEvent::SettingsTogglePlugin {
            id: id.to_string(),
            enabled,
        }
    }));
    ui.on_settings_toggle_clipboard_persist(emit_event!(state, |enabled| {
        UiEvent::SettingsToggleClipboardPersist(enabled)
    }));
    ui.on_settings_toggle_clipboard_page(emit_event!(state, |enabled| {
        UiEvent::SettingsToggleClipboardPage(enabled)
    }));
    ui.on_settings_clear_clipboard(emit_event!(state, || UiEvent::SettingsClearClipboard));
    ui.on_settings_toggle_web_engine(emit_event!(state, |key, enabled| {
        UiEvent::SettingsToggleWebEngine {
            key: key.to_string(),
            enabled,
        }
    }));
    let filter_weak = ui.as_weak();
    ui.on_settings_ext_search_edited(move |text| {
        if let Some(ui) = filter_weak.upgrade() {
            let needle = text.trim().to_lowercase();
            let hit = |hay: &str| needle.is_empty() || hay.contains(&needle);
            ui.set_settings_show_ext_apps(hit(
                "应用搜索 apps app yy 微信 vscode 启动器 已安装应用",
            ));
            ui.set_settings_show_ext_files(hit(
                "文件搜索 files file wj folder wjj 文件夹 内容 content 目录 索引",
            ));
            ui.set_settings_show_ext_web(hit(
                "网页搜索与快捷链接 web wy google bing baidu github wiki 快捷链接 quicklink",
            ));
            ui.set_settings_show_ext_devtools(hit(
                "开发者工具 开发转换工具 计算与单位换算 devtools transforms calculator units calc kfgj base64 b64 b64d url urlencode urldecode hex unhex 颜色 color rgb hsl uuid guid 时间戳 ts timestamp bm jm ys sjc json diff 校验 格式化 转义 对比 km mi gb mb 温度 华氏 摄氏 算式 汇率 货币 currency exchange usd cny eur jpy gbp",
            ));
            ui.set_settings_show_ext_clipboard(hit(
                "剪贴板历史 clipboard clip jqb jtb 剪切板 dpapi 加密",
            ));
            ui.set_settings_show_ext_system_tools(hit(
                "系统工具 窗口管理 进程管理 系统设置搜索 系统与电源动作 windows win maximize left right center 窗口 分屏 贴靠 processes kill process 进程 结束 system settings power sz zd hsz sp gj cq 锁屏 回收站 睡眠 重启 关机 注销 显示 声音 网络 蓝牙 隐私 更新 键盘 鼠标 设置",
            ));
            let plugins = ui.get_settings_installed_plugins();
            let mut rows = Vec::new();
            for index in 0..plugins.row_count() {
                if let Some(mut plugin) = plugins.row_data(index) {
                    let hay = format!(
                        "{} {} {} {}",
                        plugin.name, plugin.description, plugin.id, plugin.kind_label
                    )
                    .to_lowercase();
                    plugin.shown = hit(&hay);
                    rows.push(plugin);
                }
            }
            ui.set_settings_installed_plugins(ModelRc::new(VecModel::from(rows)));
        }
    });
    ui.on_settings_add_folder(emit_event!(state, |path| {
        UiEvent::SettingsAddFolder(path.to_string())
    }));
    ui.on_settings_remove_folder(emit_event!(state, |path| {
        UiEvent::SettingsRemoveFolder(path.to_string())
    }));
    ui.on_settings_refresh_file_index(emit_event!(state, || UiEvent::SettingsRefreshFileIndex));
    ui.on_settings_toggle_scope_pinned(emit_event!(state, |id, pinned| {
        UiEvent::SettingsToggleScopePinned {
            id: id.to_string(),
            pinned,
        }
    }));
    ui.on_settings_toggle_default_search_source(emit_event!(state, |key, enabled| {
        UiEvent::SettingsToggleDefaultSearchSource {
            key: key.to_string(),
            enabled,
        }
    }));
    ui.on_settings_toggle_hide_empty_tabs(emit_event!(state, |enabled| {
        UiEvent::SettingsToggleHideEmptyTabs(enabled)
    }));
    ui.on_settings_toggle_source_hints(emit_event!(state, |enabled| {
        UiEvent::SettingsToggleSourceHints(enabled)
    }));
    ui.on_settings_move_scope(emit_event!(state, |id, delta| {
        UiEvent::SettingsMoveScope {
            id: id.to_string(),
            delta,
        }
    }));
    ui.on_settings_move_match_priority(emit_event!(state, |id, delta| {
        UiEvent::SettingsMoveMatchPriority {
            id: id.to_string(),
            delta,
        }
    }));
    ui.on_settings_set_scope_hotkey(emit_event!(state, |id, spec| {
        UiEvent::SettingsSetScopeHotkey {
            id: id.to_string(),
            spec: spec.to_string(),
        }
    }));
    ui.on_settings_add_quicklink(emit_event!(state, |keyword, title, url| {
        UiEvent::SettingsAddQuickLink {
            keyword: keyword.to_string(),
            title: title.to_string(),
            url_template: url.to_string(),
        }
    }));
    ui.on_settings_remove_quicklink(emit_event!(state, |keyword| {
        UiEvent::SettingsRemoveQuickLink(keyword.to_string())
    }));
    ui.on_settings_pick_plugin_package(emit_event!(state, || {
        UiEvent::SettingsPickPluginPackage
    }));
    ui.on_settings_install_plugin_package(emit_event!(state, |path| {
        UiEvent::SettingsInstallPluginPackage(path.to_string())
    }));
    ui.on_settings_toggle_third_party_plugin(emit_event!(state, |id, enabled| {
        UiEvent::SettingsToggleThirdPartyPlugin {
            id: id.to_string(),
            enabled,
        }
    }));
    ui.on_settings_uninstall_third_party_plugin(emit_event!(state, |id| {
        UiEvent::SettingsUninstallThirdPartyPlugin(id.to_string())
    }));
    ui.on_settings_restore_bundled_plugin(emit_event!(state, |id| {
        UiEvent::SettingsRestoreBundledPlugin { id: id.to_string() }
    }));
    ui.on_settings_save_plugin_setting(emit_event!(state, |plugin_id, key, value| {
        UiEvent::SettingsSavePluginSetting {
            plugin_id: plugin_id.to_string(),
            key: key.to_string(),
            value: value.to_string(),
        }
    }));
    ui.on_settings_perf_refresh(emit_event!(state, || UiEvent::SettingsPerfRefresh));
    ui.on_settings_perf_reset(emit_event!(state, || UiEvent::SettingsPerfReset));
    ui.on_settings_perf_release_idle_caches(emit_event!(state, || {
        UiEvent::SettingsPerfReleaseIdleCaches
    }));
    ui.on_settings_clear_search_history(emit_event!(state, || {
        UiEvent::SettingsClearSearchHistory
    }));
    ui.on_settings_reset_frecency(emit_event!(state, || UiEvent::SettingsResetFrecency));
    ui.on_settings_open_about(emit_event!(state, || UiEvent::SettingsOpenAbout));
    ui.on_settings_toggle_update_auto_check(emit_event!(state, |enabled| {
        UiEvent::SettingsToggleUpdateAutoCheck(enabled)
    }));
    ui.on_update_check_requested(emit_event!(state, || UiEvent::SettingsCheckUpdate));
    ui.on_update_install_requested(emit_event!(state, || UiEvent::SettingsInstallUpdate));
    ui.on_update_download_requested(emit_event!(state, || {
        UiEvent::SettingsOpenUpdateDownload
    }));
    ui.on_update_restart_requested(emit_event!(state, || UiEvent::SettingsRestartToUpdate));
}

fn apply_base_settings_snapshot(ui: &LauncherUi, snapshot: pipit_protocol::view::SettingsSnapshot) {
    ui.set_settings_compact_mode(snapshot.compact_mode);
    ui.set_settings_color_mode(snapshot.color_mode.into());
    ui.set_settings_liquid_glass(snapshot.liquid_glass);
    ui.set_settings_frosted(snapshot.frosted);
    ui.set_settings_shadow_enabled(snapshot.shadow);
    ui.set_settings_active_theme(snapshot.active_theme.into());
    let theme_rows: Vec<SettingsThemeRow> = snapshot
        .themes
        .into_iter()
        .map(|t| SettingsThemeRow {
            id: t.id.into(),
            name: t.name.into(),
            description: t.description.into(),
            source: t.source.into(),
            accent: color_from_argb(t.accent),
            preview_bg: color_from_argb(t.preview_bg),
            is_light: t.is_light,
            active: t.active,
            icon_kind: t.icon_kind.into(),
            icon_text: t.icon_text.into(),
        })
        .collect();
    ui.set_settings_themes(ModelRc::new(VecModel::from(theme_rows)));
    ui.set_settings_suggest_apps(snapshot.suggestions.installed_apps);
    ui.set_settings_suggest_builtin_tools(snapshot.suggestions.builtin_tools);
    ui.set_settings_suggest_system(snapshot.suggestions.system_commands);
    ui.set_settings_suggest_folders(snapshot.suggestions.folders);
    ui.set_settings_suggest_pipit(snapshot.suggestions.pipit_commands);
    ui.set_settings_suggest_files(snapshot.suggestions.recent_files);
    ui.set_settings_suggest_clipboard(snapshot.suggestions.clipboard);
    ui.set_settings_suggestion_limit(snapshot.suggestions.limit as i32);
    ui.set_settings_result_limit(snapshot.result_limit as i32);
    ui.set_settings_section_limit(snapshot.section_limit as i32);
    ui.set_settings_scope_tabs_min_results(snapshot.scope_tabs_min_results as i32);
    ui.set_settings_single_click_open(snapshot.single_click_open);
    ui.set_settings_hide_on_focus_lost(snapshot.hide_on_focus_lost);
    ui.set_settings_preserve_session(snapshot.preserve_session);
    ui.set_settings_auto_start(snapshot.auto_start);
    let tray_rows: Vec<SettingsTrayRow> = snapshot
        .tray_items
        .into_iter()
        .map(|item| SettingsTrayRow {
            id: item.id.into(),
            title: item.title.into(),
            source: item.source.into(),
            enabled: item.enabled,
        })
        .collect();
    ui.set_settings_tray_items(ModelRc::new(VecModel::from(tray_rows)));
    ui.set_settings_search_history_enabled(snapshot.search_history_enabled);
    ui.set_settings_search_history_count(snapshot.search_history_count as i32);
    ui.set_settings_builtin_extensions_count(snapshot.builtin_extensions_count as i32);
    ui.set_settings_functional_plugins_count(snapshot.functional_plugins_count as i32);
    ui.set_settings_apps_enabled(snapshot.apps_enabled);
    ui.set_settings_files_enabled(snapshot.files_enabled);
    ui.set_settings_wechat_focus_existing(snapshot.wechat_focus_existing);
    ui.set_settings_qq_focus_existing(snapshot.qq_focus_existing);
    ui.set_settings_default_focus_existing(snapshot.default_focus_existing);
    ui.set_settings_web_enabled(snapshot.web_search.enabled);
    ui.set_settings_web_show_in_results(snapshot.web_search.show_in_results);
    ui.set_settings_web_edge_bing(snapshot.web_search.edge_bing);
    ui.set_settings_web_google(snapshot.web_search.google);
    ui.set_settings_web_baidu(snapshot.web_search.baidu);
    ui.set_settings_web_github(snapshot.web_search.github);
    ui.set_settings_web_wiki(snapshot.web_search.wiki);

    ui.set_settings_current_hotkey(snapshot.current_hotkey.into());

    let plugin_rows = snapshot
        .plugins
        .into_iter()
        .map(|plugin| SettingsPluginRow {
            id: plugin.id.into(),
            name: plugin.name.into(),
            description: plugin.description.into(),
            runtime: plugin.runtime.into(),
            keywords: plugin.keywords.into(),
            enabled: plugin.enabled,
            icon_kind: plugin.icon_kind.into(),
            icon_text: plugin.icon_text.into(),
            accent: i32::from(plugin.accent),
        })
        .collect::<Vec<_>>();
    ui.set_settings_plugins(ModelRc::new(VecModel::from(plugin_rows)));

    let installed_rows = snapshot
        .installed_plugins
        .into_iter()
        .map(|plugin| {
            let (icon, has_icon) = plugin
                .icon
                .as_ref()
                .map_or((slint::Image::default(), false), |img| {
                    (icon_to_slint_image(img), true)
                });
            SettingsInstalledPluginRow {
                id: plugin.id.into(),
                name: plugin.name.into(),
                version: plugin.version.into(),
                author: plugin.author.into(),
                description: plugin.description.into(),
                kind: plugin.kind.into(),
                kind_label: plugin.kind_label.into(),
                runtime: plugin.runtime.into(),
                host_api: plugin.host_api.into(),
                permissions_summary: plugin.permissions_summary.into(),
                permission_issue: plugin.permission_issue.into(),
                commands_summary: plugin.commands_summary.into(),
                scopes_summary: plugin.scopes_summary.into(),
                pages_summary: plugin.pages_summary.into(),
                has_theme: plugin.has_theme,
                enabled: plugin.enabled,
                bundled: plugin.bundled,
                bundled_optional: plugin.bundled_optional,
                shown: true,
                icon_kind: plugin.icon_kind.into(),
                icon_text: plugin.icon_text.into(),
                accent: i32::from(plugin.accent),
                icon,
                has_icon,
            }
        })
        .collect::<Vec<_>>();
    ui.set_settings_installed_plugins(ModelRc::new(VecModel::from(installed_rows)));

    let restorable_rows = snapshot
        .restorable_bundled_plugins
        .into_iter()
        .map(|plugin| SettingsRestorableBundledPluginRow {
            id: plugin.id.into(),
            name: plugin.name.into(),
            version: plugin.version.into(),
        })
        .collect::<Vec<_>>();
    ui.set_settings_restorable_bundled_plugins(ModelRc::new(VecModel::from(restorable_rows)));

    let plugin_setting_rows = snapshot
        .plugin_settings
        .into_iter()
        .map(|s| {
            let options = s
                .options
                .into_iter()
                .map(SharedString::from)
                .collect::<Vec<_>>();
            let option_labels = if s.option_labels.is_empty() {
                options.clone()
            } else {
                s.option_labels
                    .into_iter()
                    .map(SharedString::from)
                    .collect::<Vec<_>>()
            };
            SettingsPluginSettingRow {
                plugin_id: s.plugin_id.into(),
                key: s.key.into(),
                label: s.label.into(),
                description: s.description.into(),
                setting_type: s.setting_type.into(),
                value: s.value.into(),
                options: ModelRc::new(VecModel::from(options)),
                option_labels: ModelRc::new(VecModel::from(option_labels)),
                placeholder: s.placeholder.into(),
                secret: s.secret,
                has_secret: s.has_secret,
            }
        })
        .collect::<Vec<_>>();
    ui.set_settings_plugin_settings(ModelRc::new(VecModel::from(plugin_setting_rows)));
    ui.set_settings_keyword_conflicts_summary(snapshot.keyword_conflicts_summary.into());

    ui.set_settings_clipboard_enabled(snapshot.clipboard_enabled);
    ui.set_settings_clipboard_persist(snapshot.clipboard_persist);
    ui.set_settings_clipboard_page_enabled(snapshot.clipboard_page);
    ui.set_settings_transforms_enabled(snapshot.transforms_enabled);
    ui.set_settings_calculator_enabled(snapshot.calculator_enabled);
    ui.set_settings_units_enabled(snapshot.units_enabled);
    ui.set_settings_windows_enabled(snapshot.windows_enabled);
    ui.set_settings_processes_enabled(snapshot.processes_enabled);
    ui.set_settings_system_enabled(snapshot.system_enabled);
    ui.set_settings_system_settings_enabled(snapshot.system_settings_enabled);
    ui.set_settings_system_settings_plugin_id(snapshot.system_settings_plugin_id.into());

    let folder_rows = snapshot
        .folders
        .into_iter()
        .map(|path| SettingsFolderRow { path: path.into() })
        .collect::<Vec<_>>();
    ui.set_settings_folders(ModelRc::new(VecModel::from(folder_rows)));

    ui.set_settings_hide_empty_tabs(snapshot.hide_empty_tabs);
    ui.set_settings_source_hints(snapshot.source_hints);
    ui.set_settings_update_auto_check(snapshot.update_auto_check);
    let scope_rows = snapshot
        .scopes
        .into_iter()
        .map(|sc| SettingsScopeRow {
            id: sc.id.into(),
            label: sc.label.into(),
            source_label: sc.source_label.into(),
            keywords: sc.keywords.into(),
            icon_kind: sc.icon_kind.into(),
            icon_accent: sc.icon_accent as i32,
            pinned: sc.pinned,
            hotkey: sc.hotkey.into(),
        })
        .collect::<Vec<_>>();
    ui.set_settings_scopes(ModelRc::new(VecModel::from(scope_rows)));

    let default_source_rows = snapshot
        .default_search_sources
        .into_iter()
        .map(|source| SettingsDefaultSourceRow {
            key: source.key.into(),
            label: source.label.into(),
            description: source.description.into(),
            enabled: source.enabled,
        })
        .collect::<Vec<_>>();
    ui.set_settings_default_search_sources(ModelRc::new(VecModel::from(default_source_rows)));

    let priority_rows = snapshot
        .match_priority
        .into_iter()
        .map(|priority| SettingsPriorityRow {
            id: priority.id.into(),
            label: priority.label.into(),
            description: priority.description.into(),
        })
        .collect::<Vec<_>>();
    ui.set_settings_match_priority(ModelRc::new(VecModel::from(priority_rows)));

    let quicklink_rows = snapshot
        .quicklinks
        .into_iter()
        .map(|link| SettingsQuickLinkRow {
            keyword: link.keyword.into(),
            title: link.title.into(),
            url_template: link.url_template.into(),
        })
        .collect::<Vec<_>>();
    ui.set_settings_quicklinks(ModelRc::new(VecModel::from(quicklink_rows)));
}

fn folder_path_placeholder() -> &'static str {
    if cfg!(windows) {
        "输入要索引的绝对目录路径，例如 D:\\code\\my-app"
    } else {
        "输入要索引的绝对目录路径，例如 /home/user/code"
    }
}

fn apply_settings_snapshot(ui: &LauncherUi, snapshot: SettingsSnapshot) {
    ui.set_settings_folder_path_placeholder(folder_path_placeholder().into());
    let SettingsSnapshot {
        base,
        hotkey,
        bundled_warning,
        update,
    } = snapshot;
    apply_base_settings_snapshot(ui, base);
    apply_hotkey_settings_snapshot(ui, hotkey);
    ui.set_settings_bundled_plugin_warning(bundled_warning.into());
    apply_update_snapshot(ui, &update);
}

fn apply_update_snapshot(ui: &LauncherUi, update: &UpdateUiSnapshot) {
    ui.set_update_status(update.status.clone().into());
    ui.set_update_supported(update.supported);
    ui.set_update_in_app_install(update.in_app_install);
    ui.set_update_busy(update.busy);
    ui.set_update_available(update.available);
    ui.set_update_downloading(update.downloading);
    ui.set_update_staged(update.staged);
    ui.set_update_error(update.error);
}

fn apply_hotkey_settings_snapshot(ui: &LauncherUi, hotkey: SettingsHotkeySnapshot) {
    ui.set_settings_current_hotkey_spec(hotkey.canonical.into());
    ui.set_settings_hotkey_registered(hotkey.registered);
    ui.set_settings_hotkey_status_text(hotkey.status_text.into());
    ui.set_settings_hotkey_warning(hotkey.warning.into());
    ui.set_settings_recording_hotkey(hotkey.recording);
    let preset_rows = hotkey
        .presets
        .into_iter()
        .map(|preset| SettingsHotkeyPresetRow {
            spec: preset.spec.into(),
            label: preset.label.into(),
        })
        .collect::<Vec<_>>();
    ui.set_settings_hotkey_presets(ModelRc::new(VecModel::from(preset_rows)));
}

fn update_selected_preview(ui: &LauncherUi, state: &LauncherState) {
    let (selected, selected_index, offset_y, selection_at_first) = {
        let rows = state.rows.borrow();
        let first_selectable = rows.items.iter().position(|item| !item.is_header);
        (
            rows.selected_item().cloned(),
            rows.selected_index.map_or(-1, |index| index as i32),
            rows.selected_offset_y(),
            rows.selected_index.is_some() && rows.selected_index == first_selectable,
        )
    };
    ui.set_selected_index(selected_index);
    ui.set_selected_offset_y(offset_y);
    ui.set_selection_at_first(selection_at_first);
    if let Some(selected) = selected {
        ui.set_has_selection(true);
        ui.set_selected_title(selected.title.into());
        ui.set_selected_subtitle(selected.subtitle.into());
        ui.set_selected_description(selected.description.into());
        ui.set_selected_group(selected.group.into());
        ui.set_selected_icon_text(selected.icon_text.into());
        let (icon, has_icon) = selected
            .icon
            .as_ref()
            .map(|icon| (icon_to_slint_image(icon), true))
            .unwrap_or_default();
        ui.set_selected_icon(icon);
        ui.set_selected_has_icon(has_icon);
        ui.set_selected_accent(i32::from(selected.accent));
        ui.set_selected_shortcut(selected.shortcut.into());
    } else {
        ui.set_has_selection(false);
        ui.set_selected_title(SharedString::default());
        ui.set_selected_subtitle(SharedString::default());
        ui.set_selected_description(SharedString::default());
        ui.set_selected_group(SharedString::default());
        ui.set_selected_icon_text(SharedString::default());
        ui.set_selected_icon(slint::Image::default());
        ui.set_selected_has_icon(false);
        ui.set_selected_accent(0);
        ui.set_selected_shortcut(SharedString::default());
    }
    if selected_index >= 0 {
        ui.invoke_scroll_selection_into_view();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_bounds_prefer_remembered_foreground_monitor() {
        let remembered = Some((1920, 0, 3840, 1040));
        let cursor = Some((0, 0, 1920, 1040));
        let fallback = Some((0, 0, 1920, 1080));
        assert_eq!(
            select_activation_bounds(remembered, cursor, fallback),
            remembered
        );
    }

    #[test]
    fn activation_bounds_fall_back_to_cursor_then_window_monitor() {
        let cursor = Some((0, 0, 1920, 1040));
        let fallback = Some((0, 0, 1920, 1080));
        assert_eq!(select_activation_bounds(None, cursor, fallback), cursor);
        assert_eq!(select_activation_bounds(None, None, fallback), fallback);

        let degenerate = Some((10, 10, 10, 50));
        assert_eq!(
            select_activation_bounds(degenerate, cursor, fallback),
            cursor
        );
        assert_eq!(select_activation_bounds(None, None, None), None);
    }

    #[test]
    fn scale_for_bounds_matches_the_chosen_monitor() {
        let monitors = [((0, 0, 1920, 1080), 1.0), ((1920, 0, 3840, 1080), 1.5)];
        assert_eq!(
            scale_for_bounds(&monitors, (1920, 0, 3840, 1040)),
            Some(1.5)
        );
        assert_eq!(scale_for_bounds(&monitors, (0, 0, 1920, 1040)), Some(1.0));
        assert_eq!(
            scale_for_bounds(&monitors, (1920, 0, 4000, 1040)),
            Some(1.5)
        );
        assert_eq!(scale_for_bounds(&monitors, (5000, 0, 6000, 1000)), None);
        assert_eq!(scale_for_bounds(&[], (0, 0, 100, 100)), None);
    }

    #[test]
    fn restore_external_foreground_requires_foreground_pipit_and_live_target() {
        assert!(should_restore_external_foreground(true, false, 42, true));
        // User already switched to another window before Pipit hid.
        assert!(!should_restore_external_foreground(false, false, 42, true));
        // Lock screen must never receive a stale foreground restore.
        assert!(!should_restore_external_foreground(true, true, 42, true));
        // Remembered window was closed in the meantime.
        assert!(!should_restore_external_foreground(true, false, 42, false));
        assert!(!should_restore_external_foreground(true, false, 0, true));
    }
    use slint::platform::software_renderer::{
        MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
    };
    use slint::platform::{Platform, PlatformError, WindowAdapter};
    use std::cell::Cell;

    fn item(id: u64, title: &str) -> LauncherItem {
        LauncherItem {
            id,
            title: title.into(),
            subtitle: format!("{title} subtitle"),
            description: format!("{title} description"),
            group: "演示".into(),
            icon_text: "P".into(),
            icon_kind: String::new(),
            accent: 0,
            shortcut: String::new(),
            icon: None,
            is_header: false,
        }
    }

    fn row_is_selected(store: &RowStore, index: usize) -> bool {
        store.model.row_data(index).unwrap().selected
    }

    fn row(id: u64, title: &str, selected: bool) -> LauncherRow {
        row_for(&item(id, title), selected, None)
    }

    fn scope_chip(key: &str, label: &str, count: i32, active: bool) -> SearchScopeChip {
        SearchScopeChip {
            key: key.into(),
            label: label.into(),
            count,
            active,
            empty: false,
        }
    }

    fn scope_chip_item(key: &str, count: usize, active: bool) -> SearchScopeChipItem {
        SearchScopeChipItem {
            key: key.into(),
            label: key.into(),
            count,
            active,
            empty: count == 0,
        }
    }

    fn dispatch_key(ui: &LauncherUi, key: slint::platform::Key) {
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: key.into() });
    }

    #[test]
    fn replacing_rows_updates_the_model_and_keeps_u64_ids_exact() {
        let mut store = RowStore::new();
        let rows = vec![item(42, "Terminal"), item(u64::MAX, "Settings")];

        store.replace(rows, Some(u64::MAX));

        assert_eq!(store.model.row_count(), 2);
        assert_eq!(store.model.row_data(0).unwrap().title, "Terminal");
        assert_eq!(store.model.row_data(1).unwrap().title, "Settings");
        assert!(!row_is_selected(&store, 0));
        assert!(row_is_selected(&store, 1));
        assert_eq!(store.selected_item().unwrap().id, u64::MAX);
    }

    #[test]
    fn selecting_a_row_updates_only_the_old_and_new_model_rows() {
        let mut store = RowStore::new();
        store.replace(
            vec![item(1, "Alpha"), item(2, "Beta"), item(3, "Gamma")],
            Some(1),
        );

        let event = selected_row_event(&mut store, 2);

        assert_eq!(event, Some(UiEvent::RowSelected(3)));
        assert!(!row_is_selected(&store, 0));
        assert!(!row_is_selected(&store, 1));
        assert!(row_is_selected(&store, 2));
        assert_eq!(store.selected_item().unwrap().id, 3);
    }

    #[test]
    fn keyboard_movement_wraps_and_emits_the_new_selection() {
        let mut store = RowStore::new();
        store.replace(
            vec![item(10, "One"), item(20, "Two"), item(30, "Three")],
            Some(10),
        );

        assert_eq!(
            moved_row_event(&mut store, 1),
            Some(UiEvent::RowSelected(20))
        );
        assert_eq!(
            moved_row_event(&mut store, -1),
            Some(UiEvent::RowSelected(10))
        );
        assert_eq!(
            moved_row_event(&mut store, -1),
            Some(UiEvent::RowSelected(30))
        );
    }

    #[test]
    fn row_events_follow_model_order_and_reject_invalid_indexes() {
        let mut store = RowStore::new();
        store.replace(vec![item(100, "One"), item(200, "Two")], None);

        assert_eq!(
            selected_row_event(&mut store, 1),
            Some(UiEvent::RowSelected(200))
        );
        assert_eq!(
            activated_row_event(&store),
            Some(UiEvent::RowActivated(200))
        );
        assert_eq!(selected_row_event(&mut store, 2), None);
        assert_eq!(store.selected_item().unwrap().id, 200);
    }

    #[test]
    fn replacing_rows_with_no_selection_selects_the_first_row() {
        let mut store = RowStore::new();
        store.replace(vec![item(8, "New")], None);

        assert!(row_is_selected(&store, 0));
        assert_eq!(store.selected_item().unwrap().id, 8);
    }

    #[test]
    fn filtering_shrinks_and_restores_the_same_model_in_place() {
        let mut store = RowStore::new();
        let all = vec![
            item(1, "Alpha"),
            item(2, "Beta"),
            item(3, "Gamma"),
            item(4, "Delta"),
        ];
        store.replace(all.clone(), Some(2));
        let model_pointer = Rc::as_ptr(&store.model);

        store.replace(vec![all[1].clone(), all[3].clone()], Some(4));

        assert_eq!(Rc::as_ptr(&store.model), model_pointer);
        assert_eq!(store.model.row_count(), 2);
        assert_eq!(store.model.row_data(0).unwrap().title, "Beta");
        assert_eq!(store.model.row_data(1).unwrap().title, "Delta");
        assert!(!row_is_selected(&store, 0));
        assert!(row_is_selected(&store, 1));

        store.replace(all.clone(), Some(4));

        assert_eq!(Rc::as_ptr(&store.model), model_pointer);
        assert_eq!(store.model.row_count(), 4);
        assert_eq!(store.model.row_data(1).unwrap().title, "Beta");
        assert_eq!(store.model.row_data(3).unwrap().title, "Delta");
        assert!(!row_is_selected(&store, 1));
        assert!(row_is_selected(&store, 3));
    }

    #[test]
    fn thousand_item_filtering_reuses_the_model_and_keeps_selection() {
        let mut store = RowStore::new();
        let all = (0..1_000)
            .map(|index| item(index + 1, &format!("Item {index:04}")))
            .collect::<Vec<_>>();
        store.replace(all.clone(), Some(1));
        let model_pointer = Rc::as_ptr(&store.model);

        let even = all.iter().step_by(2).cloned().collect::<Vec<_>>();
        store.replace(even, Some(777));

        assert_eq!(Rc::as_ptr(&store.model), model_pointer);
        assert_eq!(store.model.row_count(), 500);
        assert!(row_is_selected(&store, 388));

        store.replace(all, Some(777));

        assert_eq!(Rc::as_ptr(&store.model), model_pointer);
        assert_eq!(store.model.row_count(), 1_000);
        assert!(row_is_selected(&store, 776));
    }

    #[test]
    fn query_events_preserve_unicode_text() {
        let event = query_edited_event("你好世界".into());
        match event {
            UiEvent::QueryEdited { text, .. } => assert_eq!(text, "你好世界"),
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn programmatic_query_is_silent_and_benchmark_commit_emits_once() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let emitted = Rc::new(RefCell::new(Vec::new()));
        let captured = Rc::clone(&emitted);
        ui.on_query_edited(move |text| captured.borrow_mut().push(text.to_string()));

        ui.set_query_text("engineered".into());
        assert!(emitted.borrow().is_empty());

        ui.invoke_commit_query_for_benchmark("标准提交".into());
        assert_eq!(ui.get_query_text().as_str(), "标准提交");
        assert_eq!(emitted.borrow().as_slice(), ["标准提交"]);
    }

    #[test]
    fn tool_token_keeps_cursor_in_argument_and_composes_full_query() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        ui.show().unwrap();
        ui.set_active_tool_prefix("base64 ".into());
        ui.set_active_tool_label("base64".into());

        ui.invoke_set_query_with_cursor("hello world".into(), 5);

        assert_eq!(ui.get_query_text().as_str(), "hello world");
        assert_eq!(ui.get_query_cursor_byte_offset(), 5);
        assert_eq!(
            ui.invoke_compose_query("hello world".into()).as_str(),
            "base64 hello world"
        );
    }

    #[test]
    fn colon_tool_token_composes_engine_query_without_space() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        ui.show().unwrap();
        ui.set_active_tool_prefix("g:".into());
        ui.set_active_tool_label("Google".into());

        ui.invoke_set_query_with_cursor("rust".into(), 4);

        assert_eq!(ui.get_query_text().as_str(), "rust");
        assert_eq!(ui.get_query_cursor_byte_offset(), 4);
        assert_eq!(ui.invoke_compose_query("rust".into()).as_str(), "g:rust");
        // Empty argument still composes the prefix so the kernel can show the
        // guide row for the locked engine.
        assert_eq!(ui.invoke_compose_query("".into()).as_str(), "g:");

        // Tool-token mode hides both scope bars even if chips are populated.
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "全部", 9, false),
            scope_chip("apps", "应用", 3, false),
            scope_chip("web", "网页", 3, true),
        ])));
        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(vec![scope_chip(
            "com.pipit.web-search:history",
            "浏览器历史",
            3,
            true,
        )])));
        assert!(!ui.get_scope_bars_visible());

        // Clearing the tool token restores the scope bars when chips exist.
        ui.set_active_tool_prefix("".into());
        assert!(ui.get_scope_bars_visible());
    }

    #[test]
    fn results_area_starts_under_divider_when_no_scope_tabs_are_shown() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        ui.show().unwrap();
        ui.set_scope_chips(ModelRc::new(VecModel::from(Vec::<SearchScopeChip>::new())));
        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(Vec::<SearchScopeChip>::new())));

        // Non-blank query without scope tabs: results sit directly below the
        // header divider (y=60), with height extended to keep the bottom fixed.
        ui.invoke_set_query_with_cursor("wx".into(), 2);
        assert!(!ui.get_scope_bars_visible());
        assert_eq!(ui.get_results_area_top(), 60.0);
        assert_eq!(
            ui.get_results_area_top() + ui.get_results_area_height(),
            424.0
        );

        // Blank query keeps room for the 66..84px "最近使用" caption.
        ui.invoke_set_query_with_cursor("".into(), 0);
        assert!(!ui.get_scope_bars_visible());
        assert_eq!(ui.get_results_area_top(), 84.0);
        assert_eq!(
            ui.get_results_area_top() + ui.get_results_area_height(),
            424.0
        );

        // With scope tabs (100) and sub-scope tabs (138) the offset is unchanged.
        ui.invoke_set_query_with_cursor("wx".into(), 2);
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "全部", 5, true),
            scope_chip("apps", "应用", 1, false),
            scope_chip("files", "文件", 2, false),
        ])));
        assert!(ui.get_scope_bars_visible());
        assert_eq!(ui.get_results_area_top(), 100.0);
        assert_eq!(
            ui.get_results_area_top() + ui.get_results_area_height(),
            424.0
        );

        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("files:names", "名称", 2, true),
            scope_chip("files:content", "内容", 1, false),
        ])));
        assert_eq!(ui.get_results_area_top(), 138.0);
        assert_eq!(
            ui.get_results_area_top() + ui.get_results_area_height(),
            424.0
        );
    }

    #[test]
    fn refocusing_the_search_box_does_not_reset_the_cursor() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        ui.show().unwrap();
        ui.invoke_set_query_with_cursor("pi".into(), 1);
        assert_eq!(ui.get_query_cursor_byte_offset(), 1);

        ui.set_nav_zone(3);
        ui.invoke_focus_search();

        assert_eq!(ui.get_nav_zone(), 0);
        assert_eq!(ui.get_query_text().as_str(), "pi");
        assert_eq!(ui.get_query_cursor_byte_offset(), 1);
    }

    #[test]
    fn arrow_keys_walk_input_scope_tabs_and_back() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        ui.show().unwrap();
        ui.set_query_text("wx".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            SearchScopeChip {
                key: "all".into(),
                label: "all".into(),
                count: 3,
                active: true,
                empty: false,
            },
            SearchScopeChip {
                key: "apps".into(),
                label: "apps".into(),
                count: 2,
                active: false,
                empty: false,
            },
            SearchScopeChip {
                key: "files".into(),
                label: "files".into(),
                count: 1,
                active: false,
                empty: false,
            },
        ])));
        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(vec![
            SearchScopeChip {
                key: "files:folders".into(),
                label: "folders".into(),
                count: 1,
                active: true,
                empty: false,
            },
            SearchScopeChip {
                key: "files:content".into(),
                label: "content".into(),
                count: 0,
                active: false,
                empty: false,
            },
        ])));
        ui.invoke_focus_search();
        assert_eq!(ui.get_nav_zone(), 0);

        let dispatch = |key: slint::platform::Key| {
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: key.into() });
        };

        // Down from the search box lands on the primary scope bar first (K5).
        dispatch(slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 1);
        dispatch(slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 2);
        dispatch(slint::platform::Key::UpArrow);
        assert_eq!(ui.get_nav_zone(), 1);
        dispatch(slint::platform::Key::UpArrow);
        assert_eq!(ui.get_nav_zone(), 0);
    }

    #[test]
    fn arrow_keys_walk_results_and_return_to_the_search_box() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let moved = Rc::new(RefCell::new(Vec::new()));
        let moved_log = Rc::clone(&moved);
        ui.on_move_selection(move |delta| moved_log.borrow_mut().push(delta));
        ui.show().unwrap();
        ui.set_query_text("wx".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "all", 2, true),
            scope_chip("apps", "apps", 4, false),
            scope_chip("files", "files", 5, false),
        ])));
        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("files:names", "names", 2, true),
            scope_chip("files:content", "content", 1, false),
        ])));
        ui.set_rows(ModelRc::new(VecModel::from(vec![
            row(1, "First", true),
            row(2, "Second", false),
        ])));
        ui.set_selected_index(0);
        ui.set_selection_at_first(true);
        ui.invoke_set_query_with_cursor("wx".into(), 1);

        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 1);
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 2);
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 3);
        assert!(moved.borrow().is_empty());

        dispatch_key(&ui, slint::platform::Key::UpArrow);
        assert_eq!(ui.get_nav_zone(), 2);
        dispatch_key(&ui, slint::platform::Key::UpArrow);
        assert_eq!(ui.get_nav_zone(), 1);
        dispatch_key(&ui, slint::platform::Key::UpArrow);
        assert_eq!(ui.get_nav_zone(), 0);
        assert!(moved.borrow().is_empty());
        assert_eq!(ui.get_query_cursor_byte_offset(), 1);
    }

    #[test]
    fn arrow_keys_move_inside_results_before_leaving_the_zone() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let moved = Rc::new(RefCell::new(Vec::new()));
        let moved_log = Rc::clone(&moved);
        let weak = ui.as_weak();
        ui.on_move_selection(move |delta| {
            moved_log.borrow_mut().push(delta);
            if let Some(ui) = weak.upgrade() {
                ui.set_selection_at_first(true);
            }
        });
        ui.show().unwrap();
        ui.set_query_text("wx".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "all", 3, true),
            scope_chip("apps", "apps", 4, false),
            scope_chip("files", "files", 5, false),
        ])));
        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("files:names", "names", 3, true),
            scope_chip("files:content", "content", 1, false),
        ])));
        ui.set_rows(ModelRc::new(VecModel::from(vec![
            row(1, "First", false),
            row(2, "Second", true),
            row(3, "Third", false),
        ])));
        ui.set_selected_index(1);
        ui.set_selection_at_first(false);
        ui.invoke_focus_search();

        dispatch_key(&ui, slint::platform::Key::DownArrow);
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 3);

        dispatch_key(&ui, slint::platform::Key::UpArrow);
        assert_eq!(ui.get_nav_zone(), 3);
        assert_eq!(moved.borrow().as_slice(), [-1]);

        dispatch_key(&ui, slint::platform::Key::UpArrow);
        assert_eq!(ui.get_nav_zone(), 2);
    }

    #[test]
    fn results_without_a_selected_index_return_to_the_scope_bar() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let moved = Rc::new(RefCell::new(Vec::new()));
        let moved_log = Rc::clone(&moved);
        ui.on_move_selection(move |delta| moved_log.borrow_mut().push(delta));
        ui.show().unwrap();
        ui.set_query_text("wx".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "all", 2, true),
            scope_chip("apps", "apps", 4, false),
            scope_chip("files", "files", 5, false),
        ])));
        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("files:names", "names", 2, true),
            scope_chip("files:content", "content", 1, false),
        ])));
        ui.set_rows(ModelRc::new(VecModel::from(vec![
            row(1, "First", false),
            row(2, "Second", false),
        ])));
        ui.invoke_focus_search();
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 3);
        ui.set_selected_index(-1);
        ui.set_selection_at_first(false);

        dispatch_key(&ui, slint::platform::Key::UpArrow);

        assert_eq!(ui.get_nav_zone(), 2);
        assert!(moved.borrow().is_empty());
    }

    #[test]
    fn default_chip_index_prefers_the_active_chip_then_first() {
        let chips = vec![
            scope_chip_item("all", 3, false),
            scope_chip_item("files", 2, true),
        ];
        assert_eq!(default_scope_chip_index(&chips), 1);
        assert_eq!(
            default_scope_chip_index(&[scope_chip_item("all", 0, false)]),
            0
        );
        assert_eq!(default_scope_chip_index(&[]), 0);
        // chip.empty survives the protocol -> view mapping.
        assert!(scope_chip_item("web", 0, false).empty);
    }

    #[test]
    fn tab_only_walks_the_primary_ring_and_wraps() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let primary = Rc::new(RefCell::new(Vec::new()));
        let sub = Rc::new(RefCell::new(Vec::new()));
        let primary_log = Rc::clone(&primary);
        let sub_log = Rc::clone(&sub);
        ui.on_cycle_primary_scope(move |delta| primary_log.borrow_mut().push(delta));
        ui.on_cycle_scope(move |delta| sub_log.borrow_mut().push(delta));
        ui.show().unwrap();
        ui.set_query_text("wx".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "all", 3, true),
            scope_chip("apps", "apps", 2, false),
            scope_chip("files", "files", 1, false),
        ])));
        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("files:names", "names", 1, true),
            scope_chip("files:content", "content", 1, false),
        ])));
        ui.invoke_focus_search();

        dispatch_key(&ui, slint::platform::Key::Tab);
        assert_eq!(ui.get_nav_zone(), 0, "Tab must not move nav-zone");
        assert_eq!(primary.borrow().as_slice(), [1]);
        assert!(
            sub.borrow().is_empty(),
            "Tab walks the primary ring only, never the sub ring"
        );

        dispatch_key(&ui, slint::platform::Key::Tab);
        assert_eq!(ui.get_nav_zone(), 0);
        assert_eq!(primary.borrow().as_slice(), [1, 1]);
    }

    #[test]
    fn tab_then_enter_still_activates_the_selected_row() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let activated = Rc::new(RefCell::new(0));
        let counter = Rc::clone(&activated);
        ui.on_row_activated(move || *counter.borrow_mut() += 1);
        ui.show().unwrap();
        ui.set_query_text("wx".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "all", 3, true),
            scope_chip("apps", "apps", 2, false),
        ])));
        ui.set_rows(ModelRc::new(VecModel::from(vec![row(1, "First", true)])));
        ui.set_selected_index(0);
        ui.set_selection_at_first(true);
        ui.invoke_focus_search();

        dispatch_key(&ui, slint::platform::Key::Tab);
        dispatch_key(&ui, slint::platform::Key::Return);

        assert_eq!(
            *activated.borrow(),
            1,
            "Tab keeps the search box active so Enter still activates the row"
        );
    }

    #[test]
    fn zone2_horizontal_arrows_only_cycle_the_sub_ring() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let primary = Rc::new(RefCell::new(Vec::new()));
        let sub = Rc::new(RefCell::new(Vec::new()));
        let primary_log = Rc::clone(&primary);
        let sub_log = Rc::clone(&sub);
        ui.on_cycle_primary_scope(move |delta| primary_log.borrow_mut().push(delta));
        ui.on_cycle_scope(move |delta| sub_log.borrow_mut().push(delta));
        ui.show().unwrap();
        ui.set_query_text("wx".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "all", 3, true),
            scope_chip("apps", "apps", 1, false),
            scope_chip("files", "files", 2, false),
        ])));
        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("files:names", "names", 2, true),
            scope_chip("files:content", "content", 1, false),
        ])));
        ui.invoke_focus_search();

        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 1);
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 2);

        dispatch_key(&ui, slint::platform::Key::RightArrow);
        dispatch_key(&ui, slint::platform::Key::LeftArrow);
        assert_eq!(sub.borrow().as_slice(), [1, -1]);
        assert!(
            primary.borrow().is_empty(),
            "zone 2 arrows must never switch a primary tab"
        );
    }

    #[test]
    fn normalize_nav_zone_falls_back_to_the_nearest_existing_zone() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        ui.show().unwrap();
        ui.set_query_text("wx".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "all", 3, true),
            scope_chip("apps", "apps", 4, false),
            scope_chip("files", "files", 5, false),
        ])));
        ui.set_rows(ModelRc::new(VecModel::from(Vec::<LauncherRow>::new())));
        ui.invoke_focus_search();
        ui.set_nav_zone(3);
        assert!(
            ui.get_scope_bars_visible(),
            "scope bar visible before the move"
        );
        assert_eq!(ui.get_nav_zone(), 3);

        dispatch_key(&ui, slint::platform::Key::DownArrow);

        // Rows vanished: zone 3 falls back to the scope bar (1), not the input.
        assert_eq!(ui.get_nav_zone(), 1);
    }

    #[test]
    fn clearing_sub_scope_chips_never_leaves_nav_zone_on_the_sub_bar() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        ui.show().unwrap();
        ui.set_query_text("wx".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "all", 3, true),
            scope_chip("apps", "apps", 1, false),
            scope_chip("files", "files", 2, false),
        ])));
        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("files:names", "names", 2, true),
            scope_chip("files:content", "content", 1, false),
        ])));
        ui.invoke_focus_search();
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 2);

        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(Vec::<SearchScopeChip>::new())));
        ui.invoke_normalize_nav_zone();

        assert_eq!(
            ui.get_nav_zone(),
            1,
            "zone 2 must fall back to the primary bar"
        );
    }

    #[test]
    fn clearing_primary_scope_chips_leaves_zone_one_and_down_arrow_enters_rows() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        ui.show().unwrap();
        ui.set_query_text("wx".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "all", 20, true),
            scope_chip("apps", "apps", 10, false),
            scope_chip("files", "files", 10, false),
        ])));
        ui.set_rows(ModelRc::new(VecModel::from(vec![row(1, "First", true)])));
        ui.invoke_focus_search();
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 1);

        // K2‴/K2⁗: kernel sends no chips when the gate hides the bar.
        ui.set_scope_chips(ModelRc::new(VecModel::from(Vec::<SearchScopeChip>::new())));
        assert!(!ui.get_scope_bars_visible());
        ui.invoke_normalize_nav_zone();
        assert_eq!(
            ui.get_nav_zone(),
            0,
            "zone 1 must fall back to the search box when the bar disappears"
        );
        assert_eq!(ui.get_results_area_top(), 60.0);

        // Without a bar, ↓ jumps straight from the input to the rows (zone 3).
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 3);
    }

    #[test]
    fn escape_inside_a_tab_zone_returns_to_the_search_box_before_closing() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let escaped = Rc::new(RefCell::new(0));
        let counter = Rc::clone(&escaped);
        ui.on_escape_pressed(move || *counter.borrow_mut() += 1);
        ui.show().unwrap();
        ui.set_query_text("wx".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "all", 3, true),
            scope_chip("apps", "apps", 1, false),
            scope_chip("files", "files", 2, false),
        ])));
        ui.set_sub_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("files:names", "names", 2, true),
            scope_chip("files:content", "content", 1, false),
        ])));
        ui.set_rows(ModelRc::new(VecModel::from(vec![row(1, "First", true)])));
        ui.invoke_focus_search();

        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 1);
        dispatch_key(&ui, slint::platform::Key::Escape);
        assert_eq!(ui.get_nav_zone(), 0);
        assert_eq!(
            *escaped.borrow(),
            0,
            "Esc in zone 1 only returns to the input"
        );

        dispatch_key(&ui, slint::platform::Key::DownArrow);
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 2);
        dispatch_key(&ui, slint::platform::Key::Escape);
        assert_eq!(ui.get_nav_zone(), 0);
        assert_eq!(
            *escaped.borrow(),
            0,
            "Esc in zone 2 only returns to the input"
        );

        dispatch_key(&ui, slint::platform::Key::Escape);
        assert_eq!(
            *escaped.borrow(),
            1,
            "Esc in zone 0 keeps the original semantics"
        );
    }

    #[test]
    fn enter_inside_a_tab_zone_returns_to_the_search_box_without_activating_a_row() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let activated = Rc::new(RefCell::new(0));
        let counter = Rc::clone(&activated);
        ui.on_row_activated(move || *counter.borrow_mut() += 1);
        ui.show().unwrap();
        ui.set_query_text("wx".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            scope_chip("all", "all", 3, true),
            scope_chip("apps", "apps", 4, false),
            scope_chip("files", "files", 5, false),
        ])));
        ui.set_rows(ModelRc::new(VecModel::from(vec![row(1, "First", true)])));
        ui.set_selected_index(0);
        ui.set_selection_at_first(true);
        ui.invoke_focus_search();

        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(ui.get_nav_zone(), 1);
        dispatch_key(&ui, slint::platform::Key::Return);

        assert_eq!(ui.get_nav_zone(), 0);
        assert_eq!(*activated.borrow(), 0, "Enter in a tab zone only confirms");
    }

    #[test]
    fn backspace_on_empty_tool_argument_requests_token_dismissal() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let dismissed = Rc::new(RefCell::new(0));
        let counter = Rc::clone(&dismissed);
        ui.on_tool_token_dismissed(move || *counter.borrow_mut() += 1);
        ui.set_active_tool_prefix("base64 ".into());
        ui.set_active_tool_label("base64".into());
        ui.show().unwrap();
        ui.invoke_focus_search();

        ui.window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed {
                text: slint::platform::Key::Backspace.into(),
            });

        assert_eq!(*dismissed.borrow(), 1);
    }

    #[test]
    fn action_scroll_offset_covers_first_boundary_wrap_last_and_short_content() {
        const ROW: f32 = ACTION_ROW_HEIGHT;
        const VIEW: f32 = 314.0;

        assert_eq!(action_scroll_offset_for_index(0, 0, 0.0, VIEW, ROW), 0.0);
        for index in 0..7 {
            assert_eq!(
                action_scroll_offset_for_index(index, 7, 50.0, VIEW, ROW),
                0.0
            );
        }
        assert_eq!(action_scroll_offset_for_index(0, 9, 0.0, VIEW, ROW), 0.0);
        assert_eq!(action_scroll_offset_for_index(5, 9, 0.0, VIEW, ROW), 0.0);
        assert_eq!(action_scroll_offset_for_index(7, 9, 0.0, VIEW, ROW), 38.0);
        assert_eq!(action_scroll_offset_for_index(8, 9, 0.0, VIEW, ROW), 82.0);
        assert_eq!(action_scroll_offset_for_index(8, 9, 82.0, VIEW, ROW), 82.0);
        assert_eq!(action_scroll_offset_for_index(2, 9, 82.0, VIEW, ROW), 82.0);
        assert_eq!(action_scroll_offset_for_index(1, 9, 82.0, VIEW, ROW), 44.0);
        assert_eq!(action_scroll_offset_for_index(0, 9, 44.0, VIEW, ROW), 0.0);

        let wrapped_to_last = action_scroll_offset_for_index(8, 9, 0.0, VIEW, ROW);
        assert_eq!(wrapped_to_last, 82.0);
        assert_eq!(
            action_scroll_offset_for_index(0, 9, wrapped_to_last, VIEW, ROW),
            0.0
        );
        assert_eq!(
            action_scroll_offset_for_index(23, 24, 0.0, VIEW, ROW),
            24.0 * ROW - VIEW
        );
        assert_eq!(
            action_scroll_offset_for_index(23, 24, 24.0 * ROW - VIEW, VIEW, ROW),
            24.0 * ROW - VIEW
        );
        assert_eq!(
            action_scroll_offset_for_index(0, 24, 9999.0, VIEW, ROW),
            0.0
        );
        assert_eq!(action_scroll_offset_for_index(999, 24, 0.0, VIEW, ROW), 0.0);
        assert_eq!(
            action_scroll_offset_for_index(0, 9, f32::NAN, VIEW, ROW),
            0.0
        );
        assert_eq!(action_scroll_offset_for_index(0, 9, 0.0, 0.0, ROW), 0.0);
    }

    #[test]
    fn detail_scroll_delta_and_offset_clamp_line_page_and_short_content() {
        assert_eq!(detail_scroll_delta(1, false, 400.0), DETAIL_SCROLL_LINE);
        assert_eq!(detail_scroll_delta(-1, false, 400.0), -DETAIL_SCROLL_LINE);
        let page_down = detail_scroll_delta(1, true, 400.0);
        assert!((page_down - 360.0).abs() < 0.01);
        assert_eq!(detail_scroll_delta(-1, true, 400.0), -page_down);
        assert_eq!(detail_scroll_delta(1, true, 10.0), DETAIL_SCROLL_LINE);
        assert_eq!(detail_scroll_delta(0, true, 400.0), 0.0);
        assert_eq!(detail_scroll_delta(1, false, f32::NAN), 0.0);

        // Content 1000, viewport 400 -> scrollable range [0, 600].
        assert_eq!(detail_scroll_offset(0.0, 1000.0, 400.0, 48.0), 48.0);
        assert_eq!(detail_scroll_offset(0.0, 1000.0, 400.0, -48.0), 0.0);
        assert_eq!(detail_scroll_offset(580.0, 1000.0, 400.0, 48.0), 600.0);
        assert_eq!(detail_scroll_offset(100.0, 1000.0, 400.0, -400.0), 0.0);
        assert_eq!(detail_scroll_offset(0.0, 1000.0, 400.0, 360.0), 360.0);
        assert_eq!(detail_scroll_offset(360.0, 1000.0, 400.0, 360.0), 600.0);
        // Short content or invalid input never scrolls.
        assert_eq!(detail_scroll_offset(50.0, 300.0, 400.0, 48.0), 0.0);
        assert_eq!(detail_scroll_offset(f32::NAN, 1000.0, 400.0, 48.0), 0.0);
        assert_eq!(detail_scroll_offset(0.0, 1000.0, 0.0, 48.0), 0.0);
        assert_eq!(detail_scroll_offset(0.0, 1000.0, 400.0, f32::NAN), 0.0);
    }

    #[test]
    fn actions_scroll_reset_and_close_cover_model_replacement_and_keyboard_moves() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let state = LauncherState::new();
        let ui_action = |title: &str| UiAction {
            title: title.into(),
            subtitle: String::new(),
            icon_text: "A".into(),
            icon_kind: "plugin".into(),
            accent: 0,
        };
        let nine = (0..9)
            .map(|index| ui_action(&format!("动作 {index}")))
            .collect::<Vec<_>>();
        assert!(set_actions_ui(&ui, &state, nine));
        ui.show().unwrap();

        assert_eq!(ui.get_action_list_viewport_height(), 314.0);
        assert_eq!(ui.get_action_content_height(), 396.0);
        assert_eq!(ui.get_action_scroll_offset(), 0.0);
        assert_eq!(*state.selected_action.borrow(), Some(0));
        assert_eq!(ui.get_selected_action(), 0);

        move_action_selection(&ui, &state, -1);
        assert_eq!(*state.selected_action.borrow(), Some(8));
        assert_eq!(ui.get_selected_action(), 8);
        assert_eq!(ui.get_action_scroll_offset(), 82.0);

        move_action_selection(&ui, &state, 1);
        assert_eq!(*state.selected_action.borrow(), Some(0));
        assert_eq!(ui.get_selected_action(), 0);
        assert_eq!(ui.get_action_scroll_offset(), 0.0);

        for expected in 1..=7 {
            move_action_selection(&ui, &state, 1);
            assert_eq!(ui.get_selected_action(), expected);
        }
        assert_eq!(ui.get_action_scroll_offset(), 38.0);
        move_action_selection(&ui, &state, 1);
        assert_eq!(ui.get_selected_action(), 8);
        assert_eq!(ui.get_action_scroll_offset(), 82.0);

        assert!(set_actions_ui(
            &ui,
            &state,
            vec![ui_action("动作 A"), ui_action("动作 B")]
        ));
        assert_eq!(*state.selected_action.borrow(), Some(0));
        assert_eq!(ui.get_selected_action(), 0);
        assert_eq!(ui.get_action_scroll_offset(), 0.0);
        assert_eq!(ui.get_action_list_viewport_height(), 88.0);
        assert_eq!(ui.get_action_content_height(), 88.0);

        close_actions_ui(&ui, &state);
        assert!(!ui.get_actions_open());
        assert!(state.actions.borrow().is_empty());
        assert_eq!(*state.selected_action.borrow(), None);
        assert_eq!(ui.get_selected_action(), -1);
        assert_eq!(ui.get_action_scroll_offset(), 0.0);

        assert!(!set_actions_ui(&ui, &state, Vec::new()));
        assert!(!ui.get_actions_open());
        assert!(state.actions.borrow().is_empty());
    }

    #[test]
    fn action_model_moves_wraps_and_reports_selection() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let state = LauncherState::new();
        *state.actions.borrow_mut() = vec![
            UiAction {
                title: "打开".into(),
                subtitle: "app".into(),
                icon_text: "开".into(),
                icon_kind: "app".into(),
                accent: 0,
            },
            UiAction {
                title: "复制路径".into(),
                subtitle: "path".into(),
                icon_text: "复".into(),
                icon_kind: "clipboard".into(),
                accent: 1,
            },
        ];
        *state.selected_action.borrow_mut() = Some(0);
        refresh_action_rows(&ui, &state);

        move_action_selection(&ui, &state, -1);
        assert_eq!(*state.selected_action.borrow(), Some(1));
        assert_eq!(ui.get_selected_action(), 1);

        move_action_selection(&ui, &state, 1);
        assert_eq!(*state.selected_action.borrow(), Some(0));
        assert_eq!(ui.get_selected_action(), 0);
    }

    #[test]
    fn ctrl_k_opens_actions_and_keyboard_navigates_them() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let requested = Rc::new(RefCell::new(0));
        let moved = Rc::new(RefCell::new(Vec::new()));
        let activated = Rc::new(RefCell::new(0));
        let dismissed = Rc::new(RefCell::new(0));

        let requested_counter = Rc::clone(&requested);
        ui.on_actions_requested(move || *requested_counter.borrow_mut() += 1);
        let moved_log = Rc::clone(&moved);
        ui.on_move_action(move |delta| moved_log.borrow_mut().push(delta));
        let activated_counter = Rc::clone(&activated);
        ui.on_action_activated(move || *activated_counter.borrow_mut() += 1);
        let dismissed_counter = Rc::clone(&dismissed);
        ui.on_actions_dismissed(move || *dismissed_counter.borrow_mut() += 1);

        ui.show().unwrap();
        ui.invoke_focus_search();
        let window = ui.window();
        window.dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: slint::platform::Key::Control.into(),
        });
        window.dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: slint::platform::Key::K.into(),
        });
        assert_eq!(*requested.borrow(), 1);

        ui.set_actions_open(true);
        window.dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: slint::platform::Key::DownArrow.into(),
        });
        window.dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: slint::platform::Key::Return.into(),
        });
        window.dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: slint::platform::Key::Escape.into(),
        });
        assert_eq!(moved.borrow().as_slice(), [1]);
        assert_eq!(*activated.borrow(), 1);
        assert_eq!(*dismissed.borrow(), 1);
    }

    #[test]
    fn activated_row_event_falls_back_to_first_row() {
        let mut store = RowStore::new();
        store.replace(vec![item(7, "First"), item(8, "Second")], None);
        store.selected_index = None;
        assert_eq!(activated_row_event(&store), Some(UiEvent::RowActivated(7)));
    }

    #[test]
    fn pressing_return_on_launcher_activates_once() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let activated = Rc::new(RefCell::new(0));
        let counter = Rc::clone(&activated);
        ui.on_row_activated(move || *counter.borrow_mut() += 1);
        ui.show().unwrap();
        ui.invoke_focus_search();
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed {
                text: slint::platform::Key::Return.into(),
            });
        assert_eq!(*activated.borrow(), 1);
    }

    #[test]
    fn embedded_settings_applies_snapshot_to_single_window() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        apply_settings_snapshot(
            &ui,
            SettingsSnapshot {
                base: pipit_protocol::view::SettingsSnapshot {
                    compact_mode: true,
                    color_mode: "dark".into(),
                    liquid_glass: true,
                    frosted: true,
                    shadow: true,
                    active_theme: "builtin.default".into(),
                    themes: vec![SettingsThemeItem {
                        id: "builtin.default".into(),
                        name: "Pipit 默认".into(),
                        description: "默认".into(),
                        source: "内置".into(),
                        accent: 0xFF4C8DFF,
                        preview_bg: 0xFF1B1B1F,
                        is_light: false,
                        active: true,
                        icon_kind: "theme".into(),
                        icon_text: "主".into(),
                    }],
                    suggestions: SettingsSuggestionsState {
                        installed_apps: true,
                        builtin_tools: false,
                        system_commands: true,
                        folders: false,
                        pipit_commands: true,
                        recent_files: true,
                        clipboard: false,
                        limit: 8,
                    },
                    result_limit: 20,
                    section_limit: 5,
                    scope_tabs_min_results: 10,
                    match_priority: vec![],
                    single_click_open: true,
                    hide_on_focus_lost: false,
                    preserve_session: true,
                    auto_start: true,
                    tray_items: vec![TrayQuickItem {
                        id: "builtin.clipboard".into(),
                        title: "剪贴板历史".into(),
                        source: "内置".into(),
                        enabled: true,
                    }],
                    search_history_enabled: true,
                    search_history_count: 3,
                    builtin_extensions_count: 6,
                    functional_plugins_count: 1,
                    wechat_focus_existing: true,
                    qq_focus_existing: false,
                    default_focus_existing: true,
                    apps_enabled: true,
                    files_enabled: true,
                    web_search: SettingsWebSearchState {
                        enabled: true,
                        show_in_results: true,
                        edge_bing: true,
                        google: true,
                        baidu: false,
                        github: false,
                        wiki: false,
                    },
                    current_hotkey: "Ctrl+Shift+Space".into(),
                    plugins: vec![SettingsPluginItem {
                        id: "builtin.apps".into(),
                        name: "应用搜索".into(),
                        description: "搜索并启动应用".into(),
                        runtime: "内置原生".into(),
                        keywords: "应用".into(),
                        enabled: true,
                        icon_kind: "app".into(),
                        icon_text: "应".into(),
                        accent: 0,
                    }],
                    installed_plugins: vec![
                        SettingsInstalledPluginItem {
                            id: "com.example.demo".into(),
                            name: "Demo Plugin".into(),
                            version: "1.0.0".into(),
                            author: "Tester".into(),
                            description: "Example package".into(),
                            kind: "command".into(),
                            kind_label: "命令插件".into(),
                            runtime: "declarative".into(),
                            host_api: "^1".into(),
                            permissions_summary: "无额外权限".into(),
                            permission_issue: String::new(),
                            commands_summary: "Open Docs (rs)".into(),
                            scopes_summary: String::new(),
                            pages_summary: String::new(),
                            has_theme: false,
                            enabled: true,
                            bundled: true,
                            bundled_optional: false,
                            icon_kind: "plugin".into(),
                            icon_text: "D".into(),
                            accent: 4,
                            icon: None,
                        },
                        SettingsInstalledPluginItem {
                            id: "com.pipit.translate".into(),
                            name: "翻译".into(),
                            version: "0.1.0".into(),
                            author: "Pipit".into(),
                            description: "Optional bundled plugin".into(),
                            kind: "command".into(),
                            kind_label: "命令插件".into(),
                            runtime: "native".into(),
                            host_api: "^3".into(),
                            permissions_summary: "network".into(),
                            permission_issue: String::new(),
                            commands_summary: String::new(),
                            scopes_summary: "翻译".into(),
                            pages_summary: String::new(),
                            has_theme: false,
                            enabled: true,
                            bundled: true,
                            bundled_optional: true,
                            icon_kind: "plugin".into(),
                            icon_text: "译".into(),
                            accent: 4,
                            icon: None,
                        },
                    ],
                    restorable_bundled_plugins: vec![SettingsRestorableBundledPlugin {
                        id: "com.pipit.translate".into(),
                        name: "翻译".into(),
                        version: "0.1.0".into(),
                    }],
                    plugin_settings: vec![],
                    clipboard_enabled: false,
                    clipboard_persist: false,
                    clipboard_page: true,
                    transforms_enabled: true,
                    calculator_enabled: true,
                    units_enabled: true,
                    windows_enabled: true,
                    processes_enabled: true,
                    system_enabled: true,
                    system_settings_enabled: true,
                    system_settings_plugin_id: "builtin.system_settings.windows".into(),
                    folders: vec!["D:\\code".into()],
                    hide_empty_tabs: true,
                    source_hints: false,
                    update_auto_check: false,
                    scopes: vec![SettingsScopeItem {
                        id: "files".into(),
                        label: "文件".into(),
                        source_label: "内置".into(),
                        keywords: "file / wj / 文件".into(),
                        icon_kind: "file".into(),
                        icon_accent: 2,
                        pinned: true,
                        hotkey: "Alt+F".into(),
                    }],
                    default_search_sources: vec![
                        SettingsDefaultSourceItem {
                            key: "apps".into(),
                            label: "应用".into(),
                            description: "开始菜单与 Store 应用".into(),
                            enabled: true,
                        },
                        SettingsDefaultSourceItem {
                            key: "files".into(),
                            label: "文件与文件夹".into(),
                            description: "文件与文件夹名称".into(),
                            enabled: false,
                        },
                    ],
                    quicklinks: vec![SettingsQuickLinkItem {
                        keyword: "gh".into(),
                        title: "GitHub".into(),
                        url_template: "https://github.com/search?q={query}".into(),
                    }],
                    keyword_conflicts_summary: String::new(),
                },
                hotkey: SettingsHotkeySnapshot {
                    canonical: "Ctrl+Shift+Space".into(),
                    registered: true,
                    status_text: "当前已注册".into(),
                    warning: String::new(),
                    presets: vec![
                        SettingsHotkeyPreset {
                            spec: "Ctrl+Shift+Space".into(),
                            label: "Ctrl+Shift+Space".into(),
                        },
                        SettingsHotkeyPreset {
                            spec: "Alt+Space".into(),
                            label: "Alt+Space".into(),
                        },
                    ],
                    recording: false,
                },
                bundled_warning: "随附插件同步警告：bad.pipitpkg（坏包）".into(),
                update: UpdateUiSnapshot {
                    status: "发现新版本 v0.11.0（当前 v0.10.0）· 2 个文件 · 1.0 MB".into(),
                    supported: true,
                    in_app_install: true,
                    busy: false,
                    available: true,
                    downloading: false,
                    staged: false,
                    error: false,
                },
            },
        );
        assert_eq!(ui.get_settings_suggestion_limit(), 8);
        assert_eq!(ui.get_settings_result_limit(), 20);
        assert_eq!(ui.get_settings_section_limit(), 5);
        assert_eq!(ui.get_settings_scope_tabs_min_results(), 10);
        assert_eq!(ui.get_settings_functional_plugins_count(), 1);
        assert_eq!(
            ui.get_settings_current_hotkey().as_str(),
            "Ctrl+Shift+Space"
        );
        assert_eq!(
            ui.get_settings_current_hotkey_spec().as_str(),
            "Ctrl+Shift+Space"
        );
        assert!(ui.get_settings_hotkey_registered());
        assert!(!ui.get_settings_recording_hotkey());
        assert_eq!(ui.get_settings_hotkey_status_text().as_str(), "当前已注册");
        assert!(ui.get_settings_hotkey_warning().is_empty());
        assert_eq!(ui.get_settings_hotkey_presets().row_count(), 2);
        assert_eq!(
            ui.get_settings_hotkey_presets()
                .row_data(1)
                .unwrap()
                .label
                .as_str(),
            "Alt+Space"
        );
        assert_eq!(ui.get_settings_plugins().row_count(), 1);
        assert_eq!(ui.get_settings_installed_plugins().row_count(), 2);
        let plugin_rows = ui.get_settings_installed_plugins();
        let first = plugin_rows.row_data(0).unwrap();
        assert!(first.bundled);
        assert!(!first.bundled_optional);
        let second = plugin_rows.row_data(1).unwrap();
        assert!(second.bundled);
        assert!(
            second.bundled_optional,
            "optional bundled plugin row must be distinguishable"
        );
        let restorable = ui.get_settings_restorable_bundled_plugins();
        assert_eq!(restorable.row_count(), 1);
        let restorable_row = restorable.row_data(0).unwrap();
        assert_eq!(restorable_row.id.as_str(), "com.pipit.translate");
        assert_eq!(restorable_row.name.as_str(), "翻译");
        assert_eq!(restorable_row.version.as_str(), "0.1.0");
        assert_eq!(
            ui.get_settings_bundled_plugin_warning().as_str(),
            "随附插件同步警告：bad.pipitpkg（坏包）"
        );
        assert_eq!(ui.get_settings_folders().row_count(), 1);
        assert!(ui.get_settings_hide_empty_tabs());
        assert!(!ui.get_settings_source_hints());
        assert!(!ui.get_settings_update_auto_check());
        assert_eq!(
            ui.get_update_status().as_str(),
            "发现新版本 v0.11.0（当前 v0.10.0）· 2 个文件 · 1.0 MB"
        );
        assert!(!ui.get_update_busy());
        assert!(ui.get_update_available());
        assert_eq!(ui.get_settings_scopes().row_count(), 1);
        assert_eq!(ui.get_settings_default_search_sources().row_count(), 2);
        let default_sources = ui.get_settings_default_search_sources();
        let apps_source = default_sources.row_data(0).unwrap();
        assert_eq!(apps_source.key.as_str(), "apps");
        assert!(apps_source.enabled);
        let files_source = default_sources.row_data(1).unwrap();
        assert_eq!(files_source.key.as_str(), "files");
        assert!(!files_source.enabled);
        assert_eq!(ui.get_settings_quicklinks().row_count(), 1);
    }

    #[test]
    fn settings_scope_tabs_min_results_pills_emit_events() {
        let (ui, _state, events) = wire_test_ui();
        ui.invoke_settings_set_scope_tabs_min_results(5);
        ui.invoke_settings_set_scope_tabs_min_results(10);
        ui.invoke_settings_set_scope_tabs_min_results(15);
        ui.invoke_settings_set_scope_tabs_min_results(20);
        assert_eq!(
            events.borrow().as_slice(),
            &[
                UiEvent::SettingsSetScopeTabsMinResults(5),
                UiEvent::SettingsSetScopeTabsMinResults(10),
                UiEvent::SettingsSetScopeTabsMinResults(15),
                UiEvent::SettingsSetScopeTabsMinResults(20),
            ]
        );
    }

    #[test]
    fn update_callbacks_emit_events_and_snapshot_maps_to_properties() {
        let (ui, _state, events) = wire_test_ui();
        ui.invoke_settings_toggle_update_auto_check(false);
        ui.invoke_update_check_requested();
        ui.invoke_update_install_requested();
        ui.invoke_update_download_requested();
        ui.invoke_update_restart_requested();
        assert_eq!(
            events.borrow().as_slice(),
            &[
                UiEvent::SettingsToggleUpdateAutoCheck(false),
                UiEvent::SettingsCheckUpdate,
                UiEvent::SettingsInstallUpdate,
                UiEvent::SettingsOpenUpdateDownload,
                UiEvent::SettingsRestartToUpdate,
            ]
        );

        apply_update_snapshot(
            &ui,
            &UpdateUiSnapshot {
                status: "正在下载并安装更新…".into(),
                supported: true,
                in_app_install: true,
                busy: true,
                available: true,
                downloading: true,
                staged: false,
                error: false,
            },
        );
        assert_eq!(ui.get_update_status().as_str(), "正在下载并安装更新…");
        assert!(ui.get_update_supported());
        assert!(ui.get_update_in_app_install());
        assert!(ui.get_update_busy());
        assert!(ui.get_update_available());
        assert!(ui.get_update_downloading());
        assert!(!ui.get_update_staged());
        assert!(!ui.get_update_error());

        apply_update_snapshot(
            &ui,
            &UpdateUiSnapshot {
                status: "更新已就绪，重启后生效".into(),
                supported: true,
                in_app_install: true,
                busy: false,
                available: false,
                downloading: false,
                staged: true,
                error: false,
            },
        );
        assert!(ui.get_update_staged());
        assert!(!ui.get_update_available());
        assert!(!ui.get_update_downloading());
        assert!(!ui.get_update_busy());

        apply_update_snapshot(
            &ui,
            &UpdateUiSnapshot {
                status: "检查更新失败：超时".into(),
                supported: true,
                in_app_install: true,
                busy: false,
                available: false,
                downloading: false,
                staged: false,
                error: true,
            },
        );
        assert!(ui.get_update_error());
        assert_eq!(ui.get_update_status().as_str(), "检查更新失败：超时");

        apply_update_snapshot(
            &ui,
            &UpdateUiSnapshot {
                status: "自动更新暂不可用，请到 GitHub Releases 下载安装程序".into(),
                supported: false,
                in_app_install: false,
                busy: false,
                available: false,
                downloading: false,
                staged: false,
                error: false,
            },
        );
        assert!(!ui.get_update_supported());
        assert!(!ui.get_update_in_app_install());
        assert_eq!(
            ui.get_update_status().as_str(),
            "自动更新暂不可用，请到 GitHub Releases 下载安装程序"
        );

        // Check-only platforms (macOS) keep checking enabled but point an
        // available update at the manual GitHub Releases download page.
        apply_update_snapshot(
            &ui,
            &UpdateUiSnapshot {
                status: "发现新版本 v0.13.2（当前 v0.13.1），请前往 GitHub Releases 下载安装包"
                    .into(),
                supported: true,
                in_app_install: false,
                busy: false,
                available: true,
                downloading: false,
                staged: false,
                error: false,
            },
        );
        assert!(ui.get_update_supported());
        assert!(!ui.get_update_in_app_install());
        assert!(ui.get_update_available());
    }

    #[test]
    fn version_and_update_controls_slint_contract() {
        let launcher = include_str!("../ui/launcher.slint");
        let settings = include_str!("../ui/settings.slint");
        assert!(!launcher.contains("v0.3.0"));
        assert!(!settings.contains("v0.3.0"));
        assert!(launcher.contains("in property <string> app-version"));
        assert!(launcher.contains("· v\\{root.app-version}"));
        assert!(settings.contains("in property <string> app-version"));
        assert!(settings.contains("Esc 关闭 · v\\{root.app-version}"));
        assert!(launcher.contains("app-version: root.app-version;"));
        assert!(launcher.contains("update-status: root.update-status"));
        assert!(launcher.contains("update-supported: root.update-supported"));
        assert!(launcher.contains("in property <bool> update-supported"));
        assert!(launcher.contains("update-in-app-install: root.update-in-app-install"));
        assert!(launcher.contains("in property <bool> update-in-app-install"));
        assert!(launcher.contains("enabled: root.update-supported"));
        assert!(launcher.contains("in property <bool> enabled: true"));
        assert!(launcher.contains("update-available: root.update-available"));
        assert!(launcher.contains("check-update-requested => { root.update-check-requested(); }"));
        assert!(
            launcher.contains("install-update-requested => { root.update-install-requested(); }")
        );
        assert!(
            launcher.contains("download-update-requested => { root.update-download-requested(); }")
        );
        assert!(
            launcher
                .contains("restart-to-update-requested => { root.update-restart-requested(); }")
        );
        assert!(launcher.contains("\"检查更新\""));
        assert!(launcher.contains("\"下载并安装\""));
        assert!(launcher.contains("\"前往下载\""));
        assert!(launcher.contains("\"重启以更新\""));
        // Platforms that can check updates expose the auto-check toggle;
        // platforms without an updater show a non-interactive info row.
        assert!(settings.contains("in property <bool> update-supported"));
        assert!(settings.contains("if root.update-supported : SettingToggleRow"));
        assert!(settings.contains("if !root.update-supported : SettingInfoRow"));
        assert!(settings.contains("\"启动时自动检查更新\""));
        assert!(settings.contains("toggle-update-auto-check"));
        assert!(settings.contains("本版自动更新暂不可用"));
        assert!(settings.contains("已停用"));
        assert!(launcher.contains("settings-toggle-update-auto-check"));
        assert!(settings.contains("\"关于 Pipit · 有新版本\""));
    }

    fn wire_test_ui() -> (LauncherUi, Rc<LauncherState>, Rc<RefCell<Vec<UiEvent>>>) {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let state = Rc::new(LauncherState::new());
        let events = Rc::new(RefCell::new(Vec::new()));
        let recorder = Rc::clone(&events);
        state.set_event_handler(move |event| recorder.borrow_mut().push(event));
        wire_settings_callbacks(&ui, &state);
        wire_row_clicked_callback(&ui, &state);
        wire_page_block_copy_callback(&ui, &state);
        let escape_state = Rc::downgrade(&state);
        ui.on_escape_pressed(move || {
            if let Some(state) = escape_state.upgrade() {
                state.emit(UiEvent::EscapePressed);
            }
        });
        sync_route_to_ui(&ui, &state);
        (ui, state, events)
    }

    #[test]
    fn settings_toggle_source_hints_callback_emits_event() {
        let (ui, _state, events) = wire_test_ui();
        ui.invoke_settings_toggle_source_hints(false);
        assert_eq!(
            events.borrow().as_slice(),
            &[UiEvent::SettingsToggleSourceHints(false)]
        );
    }

    #[test]
    fn settings_toggle_default_search_source_callback_emits_event() {
        let (ui, _state, events) = wire_test_ui();
        ui.invoke_settings_toggle_default_search_source("files".into(), true);
        ui.invoke_settings_toggle_default_search_source("processes".into(), false);
        assert_eq!(
            events.borrow().as_slice(),
            &[
                UiEvent::SettingsToggleDefaultSearchSource {
                    key: "files".into(),
                    enabled: true,
                },
                UiEvent::SettingsToggleDefaultSearchSource {
                    key: "processes".into(),
                    enabled: false,
                },
            ]
        );
    }

    #[test]
    fn settings_slint_exposes_default_search_source_list_in_search_page() {
        let settings = include_str!("../ui/settings.slint");
        assert!(settings.contains("SettingsDefaultSourceRow"));
        assert!(settings.contains("default-search-sources"));
        assert!(settings.contains("toggle-default-search-source"));
        assert!(settings.contains("默认搜索范围"));
        assert!(settings.contains("只在进入该分类或使用显式前缀时检索"));
        assert!(!settings.contains("隐藏无结果的分类 Tab"));
        assert!(!settings.contains("标签条最少结果数"));
    }

    #[test]
    fn settings_slint_exposes_source_hints_toggle_on_search_page() {
        let settings = include_str!("../ui/settings.slint");
        assert!(settings.contains("source-hints"));
        assert!(settings.contains("toggle-source-hints"));
        assert!(settings.contains("「在其他来源」提示"));
        let search_tab = settings
            .find("if root.active-tab == 2")
            .expect("search tab block");
        let search_section = settings
            .find("if root.search-section == 0")
            .expect("search section 0 block");
        let toggle = settings
            .find("\"「在其他来源」提示\"")
            .expect("source hints toggle title");
        let next_section = settings
            .find("if root.search-section == 1")
            .expect("search section 1 block");
        assert!(
            search_tab < search_section && search_section < toggle && toggle < next_section,
            "source hints toggle must stay inside the search page section 0 block"
        );
        let launcher = include_str!("../ui/launcher.slint");
        assert!(launcher.contains("settings-source-hints"));
        assert!(launcher.contains("settings-toggle-source-hints"));
    }

    #[test]
    fn settings_restore_bundled_plugin_callback_emits_event() {
        let (ui, _state, events) = wire_test_ui();
        ui.invoke_settings_restore_bundled_plugin("com.pipit.translate".into());
        assert_eq!(
            events.borrow().as_slice(),
            &[UiEvent::SettingsRestoreBundledPlugin {
                id: "com.pipit.translate".into(),
            }]
        );
    }

    #[test]
    fn settings_slint_distinguishes_required_and_optional_bundled_plugins() {
        let settings = include_str!("../ui/settings.slint");
        assert!(settings.contains("bundled-optional: bool"));
        assert!(settings.contains("export struct SettingsRestorableBundledPluginRow"));
        assert!(settings.contains("\"可选\""));
        assert!(settings.contains("\"基础功能\""));
        assert!(settings.contains("\"可选功能\""));
        assert!(settings.contains("\"第三方插件\""));
        assert!(settings.contains("\"网页搜索与快捷链接\""));
        assert!(settings.contains("plugin.id != \"com.pipit.developer-tools\""));
        assert!(settings.contains("plugin.id != \"com.pipit.system-tools\""));
        assert!(settings.contains("text: \"外观\""));
        assert!(settings.contains("folder-path-placeholder"));
        assert!(settings.contains("if (root.configurable)"));
        assert!(!settings.contains("root.toggled(!root.checked);\n            }\n        }\n    }\n\n    if root.has-icon-image"));
        assert!(settings.contains("uninstallable: !plugin.bundled || plugin.bundled-optional;"));
        assert!(settings.contains("if !plugin.bundled || plugin.bundled-optional : ActionButton"));
        assert!(settings.contains("已卸载的可选功能"));
        assert!(settings.contains("restore-bundled-plugin(restorable.id)"));
        assert!(!settings.contains("builtin.windows）"));
        assert!(!settings.contains("com.pipit.developer-tools 插件"));
    }

    #[test]
    fn launcher_slint_defines_one_window_without_always_on_top() {
        let launcher = include_str!("../ui/launcher.slint");
        let settings = include_str!("../ui/settings.slint");
        assert_eq!(launcher.matches("inherits Window").count(), 1);
        assert!(launcher.contains("export component LauncherUi inherits Window"));
        assert!(!launcher.contains("always-on-top"));
        assert!(!settings.contains("always-on-top"));
        assert!(!settings.contains("inherits Window"));
        assert!(launcher.contains("settings-page := PipitSettings"));
        assert!(launcher.contains("about-page := PipitAbout"));
    }

    #[test]
    fn route_state_tracks_root_nested_about_tabs_and_back() {
        let mut route = RouteState::new();
        assert!(route.is_search());
        assert!(!route.is_settings());
        assert!(!route.is_about());
        assert_eq!(route.settings_tab(), None);
        assert_eq!(route.settings_props(), None);

        route.open_settings(None);
        assert_eq!(route.current(), &AppRoute::SettingsRoot { tab: 0 });
        assert!(route.is_settings());
        assert_eq!(route.settings_tab(), Some(0));
        route.set_settings_tab(2);
        assert_eq!(
            route.stack,
            vec![AppRoute::Search, AppRoute::SettingsRoot { tab: 2 }]
        );
        assert_eq!(route.last_settings_tab, 2);

        route.open_nested(SettingsNested::Extension("devtools".into()));
        assert_eq!(route.settings_tab(), Some(3));
        assert_eq!(
            route.settings_props(),
            Some((3, "devtools".into(), String::new()))
        );
        route.open_nested(SettingsNested::Plugin("com.example.demo".into()));
        assert_eq!(route.stack.len(), 3);
        assert_eq!(
            route.settings_props(),
            Some((3, String::new(), "com.example.demo".into()))
        );
        route.open_about();
        assert!(route.is_about());
        assert_eq!(route.stack.len(), 4);
        route.back();
        assert_eq!(
            route.settings_props(),
            Some((3, String::new(), "com.example.demo".into()))
        );
        route.back();
        assert_eq!(route.current(), &AppRoute::SettingsRoot { tab: 2 });
        route.back();
        assert!(route.is_search());
        assert!(!route.back());

        route.open_settings(None);
        assert_eq!(route.current(), &AppRoute::SettingsRoot { tab: 2 });
        route.open_nested(SettingsNested::Extension("clipboard".into()));
        route.open_settings(None);
        assert_eq!(route.current(), &AppRoute::SettingsRoot { tab: 2 });
        assert_eq!(route.stack.len(), 2);

        route.open_about();
        assert!(route.is_about());
        route.open_settings(None);
        assert_eq!(route.current(), &AppRoute::SettingsRoot { tab: 2 });

        route.reset_search();
        route.open_about();
        route.open_settings(None);
        assert_eq!(
            route.stack,
            vec![AppRoute::Search, AppRoute::SettingsRoot { tab: 2 }]
        );
        route.set_settings_tab(4);
        route.open_about();
        route.open_settings(None);
        assert_eq!(route.current(), &AppRoute::SettingsRoot { tab: 4 });
        route.set_settings_tab(1);
        route.open_about();
        route.open_settings(Some(4));
        assert_eq!(
            route.stack,
            vec![AppRoute::Search, AppRoute::SettingsRoot { tab: 4 }]
        );
    }

    #[test]
    fn route_callbacks_sync_single_window_props_and_preserve_search_query() {
        let (ui, state, events) = wire_test_ui();
        ui.show().unwrap();
        ui.set_query_text("keep me".into());
        apply_route_transition(&ui, &state, |route| route.open_settings(Some(1)));
        assert_eq!(ui.get_app_page(), 1);
        assert_eq!(ui.get_settings_active_tab(), 1);
        assert_eq!(ui.get_settings_selected_extension().as_str(), "");
        assert_eq!(ui.get_settings_selected_plugin_id().as_str(), "");
        assert_eq!(ui.get_query_text().as_str(), "keep me");

        ui.invoke_settings_tab_changed(2);
        assert_eq!(ui.get_app_page(), 1);
        assert_eq!(ui.get_settings_active_tab(), 2);
        ui.invoke_settings_open_extension("devtools".into());
        assert_eq!(ui.get_settings_active_tab(), 3);
        assert_eq!(ui.get_settings_selected_extension().as_str(), "devtools");
        assert_eq!(ui.get_settings_selected_plugin_id().as_str(), "");
        ui.invoke_settings_open_plugin("com.example.demo".into());
        assert_eq!(ui.get_settings_selected_extension().as_str(), "");
        assert_eq!(
            ui.get_settings_selected_plugin_id().as_str(),
            "com.example.demo"
        );

        ui.invoke_app_back_requested();
        assert_eq!(ui.get_app_page(), 1);
        assert_eq!(ui.get_settings_active_tab(), 2);
        assert_eq!(ui.get_settings_selected_extension().as_str(), "");
        assert_eq!(ui.get_settings_selected_plugin_id().as_str(), "");

        ui.invoke_app_back_requested();
        assert_eq!(ui.get_app_page(), 0);
        assert_eq!(ui.get_query_text().as_str(), "keep me");

        apply_route_transition(&ui, &state, |route| route.open_about());
        assert_eq!(ui.get_app_page(), 2);
        assert_eq!(ui.get_query_text().as_str(), "keep me");
        ui.invoke_app_back_requested();
        assert_eq!(ui.get_app_page(), 0);
        assert_eq!(ui.get_query_text().as_str(), "keep me");

        events.borrow_mut().clear();
        ui.invoke_settings_open_about();
        assert!(matches!(
            events.borrow().as_slice(),
            [UiEvent::SettingsOpenAbout]
        ));
    }

    #[test]
    fn route_sizes_match_search_settings_and_about_contracts() {
        let (ui, _state, _events) = wire_test_ui();
        assert_eq!(desired_launcher_logical_size(&ui), (720.0, 490.0));
        ui.set_page_open(true);
        assert_eq!(desired_launcher_logical_size(&ui), (720.0, 640.0));
        ui.set_page_open(false);
        ui.set_compact_mode(true);
        assert_eq!(desired_launcher_logical_size(&ui), (720.0, 78.0));
        ui.set_app_page(1);
        assert_eq!(desired_launcher_logical_size(&ui), (780.0, 576.0));
        ui.set_app_page(2);
        assert_eq!(desired_launcher_logical_size(&ui), (520.0, 360.0));
    }

    #[test]
    fn scope_hotkey_exits_settings_through_route_transition_and_cancels_recording() {
        let (ui, state, events) = wire_test_ui();
        ui.show().unwrap();
        apply_route_transition(&ui, &state, |route| route.open_settings(Some(4)));
        ui.invoke_settings_open_extension("devtools".into());
        assert_eq!(ui.get_settings_active_tab(), 3);
        assert_eq!(desired_launcher_logical_size(&ui), (780.0, 576.0));
        ui.set_settings_recording_hotkey(true);
        assert!(ui.get_hotkey_recording());
        events.borrow_mut().clear();

        show_launcher_with_scope(&ui, &state, "files".into());

        assert_eq!(ui.get_app_page(), 0);
        assert!(state.route.borrow().is_search());
        assert_eq!(desired_launcher_logical_size(&ui), (720.0, 490.0));
        assert!(!ui.get_hotkey_recording());
        assert!(matches!(
            events.borrow().as_slice(),
            [UiEvent::SettingsCancelHotkeyRecording]
        ));

        dispatch_key(&ui, slint::platform::Key::Escape);
        assert!(matches!(
            events.borrow().as_slice(),
            [
                UiEvent::SettingsCancelHotkeyRecording,
                UiEvent::EscapePressed
            ]
        ));

        events.borrow_mut().clear();
        show_launcher_with_scope(&ui, &state, "files".into());
        assert!(events.borrow().is_empty());
    }

    #[test]
    fn scope_hotkey_without_recording_does_not_emit_cancel() {
        let (ui, state, events) = wire_test_ui();
        ui.show().unwrap();
        apply_route_transition(&ui, &state, |route| route.open_settings(Some(2)));
        events.borrow_mut().clear();

        show_launcher_with_scope(&ui, &state, "apps".into());

        assert_eq!(ui.get_app_page(), 0);
        assert!(state.route.borrow().is_search());
        assert!(events.borrow().is_empty());

        show_launcher_with_scope(&ui, &state, "apps".into());
        assert!(events.borrow().is_empty());
    }

    #[test]
    fn show_if_hidden_activation_reveals_hidden_window_without_toggling_visible() {
        let (ui, state, _events) = wire_test_ui();
        wire_activation_callback(&ui, &state);
        assert!(!ui.window().is_visible());

        ui.invoke_activation_requested(ACTIVATION_SHOW_IF_HIDDEN, "".into());
        assert!(ui.window().is_visible());

        // A repeated activation signal must not hide an already visible window.
        ui.invoke_activation_requested(ACTIVATION_SHOW_IF_HIDDEN, "".into());
        assert!(ui.window().is_visible());

        hide_launcher_ui(&ui, &state);
        assert!(!ui.window().is_visible());
        ui.invoke_activation_requested(ACTIVATION_SHOW_IF_HIDDEN, "".into());
        assert!(ui.window().is_visible());
    }

    #[test]
    fn perf_timer_lifecycle_follows_visibility_and_performance_route() {
        let (ui, state, events) = wire_test_ui();
        ui.show().unwrap();
        apply_route_transition(&ui, &state, |route| route.open_settings(Some(0)));
        assert!(!state.perf_timer.running());
        events.borrow_mut().clear();

        ui.invoke_settings_tab_changed(4);
        assert!(state.perf_timer.running());
        assert!(matches!(
            events.borrow().as_slice(),
            [UiEvent::PerfMonitorTick]
        ));
        events.borrow_mut().clear();
        sync_perf_timer(&ui, &state);
        assert!(state.perf_timer.running());
        assert!(events.borrow().is_empty());
        ui.invoke_settings_tab_changed(0);
        assert!(!state.perf_timer.running());

        apply_route_transition(&ui, &state, |route| route.open_about());
        assert!(!state.perf_timer.running());
        apply_route_transition(&ui, &state, |route| route.open_settings(Some(4)));
        assert!(state.perf_timer.running());

        events.borrow_mut().clear();
        begin_launcher_hide(&state);
        assert!(!state.perf_timer.running());
        assert!(matches!(
            events.borrow().as_slice(),
            [UiEvent::SettingsCancelHotkeyRecording]
        ));
        sync_perf_timer(&ui, &state);
        assert!(state.perf_timer.running());

        assert!(hide_launcher_window(&ui, &state, false).is_ok());
        assert!(!ui.window().is_visible());
        assert!(!state.perf_timer.running());
        ui.invoke_settings_tab_changed(0);
        assert!(!state.perf_timer.running());
        ui.invoke_settings_tab_changed(4);
        assert!(!state.perf_timer.running());
        ui.show().unwrap();
        sync_perf_timer(&ui, &state);
        assert!(state.perf_timer.running());

        assert!(hide_launcher_window(&ui, &state, true).is_ok());
        assert!(!ui.window().is_visible());
        assert!(!state.perf_timer.running());
        toggle_launcher(&ui, &state);
        assert!(ui.window().is_visible());
        assert!(state.perf_timer.running());
        toggle_launcher(&ui, &state);
        assert!(!ui.window().is_visible());
        assert!(!state.perf_timer.running());

        toggle_launcher(&ui, &state);
        assert!(state.perf_timer.running());
        hide_launcher_ui(&ui, &state);
        assert!(!ui.window().is_visible());
        assert!(!state.perf_timer.running());

        apply_route_transition(&ui, &state, |route| route.open_settings(Some(0)));
        assert!(!state.perf_timer.running());
        toggle_launcher(&ui, &state);
        assert!(ui.window().is_visible());
        assert!(!state.perf_timer.running());
        ui.invoke_settings_tab_changed(4);
        assert!(state.perf_timer.running());
        ui.invoke_settings_tab_changed(2);
        assert!(!state.perf_timer.running());
    }

    #[test]
    fn escape_walks_nested_settings_root_search_and_recording_only_cancels_capture() {
        let (ui, state, events) = wire_test_ui();
        ui.show().unwrap();
        ui.set_query_text("needle".into());
        apply_route_transition(&ui, &state, |route| route.open_settings(Some(2)));
        ui.invoke_settings_open_extension("devtools".into());
        assert_eq!(ui.get_app_page(), 1);
        assert_eq!(ui.get_settings_active_tab(), 3);
        events.borrow_mut().clear();

        dispatch_key(&ui, slint::platform::Key::Escape);
        assert_eq!(ui.get_app_page(), 1);
        assert_eq!(ui.get_settings_active_tab(), 2);
        assert!(events.borrow().is_empty());

        ui.invoke_settings_open_extension("devtools".into());
        ui.invoke_focus_current_page();
        ui.set_settings_recording_hotkey(true);
        dispatch_key(&ui, slint::platform::Key::Escape);
        assert_eq!(ui.get_app_page(), 1);
        assert_eq!(ui.get_settings_active_tab(), 3);
        assert!(matches!(
            events.borrow().as_slice(),
            [UiEvent::SettingsCancelHotkeyRecording]
        ));
        events.borrow_mut().clear();
        ui.set_settings_recording_hotkey(false);

        dispatch_key(&ui, slint::platform::Key::Escape);
        assert_eq!(ui.get_app_page(), 1);
        assert_eq!(ui.get_settings_active_tab(), 2);
        dispatch_key(&ui, slint::platform::Key::Escape);
        assert_eq!(ui.get_app_page(), 0);
        assert_eq!(ui.get_query_text().as_str(), "needle");
        assert!(events.borrow().is_empty());
        dispatch_key(&ui, slint::platform::Key::Escape);
        assert!(matches!(
            events.borrow().as_slice(),
            [UiEvent::EscapePressed]
        ));
    }

    #[test]
    fn leaving_settings_cancels_active_hotkey_recording() {
        let (ui, state, events) = wire_test_ui();
        apply_route_transition(&ui, &state, |route| route.open_settings(Some(0)));
        ui.set_settings_recording_hotkey(true);
        events.borrow_mut().clear();
        apply_route_transition(&ui, &state, |route| route.open_about());
        assert_eq!(ui.get_app_page(), 2);
        assert!(matches!(
            events.borrow().as_slice(),
            [UiEvent::SettingsCancelHotkeyRecording]
        ));
    }

    #[test]
    fn auto_hide_requires_search_and_honors_reason_counts() {
        let (ui, state, _events) = wire_test_ui();
        ui.set_hide_on_focus_lost(true);
        assert!(can_auto_hide(&ui, &state, true));
        assert!(!can_auto_hide(&ui, &state, false));

        ui.set_hide_on_focus_lost(false);
        assert!(!can_auto_hide(&ui, &state, true));
        ui.set_hide_on_focus_lost(true);

        ui.set_app_page(1);
        assert!(!can_auto_hide(&ui, &state, true));
        ui.set_app_page(2);
        assert!(!can_auto_hide(&ui, &state, true));
        ui.set_app_page(0);

        ui.set_actions_open(true);
        assert!(!can_auto_hide(&ui, &state, true));
        ui.set_actions_open(false);
        ui.set_page_open(true);
        assert!(!can_auto_hide(&ui, &state, true));
        ui.set_page_open(false);
        ui.set_settings_recording_hotkey(true);
        assert!(!can_auto_hide(&ui, &state, true));
        ui.set_settings_recording_hotkey(false);
        assert!(can_auto_hide(&ui, &state, true));

        state
            .focus
            .borrow_mut()
            .suppress(FocusSuppression::NativeDialog);
        assert!(!can_auto_hide(&ui, &state, true));
        state
            .focus
            .borrow_mut()
            .suppress(FocusSuppression::NativeDialog);
        state
            .focus
            .borrow_mut()
            .release(FocusSuppression::NativeDialog);
        assert!(!can_auto_hide(&ui, &state, true));
        state
            .focus
            .borrow_mut()
            .suppress(FocusSuppression::ForegroundHandoff);
        state
            .focus
            .borrow_mut()
            .release(FocusSuppression::NativeDialog);
        assert!(!can_auto_hide(&ui, &state, true));
        assert!(
            state
                .focus
                .borrow_mut()
                .consume(FocusSuppression::ForegroundHandoff)
        );
        assert!(
            !state
                .focus
                .borrow_mut()
                .consume(FocusSuppression::ForegroundHandoff)
        );
        assert!(can_auto_hide(&ui, &state, true));
    }

    #[test]
    fn hotkey_recording_is_host_driven_and_escape_only_cancels() {
        let (ui, state, events) = wire_test_ui();
        ui.show().unwrap();
        apply_route_transition(&ui, &state, |route| route.open_settings(Some(0)));
        ui.invoke_focus_current_page();
        ui.set_settings_recording_hotkey(true);
        events.borrow_mut().clear();

        ui.window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: "k".into() });
        assert!(events.borrow().is_empty());

        dispatch_key(&ui, slint::platform::Key::Escape);
        assert!(matches!(
            events.borrow().as_slice(),
            [UiEvent::SettingsCancelHotkeyRecording]
        ));
    }

    #[test]
    fn applying_preset_while_recording_cancels_capture_before_apply() {
        let (ui, state, events) = wire_test_ui();
        apply_route_transition(&ui, &state, |route| route.open_settings(Some(0)));
        events.borrow_mut().clear();

        ui.set_settings_recording_hotkey(true);
        ui.invoke_apply_hotkey_preset("Command+Space".into());
        {
            let recorded = events.borrow();
            assert_eq!(recorded.len(), 2);
            assert!(matches!(
                recorded[0],
                UiEvent::SettingsCancelHotkeyRecording
            ));
            assert!(matches!(
                &recorded[1],
                UiEvent::SettingsApplyHotkey(spec) if spec == "Command+Space"
            ));
        }

        events.borrow_mut().clear();
        ui.set_settings_recording_hotkey(false);
        ui.invoke_apply_hotkey_preset("Option+Space".into());
        {
            let recorded = events.borrow();
            assert_eq!(recorded.len(), 1);
            assert!(matches!(
                &recorded[0],
                UiEvent::SettingsApplyHotkey(spec) if spec == "Option+Space"
            ));
        }
    }

    #[test]
    fn settings_hotkey_recording_emits_start_and_cancel_on_close() {
        let (ui, state, events) = wire_test_ui();
        apply_route_transition(&ui, &state, |route| route.open_settings(Some(0)));
        events.borrow_mut().clear();

        ui.set_settings_recording_hotkey(true);
        ui.invoke_settings_start_hotkey_recording();
        ui.invoke_settings_cancel_hotkey_recording();
        ui.invoke_app_back_requested();
        assert_eq!(ui.get_app_page(), 0);
        let events = events.borrow();
        assert!(matches!(
            events.as_slice(),
            [
                UiEvent::SettingsStartHotkeyRecording,
                UiEvent::SettingsCancelHotkeyRecording,
                UiEvent::SettingsCancelHotkeyRecording
            ]
        ));
    }

    #[test]
    fn window_events_cancel_hotkey_capture() {
        use winit::event::WindowEvent;

        assert!(window_event_cancels_hotkey_capture(&WindowEvent::Focused(
            false
        )));
        assert!(window_event_cancels_hotkey_capture(
            &WindowEvent::CloseRequested
        ));
        assert!(window_event_cancels_hotkey_capture(&WindowEvent::Occluded(
            true
        )));
        assert!(!window_event_cancels_hotkey_capture(&WindowEvent::Focused(
            true
        )));
        assert!(!window_event_cancels_hotkey_capture(
            &WindowEvent::Occluded(false)
        ));
    }

    #[test]
    fn macos_hotkey_snapshot_props_show_labels_presets_and_warning() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        apply_hotkey_settings_snapshot(
            &ui,
            SettingsHotkeySnapshot {
                canonical: "Command+Space".into(),
                registered: false,
                status_text: "当前未注册 · 热键不可用".into(),
                warning:
                    "Command+Space 已被系统或其他应用占用；macOS 默认通常使用 Spotlight 快捷键。"
                        .into(),
                presets: vec![
                    SettingsHotkeyPreset {
                        spec: "Option+Space".into(),
                        label: "Option+Space".into(),
                    },
                    SettingsHotkeyPreset {
                        spec: "Control+Option+Space".into(),
                        label: "Control+Option+Space".into(),
                    },
                    SettingsHotkeyPreset {
                        spec: "Option+Q".into(),
                        label: "Option+Q".into(),
                    },
                    SettingsHotkeyPreset {
                        spec: "Control+Option+Q".into(),
                        label: "Control+Option+Q".into(),
                    },
                ],
                recording: true,
            },
        );
        assert_eq!(
            ui.get_settings_current_hotkey_spec().as_str(),
            "Command+Space"
        );
        assert!(ui.get_settings_recording_hotkey());
        assert!(!ui.get_settings_hotkey_registered());
        assert_eq!(
            ui.get_settings_hotkey_status_text().as_str(),
            "当前未注册 · 热键不可用"
        );
        let warning = ui.get_settings_hotkey_warning();
        assert!(warning.contains("Command+Space"));
        assert!(warning.contains("Spotlight"));
        let presets = ui.get_settings_hotkey_presets();
        assert_eq!(presets.row_count(), 4);
        let labels: Vec<String> = (0..presets.row_count())
            .map(|index| presets.row_data(index).unwrap().label.to_string())
            .collect();
        assert_eq!(
            labels,
            [
                "Option+Space",
                "Control+Option+Space",
                "Option+Q",
                "Control+Option+Q"
            ]
        );
        assert!(
            labels
                .iter()
                .all(|label| !label.contains("Win") && !label.contains("Ctrl"))
        );
    }

    #[test]
    fn row_store_skips_section_headers_for_selection_and_movement() {
        let mut store = RowStore::new();
        let mut header = item(0, "应用");
        header.is_header = true;
        store.replace(vec![header, item(10, "One"), item(20, "Two")], None);

        assert_eq!(store.selected_item().unwrap().id, 10);
        assert_eq!(selected_row_event(&mut store, 0), None);
        assert_eq!(
            moved_row_event(&mut store, 1),
            Some(UiEvent::RowSelected(20))
        );
        assert_eq!(
            moved_row_event(&mut store, 1),
            Some(UiEvent::RowSelected(10))
        );
    }

    #[test]
    fn page_dynamic_update_preserves_user_inputs_and_filter() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        ui.set_page_open(true);
        ui.set_page_input_a("typed json".into());
        ui.set_page_input_b("right side".into());
        ui.set_page_filter("needle".into());

        let page = LauncherPage {
            kind: "clipboard".into(),
            title: "should not overwrite dynamically".into(),
            output: "fresh output".into(),
            status: "fresh status".into(),
            rows: vec![PageRowItem {
                id: 1,
                title: "row".into(),
                subtitle: "subtitle".into(),
                icon_kind: "clipboard".into(),
                icon_text: "剪".into(),
                accent: 4,
                selected: true,
                pinned: false,
                previewable: false,
                icon: None,
            }],
            selected_row: 0,
            ..Default::default()
        };
        apply_page_to_ui(&ui, &page, false);

        assert_eq!(ui.get_page_input_a().as_str(), "typed json");
        assert_eq!(ui.get_page_input_b().as_str(), "right side");
        assert_eq!(ui.get_page_filter().as_str(), "needle");
        assert_eq!(ui.get_page_output().as_str(), "fresh output");
        assert_eq!(ui.get_page_status().as_str(), "fresh status");
        assert_eq!(ui.get_page_rows().row_count(), 1);
        assert_eq!(ui.get_page_selected_row(), 0);
    }

    #[test]
    fn page_filter_return_activates_once_and_escape_closes_once() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let activated = Rc::new(RefCell::new(Vec::new()));
        let closed = Rc::new(RefCell::new(0));
        let activated_log = Rc::clone(&activated);
        ui.on_page_row_activated(move |index| activated_log.borrow_mut().push(index));
        let closed_counter = Rc::clone(&closed);
        ui.on_page_close_requested(move || *closed_counter.borrow_mut() += 1);
        ui.show().unwrap();

        ui.set_page_open(true);
        ui.set_page_kind("clipboard".into());
        ui.set_page_rows(ModelRc::new(VecModel::from(vec![PageRow {
            id: 1,
            title: "first".into(),
            subtitle: String::new().into(),
            icon_kind: "clipboard".into(),
            icon_text: "剪".into(),
            accent: 4,
            selected: true,
            pinned: false,
            previewable: false,
            icon: Default::default(),
            has_icon: false,
        }])));
        ui.set_page_selected_row(0);
        ui.invoke_focus_page();

        let window = ui.window();
        window.dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: slint::platform::Key::Return.into(),
        });
        assert_eq!(activated.borrow().as_slice(), [0]);

        window.dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: slint::platform::Key::Escape.into(),
        });
        assert_eq!(*closed.borrow(), 1);
    }

    #[test]
    fn horizontal_scope_switch_respects_utf8_cursor_boundaries() {
        assert!(horizontal_scope_switch_allowed("", 0, -1));
        assert!(horizontal_scope_switch_allowed("", 0, 1));
        assert!(!horizontal_scope_switch_allowed("", 0, 0));

        let text = "中文json";
        let end = text.len();
        assert_eq!(end, 10);

        assert!(horizontal_scope_switch_allowed(text, 0, -1));
        assert!(!horizontal_scope_switch_allowed(text, 0, 1));
        assert!(!horizontal_scope_switch_allowed(text, 3, -1));
        assert!(!horizontal_scope_switch_allowed(text, 3, 1));
        assert!(!horizontal_scope_switch_allowed(text, end, -1));
        assert!(horizontal_scope_switch_allowed(text, end, 1));
        assert!(horizontal_scope_switch_allowed(text, end + 5, 1));
    }

    struct SoftwarePreviewPlatform {
        window: Rc<MinimalSoftwareWindow>,
        clock: Rc<Cell<Duration>>,
    }

    impl Platform for SoftwarePreviewPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.window.clone())
        }

        fn duration_since_start(&self) -> Duration {
            self.clock.get()
        }
    }

    fn test_theme_palette(light: bool) -> UiThemePalette {
        UiThemePalette {
            is_light: light,
            liquid_glass: true,
            frosted: true,
            shadow: true,
            panel_bg: if light { 0xFAF8F9FB } else { 0xF8181A20 },
            panel_bg_bottom: if light { 0xFDF3F5F8 } else { 0xFC14161B },
            sidebar_bg: if light { 0xFFF0F2F6 } else { 0xFF13151A },
            header_bg: if light { 0xFFF8F9FB } else { 0xFF181A20 },
            footer_bg: if light { 0xFFF2F4F8 } else { 0xFF14161B },
            card_bg: if light { 0xFFFFFFFF } else { 0xFF1E2129 },
            card_hover: if light { 0xFFF4F6FA } else { 0xFF252933 },
            card_border: if light { 0x0E0F172A } else { 0x10FFFFFF },
            input_bg: if light { 0xFFFFFFFF } else { 0xFF20242D },
            input_border: if light { 0x180F172A } else { 0x1AFFFFFF },
            row_selected: if light { 0x162563EB } else { 0x263B82F6 },
            row_hover: if light { 0x0A0F172A } else { 0x0FFFFFFF },
            pill_bg: if light { 0x0B0F172A } else { 0x12FFFFFF },
            pill_active_bg: if light { 0x1A2563EB } else { 0x263B82F6 },
            pill_active_border: if light { 0x482563EB } else { 0x5C60A5FA },
            popup_bg: if light { 0xFFFFFFFF } else { 0xFF1E2129 },
            panel_border: if light { 0x180F172A } else { 0x22FFFFFF },
            divider: if light { 0x0B0F172A } else { 0x0CFFFFFF },
            glass_rim_top: if light { 0xCCFFFFFF } else { 0x2CFFFFFF },
            glass_rim_bottom: if light { 0x120F172A } else { 0x0CFFFFFF },
            glass_sheen: if light { 0x2CFFFFFF } else { 0x0EFFFFFF },
            shadow_color: if light { 0x520F172A } else { 0xCC000000 },
            text_primary: if light { 0xFF111827 } else { 0xFFF1F5F9 },
            text_secondary: if light { 0xFF4B5563 } else { 0xFF9CA3AF },
            text_muted: 0xFF6B7280,
            accent: if light { 0xFF2563EB } else { 0xFF3B82F6 },
            accent_hover: if light { 0xFF1D4ED8 } else { 0xFF2563EB },
            accent_text: if light { 0xFF1D4ED8 } else { 0xFF7CB4FF },
            accent_soft: if light { 0x142563EB } else { 0x203B82F6 },
            danger_bg: if light { 0x14DC2626 } else { 0x22EF4444 },
            danger_hover: if light { 0x24DC2626 } else { 0x36EF4444 },
            danger_border: if light { 0x36DC2626 } else { 0x44EF4444 },
            danger_text: if light { 0xFFB91C1C } else { 0xFFFCA5A5 },
            success_text: if light { 0xFF047857 } else { 0xFF4ADE80 },
            warning_text: if light { 0xFFB45309 } else { 0xFFFBBF24 },
            scrollbar_thumb: if light { 0x000F172A } else { 0x00FFFFFF },
            scrollbar_thumb_hover: if light { 0x000F172A } else { 0x00FFFFFF },
            panel_radius: 16.0,
            row_radius: 8.0,
        }
    }

    fn composite_rgb(top: slint::Color, bottom: slint::Color) -> (f32, f32, f32) {
        let alpha = top.alpha() as f32 / 255.0;
        let mix =
            |top: u8, bottom: u8| (top as f32 * alpha + bottom as f32 * (1.0 - alpha)) / 255.0;
        (
            mix(top.red(), bottom.red()),
            mix(top.green(), bottom.green()),
            mix(top.blue(), bottom.blue()),
        )
    }

    fn relative_luminance(rgb: (f32, f32, f32)) -> f32 {
        let linear = |channel: f32| {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(rgb.0) + 0.7152 * linear(rgb.1) + 0.0722 * linear(rgb.2)
    }

    fn contrast_ratio(first: (f32, f32, f32), second: (f32, f32, f32)) -> f32 {
        let first = relative_luminance(first);
        let second = relative_luminance(second);
        (first.max(second) + 0.05) / (first.min(second) + 0.05)
    }

    fn rgb(color: slint::Color) -> (f32, f32, f32) {
        (
            color.red() as f32 / 255.0,
            color.green() as f32 / 255.0,
            color.blue() as f32 / 255.0,
        )
    }

    fn displayed_border_contrast(border: slint::Color, field_bg: slint::Color) -> f32 {
        contrast_ratio(composite_rgb(border, field_bg), rgb(field_bg))
    }

    fn assert_pixel(
        buffer: &[PremultipliedRgbaColor],
        width: usize,
        x: usize,
        y: usize,
        expected: (u8, u8, u8),
    ) {
        let pixel = buffer[y * width + x];
        let close = |actual: u8, expected: u8| (i32::from(actual) - i32::from(expected)).abs() <= 2;
        assert!(
            close(pixel.red, expected.0)
                && close(pixel.green, expected.1)
                && close(pixel.blue, expected.2),
            "pixel ({x},{y}) was ({}, {}, {}), expected {expected:?}",
            pixel.red,
            pixel.green,
            pixel.blue
        );
        assert_eq!(pixel.alpha, 255, "pixel ({x},{y}) must be opaque");
    }

    fn settle_test_clock(clock: &Rc<Cell<Duration>>) {
        clock.set(clock.get() + Duration::from_millis(200));
        slint::platform::update_timers_and_animations();
    }

    fn render_test_frame(
        window: &MinimalSoftwareWindow,
        clock: &Rc<Cell<Duration>>,
        width: u32,
        height: u32,
    ) -> Vec<PremultipliedRgbaColor> {
        settle_test_clock(clock);
        let mut buffer = vec![PremultipliedRgbaColor::default(); (width * height) as usize];
        let mut drawn = false;
        for _ in 0..4 {
            window.request_redraw();
            drawn |= window.draw_if_needed(|renderer| {
                renderer.render(&mut buffer, width as usize);
            });
        }
        assert!(drawn, "nothing was rendered");
        buffer
    }

    /// Expected absolute card rect (x, y, width, height) of the clipboard preview at
    /// a given window width, mirroring the launcher.slint two-column formula.
    fn count_dark_pixels(
        buffer: &[PremultipliedRgbaColor],
        width: usize,
        x0: usize,
        y0: usize,
        x1: usize,
        y1: usize,
    ) -> usize {
        let mut count = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let pixel = buffer[y * width + x];
                let luminance = (0.2126 * f32::from(pixel.red)
                    + 0.7152 * f32::from(pixel.green)
                    + 0.0722 * f32::from(pixel.blue))
                    / 255.0;
                if pixel.alpha == 255 && luminance < 0.6 {
                    count += 1;
                }
            }
        }
        count
    }

    fn count_blue_pixels(
        buffer: &[PremultipliedRgbaColor],
        width: usize,
        x0: usize,
        y0: usize,
        x1: usize,
        y1: usize,
    ) -> usize {
        let mut count = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let pixel = buffer[y * width + x];
                if pixel.alpha == 255
                    && pixel.blue > 120
                    && u16::from(pixel.blue) > u16::from(pixel.red) + 60
                {
                    count += 1;
                }
            }
        }
        count
    }

    fn is_opaque_card_white(pixel: PremultipliedRgbaColor) -> bool {
        pixel.alpha == 255 && pixel.red >= 250 && pixel.green >= 250 && pixel.blue >= 250
    }

    fn render_clipboard_page_checks(
        ui: &LauncherUi,
        window: &MinimalSoftwareWindow,
        clock: &Rc<Cell<Duration>>,
    ) {
        const WIDTH: u32 = 720;
        const HEIGHT: u32 = 490;
        window.set_size(slint::PhysicalSize::new(WIDTH, HEIGHT));
        ui.set_page_open(false);
        ui.set_query_text(SharedString::default());
        ui.set_active_scope_id("clipboard".into());
        ui.set_active_scope_label("剪贴板".into());
        ui.set_scope_chips(ModelRc::new(VecModel::from(vec![
            SearchScopeChip {
                key: "all".into(),
                label: "全部".into(),
                count: 20,
                active: false,
                empty: false,
            },
            SearchScopeChip {
                key: "files".into(),
                label: "文件".into(),
                count: 15,
                active: false,
                empty: false,
            },
            SearchScopeChip {
                key: "clipboard".into(),
                label: "剪贴板".into(),
                count: 5,
                active: true,
                empty: false,
            },
            SearchScopeChip {
                key: "web".into(),
                label: "网页".into(),
                count: 2,
                active: false,
                empty: false,
            },
        ])));
        ui.set_clipboard_tab_rows(ModelRc::new(VecModel::from(vec![
            PageRow {
                id: 2,
                title: "短文本直接展示内容".into(),
                subtitle: "9 字符 · 1 行".into(),
                icon_kind: "clipboard".into(),
                icon_text: "剪".into(),
                accent: 4,
                selected: true,
                pinned: true,
                previewable: false,
                icon: slint::Image::default(),
                has_icon: false,
            },
            PageRow {
                id: 1,
                title: "Pipit 剪贴板长文本只显示首行摘要…".into(),
                subtitle: "长文本 · 268 字符 · 6 行".into(),
                icon_kind: "clipboard".into(),
                icon_text: "剪".into(),
                accent: 4,
                selected: false,
                pinned: false,
                previewable: true,
                icon: slint::Image::default(),
                has_icon: false,
            },
        ])));
        ui.set_clipboard_tab_selected_row(0);
        ui.set_clipboard_tab_persist_enabled(false);
        ui.set_clipboard_tab_summary("4 条文本 · 1 张图片 · 仅内存 · 退出清空".into());
        ui.set_clipboard_tab_has_history(true);
        ui.set_clipboard_tab_actions(ModelRc::new(VecModel::from(vec![
            PageAction {
                key: "unpin_all".into(),
                label: "取消全部固定".into(),
                primary: false,
                danger: false,
                align_right: true,
            },
            PageAction {
                key: "clear".into(),
                label: "清空历史".into(),
                primary: false,
                danger: true,
                align_right: true,
            },
        ])));
        ui.set_clipboard_tab_preview_open(false);
        let frame = render_test_frame(window, clock, WIDTH, HEIGHT);
        // Inline list card spans x=14..706 with symmetric margins and sits below
        // the search box + scope tabs + toolbar.
        assert_pixel(&frame, WIDTH as usize, 22, 350, (255, 255, 255));
        assert_pixel(&frame, WIDTH as usize, 698, 350, (255, 255, 255));
        let right_margin = frame[350 * WIDTH as usize + 712];
        assert!(
            !is_opaque_card_white(right_margin),
            "right margin must show panel background, not a card: {right_margin:?}"
        );
        assert!(
            count_dark_pixels(&frame, WIDTH as usize, 60, 140, 520, 260) >= 40,
            "inline clipboard rows must render text"
        );

        // Preview dialog for a long text entry (centered 520x380 dialog at 720x490).
        ui.set_clipboard_tab_blocks(ModelRc::new(VecModel::from(vec![
            PageBlock {
                kind: "key_value".into(),
                label: "摘要".into(),
                title: String::new().into(),
                text: "268 字符 · 6 行 · 已固定".into(),
                tone: String::new().into(),
                copyable: false,
                items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
            },
            PageBlock {
                kind: "paragraph".into(),
                label: "全文预览".into(),
                title: String::new().into(),
                text: "长文本预览正文第一行\n第二行".into(),
                tone: String::new().into(),
                copyable: true,
                items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
            },
        ])));
        ui.set_clipboard_tab_preview_image(slint::Image::default());
        ui.set_clipboard_tab_preview_has_image(false);
        ui.set_clipboard_tab_preview_open(true);
        let frame = render_test_frame(window, clock, WIDTH, HEIGHT);
        assert_pixel(&frame, WIDTH as usize, 106, 300, (255, 255, 255));
        assert_pixel(&frame, WIDTH as usize, 610, 420, (255, 255, 255));
        let backdrop = frame[40 * WIDTH as usize + 40];
        assert!(
            !is_opaque_card_white(backdrop),
            "modal backdrop must dim the page behind the dialog: {backdrop:?}"
        );
        assert!(
            count_dark_pixels(&frame, WIDTH as usize, 118, 155, 602, 375) >= 20,
            "preview dialog must render the text body"
        );

        // Preview dialog for an image entry renders the thumbnail.
        ui.set_clipboard_tab_blocks(ModelRc::new(VecModel::from(vec![
            PageBlock {
                kind: "key_value".into(),
                label: "尺寸".into(),
                title: String::new().into(),
                text: "640 × 480".into(),
                tone: String::new().into(),
                copyable: false,
                items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
            },
            PageBlock {
                kind: "key_value".into(),
                label: "大小".into(),
                title: String::new().into(),
                text: "2.0 KB".into(),
                tone: String::new().into(),
                copyable: false,
                items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
            },
            PageBlock {
                kind: "paragraph".into(),
                label: "说明".into(),
                title: String::new().into(),
                text: "图片仅本地暂存，退出清空；按回车复制回剪贴板。".into(),
                tone: String::new().into(),
                copyable: false,
                items: ModelRc::new(VecModel::from(Vec::<SharedString>::new())),
            },
        ])));
        ui.set_clipboard_tab_preview_image(icon_to_slint_image(&IconImage {
            width: 2,
            height: 2,
            rgba: vec![
                32, 64, 160, 255, 32, 64, 160, 255, 32, 64, 160, 255, 32, 64, 160, 255,
            ]
            .into(),
        }));
        ui.set_clipboard_tab_preview_has_image(true);
        let frame = render_test_frame(window, clock, WIDTH, HEIGHT);
        assert!(
            count_blue_pixels(&frame, WIDTH as usize, 118, 155, 602, 322) >= 500,
            "preview dialog must render the image thumbnail"
        );

        ui.set_clipboard_tab_preview_open(false);
        ui.set_clipboard_tab_preview_has_image(false);
        ui.set_active_scope_id("all".into());
        ui.set_active_scope_label(String::new().into());
    }

    #[test]
    fn search_field_component_is_transparent_raycast_style_command_bar() {
        let source = include_str!("../ui/search_field.slint");
        assert!(source.contains("export component SearchFieldSurface inherits Rectangle"));
        assert_eq!(source.matches("Rectangle").count(), 1);
        assert_eq!(source.matches("background:").count(), 1);
        assert_eq!(source.matches("border-width:").count(), 1);
        assert!(source.contains("background: transparent;"));
        assert!(source.contains("border-width: 0px;"));
        for forbidden in [
            "border-color",
            "border-radius",
            "gradient",
            "shadow",
            "blur",
            "glow",
            "outline",
            "opacity",
            "Theme.accent",
            "Theme.search-field",
            "animate ",
        ] {
            assert!(
                !source.contains(forbidden),
                "search_field.slint must not contain {forbidden}"
            );
        }
    }

    #[test]
    fn launcher_search_field_drives_states_from_real_nav_zone_and_pointer() {
        let launcher = include_str!("../ui/launcher.slint");
        assert!(launcher.contains("import { SearchFieldSurface } from \"search_field.slint\";"));
        assert!(launcher.contains("property <bool> search-field-focused: root.nav-zone == 0;"));
        assert!(launcher.contains(
            "property <bool> search-field-hovered: search-field-hover.has-hover || search-input-hover.has-hover || scope-dismiss-touch.has-hover || tool-dismiss-touch.has-hover || clear-touch.has-hover;"
        ));
        let start = launcher.find("// Search bar header").unwrap();
        let end = start
            + launcher[start..]
                .find("// Host-owned secondary page")
                .unwrap();
        let region = &launcher[start..end];
        let surface_position = region.find("SearchFieldSurface {").unwrap();
        let hover_position = region.find("search-field-hover := TouchArea").unwrap();
        assert!(surface_position < hover_position);
        let input_hover_position = region.find("search-input-hover := TouchArea").unwrap();
        let input_clip_position = region.find("input-clip := Rectangle").unwrap();
        assert!(input_hover_position < input_clip_position);
        assert!(region.contains("x: 0px;"));
        assert!(region.contains("y: 0px;"));
        assert!(region.contains("width: parent.width;"));
        assert!(region.contains("height: 56px;"));
        assert!(region.contains("focused: root.search-field-focused;"));
        assert!(region.contains("hovered: root.search-field-hovered;"));
        assert!(region.contains("scope-dismiss-touch := TouchArea {"));
        assert!(region.contains("tool-dismiss-touch := TouchArea {"));
        assert!(region.contains("clear-touch := TouchArea {"));
        assert!(!region.contains("WindowMoveArea"));

        let surface_end = surface_position
            + region[surface_position..]
                .find('}')
                .expect("search field surface closes");
        let surface = &region[surface_position..=surface_end];
        assert!(!surface.contains("Theme.accent"));
        assert!(!surface.contains("gradient"));
        assert!(!surface.contains("animate "));

        let glyph_start = region.find("SearchGlyph {").unwrap();
        let glyph_end = glyph_start
            + region[glyph_start..]
                .find('}')
                .expect("search glyph closes");
        let glyph = &region[glyph_start..=glyph_end];
        assert!(glyph.contains("Theme.text-secondary"));
        assert!(glyph.contains("Theme.text-muted"));
        assert!(!glyph.contains("accent"));
        assert!(!glyph.contains("animate "));

        let clear_start = region.find("clear-button := Rectangle").unwrap();
        let clear_button = &region[clear_start..];
        assert!(clear_button.contains("Theme.card-hover"));
        assert!(clear_button.contains("Theme.pill-bg"));
        assert!(clear_button.contains("Theme.text-secondary"));
        assert!(!clear_button.contains("accent"));

        for forbidden in [
            "Theme.accent.with-alpha",
            "Theme.input-bg.with-alpha",
            "animate background",
            "animate tint",
            "border-color: root.nav-zone",
        ] {
            assert!(
                !region.contains(forbidden),
                "search bar must not contain {forbidden}"
            );
        }
    }

    #[test]
    fn launcher_panel_is_frameless_edge_to_edge_and_drag_anywhere() {
        let launcher = include_str!("../ui/launcher.slint");
        let panel_start = launcher.find("panel := Rectangle {").unwrap();
        let move_area = panel_start + launcher[panel_start..].find("WindowMoveArea {").unwrap();
        let header = launcher.find("// Search bar header").unwrap();
        assert!(
            panel_start < move_area && move_area < header,
            "the launcher panel must wrap its content in one WindowMoveArea"
        );
        let panel_prefix = &launcher[panel_start..move_area];
        assert!(!panel_prefix.contains("border-width"));
        assert!(!panel_prefix.contains("Theme.panel-border"));
        assert!(panel_prefix.contains("x: 0px;"));
        assert!(panel_prefix.contains("y: 0px;"));
        assert!(panel_prefix.contains("width: root.width;"));
        assert!(panel_prefix.contains("height: root.height;"));
        assert!(panel_prefix.contains("border-radius: min(12px, Theme.panel-radius);"));
        for forbidden in [
            "glass-rim",
            "Symmetric outer elevation halo",
            "shadow-enabled ? 4px",
            "shadow-enabled ? 8px",
        ] {
            assert!(
                !launcher.contains(forbidden),
                "launcher shell must not contain {forbidden}"
            );
        }
    }

    #[test]
    fn settings_panel_is_frameless_static_and_drag_anywhere() {
        let settings = include_str!("../ui/settings.slint");
        for forbidden in [
            "aura-drift",
            "animate x { duration: 9000ms",
            "animate y { duration: 9000ms",
            "duration: 13000ms",
            "duration: 11000ms",
            "glass-rim",
            "Theme.panel-border",
            "Symmetric outer elevation halo",
            "shadow-enabled ? 4px",
            "shadow-enabled ? 8px",
        ] {
            assert!(
                !settings.contains(forbidden),
                "settings shell must not contain {forbidden}"
            );
        }
        assert!(
            settings.contains("Theme.accent.with-alpha(0.15) 0%")
                && settings.contains("Theme.accent-hover.with-alpha(0.1) 0%"),
            "settings ambient glow should stay static and accent-derived"
        );
        assert!(!settings.contains("easing: ease-in-out"));
        let panel_start = settings.find("panel := Rectangle {").unwrap();
        let move_area = panel_start + settings[panel_start..].find("WindowMoveArea {").unwrap();
        assert!(panel_start < move_area);
        let panel_prefix = &settings[panel_start..move_area];
        assert!(!panel_prefix.contains("border-width"));
        assert!(panel_prefix.contains("x: 0px;"));
        assert!(panel_prefix.contains("y: 0px;"));
        assert!(panel_prefix.contains("width: root.width;"));
        assert!(panel_prefix.contains("height: root.height;"));
        assert!(panel_prefix.contains("border-radius: root.shell-radius;"));
        assert!(
            settings
                .contains("private property <length> shell-radius: min(12px, Theme.panel-radius);")
        );
    }

    #[test]
    fn search_field_theme_tokens_are_controlled_in_dark_and_light() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        for light in [false, true] {
            apply_palette_to_global(ui.global::<Theme>(), &test_theme_palette(light));
            let theme = ui.global::<Theme>();
            let background = theme.get_search_field_bg();
            let hover = theme.get_search_field_bg_hover();
            let focus_bg = theme.get_search_field_bg_focus();
            let focus = theme.get_search_field_border_focus();
            let focus_line = theme.get_search_field_focus_line();
            assert_eq!(background, theme.get_input_bg());
            assert_eq!(background.alpha(), 255);
            assert_eq!(hover.alpha(), 255);
            assert_eq!(focus_bg.alpha(), 255);
            assert_ne!(background, hover);
            assert_ne!(hover, focus_bg);
            assert_ne!(background, focus_bg);

            assert!(
                (100..200).contains(&focus.alpha()),
                "focus ring must blend accent without full strength: alpha {}",
                focus.alpha()
            );
            let accent = theme.get_accent();
            assert_ne!(
                (focus.red(), focus.green(), focus.blue()),
                (accent.red(), accent.green(), accent.blue())
            );
            assert!(focus.blue() > focus.red() && focus.blue() > focus.green());
            assert!(
                i32::from(focus.blue()) - i32::from(focus.red()) > 80,
                "focus ring must keep a visible accent hue"
            );

            assert!(
                (100..200).contains(&focus_line.alpha()),
                "focus underline must blend accent without full strength: alpha {}",
                focus_line.alpha()
            );
            assert!(
                focus_line.blue() > focus_line.red() && focus_line.blue() > focus_line.green(),
                "focus underline must keep the accent hue"
            );

            let focus_contrast = displayed_border_contrast(focus, focus_bg);
            let focus_line_contrast = displayed_border_contrast(focus_line, focus_bg);
            let primary_contrast = contrast_ratio(rgb(theme.get_text_primary()), rgb(focus_bg));
            assert!(
                focus_contrast >= 1.35,
                "light={light}: focus ring must stay visible ({focus_contrast})"
            );
            assert!(
                focus_line_contrast >= 1.4,
                "light={light}: focus underline must stay visible ({focus_line_contrast})"
            );
            assert!(
                focus_contrast <= 3.5 && focus_line_contrast <= 3.5,
                "light={light}: focus indicators must stay controlled ({focus_contrast}, {focus_line_contrast})"
            );
            assert!(
                focus_contrast < primary_contrast && focus_line_contrast < primary_contrast,
                "light={light}: focus indicators must not overpower primary text ({focus_contrast}, {focus_line_contrast} vs {primary_contrast})"
            );
            assert!(
                primary_contrast >= 4.5,
                "light={light}: text must stay readable on the field ({primary_contrast})"
            );

            let hover_lift = contrast_ratio(rgb(hover), rgb(background));
            let focus_lift = contrast_ratio(rgb(focus_bg), rgb(background));
            assert!(
                hover_lift > 1.01,
                "light={light}: hover fill must lift off the idle fill ({hover_lift})"
            );
            assert!(
                focus_lift > hover_lift,
                "light={light}: focus fill must read beyond hover ({focus_lift} vs {hover_lift})"
            );
        }
    }

    #[test]
    fn search_field_renders_dark_and_light_states_from_real_window_signals() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let clock = Rc::new(Cell::new(Duration::ZERO));
        slint::platform::set_platform(Box::new(SoftwarePreviewPlatform {
            window: window.clone(),
            clock: Rc::clone(&clock),
        }))
        .unwrap();

        let ui = LauncherUi::new().unwrap();
        window.set_size(slint::PhysicalSize::new(720, 490));
        apply_palette_to_global(ui.global::<Theme>(), &test_theme_palette(false));
        ui.set_query_text(SharedString::from("pipit"));
        ui.show().unwrap();

        const WIDTH: u32 = 720;
        const HEIGHT: u32 = 490;
        let pixel_rgba = |frame: &[PremultipliedRgbaColor], x: usize, y: usize| {
            let pixel = frame[y * WIDTH as usize + x];
            (pixel.red, pixel.green, pixel.blue, pixel.alpha)
        };
        let close = |left: u8, right: u8| (i32::from(left) - i32::from(right)).abs() <= 2;
        // The Raycast-style command bar has no boxed surface, stroke or focus
        // underline: idle / hover / focus keep the exact same panel pixels across
        // the header (points avoid the icon, text, caret and clear button).
        const HEADER_PROBES: [(usize, usize); 9] = [
            (18, 28),
            (360, 28),
            (704, 28),
            (20, 54),
            (360, 54),
            (20, 55),
            (360, 55),
            (700, 55),
            (360, 8),
        ];
        let assert_same_header = |expected: &[PremultipliedRgbaColor],
                                  actual: &[PremultipliedRgbaColor],
                                  label: &str| {
            for (x, y) in HEADER_PROBES {
                let reference = pixel_rgba(expected, x, y);
                let observed = pixel_rgba(actual, x, y);
                assert!(
                    close(observed.0, reference.0)
                        && close(observed.1, reference.1)
                        && close(observed.2, reference.2)
                        && close(observed.3, reference.3),
                    "{label}: header pixel ({x},{y}) changed from {reference:?} to {observed:?}"
                );
            }
        };

        for light in [false, true] {
            apply_palette_to_global(ui.global::<Theme>(), &test_theme_palette(light));

            ui.set_nav_zone(3);
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::PointerExited);
            let idle_frame = render_test_frame(&window, &clock, WIDTH, HEIGHT);
            let reference = pixel_rgba(&idle_frame, 360, 28);
            assert!(
                reference.3 >= 200,
                "header reference pixel must be visible, got {reference:?}"
            );

            ui.window()
                .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                    position: slint::LogicalPosition::new(360.0, 28.0),
                });
            let hover_frame = render_test_frame(&window, &clock, WIDTH, HEIGHT);
            assert_same_header(&idle_frame, &hover_frame, "hover");

            ui.set_nav_zone(0);
            let focus_frame = render_test_frame(&window, &clock, WIDTH, HEIGHT);
            assert_same_header(&idle_frame, &focus_frame, "focus");
        }

        // The hover-tracking wrapper must not swallow presses meant for the input or clear button.
        let input_position = slint::LogicalPosition::new(360.0, 28.0);
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerPressed {
                position: input_position,
                button: slint::platform::PointerEventButton::Left,
            });
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerReleased {
                position: input_position,
                button: slint::platform::PointerEventButton::Left,
            });
        settle_test_clock(&clock);
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::KeyPressed { text: "x".into() });
        assert_eq!(ui.get_query_text().as_str(), "pipitx");

        let clear_position = slint::LogicalPosition::new(688.0, 28.0);
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                position: clear_position,
            });
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerPressed {
                position: clear_position,
                button: slint::platform::PointerEventButton::Left,
            });
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerReleased {
                position: clear_position,
                button: slint::platform::PointerEventButton::Left,
            });
        assert_eq!(ui.get_query_text().as_str(), "");

        // Reuse the single software-render platform installed above to check the
        // clipboard page preview card geometry and pixels at 420/720/1100 widths.
        apply_palette_to_global(ui.global::<Theme>(), &test_theme_palette(true));
        render_clipboard_page_checks(&ui, &window, &clock);
    }

    #[test]
    fn clicked_row_event_uses_selected_row_with_first_row_fallback() {
        let mut store = RowStore::new();
        store.replace(vec![item(7, "First"), item(8, "Second")], None);
        assert_eq!(clicked_row_event(&store), Some(UiEvent::RowClicked(7)));
        store.selected_index = None;
        assert_eq!(clicked_row_event(&store), Some(UiEvent::RowClicked(7)));
        assert_eq!(activated_row_event(&store), Some(UiEvent::RowActivated(7)));
    }

    #[test]
    fn row_clicked_and_page_block_copy_callbacks_emit_events() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let state = Rc::new(LauncherState::new());
        let recorded = Rc::new(RefCell::new(Vec::new()));
        let recorder = Rc::clone(&recorded);
        state.set_event_handler(move |event| recorder.borrow_mut().push(event));
        wire_row_clicked_callback(&ui, &state);
        wire_page_block_copy_callback(&ui, &state);
        state
            .rows
            .borrow_mut()
            .replace(vec![item(11, "First"), item(12, "Second")], Some(12));
        ui.invoke_row_clicked();
        ui.invoke_page_block_copy(3);
        ui.invoke_page_block_copy(-2);
        assert_eq!(
            recorded.borrow().as_slice(),
            &[
                UiEvent::RowClicked(12),
                UiEvent::PageBlockCopy(3),
                UiEvent::PageBlockCopy(0),
            ]
        );
    }

    fn dispatch_pointer_click(
        ui: &LauncherUi,
        x: f32,
        y: f32,
        button: slint::platform::PointerEventButton,
    ) {
        let position = slint::LogicalPosition::new(x, y);
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerPressed { position, button });
        ui.window()
            .dispatch_event(slint::platform::WindowEvent::PointerReleased { position, button });
    }

    struct RowPointerLog {
        clicked: Rc<RefCell<i32>>,
        activated: Rc<RefCell<i32>>,
        secondary: Rc<RefCell<i32>>,
        actions_requested: Rc<RefCell<i32>>,
    }

    fn row_pointer_ui() -> (LauncherUi, RowPointerLog) {
        let ui = LauncherUi::new().unwrap();
        let log = RowPointerLog {
            clicked: Rc::new(RefCell::new(0)),
            activated: Rc::new(RefCell::new(0)),
            secondary: Rc::new(RefCell::new(0)),
            actions_requested: Rc::new(RefCell::new(0)),
        };
        let clicked = Rc::clone(&log.clicked);
        ui.on_row_clicked(move || *clicked.borrow_mut() += 1);
        let activated = Rc::clone(&log.activated);
        ui.on_row_activated(move || *activated.borrow_mut() += 1);
        let secondary = Rc::clone(&log.secondary);
        ui.on_row_secondary_activated(move || *secondary.borrow_mut() += 1);
        let actions_requested = Rc::clone(&log.actions_requested);
        ui.on_actions_requested(move || *actions_requested.borrow_mut() += 1);
        ui.set_rows(ModelRc::new(VecModel::from(vec![
            row(1, "Only", false),
            row(2, "Second", false),
        ])));
        ui.show().unwrap();
        (ui, log)
    }

    #[test]
    fn row_single_click_open_emits_row_clicked_and_right_click_requests_actions() {
        i_slint_backend_testing::init_no_event_loop();
        let (ui, log) = row_pointer_ui();
        ui.set_single_click_open(true);
        dispatch_pointer_click(&ui, 360.0, 105.0, slint::platform::PointerEventButton::Left);
        assert_eq!(*log.clicked.borrow(), 1);
        assert_eq!(*log.activated.borrow(), 0);

        ui.invoke_focus_search();
        dispatch_key(&ui, slint::platform::Key::Return);
        assert_eq!(*log.activated.borrow(), 1);
        assert_eq!(*log.clicked.borrow(), 1);

        let (ui, log) = row_pointer_ui();
        ui.set_single_click_open(true);
        dispatch_pointer_click(
            &ui,
            360.0,
            105.0,
            slint::platform::PointerEventButton::Right,
        );
        assert_eq!(*log.actions_requested.borrow(), 1);
        assert_eq!(*log.secondary.borrow(), 0);
        assert_eq!(*log.clicked.borrow(), 0);
        assert_eq!(*log.activated.borrow(), 0);
    }

    #[test]
    fn row_double_click_when_single_click_disabled_emits_row_clicked() {
        i_slint_backend_testing::init_no_event_loop();
        let (ui, log) = row_pointer_ui();
        ui.set_single_click_open(false);
        dispatch_pointer_click(&ui, 360.0, 105.0, slint::platform::PointerEventButton::Left);
        assert_eq!(*log.clicked.borrow(), 0);
        assert_eq!(*log.activated.borrow(), 0);
        // The testing backend keeps a constant clock, so the next press is
        // recognized as the second click of a double click.
        dispatch_pointer_click(&ui, 360.0, 105.0, slint::platform::PointerEventButton::Left);
        assert_eq!(*log.clicked.borrow(), 1);
        assert_eq!(*log.activated.borrow(), 0);

        ui.invoke_focus_search();
        dispatch_key(&ui, slint::platform::Key::Return);
        assert_eq!(*log.activated.borrow(), 1);
    }

    #[test]
    fn dynamic_detail_page_enter_runs_primary_action_and_escape_closes() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let actions = Rc::new(RefCell::new(Vec::new()));
        let closed = Rc::new(RefCell::new(0));
        let action_log = Rc::clone(&actions);
        ui.on_page_action(move |key| action_log.borrow_mut().push(key.to_string()));
        let close_counter = Rc::clone(&closed);
        ui.on_page_close_requested(move || *close_counter.borrow_mut() += 1);
        ui.show().unwrap();
        ui.set_page_open(true);
        ui.set_page_kind("plugin_dynamic_detail".into());
        ui.set_page_primary_key("detail-action-0".into());
        ui.invoke_focus_page();

        dispatch_key(&ui, slint::platform::Key::Return);
        assert_eq!(actions.borrow().as_slice(), ["detail-action-0"]);
        dispatch_key(&ui, slint::platform::Key::Escape);
        assert_eq!(*closed.borrow(), 1);

        // Without a primary key Enter does not trigger a page action.
        ui.set_page_primary_key("".into());
        ui.invoke_focus_page();
        dispatch_key(&ui, slint::platform::Key::Return);
        assert_eq!(actions.borrow().as_slice(), ["detail-action-0"]);
    }

    #[test]
    fn dynamic_detail_arrow_and_page_keys_request_block_scroll() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let scrolls = Rc::new(RefCell::new(Vec::new()));
        let scroll_log = Rc::clone(&scrolls);
        ui.on_page_detail_scroll(move |direction, page| {
            scroll_log.borrow_mut().push((direction, page));
        });
        let actions = Rc::new(RefCell::new(Vec::new()));
        let action_log = Rc::clone(&actions);
        ui.on_page_action(move |key| action_log.borrow_mut().push(key.to_string()));
        ui.show().unwrap();
        ui.set_page_open(true);
        ui.set_page_kind("plugin_dynamic_detail".into());
        ui.set_page_primary_key("detail-action-0".into());
        ui.invoke_focus_page();

        dispatch_key(&ui, slint::platform::Key::DownArrow);
        dispatch_key(&ui, slint::platform::Key::UpArrow);
        dispatch_key(&ui, slint::platform::Key::PageDown);
        dispatch_key(&ui, slint::platform::Key::PageUp);
        assert_eq!(
            scrolls.borrow().as_slice(),
            [(1, false), (-1, false), (1, true), (-1, true)]
        );
        assert!(actions.borrow().is_empty());

        dispatch_key(&ui, slint::platform::Key::Return);
        assert_eq!(actions.borrow().as_slice(), ["detail-action-0"]);

        // Other page kinds keep their existing key handling.
        ui.set_page_kind("json".into());
        ui.invoke_focus_page();
        dispatch_key(&ui, slint::platform::Key::DownArrow);
        assert_eq!(scrolls.borrow().len(), 4);
    }

    #[test]
    fn page_blocks_map_to_slint_model_and_clear_on_close() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        ui.set_page_open(true);
        let page = LauncherPage {
            kind: "plugin_dynamic_detail".into(),
            title: "详情".into(),
            subtitle: "插件".into(),
            primary_key: "detail-action-0".into(),
            status: "插件 · Esc 返回".into(),
            actions: vec![PageActionItem {
                key: "detail-action-0".into(),
                label: "复制译文".into(),
                primary: true,
                danger: false,
                align_right: false,
            }],
            blocks: vec![
                LauncherPageBlock {
                    kind: "heading".into(),
                    text: "标题".into(),
                    ..Default::default()
                },
                LauncherPageBlock {
                    kind: "paragraph".into(),
                    text: "正文".into(),
                    ..Default::default()
                },
                LauncherPageBlock {
                    kind: "key_value".into(),
                    label: "源语言".into(),
                    text: "中文".into(),
                    copyable: false,
                    ..Default::default()
                },
                LauncherPageBlock {
                    kind: "list".into(),
                    title: "语种".into(),
                    items: vec!["英语".into(), "日语".into()],
                    ..Default::default()
                },
                LauncherPageBlock {
                    kind: "copyable".into(),
                    label: "译文".into(),
                    text: "Hello".into(),
                    copyable: true,
                    ..Default::default()
                },
                LauncherPageBlock {
                    kind: "notice".into(),
                    tone: "warning".into(),
                    text: "提示".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        apply_page_to_ui(&ui, &page, true);
        assert_eq!(ui.get_page_kind().as_str(), "plugin_dynamic_detail");
        assert_eq!(ui.get_page_blocks().row_count(), 6);
        let blocks = ui.get_page_blocks();
        assert_eq!(blocks.row_data(0).unwrap().kind, "heading");
        assert_eq!(blocks.row_data(0).unwrap().text, "标题");
        assert_eq!(blocks.row_data(2).unwrap().label, "源语言");
        assert_eq!(blocks.row_data(2).unwrap().text, "中文");
        let list = blocks.row_data(3).unwrap();
        assert_eq!(list.title, "语种");
        assert_eq!(list.items.row_count(), 2);
        assert_eq!(list.items.row_data(1).unwrap().as_str(), "日语");
        let copyable = blocks.row_data(4).unwrap();
        assert_eq!(copyable.kind, "copyable");
        assert_eq!(copyable.label, "译文");
        assert!(copyable.copyable);
        let notice = blocks.row_data(5).unwrap();
        assert_eq!(notice.kind, "notice");
        assert_eq!(notice.tone, "warning");
        assert_eq!(ui.get_page_primary_key().as_str(), "detail-action-0");
        assert_eq!(ui.get_page_actions().row_count(), 1);

        clear_page_ui(&ui);
        assert_eq!(ui.get_page_blocks().row_count(), 0);
        assert_eq!(ui.get_page_actions().row_count(), 0);
        assert!(!ui.get_page_open());
    }

    #[test]
    fn settings_plugin_route_keeps_return_stack_to_search() {
        let mut route = RouteState::new();
        route.open_settings(Some(3));
        route.open_nested(SettingsNested::Plugin("com.pipit.translate".into()));
        assert_eq!(
            route.settings_props(),
            Some((3, String::new(), "com.pipit.translate".into()))
        );
        assert_eq!(route.stack.len(), 3);
        assert!(route.back());
        assert_eq!(route.current(), &AppRoute::SettingsRoot { tab: 3 });
        assert!(route.back());
        assert!(route.is_search());
    }

    fn clipboard_page_with_blocks(
        blocks: Vec<LauncherPageBlock>,
        rows: Vec<PageRowItem>,
    ) -> LauncherPage {
        let selected_row = if rows.is_empty() { -1 } else { 0 };
        LauncherPage {
            kind: "clipboard".into(),
            title: "剪贴板历史".into(),
            subtitle: "内置剪贴板插件 · 1 条文本 · 1 张图片".into(),
            status: "共 1 条 · 回车复制 · 右键固定或取消固定".into(),
            rows,
            blocks,
            selected_row,
            ..Default::default()
        }
    }

    fn clipboard_row(selected: bool) -> PageRowItem {
        PageRowItem {
            id: 7,
            title: "第一行 第二行预览正文".into(),
            subtitle: "12 字符 · 2 行".into(),
            icon_kind: "clipboard".into(),
            icon_text: "剪".into(),
            accent: 4,
            selected,
            pinned: false,
            previewable: false,
            icon: None,
        }
    }

    fn clipboard_previewable_row(selected: bool) -> PageRowItem {
        PageRowItem {
            id: 8,
            title: "长文本首行摘要…".into(),
            subtitle: "长文本 · 268 字符 · 6 行".into(),
            icon_kind: "clipboard".into(),
            icon_text: "剪".into(),
            accent: 4,
            selected,
            pinned: false,
            previewable: true,
            icon: None,
        }
    }

    fn clipboard_text_blocks() -> Vec<LauncherPageBlock> {
        vec![
            LauncherPageBlock {
                kind: "key_value".into(),
                label: "摘要".into(),
                text: "12 字符 · 2 行".into(),
                ..Default::default()
            },
            LauncherPageBlock {
                kind: "paragraph".into(),
                label: "全文预览".into(),
                text: "第一行\n第二行预览正文".into(),
                copyable: true,
                ..Default::default()
            },
        ]
    }

    fn clipboard_image_blocks() -> Vec<LauncherPageBlock> {
        vec![
            LauncherPageBlock {
                kind: "key_value".into(),
                label: "尺寸".into(),
                text: "640 × 480".into(),
                ..Default::default()
            },
            LauncherPageBlock {
                kind: "key_value".into(),
                label: "大小".into(),
                text: "12.0 KB".into(),
                ..Default::default()
            },
            LauncherPageBlock {
                kind: "paragraph".into(),
                label: "说明".into(),
                text: "图片仅本地暂存，退出清空；按回车复制回剪贴板。".into(),
                ..Default::default()
            },
        ]
    }

    #[test]
    fn launcher_slint_renders_single_column_clipboard_with_preview_dialog() {
        let launcher = include_str!("../ui/launcher.slint");

        // The persistent side-by-side preview is gone; rows are single-column.
        assert!(!launcher.contains("clipboard-preview-visible"));
        assert!(!launcher.contains("clipboard-left-width"));
        assert!(!launcher.contains("ClipboardPreviewCard"));
        assert!(launcher.contains("property <bool> clipboard-preview-open: root.page-kind == \"clipboard\" && root.page-preview-open;"));
        assert!(launcher.contains("width: root.width - 32px;"));
        assert!(launcher.contains("height: 60px;"));
        assert!(launcher.contains("text: \"预览\";"));
        assert!(launcher.contains("if (row.previewable) {"));
        assert!(launcher.contains("root.open-clipboard-preview();"));
        assert!(launcher.contains("if (!row.previewable) {"));

        // Preview dialog component: metadata chips, scrollable body, thumbnail, copy/close.
        assert!(launcher.contains("component ClipboardPreviewDialog inherits Rectangle {"));
        let dialog_start = launcher.find("component ClipboardPreviewDialog").unwrap();
        let dialog_end = dialog_start
            + launcher[dialog_start..]
                .find("component AboutButton")
                .unwrap();
        let dialog = &launcher[dialog_start..dialog_end];
        assert!(dialog.contains("in property <[PageBlock]> blocks;"));
        assert!(dialog.contains("in property <image> preview-image;"));
        assert!(dialog.contains("in property <bool> has-preview-image: false;"));
        assert!(dialog.contains("callback activate-requested();"));
        assert!(dialog.contains("callback close-requested();"));
        assert!(dialog.contains("text: root.has-preview-image ? \"图片预览\" : \"文本预览\";"));
        assert!(dialog.contains("source: root.preview-image;"));
        assert!(dialog.contains("image-fit: contain;"));
        assert!(dialog.contains("block.kind == \"key_value\""));
        assert!(dialog.contains("block.kind == \"paragraph\""));
        assert!(dialog.contains("FloatingScrollbar"));
        assert!(dialog.contains("text: \"复制并关闭\";"));
        assert!(dialog.contains("text: \"关闭\";"));
        assert!(dialog.contains("clicked => { root.activate-requested(); }"));
        assert!(dialog.contains("clicked => { root.close-requested(); }"));
        assert!(!dialog.contains("page-block-copy"));

        // Overlay: backdrop click / Esc / Enter close the dialog; copy activates row.
        assert!(launcher.contains("page-preview-scope := FocusScope {"));
        assert!(launcher.contains("visible: root.clipboard-preview-open;"));
        assert!(launcher.contains("root.close-clipboard-preview();"));
        assert!(launcher.contains("root.page-row-activated(root.page-selected-row);"));
        assert!(launcher.contains("preview-backdrop-touch := TouchArea {"));
        assert!(launcher.contains("ClipboardPreviewDialog {"));

        // Header persistence toggle uses the page model state, not settings snapshot.
        assert!(launcher.contains("x: parent.width - 190px;"));
        assert!(launcher.contains("text: \"持久保存\";"));
        assert!(launcher.contains("root.page-persist-enabled"));
        assert!(launcher.contains("clicked => { root.page-action(\"toggle_persist\"); }"));
        assert!(launcher.contains("text: \"开启持久保存\";"));
        assert!(!launcher.contains("加密保存"));

        // Flat clipboard filter with glyph, inline clear and Esc-clears-filter behavior.
        assert!(launcher.contains("if root.page-kind == \"clipboard\" : SearchGlyph {"));
        assert!(launcher.contains(
            "if root.page-kind == \"clipboard\" && !root.page-filter.is-empty : Rectangle {"
        ));
        assert!(launcher.contains("root.page-filter = \"\";"));
        assert!(
            launcher.contains("page-actions.length > 0 ? root.width - 204px : root.width - 32px")
        );
        assert!(
            launcher
                .contains("Hint { x: 74px; y: 0; key-label: \"Enter\"; action-label: \"复制\"; }")
        );
        assert!(
            launcher.contains(
                "Hint { x: 0; y: 0; key-label: \"Enter\"; action-label: \"复制并关闭\"; }"
            )
        );

        // Plugin dynamic detail keeps the shared PageBlocksCard (only remaining user).
        assert!(launcher.contains("component PageBlocksCard inherits Rectangle {"));
        let card_start = launcher.find("component PageBlocksCard").unwrap();
        let card_end = card_start
            + launcher[card_start..]
                .find("component ClipboardPreviewDialog")
                .unwrap();
        let card = &launcher[card_start..card_end];
        assert!(card.contains("in property <[PageBlock]> blocks;"));
        assert!(card.contains("in property <bool> show-empty-placeholder: true;"));
        assert!(card.contains("root.copy-requested(index)"));
        for kind in [
            "heading",
            "paragraph",
            "key_value",
            "list",
            "copyable",
            "notice",
        ] {
            assert!(
                card.contains(&format!("block.kind == \"{kind}\"")),
                "PageBlocksCard must render {kind} blocks"
            );
        }
        let detail_start = launcher.find("// V5 dynamic detail page").unwrap();
        let detail = &launcher[detail_start..];
        assert!(detail.contains("detail-blocks-card := PageBlocksCard {"));
        assert!(detail.contains("visible: root.page-kind == \"plugin_dynamic_detail\";"));
        assert!(detail.contains("blocks: root.page-blocks;"));
        assert!(!detail.contains("show-empty-placeholder: false;"));
        assert_eq!(launcher.matches("PageBlocksCard {").count(), 1);
    }

    #[test]
    fn clipboard_page_maps_blocks_preview_image_and_persist_state() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        ui.set_page_open(true);

        // Text item selected: 摘要 key/value + 全文预览 paragraph (with newline preserved).
        let mut text_page =
            clipboard_page_with_blocks(clipboard_text_blocks(), vec![clipboard_row(true)]);
        text_page.persist_enabled = true;
        apply_page_to_ui(&ui, &text_page, true);
        assert_eq!(ui.get_page_kind().as_str(), "clipboard");
        assert_eq!(ui.get_page_selected_row(), 0);
        assert!(ui.get_page_persist_enabled());
        assert!(!ui.get_page_preview_has_image());
        let blocks = ui.get_page_blocks();
        assert_eq!(blocks.row_count(), 2);
        let summary = blocks.row_data(0).unwrap();
        assert_eq!(summary.kind, "key_value");
        assert_eq!(summary.label, "摘要");
        assert_eq!(summary.text, "12 字符 · 2 行");
        let body = blocks.row_data(1).unwrap();
        assert_eq!(body.kind, "paragraph");
        assert_eq!(body.label, "全文预览");
        assert_eq!(body.text, "第一行\n第二行预览正文");
        assert!(body.copyable);

        // Moving the selection (dynamic refresh keeps user inputs) swaps in image blocks
        // and the thumbnail image preview flag.
        let mut image_page =
            clipboard_page_with_blocks(clipboard_image_blocks(), vec![clipboard_row(true)]);
        image_page.preview_image = Some(IconImage {
            width: 2,
            height: 2,
            rgba: vec![1u8; 16].into(),
        });
        apply_page_to_ui(&ui, &image_page, false);
        assert_eq!(ui.get_page_kind().as_str(), "clipboard");
        assert!(ui.get_page_preview_has_image());
        assert!(!ui.get_page_persist_enabled());
        let blocks = ui.get_page_blocks();
        assert_eq!(blocks.row_count(), 3);
        let labels: Vec<String> = (0..blocks.row_count())
            .map(|index| blocks.row_data(index).unwrap().label.to_string())
            .collect();
        assert_eq!(labels, ["尺寸", "大小", "说明"]);
        assert_eq!(blocks.row_data(0).unwrap().kind, "key_value");
        assert_eq!(blocks.row_data(0).unwrap().text, "640 × 480");
        assert_eq!(blocks.row_data(1).unwrap().kind, "key_value");
        assert_eq!(blocks.row_data(1).unwrap().text, "12.0 KB");
        assert_eq!(blocks.row_data(2).unwrap().kind, "paragraph");
        assert_eq!(
            blocks.row_data(2).unwrap().text,
            "图片仅本地暂存，退出清空；按回车复制回剪贴板。"
        );

        // Clear resets preview image, blocks and persistence state.
        clear_page_ui(&ui);
        assert_eq!(ui.get_page_blocks().row_count(), 0);
        assert!(!ui.get_page_preview_has_image());
        assert!(!ui.get_page_persist_enabled());
    }

    #[test]
    fn clipboard_previewable_row_click_opens_dialog_and_escape_closes_it() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = LauncherUi::new().unwrap();
        let window = ui.window();
        window.set_size(slint::PhysicalSize::new(720, 640));
        let page = LauncherPage {
            kind: "clipboard".into(),
            rows: vec![clipboard_row(false), clipboard_previewable_row(true)],
            selected_row: 1,
            ..Default::default()
        };
        apply_page_to_ui(&ui, &page, true);
        ui.set_page_open(true);
        ui.set_page_preview_open(false);
        ui.show().unwrap();
        let click = |y: f32| {
            let position = slint::LogicalPosition::new(200.0, y);
            window.dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
            window.dispatch_event(slint::platform::WindowEvent::PointerPressed {
                position,
                button: slint::platform::PointerEventButton::Left,
            });
            window.dispatch_event(slint::platform::WindowEvent::PointerReleased {
                position,
                button: slint::platform::PointerEventButton::Left,
            });
        };

        // Row 0 (short text, y 114..174) only selects; no dialog.
        click(140.0);
        assert!(!ui.get_page_preview_open());
        // Row 1 (long text, y 176..236) opens the preview dialog.
        click(200.0);
        assert!(ui.get_page_preview_open());
        // Escape closes the dialog without closing the page.
        window.dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: slint::platform::Key::Escape.into(),
        });
        assert!(!ui.get_page_preview_open());
        assert!(ui.get_page_open());
    }

    #[test]
    fn launcher_slint_renders_inline_clipboard_scope_tab() {
        let launcher = include_str!("../ui/launcher.slint");
        let settings = include_str!("../ui/settings.slint");
        assert!(launcher.contains("in property <string> active-scope-id: \"all\";"));
        assert!(launcher.contains(
            "property <bool> clipboard-tab-visible: root.app-page == 0 && !root.page-open && !root.tool-token-active && root.active-scope-id == \"clipboard\" && root.show-results;"
        ));
        for needle in [
            "in property <[PageRow]> clipboard-tab-rows;",
            "in property <int> clipboard-tab-selected-row: -1;",
            "in property <bool> clipboard-tab-persist-enabled: false;",
            "in property <[PageAction]> clipboard-tab-actions;",
            "in property <string> clipboard-tab-summary: \"\";",
            "in property <bool> clipboard-tab-has-history: false;",
            "in property <[PageBlock]> clipboard-tab-blocks;",
            "callback clipboard-tab-action(key: string);",
            "callback clipboard-tab-preview-requested(index: int);",
            "callback clipboard-tab-row-secondary(index: int);",
            "public function open-clipboard-tab-preview()",
            "public function close-clipboard-tab-preview()",
            "public function scroll-clipboard-tab-row(index: int)",
        ] {
            assert!(launcher.contains(needle), "launcher.slint missing {needle}");
        }
        // Inline tab lives directly under the search box / scope tabs, with its own
        // compact toolbar and no secondary-page back/Esc header.
        assert!(launcher.contains(
            "property <length> clipboard-tab-top: root.show-scope-bars ? root.results-area-top : 58px;"
        ));
        assert!(launcher.contains("y: root.clipboard-tab-top;"));
        assert!(launcher.contains(
            "height: parent.height - root.results-bottom-inset - root.clipboard-tab-top;"
        ));
        assert!(launcher.contains("visible: root.clipboard-tab-visible;"));
        assert!(launcher.contains("clipboard-tab-flick := Flickable {"));
        assert!(launcher.contains("if root.clipboard-tab-rows.length == 0 : Rectangle {"));
        assert!(launcher.contains("text: root.clipboard-tab-summary;"));
        assert!(launcher.contains("text: \"持久保存\";"));
        assert!(launcher.contains("clicked => { root.clipboard-tab-action(\"toggle_persist\"); }"));
        assert!(launcher.contains("text: \"开启持久保存\";"));
        assert!(launcher.contains("root.row-selected(index);"));
        assert!(launcher.contains("root.clipboard-tab-preview-requested(index);"));
        assert!(launcher.contains("root.clipboard-tab-row-secondary(index);"));
        assert!(launcher.contains("root.row-clicked();"));
        assert!(launcher.contains("clipboard-tab-preview-scope := FocusScope {"));
        assert!(
            launcher.contains(
                "visible: root.clipboard-tab-visible && root.clipboard-tab-preview-open;"
            )
        );
        assert!(launcher.contains("blocks: root.clipboard-tab-blocks;"));
        assert!(launcher.contains("preview-image: root.clipboard-tab-preview-image;"));
        assert!(launcher.contains("root.row-activated();"));
        assert!(
            launcher.contains("if root.clipboard-tab-visible && !root.actions-open : Rectangle {")
        );
        // Generic results/empty containers yield to the inline clipboard tab.
        assert!(launcher.contains(
            "visible: root.show-results && !root.page-open && root.rows.length > 0 && !root.clipboard-tab-visible;"
        ));
        assert!(launcher.contains(
            "if root.show-results && !root.page-open && root.rows.length == 0 && !root.clipboard-tab-visible : Rectangle {"
        ));
        // Settings no longer expose the removed clipboard secondary page / encryption wording.
        assert!(!settings.contains("启用剪贴板二级页面"));
        assert!(!settings.contains("加密保存剪贴板历史"));
        assert!(settings.contains("明文保存在本机数据目录（不加密"));
    }

    #[test]
    fn launcher_slint_exposes_row_clicked_and_dynamic_detail_blocks() {
        let launcher = include_str!("../ui/launcher.slint");
        assert!(launcher.contains("callback row-clicked();"));
        assert!(launcher.contains("callback page-block-copy(index: int);"));
        assert!(launcher.contains("callback page-detail-scroll(direction: int, page: bool);"));
        assert!(launcher.contains("public function set-page-detail-scroll-offset"));
        assert!(launcher.contains("row-clicked()"));
        assert!(launcher.contains("plugin_dynamic_detail"));
        assert!(launcher.contains("page-blocks"));
        assert!(launcher.contains("block.kind == \"copyable\""));
        assert!(launcher.contains("root.page-block-copy(index)"));
        assert!(launcher.contains("root.page-primary-key"));
    }
}
