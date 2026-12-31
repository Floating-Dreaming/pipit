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
use pipit_protocol::view::UiAction;

use crate::commands::{Catalog, ClipboardEntry, SearchResult};
use crate::context_actions::{ContextActionSnapshot, HostContextTarget};
use crate::dynamic_query::{DynamicQueryCache, DynamicQueryDebounce, InlineQueryState};
use crate::frecency::Frecency;
use crate::perf_monitor;
use crate::plugin_packages;
use crate::plugin_runtime;
use crate::scopes;
use crate::search_history;
use crate::settings::AppSettings;

pub enum SearchBackend {
    Demo(Vec<pipit_protocol::view::LauncherItem>),
    Commands(Box<Catalog>),
}

pub struct KernelState {
    pub backend: SearchBackend,
    pub current_results: Vec<SearchResult>,
    pub full_results: Vec<SearchResult>,
    pub scope_registry: scopes::ScopeRegistry,
    pub active_scope_id: String,
    pub visible_primary_scope_ids: Vec<String>,
    pub visible_sub_scope_ids: Vec<String>,
    pub more_scopes: HashMap<u64, String>,
    pub source_hints: HashMap<u64, String>,
    pub action_options: Vec<ActionOption>,
    pub action_panel: Option<ActionPanelState>,
    pub query: String,
    pub active_tool: Option<ToolQueryContext>,
    pub selected_key: Option<u64>,
    pub status_hint: String,
    pub frecency: Frecency,
    pub search_history: search_history::SearchHistory,
    pub settings: AppSettings,
    pub perf: perf_monitor::PerfMonitor,
    pub hotkey_warning: Option<String>,
    pub content_generation: Arc<AtomicU64>,
    pub content_cancel: Arc<AtomicBool>,
    pub clipboard_entries: Vec<ClipboardEntry>,
    pub clipboard_sequence: u64,
    pub clipboard_persist: bool,
    pub runtime_error: Option<String>,
    pub active_page: Option<ActivePage>,
    pub installed_plugins: Vec<plugin_packages::InstalledPlugin>,
    pub bundled_warning: Option<String>,
    pub plugin_settings_cache: plugin_packages::PluginSettingsCache,
    pub plugin_runtime: plugin_runtime::PluginRuntimeManager,
    pub plugin_service: plugin_runtime::PluginServiceHandle,
    pub dynamic_plugin_owner: Option<Arc<plugin_packages::InstalledPlugin>>,
    pub dynamic_plugin_scope_id: String,
    pub dynamic_plugin_query: String,
    pub dynamic_plugin_items: Vec<pipit_protocol::rpc::DynamicPluginItem>,
    pub dynamic_plugin_error: Option<String>,
    pub plugin_query_generation: u64,
    pub dynamic_query_debounce: DynamicQueryDebounce,
    pub dynamic_query_cache: DynamicQueryCache,
    pub inline_query: InlineQueryState,
    pub full_results_query: String,
    /// Scope the cached `full_results` snapshot was computed for. Empty keeps
    /// legacy tests/fixtures that only seed `full_results_query` reusable.
    pub full_results_scope: String,
    pub content_hit_count: usize,
    pub content_hits: Vec<SearchResult>,
    pub last_file_refresh: Option<Instant>,
    pub file_refresh_in_flight: Arc<AtomicBool>,
    pub last_app_refresh: Option<Instant>,
    pub app_refresh_in_flight: Arc<AtomicBool>,
    pub volatile_refresh_in_flight: Arc<AtomicBool>,
}

#[derive(Clone, Debug)]
pub enum ActivePage {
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
pub struct ActionOption {
    pub ui: UiAction,
    pub kind: ActionKind,
}

#[derive(Clone)]
pub enum ActionKind {
    Primary(crate::commands::Action),
    Secondary(crate::commands::Action),
    Context(Box<ContextActionSnapshot>),
    PageNext,
    PageBack,
}

#[derive(Clone)]
pub struct ActionPanelState {
    pub result_key: u64,
    pub target: Option<HostContextTarget>,
    pub all_options: Vec<ActionOption>,
    pub page: usize,
}

#[derive(Clone, Debug)]
pub struct ToolQueryContext {
    pub prefix: String,
    pub label: String,
    pub previous_query: String,
    pub previous_scope_id: String,
}

impl KernelState {
    /// Flushes host-owned state that persists on a debounce window. Called
    /// explicitly on shutdown so deferred writes do not depend on `Drop`
    /// running (for example after `process::exit` or with leaked `Rc`s).
    pub fn flush_debounced_state(&mut self) {
        self.frecency.flush();
    }
}

#[cfg(test)]
#[path = "tests/state.rs"]
mod tests;
