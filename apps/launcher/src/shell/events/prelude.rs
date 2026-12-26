//! Names shared by the per-domain UI event handlers.

pub(crate) use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

pub(crate) use crate::commands::{
    Action, AppEntry, ClipboardEntry, FileEntry, ProcessEntry, SearchResult, WindowEntry,
};
pub(crate) use crate::context_actions::CONTEXT_ACTION_STALE_MESSAGE;
pub(crate) use crate::dynamic_query::DynamicQueryMode;
pub(crate) use crate::kernel::actions::*;
pub(crate) use crate::kernel::clipboard::*;
pub(crate) use crate::kernel::helpers::*;
pub(crate) use crate::kernel::hotkeys::*;
pub(crate) use crate::kernel::navigation::*;
pub(crate) use crate::kernel::plugin_cli::*;
pub(crate) use crate::kernel::plugins::*;
pub(crate) use crate::kernel::query::*;
pub(crate) use crate::kernel::state::{
    ActionKind, ActionPanelState, ActivePage, KernelState, SearchBackend,
};
pub(crate) use crate::quicklinks::QuickLink;
pub(crate) use crate::settings::{DisplayMode, LaunchBehavior};
pub(crate) use crate::shell::adapters::*;
pub(crate) use pipit_platform_windows::{
    HotkeyPlatform, HotkeySpec, hotkey_label, hotkey_modifier_hint,
};
pub(crate) use pipit_protocol::rpc::{DynamicActionOutcome, DynamicPluginItem};
pub(crate) use pipit_ui::{
    ContentHit, FileHit, LauncherHandle, LauncherItem, ProcessHit, UiEvent, WindowHit,
};
pub(crate) use theme::ColorMode;

pub(crate) use crate::AppState;
pub(crate) use crate::benchmark::QueryTiming;
pub(crate) use crate::ime_log::ImeCommitRecord;
pub(crate) use crate::settings;
pub(crate) use crate::{bundled_plugins, content_search, demo_data};
pub(crate) use crate::{file_index, plugin_packages, scopes, session, theme, tray_menu};
