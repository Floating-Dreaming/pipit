//! Session-level scheduling and in-memory caching for dynamic plugin queries.
//!
//! Implements ADR-0049: keyboard edits inside a dynamic plugin scope wait for
//! a single-shot debounce, while explicit entries (opening a scope, switching
//! scopes/languages, refreshes and retries) submit immediately. Successful
//! query results are kept in a bounded in-memory cache that never touches disk.

use std::time::{Duration, Instant};

use pipit_protocol::rpc::DynamicPluginItem;

/// Single-shot debounce delay for dynamic queries triggered by keyboard edits.
pub const DYNAMIC_QUERY_DEBOUNCE: Duration = Duration::from_millis(300);
/// Minimum trimmed query length (in Unicode scalar values) before an unscoped
/// global query targets trusted inline providers. Mirrors the scoped dynamic
/// content-search threshold so a single keystroke never starts plugin workers.
pub const MIN_INLINE_QUERY_CHARS: usize = 2;
/// Maximum number of cached dynamic query results.
pub const DYNAMIC_QUERY_CACHE_MAX_ENTRIES: usize = 8;
/// Maximum total estimated size of all cached dynamic query results (256 KiB).
pub const DYNAMIC_QUERY_CACHE_MAX_BYTES: usize = 256 * 1024;
/// Time-to-live of a cached dynamic query result.
pub const DYNAMIC_QUERY_CACHE_TTL: Duration = Duration::from_secs(60);

/// Fixed bookkeeping overhead charged to every cached entry on top of the
/// UTF-8 byte length of its key strings.
const ENTRY_OVERHEAD_BYTES: usize = 64;
/// Fixed structural overhead charged to every cached item (length prefixes,
/// tags and collection headers not covered by the string byte sums below).
const ITEM_OVERHEAD_BYTES: usize = 64;
/// Fixed structural overhead charged to every dynamic secondary action.
const ACTION_OVERHEAD_BYTES: usize = 32;

/// Deterministic byte estimate for one dynamic plugin item: the UTF-8 byte
/// length of every string field, the detail's `encoded_bytes()`, secondary
/// action string bytes, and fixed structural overhead.
pub fn dynamic_query_item_bytes(item: &DynamicPluginItem) -> usize {
    let secondary = item
        .secondary_actions
        .iter()
        .map(|action| {
            action.label.len()
                + action.action_kind.len()
                + action.action_value.len()
                + action.action_argument.len()
                + ACTION_OVERHEAD_BYTES
        })
        .sum::<usize>();
    item.id.len()
        + item.title.len()
        + item.subtitle.len()
        + item.icon_kind.len()
        + item.action_kind.len()
        + item.action_value.len()
        + item.action_argument.len()
        + ITEM_OVERHEAD_BYTES
        + secondary
        + item
            .detail
            .as_ref()
            .map_or(0, |detail| detail.encoded_bytes())
}

/// Deterministic byte estimate for one cache entry: key string bytes, fixed
/// entry overhead, and the estimated size of every cached item.
pub fn dynamic_query_entry_bytes(key: &DynamicQueryCacheKey, items: &[DynamicPluginItem]) -> usize {
    ENTRY_OVERHEAD_BYTES
        + key.plugin_id.len()
        + key.scope_id.len()
        + key.query.len()
        + items.iter().map(dynamic_query_item_bytes).sum::<usize>()
}

/// Normalized cache key for a dynamic query result. `scope_id` is the raw
/// plugin scope id (the same value carried by `PluginServiceEvent::QueryFinished`
/// and sent to the worker) so lookups and writes always agree.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DynamicQueryCacheKey {
    plugin_id: String,
    scope_id: String,
    query: String,
}

impl DynamicQueryCacheKey {
    pub fn new(
        plugin_id: impl Into<String>,
        scope_id: impl Into<String>,
        query: impl Into<String>,
    ) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            scope_id: scope_id.into(),
            query: query.into(),
        }
    }
}

#[derive(Debug)]
struct DynamicQueryCacheEntry {
    key: DynamicQueryCacheKey,
    items: Vec<DynamicPluginItem>,
    bytes: usize,
    stored_at: Instant,
    last_used: u64,
}

/// Bounded, in-memory, TTL-expiring LRU cache of successful dynamic query
/// results. All time inputs are injected so expiry and eviction are testable
/// without sleeping.
#[derive(Debug, Default)]
pub struct DynamicQueryCache {
    entries: Vec<DynamicQueryCacheEntry>,
    total_bytes: usize,
    clock: u64,
}

impl DynamicQueryCache {
    pub fn new() -> Self {
        Self::default()
    }

    fn purge_expired(&mut self, now: Instant) {
        let mut removed_bytes = 0;
        self.entries.retain(|entry| {
            let expired = now.saturating_duration_since(entry.stored_at) >= DYNAMIC_QUERY_CACHE_TTL;
            if expired {
                removed_bytes += entry.bytes;
            }
            !expired
        });
        self.total_bytes = self.total_bytes.saturating_sub(removed_bytes);
    }

    /// Returns a clone of the cached items when present and unexpired. Expired
    /// entries are removed on lookup; hits refresh recency for LRU eviction.
    pub fn get(
        &mut self,
        key: &DynamicQueryCacheKey,
        now: Instant,
    ) -> Option<Vec<DynamicPluginItem>> {
        self.purge_expired(now);
        let index = self.entries.iter().position(|entry| &entry.key == key)?;
        self.clock = self.clock.wrapping_add(1);
        let last_used = self.clock;
        let entry = &mut self.entries[index];
        entry.last_used = last_used;
        Some(entry.items.clone())
    }

    /// Stores `items` under `key`. Returns `false` when the entry alone exceeds
    /// the byte budget (nothing is cached in that case). Existing entries for
    /// the same key are replaced; least-recently-used entries are evicted until
    /// the entry/count limits hold.
    pub fn insert(
        &mut self,
        key: DynamicQueryCacheKey,
        items: Vec<DynamicPluginItem>,
        now: Instant,
    ) -> bool {
        self.purge_expired(now);
        if let Some(index) = self.entries.iter().position(|entry| entry.key == key) {
            let removed = self.entries.remove(index);
            self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        }
        let bytes = dynamic_query_entry_bytes(&key, &items);
        if bytes > DYNAMIC_QUERY_CACHE_MAX_BYTES {
            return false;
        }
        while !self.entries.is_empty()
            && (self.entries.len() >= DYNAMIC_QUERY_CACHE_MAX_ENTRIES
                || self.total_bytes.saturating_add(bytes) > DYNAMIC_QUERY_CACHE_MAX_BYTES)
        {
            let evict_index = self
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(index, _)| index)
                .expect("non-empty entries");
            let removed = self.entries.remove(evict_index);
            self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        }
        self.clock = self.clock.wrapping_add(1);
        let last_used = self.clock;
        self.entries.push(DynamicQueryCacheEntry {
            key,
            items,
            bytes,
            stored_at: now,
            last_used,
        });
        self.total_bytes += bytes;
        true
    }

    /// Removes the entry stored under `key`, if any, returning whether an
    /// entry was removed. Used by explicit retries so the next query cannot be
    /// satisfied from a stale cache hit.
    pub fn remove(&mut self, key: &DynamicQueryCacheKey) -> bool {
        let Some(index) = self.entries.iter().position(|entry| &entry.key == key) else {
            return false;
        };
        let removed = self.entries.remove(index);
        self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
        true
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
        self.clock = 0;
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(test)]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }
}

/// Whether a dynamic query change came from keyboard editing (debounced) or an
/// explicit navigation/refresh action (submitted immediately).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DynamicQueryMode {
    Immediate,
    Debounced,
    /// Explicit retry: bypass the cache and any matching snapshot, and submit
    /// the query immediately.
    Retry,
}

/// Pure scheduling decision for one dynamic query request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DynamicQueryDecision {
    /// The current dynamic snapshot already matches the request; keep it.
    KeepCurrent,
    /// Serve the request from the session cache without calling the worker.
    UseCache,
    /// Clear the snapshot and schedule a single-shot debounce.
    ScheduleDebounce,
    /// Cancel any pending debounce and submit the query now.
    SubmitNow,
}

/// Decides how a dynamic query request should be satisfied.
///
/// `snapshot_matches` is `true` when the stored dynamic scope/query already
/// equals the request (`cache_miss == false`). `cache_has_result` should only
/// be `true` when a fresh cache lookup for the request succeeded.
pub fn decide_dynamic_query(
    snapshot_matches: bool,
    mode: DynamicQueryMode,
    cache_has_result: bool,
    pending_matches: bool,
) -> DynamicQueryDecision {
    match (mode, snapshot_matches) {
        (DynamicQueryMode::Retry, _) => DynamicQueryDecision::SubmitNow,
        (_, false) if cache_has_result => DynamicQueryDecision::UseCache,
        (DynamicQueryMode::Immediate, false) => DynamicQueryDecision::SubmitNow,
        (DynamicQueryMode::Debounced, false) => DynamicQueryDecision::ScheduleDebounce,
        (DynamicQueryMode::Immediate, true) if pending_matches => DynamicQueryDecision::SubmitNow,
        (_, true) => DynamicQueryDecision::KeepCurrent,
    }
}

/// A normalized dynamic query request: the plugin id, the resolved (manifest
/// qualified) scope id stored in `AppState`, the raw scope id sent to the
/// worker and carried by `PluginServiceEvent::QueryFinished`, and the query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynamicQueryRequest {
    pub plugin_id: String,
    pub resolved_scope_id: String,
    pub raw_scope_id: String,
    pub query: String,
}

impl DynamicQueryRequest {
    pub fn new(
        plugin_id: impl Into<String>,
        resolved_scope_id: impl Into<String>,
        raw_scope_id: impl Into<String>,
        query: impl Into<String>,
    ) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            resolved_scope_id: resolved_scope_id.into(),
            raw_scope_id: raw_scope_id.into(),
            query: query.into(),
        }
    }

    pub fn cache_key(&self) -> DynamicQueryCacheKey {
        DynamicQueryCacheKey::new(
            self.plugin_id.clone(),
            self.raw_scope_id.clone(),
            self.query.clone(),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingDynamicQuery {
    pub token: u64,
    pub request: DynamicQueryRequest,
}

/// Maximum bounded inline-query slot count across all trusted providers.
pub const MAX_INLINE_QUERY_SLOTS: usize = 64;
/// Maximum results accepted per inline scope request.
pub const MAX_INLINE_RESULTS_PER_SCOPE: usize = 20;
/// Maximum inline scopes kept in the cold-start warm-up gate (bounded state).
pub const MAX_INLINE_WARMING_SCOPES: usize = 64;

/// One inline scope target of the current unscoped global query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineQuerySlot {
    pub request: DynamicQueryRequest,
    /// Inline session generation that created this slot; results for a slot
    /// from an older generation are rejected.
    pub generation: u64,
    /// Allocated plugin-service request id while this slot's query is in
    /// flight; cleared when the result/error is accepted or the query changes.
    pub request_id: Option<u64>,
    /// Results accepted from the plugin or restored from the session cache.
    pub items: Vec<DynamicPluginItem>,
    /// True once a cached result or a fresh plugin response was applied.
    pub complete: bool,
}

/// Session state for trusted first-party inline providers answering the
/// current unscoped global query asynchronously. Reset increments `generation`
/// and drops all slots/request ids so stale responses cannot be accepted.
#[derive(Debug, Default)]
pub struct InlineQueryState {
    pub query: String,
    pub generation: u64,
    pub slots: Vec<InlineQuerySlot>,
    /// Inline scopes ("<plugin_id>:<raw_scope_id>") whose cold first scan hit
    /// the query timeout. They stay out of the inline candidate set until that
    /// scope completes one scan or has a cache hit (K6′ fallback). Bounded by
    /// `MAX_INLINE_WARMING_SCOPES` and preserved across `reset()`.
    pub warming_up: std::collections::HashSet<String>,
}

impl InlineQueryState {
    pub fn reset(&mut self) {
        // `warming_up` is intentionally kept: only a completed scan clears it.
        self.generation = self.generation.wrapping_add(1);
        self.query.clear();
        self.slots.clear();
    }

    pub fn is_active(&self) -> bool {
        !self.query.is_empty() || !self.slots.is_empty()
    }

    /// Gates one scope out of inline routing after a cold-start timeout; the
    /// set never grows past `MAX_INLINE_WARMING_SCOPES`.
    pub fn mark_warming_up(&mut self, scope_key: String) {
        if self.warming_up.contains(&scope_key) || self.warming_up.len() < MAX_INLINE_WARMING_SCOPES
        {
            self.warming_up.insert(scope_key);
        }
    }

    pub fn clear_warming_up(&mut self, scope_key: &str) -> bool {
        self.warming_up.remove(scope_key)
    }

    pub fn is_warming_up(&self, scope_key: &str) -> bool {
        self.warming_up.contains(scope_key)
    }
}

/// Tracks the single pending debounced dynamic query. Each schedule issues a
/// fresh token and replaces the previous pending request, so a stale timer
/// callback cannot submit an outdated query.
#[derive(Debug, Default)]
pub struct DynamicQueryDebounce {
    next_token: u64,
    pending: Option<PendingDynamicQuery>,
}

impl DynamicQueryDebounce {
    pub fn schedule(&mut self, request: DynamicQueryRequest) -> u64 {
        self.next_token = self.next_token.wrapping_add(1);
        let token = self.next_token;
        self.pending = Some(PendingDynamicQuery { token, request });
        token
    }

    pub fn cancel(&mut self) -> Option<PendingDynamicQuery> {
        self.pending.take()
    }

    pub fn pending(&self) -> Option<&PendingDynamicQuery> {
        self.pending.as_ref()
    }

    pub fn pending_token(&self) -> Option<u64> {
        self.pending.as_ref().map(|pending| pending.token)
    }

    /// Consumes the pending query only when `token` and `request` still match
    /// the stored pending entry. Otherwise leaves state untouched so a newer
    /// pending query survives stale callbacks.
    pub fn take_if_current(
        &mut self,
        token: u64,
        request: &DynamicQueryRequest,
    ) -> Option<DynamicQueryRequest> {
        let matches = self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.token == token && &pending.request == request);
        if !matches {
            return None;
        }
        self.pending.take().map(|pending| pending.request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, title: &str) -> DynamicPluginItem {
        DynamicPluginItem {
            id: id.to_owned(),
            title: title.to_owned(),
            subtitle: String::new(),
            icon_kind: "text".to_owned(),
            action_kind: "copy_text".to_owned(),
            action_value: title.to_owned(),
            action_argument: String::new(),
            secondary_actions: Vec::new(),
            detail: None,
        }
    }

    fn key(plugin: &str, scope: &str, query: &str) -> DynamicQueryCacheKey {
        DynamicQueryCacheKey::new(plugin, scope, query)
    }

    #[test]
    fn cache_hit_and_miss_are_keyed_by_plugin_scope_and_query() {
        let now = Instant::now();
        let mut cache = DynamicQueryCache::new();
        let base = key("com.pipit.translate", "translate", "hello");
        assert!(cache.get(&base, now).is_none());

        assert!(cache.insert(base.clone(), vec![item("1", "你好")], now));
        assert!(cache.insert(
            key("other.plugin", "translate", "hello"),
            vec![item("2", "A")],
            now
        ));
        assert!(cache.insert(
            key("com.pipit.translate", "to-zh", "hello"),
            vec![item("3", "B")],
            now
        ));
        assert!(cache.insert(
            key("com.pipit.translate", "translate", "bye"),
            vec![item("4", "C")],
            now
        ));
        assert_eq!(cache.len(), 4);

        let hit = cache.get(&base, now).expect("hit");
        assert_eq!(hit, vec![item("1", "你好")]);
        assert_eq!(
            cache
                .get(&key("other.plugin", "translate", "hello"), now)
                .expect("plugin distinguishes key"),
            vec![item("2", "A")]
        );
        assert_eq!(
            cache
                .get(&key("com.pipit.translate", "to-zh", "hello"), now)
                .expect("scope distinguishes key"),
            vec![item("3", "B")]
        );
        assert_eq!(
            cache
                .get(&key("com.pipit.translate", "translate", "bye"), now)
                .expect("query distinguishes key"),
            vec![item("4", "C")]
        );
        assert!(
            cache
                .get(&key("com.pipit.translate", "translate", "missing"), now)
                .is_none()
        );
    }

    #[test]
    fn cache_ttl_expires_on_lookup_without_sleeping() {
        let now = Instant::now();
        let mut cache = DynamicQueryCache::new();
        let entry_key = key("com.pipit.translate", "translate", "hello");
        assert!(cache.insert(entry_key.clone(), vec![item("1", "你好")], now));

        let just_before = now + DYNAMIC_QUERY_CACHE_TTL - Duration::from_millis(1);
        assert!(cache.get(&entry_key, just_before).is_some());
        let expired_at = now + DYNAMIC_QUERY_CACHE_TTL;
        assert!(cache.get(&entry_key, expired_at).is_none());
        assert!(cache.is_empty());
        assert_eq!(cache.total_bytes(), 0);
    }

    #[test]
    fn cache_evicts_least_recently_used_beyond_entry_limit() {
        let now = Instant::now();
        let mut cache = DynamicQueryCache::new();
        for index in 0..DYNAMIC_QUERY_CACHE_MAX_ENTRIES {
            assert!(cache.insert(
                key("p", "s", &format!("q{index}")),
                vec![item("i", "t")],
                now
            ));
        }
        assert_eq!(cache.len(), DYNAMIC_QUERY_CACHE_MAX_ENTRIES);

        // Touch the oldest entry so the second-oldest becomes the LRU victim.
        let touched = key("p", "s", "q0");
        assert!(cache.get(&touched, now).is_some());
        assert!(cache.insert(key("p", "s", "q-new"), vec![item("i", "t")], now));
        assert_eq!(cache.len(), DYNAMIC_QUERY_CACHE_MAX_ENTRIES);
        assert!(cache.get(&touched, now).is_some());
        assert!(cache.get(&key("p", "s", "q1"), now).is_none());
        assert!(cache.get(&key("p", "s", "q-new"), now).is_some());
    }

    #[test]
    fn cache_evicts_oldest_until_total_bytes_budget_holds() {
        let now = Instant::now();
        let mut cache = DynamicQueryCache::new();
        let big = "x".repeat(100 * 1024);
        let mut large_item = item("i", &big);
        large_item.action_value = "v".to_owned();
        for index in 0..2 {
            let entry_key = key("p", "s", &format!("q{index}"));
            assert!(cache.insert(entry_key.clone(), vec![large_item.clone()], now));
            assert!(cache.get(&entry_key, now).is_some());
        }
        assert_eq!(cache.len(), 2);
        assert!(cache.total_bytes() <= DYNAMIC_QUERY_CACHE_MAX_BYTES);

        let third = key("p", "s", "q2");
        assert!(cache.insert(third.clone(), vec![large_item], now));
        assert!(cache.total_bytes() <= DYNAMIC_QUERY_CACHE_MAX_BYTES);
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&key("p", "s", "q0"), now).is_none());
        assert!(cache.get(&key("p", "s", "q1"), now).is_some());
        assert!(cache.get(&third, now).is_some());
    }

    #[test]
    fn oversized_entry_is_not_cached_and_replaces_stale_same_key() {
        let now = Instant::now();
        let mut cache = DynamicQueryCache::new();
        let entry_key = key("p", "s", "q");
        assert!(cache.insert(entry_key.clone(), vec![item("i", "small")], now));
        assert!(cache.get(&entry_key, now).is_some());

        let too_big = "y".repeat(DYNAMIC_QUERY_CACHE_MAX_BYTES);
        assert!(!cache.insert(entry_key.clone(), vec![item("i", &too_big)], now));
        assert!(cache.is_empty());
        assert_eq!(cache.total_bytes(), 0);
        assert!(cache.get(&entry_key, now).is_none());
    }

    #[test]
    fn cache_updates_same_key_clear_and_exposes_bounds() {
        let now = Instant::now();
        let mut cache = DynamicQueryCache::new();
        let entry_key = key("p", "s", "q");
        assert!(cache.insert(entry_key.clone(), vec![item("1", "old")], now));
        let first_bytes = cache.total_bytes();
        let later = now + Duration::from_secs(10);
        assert!(cache.insert(entry_key.clone(), vec![item("22", "newer-title")], later));
        assert_eq!(cache.len(), 1);
        assert_ne!(cache.total_bytes(), first_bytes);
        assert_eq!(
            cache.get(&entry_key, later).expect("updated"),
            vec![item("22", "newer-title")]
        );
        assert!(
            cache
                .get(
                    &entry_key,
                    now + DYNAMIC_QUERY_CACHE_TTL + Duration::from_secs(11)
                )
                .is_none()
        );

        assert!(cache.insert(entry_key, vec![item("3", "x")], now));
        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cache.total_bytes(), 0);
    }

    #[test]
    fn debounced_edits_keep_only_the_last_query() {
        let first = DynamicQueryRequest::new("p", "p:translate", "translate", "h");
        let second = DynamicQueryRequest::new("p", "p:translate", "translate", "he");
        let mut debounce = DynamicQueryDebounce::default();

        let first_token = debounce.schedule(first.clone());
        let second_token = debounce.schedule(second.clone());
        assert_ne!(first_token, second_token);
        assert_eq!(debounce.pending_token(), Some(second_token));

        // Stale timer callback for the first edit must not submit or disturb.
        assert_eq!(debounce.take_if_current(first_token, &first), None);
        assert_eq!(debounce.pending_token(), Some(second_token));
        // Mismatched request under the current token also must not submit.
        assert_eq!(debounce.take_if_current(second_token, &first), None);
        assert_eq!(
            debounce.take_if_current(second_token, &second),
            Some(second.clone())
        );
        assert_eq!(debounce.take_if_current(second_token, &second), None);
        assert!(debounce.pending().is_none());

        let token = debounce.schedule(second.clone());
        assert!(debounce.cancel().is_some());
        assert_eq!(debounce.pending_token(), None);
        assert_eq!(debounce.take_if_current(token, &second), None);
    }

    #[test]
    fn decision_matrix_covers_cache_debounce_immediate_and_wait() {
        use DynamicQueryDecision::*;
        use DynamicQueryMode::*;

        assert_eq!(
            decide_dynamic_query(false, Debounced, false, false),
            ScheduleDebounce
        );
        assert_eq!(
            decide_dynamic_query(false, Debounced, true, false),
            UseCache
        );
        assert_eq!(
            decide_dynamic_query(false, Immediate, false, false),
            SubmitNow
        );
        assert_eq!(
            decide_dynamic_query(false, Immediate, true, false),
            UseCache
        );
        assert_eq!(
            decide_dynamic_query(true, Debounced, false, false),
            KeepCurrent
        );
        assert_eq!(
            decide_dynamic_query(true, Debounced, false, true),
            KeepCurrent
        );
        assert_eq!(
            decide_dynamic_query(true, Immediate, false, false),
            KeepCurrent
        );
        assert_eq!(
            decide_dynamic_query(true, Immediate, false, true),
            SubmitNow
        );
        assert_eq!(
            decide_dynamic_query(true, Immediate, true, false),
            KeepCurrent
        );
    }

    #[test]
    fn entry_byte_estimate_includes_detail_and_action_payloads() {
        use pipit_protocol::detail::{DetailBlock, DynamicActionSpec, DynamicDetail};

        let mut value = item("id", "title");
        let base = dynamic_query_item_bytes(&value);
        value.secondary_actions.push(DynamicActionSpec {
            label: "copy".to_owned(),
            action_kind: "copy_text".to_owned(),
            action_value: "12345".to_owned(),
            action_argument: String::new(),
        });
        let with_action = dynamic_query_item_bytes(&value);
        assert!(with_action > base);

        value.detail = Some(DynamicDetail {
            title: "详情".to_owned(),
            subtitle: String::new(),
            blocks: vec![DetailBlock::Paragraph {
                text: "body".to_owned(),
            }],
            actions: Vec::new(),
        });
        let with_detail = dynamic_query_item_bytes(&value);
        assert_eq!(
            with_detail - with_action,
            value
                .detail
                .as_ref()
                .map_or(0, |detail| detail.encoded_bytes())
        );

        let entry_key = key("p", "s", "q");
        assert_eq!(
            dynamic_query_entry_bytes(&entry_key, std::slice::from_ref(&value)),
            ENTRY_OVERHEAD_BYTES
                + entry_key.plugin_id.len()
                + entry_key.scope_id.len()
                + entry_key.query.len()
                + with_detail
        );
    }

    #[test]
    fn warming_up_is_bounded_and_survives_reset() {
        let mut state = InlineQueryState::default();
        for index in 0..(MAX_INLINE_WARMING_SCOPES + 5) {
            state.mark_warming_up(format!("com.example.p:scope{index}"));
        }
        assert_eq!(state.warming_up.len(), MAX_INLINE_WARMING_SCOPES);
        assert!(state.is_warming_up("com.example.p:scope0"));
        // Re-marking an existing scope never grows the bounded set.
        state.mark_warming_up("com.example.p:scope0".into());
        assert_eq!(state.warming_up.len(), MAX_INLINE_WARMING_SCOPES);

        state.generation = 7;
        state.query = "x".into();
        state.reset();
        assert_eq!(state.generation, 8);
        assert!(!state.is_active());
        assert!(
            state.is_warming_up("com.example.p:scope0"),
            "reset keeps the warm-up gate until a scan completes"
        );
    }

    #[test]
    fn clearing_a_warmup_gate_is_idempotent() {
        let mut state = InlineQueryState::default();
        state.mark_warming_up("p:s".into());
        assert!(state.is_warming_up("p:s"));
        assert!(state.clear_warming_up("p:s"));
        assert!(!state.clear_warming_up("p:s"));
        assert!(!state.is_warming_up("p:s"));
    }
}
