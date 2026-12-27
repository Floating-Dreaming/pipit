//! Navigation and activation target resolution for launcher rows.

use std::collections::HashMap;

use super::state::KernelState;
use crate::commands::{Action, SearchResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowActivationTarget {
    SourceHint(String),
    BrowseScope(String),
    Result,
}

pub fn row_activation_target(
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
pub enum SecondaryActivationTarget {
    SourceHint,
    Result(Option<Action>),
}

pub fn secondary_activation_target(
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
pub const DYNAMIC_RESULT_ID_BASE: u64 = u64::MAX - 400;

pub const GUIDANCE_RESULT_ID: u64 = u64::MAX - 5_000;

pub fn dynamic_result_id(index: usize) -> u64 {
    DYNAMIC_RESULT_ID_BASE - index as u64
}

pub fn dynamic_result_index(key: u64) -> Option<usize> {
    const MAX_DYNAMIC_RESULTS: u64 = 1024;
    let offset = DYNAMIC_RESULT_ID_BASE.checked_sub(key)?;
    (offset < MAX_DYNAMIC_RESULTS).then_some(offset as usize)
}

/// Synthetic id range for inline trusted-provider results prepended to global
/// results. Reserved below `DYNAMIC_RESULT_ID_BASE` and above `-100_000`.
pub const INLINE_RESULT_ID_BASE: u64 = u64::MAX - 150_000;
/// Per-slot id stride, larger than the maximum items returned per scope.
pub const INLINE_RESULT_ID_STRIDE: u64 = 32;

pub fn inline_result_id(slot_index: usize, item_index: usize) -> u64 {
    INLINE_RESULT_ID_BASE - (slot_index as u64 * INLINE_RESULT_ID_STRIDE + item_index as u64)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowClickedTarget {
    SourceHint(String),
    BrowseScope(String),
    DynamicDetail,
    ActivateResult,
}

pub fn row_clicked_target(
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

pub fn result_is_dynamic_detail(state: &KernelState, result: &SearchResult) -> bool {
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

#[cfg(test)]
#[path = "tests/navigation.rs"]
mod tests;
