//! Domain state owned by the kernel.
//!
//! Runtime handles (global hotkeys, clipboard watcher, Slint timers, the
//! activation handle, benchmark recorder and IME log) live on the shell's
//! `AppState`, which dereferences to this struct so domain code and existing
//! field access stay ergonomic.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64},
    },
    time::Instant,
};

use pipit_protocol::detail::{DynamicDetail, DynamicDetailAction};
use pipit_protocol::view::PageDiffLineItem;
use pipit_ui::UiAction;

use crate::commands::{Catalog, ClipboardEntry, SearchResult};
use crate::context_actions::{ContextActionSnapshot, HostContextTarget};
use crate::dynamic_query::{DynamicQueryCache, DynamicQueryDebounce};
use crate::frecency::Frecency;
use crate::perf_monitor;
use crate::plugin_packages;
use crate::plugin_runtime;
use crate::scopes;
use crate::search_history;
use crate::settings::AppSettings;

pub(crate) enum SearchBackend {
    Demo(Vec<pipit_ui::LauncherItem>),
    Commands(Box<Catalog>),
}

pub(crate) struct KernelState {
    pub(crate) backend: SearchBackend,
    pub(crate) current_results: Vec<SearchResult>,
    pub(crate) full_results: Vec<SearchResult>,
    pub(crate) scope_registry: scopes::ScopeRegistry,
    pub(crate) active_scope_id: String,
    pub(crate) visible_primary_scope_ids: Vec<String>,
    pub(crate) visible_sub_scope_ids: Vec<String>,
    pub(crate) more_scopes: HashMap<u64, String>,
    pub(crate) source_hints: HashMap<u64, String>,
    pub(crate) action_options: Vec<ActionOption>,
    pub(crate) action_panel: Option<ActionPanelState>,
    pub(crate) query: String,
    pub(crate) active_tool: Option<ToolQueryContext>,
    pub(crate) selected_key: Option<u64>,
    pub(crate) status_hint: String,
    pub(crate) frecency: Frecency,
    pub(crate) search_history: search_history::SearchHistory,
    pub(crate) settings: AppSettings,
    pub(crate) perf: perf_monitor::PerfMonitor,
    pub(crate) hotkey_warning: Option<String>,
    pub(crate) content_generation: Arc<AtomicU64>,
    pub(crate) content_cancel: Arc<AtomicBool>,
    pub(crate) clipboard_entries: Vec<ClipboardEntry>,
    pub(crate) clipboard_sequence: u64,
    pub(crate) clipboard_persist: bool,
    pub(crate) runtime_error: Option<String>,
    pub(crate) active_page: Option<ActivePage>,
    pub(crate) installed_plugins: Vec<plugin_packages::InstalledPlugin>,
    pub(crate) bundled_warning: Option<String>,
    pub(crate) plugin_settings_cache: plugin_packages::PluginSettingsCache,
    pub(crate) plugin_runtime: plugin_runtime::PluginRuntimeManager,
    pub(crate) plugin_service: plugin_runtime::PluginServiceHandle,
    pub(crate) dynamic_plugin_owner: Option<Arc<plugin_packages::InstalledPlugin>>,
    pub(crate) dynamic_plugin_scope_id: String,
    pub(crate) dynamic_plugin_query: String,
    pub(crate) dynamic_plugin_items: Vec<pipit_protocol::rpc::DynamicPluginItem>,
    pub(crate) dynamic_plugin_error: Option<String>,
    pub(crate) plugin_query_generation: u64,
    pub(crate) dynamic_query_debounce: DynamicQueryDebounce,
    pub(crate) dynamic_query_cache: DynamicQueryCache,
    pub(crate) full_results_query: String,
    pub(crate) content_hit_count: usize,
    pub(crate) content_hits: Vec<SearchResult>,
    pub(crate) last_file_refresh: Option<Instant>,
    pub(crate) file_refresh_in_flight: Arc<AtomicBool>,
    pub(crate) volatile_refresh_in_flight: Arc<AtomicBool>,
}

#[derive(Clone, Debug)]
pub(crate) enum ActivePage {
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
pub(crate) struct ActionOption {
    pub(crate) ui: UiAction,
    pub(crate) kind: ActionKind,
}

#[derive(Clone)]
pub(crate) enum ActionKind {
    Primary(crate::commands::Action),
    Secondary(crate::commands::Action),
    Context(Box<ContextActionSnapshot>),
    PageNext,
    PageBack,
}

#[derive(Clone)]
pub(crate) struct ActionPanelState {
    pub(crate) result_key: u64,
    pub(crate) target: Option<HostContextTarget>,
    pub(crate) all_options: Vec<ActionOption>,
    pub(crate) page: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct ToolQueryContext {
    pub(crate) prefix: String,
    pub(crate) label: String,
    pub(crate) previous_query: String,
    pub(crate) previous_scope_id: String,
}
