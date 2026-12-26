use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use pipit_plugin_sdk::{
    DetailBlock, DynamicActionSpec, DynamicDetail, DynamicDetailAction, MAX_DETAIL_BLOCKS,
    MAX_DETAIL_BYTES, MAX_DETAIL_SUBTITLE_BYTES, MAX_DETAIL_TITLE_BYTES, MAX_DETAIL_VALUE_BYTES,
    MAX_DYNAMIC_ACTION_VALUE_BYTES, NoticeTone, PipitPlugin, QueryItem, QueryRequest, host,
    validate_detail,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

const API_URL: &str = "https://openapi.youdao.com/api";
const MAX_INPUT_CHARS: usize = 5000;
const MAX_PAIR_LABEL_BYTES: usize = 256;
const ICON_KIND: &str = "convert";
const TRANSLATION_ID: &str = "translation";
const ERROR_ID: &str = "translation-error";
const GUIDE_ID: &str = "translation-setup";
const DEFAULT_ERROR_SUBTITLE: &str = "按 Enter 重试或检查设置";
const TOO_LONG_SUBTITLE: &str = "输入超过 5000 字符，请缩短后重试";
const GUIDE_TITLE: &str = "未配置翻译密钥";
const GUIDE_TEXT: &str = "在 设置 → 插件 → 翻译 中填写 AppKey 与 AppSecret";
const PRIMARY_LABEL: &str = "复制译文";
const TRUNCATION_NOTICE: &str = "内容过长，详情已截断；完整译文可按 Enter 复制";
const COPYABLE_LABEL_BYTES: usize = 6;
const MAX_DETAIL_TOTAL_CHUNKS: usize = 20;

const CACHE_MAX_ENTRIES: usize = 16;
const CACHE_TTL_SECS: u64 = 5 * 60;
const CACHE_MAX_BYTES: usize = 256 * 1024;
const CACHE_ENTRY_OVERHEAD: usize = 32;

const SCOPE_SWITCHES: [(&str, &str); 4] = [
    ("切换为英文", "to-en"),
    ("切换为中文", "to-zh"),
    ("切换为日文", "to-ja"),
    ("切换为韩文", "to-ko"),
];

#[derive(Default)]
struct TranslatePlugin;

impl PipitPlugin for TranslatePlugin {
    fn query(&mut self, req: QueryRequest) -> Vec<QueryItem> {
        let settings = TranslateSettings {
            app_key: host::get_setting("app_key").ok().flatten(),
            app_secret: host::get_setting("app_secret").ok().flatten(),
            default_target: host::get_setting("default_target").ok().flatten(),
        };
        handle_query(req, &settings, &HostHttp, unix_now_secs())
    }
}

fn main() -> Result<(), String> {
    pipit_plugin_sdk::native::serve_native::<TranslatePlugin>()
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct TranslateSettings {
    app_key: Option<String>,
    app_secret: Option<String>,
    default_target: Option<String>,
}

trait HttpTransport {
    fn post_form(&self, url: &str, body: &str) -> Result<(u16, Vec<u8>), String>;
}

struct HostHttp;

impl HttpTransport for HostHttp {
    fn post_form(&self, url: &str, body: &str) -> Result<(u16, Vec<u8>), String> {
        host::http_post_form(url, body)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CachedTranslation {
    translation: String,
    pair_label: String,
}

struct CacheEntry {
    query: String,
    from: &'static str,
    to: &'static str,
    inserted_at: u64,
    size: usize,
    value: CachedTranslation,
}

struct TranslationCache {
    entries: Vec<CacheEntry>,
    total_bytes: usize,
}

impl TranslationCache {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            total_bytes: 0,
        }
    }

    fn get(&mut self, query: &str, from: &str, to: &str, now: u64) -> Option<CachedTranslation> {
        self.evict_expired(now);
        self.entries
            .iter()
            .find(|entry| entry.query == query && entry.from == from && entry.to == to)
            .map(|entry| entry.value.clone())
    }

    fn put(
        &mut self,
        query: &str,
        from: &'static str,
        to: &'static str,
        value: CachedTranslation,
        now: u64,
    ) {
        self.evict_expired(now);
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.query == query && entry.from == from && entry.to == to)
        {
            let removed = self.entries.remove(index);
            self.total_bytes -= removed.size;
        }
        let size = entry_size(query, from, to, &value);
        if size > CACHE_MAX_BYTES {
            return;
        }
        while !self.entries.is_empty()
            && (self.entries.len() >= CACHE_MAX_ENTRIES
                || self.total_bytes + size > CACHE_MAX_BYTES)
        {
            let oldest = self
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(index, entry)| (entry.inserted_at, *index))
                .map(|(index, _)| index)
                .unwrap_or(0);
            let removed = self.entries.remove(oldest);
            self.total_bytes -= removed.size;
        }
        if self.entries.len() < CACHE_MAX_ENTRIES && self.total_bytes + size <= CACHE_MAX_BYTES {
            self.entries.push(CacheEntry {
                query: query.to_owned(),
                from,
                to,
                inserted_at: now,
                size,
                value,
            });
            self.total_bytes += size;
        }
    }

    fn evict_expired(&mut self, now: u64) {
        self.entries
            .retain(|entry| now.saturating_sub(entry.inserted_at) < CACHE_TTL_SECS);
        self.total_bytes = self.entries.iter().map(|entry| entry.size).sum();
    }
}

fn entry_size(query: &str, from: &str, to: &str, value: &CachedTranslation) -> usize {
    query.len()
        + from.len()
        + to.len()
        + value.translation.len()
        + value.pair_label.len()
        + CACHE_ENTRY_OVERHEAD
}

fn global_cache() -> &'static Mutex<TranslationCache> {
    static CACHE: OnceLock<Mutex<TranslationCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(TranslationCache::new()))
}

fn handle_query(
    req: QueryRequest,
    settings: &TranslateSettings,
    http: &impl HttpTransport,
    now: u64,
) -> Vec<QueryItem> {
    let mut cache = global_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    query_inner(req, settings, http, now, &mut cache)
}

fn query_inner(
    req: QueryRequest,
    settings: &TranslateSettings,
    http: &impl HttpTransport,
    now: u64,
    cache: &mut TranslationCache,
) -> Vec<QueryItem> {
    let Some((from, to)) = resolve_languages(
        &req.scope_id,
        settings.default_target.as_deref(),
        &req.query,
    ) else {
        return Vec::new();
    };
    let trimmed = req.query.trim();
    if trimmed.is_empty() || req.limit == 0 {
        return Vec::new();
    }
    if trimmed.chars().count() > MAX_INPUT_CHARS {
        return vec![error_result(
            Failure::Business("103".to_owned()),
            TOO_LONG_SUBTITLE,
        )];
    }
    let Some(app_key) = configured_value(settings.app_key.as_deref()) else {
        return vec![guide_item()];
    };
    let Some(app_secret) = configured_value(settings.app_secret.as_deref()) else {
        return vec![guide_item()];
    };
    let original = sanitize_text(trimmed);
    if let Some(hit) = cache.get(trimmed, from, to, now) {
        return vec![success_item(&original, &hit.translation, &hit.pair_label)];
    }
    let salt = next_salt();
    let body = build_form_body(trimmed, from, to, app_key, app_secret, &salt, now);
    let (status, payload) = match http.post_form(API_URL, &body) {
        Ok(response) => response,
        Err(_) => return vec![error_result(Failure::Transport, DEFAULT_ERROR_SUBTITLE)],
    };
    if !(200..300).contains(&status) {
        return vec![error_result(
            Failure::ServiceUnavailable,
            DEFAULT_ERROR_SUBTITLE,
        )];
    }
    match parse_api_response(&payload, from, to) {
        Ok(parsed) => {
            cache.put(trimmed, from, to, parsed.clone(), now);
            vec![success_item(
                &original,
                &parsed.translation,
                &parsed.pair_label,
            )]
        }
        Err(failure) => vec![error_result(failure, DEFAULT_ERROR_SUBTITLE)],
    }
}

fn configured_value(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|trimmed| !trimmed.is_empty())
}

fn resolve_languages(
    scope_id: &str,
    default_target: Option<&str>,
    query: &str,
) -> Option<(&'static str, &'static str)> {
    let fixed = match scope_id {
        "to-zh" => Some(("auto", "zh-CHS")),
        "to-en" => Some(("auto", "en")),
        "to-ja" => Some(("auto", "ja")),
        "to-ko" => Some(("auto", "ko")),
        "to-fr" => Some(("auto", "fr")),
        "to-es" => Some(("auto", "es")),
        "zh-en" => Some(("zh-CHS", "en")),
        "en-zh" => Some(("en", "zh-CHS")),
        "zh-ja" => Some(("zh-CHS", "ja")),
        "ja-zh" => Some(("ja", "zh-CHS")),
        "zh-ko" => Some(("zh-CHS", "ko")),
        "ko-zh" => Some(("ko", "zh-CHS")),
        _ => None,
    };
    if fixed.is_some() {
        return fixed;
    }
    if scope_id != "translate" {
        return None;
    }
    let target = match default_target
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("zh-chs") => "zh-CHS",
        Some("en") => "en",
        Some("ja") => "ja",
        Some("ko") => "ko",
        Some("fr") => "fr",
        Some("es") => "es",
        _ if contains_han(query) => "en",
        _ => "zh-CHS",
    };
    Some(("auto", target))
}

fn contains_han(query: &str) -> bool {
    query.chars().any(|ch| {
        matches!(
            ch as u32,
            0x3400..=0x4DBF
                | 0x4E00..=0x9FFF
                | 0xF900..=0xFAFF
                | 0x20000..=0x2A6DF
                | 0x2A700..=0x2EBEF
                | 0x30000..=0x323AF
        )
    })
}

static SALT_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_salt() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let counter = SALT_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{nanos:x}{counter:x}")
}

fn sign_input(q: &str) -> String {
    let chars: Vec<char> = q.chars().collect();
    if chars.len() <= 20 {
        return q.to_owned();
    }
    let head: String = chars[..10].iter().collect();
    let tail: String = chars[chars.len() - 10..].iter().collect();
    format!("{head}{}{tail}", chars.len())
}

fn hex_sha256(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    out
}

fn compute_sign(q: &str, app_key: &str, app_secret: &str, salt: &str, curtime: u64) -> String {
    let input = sign_input(q);
    let material = format!("{app_key}{input}{salt}{curtime}{app_secret}");
    hex_sha256(material.as_bytes())
}

fn url_encode(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(HEX[usize::from(byte >> 4)] as char);
            out.push(HEX[usize::from(byte & 0x0f)] as char);
        }
    }
    out
}

fn build_form_body(
    q: &str,
    from: &str,
    to: &str,
    app_key: &str,
    app_secret: &str,
    salt: &str,
    curtime: u64,
) -> String {
    let sign = compute_sign(q, app_key, app_secret, salt, curtime);
    format!(
        "q={}&from={}&to={}&appKey={}&salt={}&sign={}&signType=v3&curtime={}",
        url_encode(q),
        url_encode(from),
        url_encode(to),
        url_encode(app_key),
        url_encode(salt),
        url_encode(&sign),
        url_encode(&curtime.to_string()),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Failure {
    Transport,
    ServiceUnavailable,
    Business(String),
}

impl Failure {
    fn category(&self) -> (&'static str, bool) {
        match self {
            Failure::Transport => ("无法连接翻译服务", false),
            Failure::ServiceUnavailable => ("翻译服务暂时不可用", false),
            Failure::Business(code) => match code.as_str() {
                "102" => ("不支持该语种组合", false),
                "103" => ("文本过长", false),
                "108" | "110" | "111" | "112" | "202" | "203" | "205" | "206" | "207" => (
                    "密钥或应用配置有误，请检查 AppKey/AppSecret 与服务绑定",
                    true,
                ),
                "401" => ("账户余额不足", false),
                "411" | "412" => ("请求过于频繁，请稍后重试", false),
                _ => ("翻译服务暂时不可用", false),
            },
        }
    }
}

fn parse_api_response(body: &[u8], from: &str, to: &str) -> Result<CachedTranslation, Failure> {
    let value: Value = serde_json::from_slice(body).map_err(|_| Failure::ServiceUnavailable)?;
    let code = match value.get("errorCode") {
        Some(Value::String(text)) => text.trim().to_owned(),
        Some(Value::Number(number)) => number
            .as_i64()
            .map_or_else(|| number.to_string(), |code| code.to_string()),
        _ => return Err(Failure::ServiceUnavailable),
    };
    if code != "0" {
        return Err(Failure::Business(code));
    }
    let segments = value
        .get("translation")
        .and_then(Value::as_array)
        .ok_or(Failure::ServiceUnavailable)?;
    let mut raw = String::new();
    for (index, segment) in segments.iter().enumerate() {
        let text = segment.as_str().ok_or(Failure::ServiceUnavailable)?;
        if index > 0 {
            raw.push('\n');
        }
        raw.push_str(text);
    }
    let translation = sanitize_text(&raw);
    if translation.trim().is_empty() {
        return Err(Failure::ServiceUnavailable);
    }
    let raw_pair = value.get("l").and_then(Value::as_str);
    let pair_label = language_pair_label(raw_pair, from, to);
    Ok(CachedTranslation {
        translation,
        pair_label,
    })
}

fn language_pair_label(raw_pair: Option<&str>, from: &str, to: &str) -> String {
    let (source, target) = raw_pair
        .and_then(split_language_pair)
        .unwrap_or_else(|| (language_label(from), language_label(to)));
    truncate_display(&format!("{source} → {target}"), MAX_PAIR_LABEL_BYTES)
}

fn split_language_pair(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    let separator = trimmed.find('2')?;
    let source = language_label(&trimmed[..separator]);
    let target = language_label(&trimmed[separator + 1..]);
    if source.is_empty() || target.is_empty() {
        return None;
    }
    Some((source, target))
}

fn language_label(code: &str) -> String {
    let trimmed = code.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "auto" => "自动检测".to_owned(),
        "zh-chs" => "中文".to_owned(),
        "en" => "英语".to_owned(),
        "ja" => "日语".to_owned(),
        "ko" => "韩语".to_owned(),
        "fr" => "法语".to_owned(),
        "es" => "西班牙语".to_owned(),
        _ => truncate_display(&single_line(trimmed), 64),
    }
}

fn single_line(value: &str) -> String {
    value
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn sanitize_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\n');
            }
            '\n' | '\t' => out.push(ch),
            ch if ch.is_control() => out.push(' '),
            ch => out.push(ch),
        }
    }
    out
}

fn floor_char_boundary(text: &str, mut max_bytes: usize) -> usize {
    if max_bytes >= text.len() {
        return text.len();
    }
    while max_bytes > 0 && !text.is_char_boundary(max_bytes) {
        max_bytes -= 1;
    }
    max_bytes
}

fn truncate_payload(text: &str, max_bytes: usize) -> &str {
    &text[..floor_char_boundary(text, max_bytes)]
}

fn truncate_display(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    const ELLIPSIS: &str = "…";
    let limit = max_bytes.saturating_sub(ELLIPSIS.len());
    let cut = floor_char_boundary(text, limit);
    let trimmed = text[..cut].trim_end();
    format!("{trimmed}{ELLIPSIS}")
}

fn action_spec(label: &str, kind: &str, value: &str) -> DynamicActionSpec {
    DynamicActionSpec {
        label: label.to_owned(),
        action_kind: kind.to_owned(),
        action_value: value.to_owned(),
        action_argument: String::new(),
    }
}

fn spec_bytes(spec: &DynamicActionSpec) -> usize {
    spec.label.len() + spec.action_kind.len() + spec.action_value.len() + spec.action_argument.len()
}

fn guide_item() -> QueryItem {
    QueryItem {
        id: GUIDE_ID.to_owned(),
        title: GUIDE_TITLE.to_owned(),
        subtitle: GUIDE_TEXT.to_owned(),
        icon_kind: ICON_KIND.to_owned(),
        action_kind: "copy_text".to_owned(),
        action_value: GUIDE_TEXT.to_owned(),
        action_argument: String::new(),
        secondary_actions: vec![action_spec("打开插件设置", "open_plugin_settings", "")],
        detail: None,
    }
}

fn error_result(failure: Failure, subtitle: &str) -> QueryItem {
    let (category, credential) = failure.category();
    let mut secondary_actions = vec![action_spec("重试", "retry_query", "")];
    if credential {
        secondary_actions.push(action_spec("检查密钥", "open_plugin_settings", ""));
    }
    QueryItem {
        id: ERROR_ID.to_owned(),
        title: truncate_display(&format!("翻译失败：{category}"), 256),
        subtitle: truncate_display(subtitle, 512),
        icon_kind: ICON_KIND.to_owned(),
        action_kind: "retry_query".to_owned(),
        action_value: String::new(),
        action_argument: String::new(),
        secondary_actions,
        detail: None,
    }
}

fn success_item(original: &str, translation: &str, pair_label: &str) -> QueryItem {
    let sanitized_translation = sanitize_text(translation);
    let sanitized_original = sanitize_text(original);
    let translation = truncate_payload(&sanitized_translation, MAX_DYNAMIC_ACTION_VALUE_BYTES);
    let original = truncate_payload(&sanitized_original, MAX_DYNAMIC_ACTION_VALUE_BYTES);
    let pair_label = truncate_display(pair_label, MAX_PAIR_LABEL_BYTES);
    let title = title_line(translation, 256);
    let subtitle = truncate_display(&pair_label, MAX_DETAIL_SUBTITLE_BYTES);
    let mut secondary_actions = Vec::with_capacity(1 + SCOPE_SWITCHES.len());
    secondary_actions.push(action_spec("复制原文", "copy_text", original));
    for (label, scope) in SCOPE_SWITCHES {
        secondary_actions.push(action_spec(label, "enter_scope", scope));
    }
    QueryItem {
        id: TRANSLATION_ID.to_owned(),
        title,
        subtitle,
        icon_kind: ICON_KIND.to_owned(),
        action_kind: "copy_text".to_owned(),
        action_value: translation.to_owned(),
        action_argument: String::new(),
        secondary_actions,
        detail: Some(build_detail(original, translation, &pair_label)),
    }
}

fn title_line(value: &str, max_bytes: usize) -> String {
    let cleaned = single_line(value);
    truncate_display(&cleaned, max_bytes)
}

fn split_chunks(text: &str, max_bytes: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut start = 0usize;
    let mut end = 0usize;
    for ch in text.chars() {
        let ch_len = ch.len_utf8();
        if end > start && end - start + ch_len > max_bytes {
            push_chunk(text, start, end, &mut chunks);
            start = end;
        }
        end += ch_len;
    }
    if end > start {
        push_chunk(text, start, end, &mut chunks);
    }
    chunks
}

fn push_chunk(text: &str, start: usize, end: usize, chunks: &mut Vec<String>) {
    let piece = &text[start..end];
    if !piece.trim().is_empty() {
        chunks.push(piece.to_owned());
    }
}

fn chunks_cost(chunks: &[String]) -> usize {
    chunks
        .iter()
        .map(|chunk| COPYABLE_LABEL_BYTES + chunk.len())
        .sum()
}

fn chunked_cost(text: &str) -> usize {
    chunks_cost(&split_chunks(text, MAX_DETAIL_VALUE_BYTES))
}

fn max_prefix_within(text: &str, budget: usize) -> String {
    if chunked_cost(text) <= budget {
        return text.to_owned();
    }
    let boundaries: Vec<usize> = text
        .char_indices()
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
        .collect();
    let mut low = 0usize;
    let mut high = boundaries.len() - 1;
    while low < high {
        let mid = low + (high - low).div_ceil(2);
        if chunked_cost(&text[..boundaries[mid]]) <= budget {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    text[..boundaries[low]].to_owned()
}

fn allocate_detail_text(
    translation: &str,
    original: &str,
    reserved_bytes: usize,
) -> (String, String, String, bool) {
    let budget = MAX_DETAIL_BYTES.saturating_sub(reserved_bytes);
    let seed_len = translation
        .chars()
        .next()
        .map(char::len_utf8)
        .unwrap_or(0)
        .min(budget);
    let mut primary_value = translation[..seed_len].to_owned();
    let remaining = budget - seed_len;
    let pool_translation = remaining / 2;
    let pool_original = remaining - pool_translation;
    let mut translation_text = max_prefix_within(translation, pool_translation);
    let mut translation_cost = chunked_cost(&translation_text);
    let mut original_text = max_prefix_within(original, pool_original);
    let mut original_cost = chunked_cost(&original_text);
    let mut leftover = remaining.saturating_sub(translation_cost + original_cost);

    if translation_text.len() < translation.len() && leftover > 0 {
        let extended = max_prefix_within(translation, translation_cost + leftover);
        let extended_cost = chunked_cost(&extended);
        leftover -= extended_cost - translation_cost;
        translation_text = extended;
        translation_cost = extended_cost;
    }
    if primary_value.len() < translation.len() && leftover > 0 {
        let rest = &translation[primary_value.len()..];
        let extra = truncate_payload(rest, leftover);
        leftover -= extra.len();
        primary_value.push_str(extra);
    }
    if original_text.len() < original.len() && leftover > 0 {
        let extended = max_prefix_within(original, original_cost + leftover);
        original_cost = chunked_cost(&extended);
        original_text = extended;
    }
    let truncated = translation_text.len() < translation.len()
        || original_text.len() < original.len()
        || primary_value.len() < translation.len();
    debug_assert!(
        reserved_bytes + primary_value.len() + translation_cost + original_cost <= MAX_DETAIL_BYTES
    );
    (translation_text, original_text, primary_value, truncated)
}

fn build_detail(original: &str, translation: &str, pair_label: &str) -> DynamicDetail {
    let pair = truncate_display(pair_label, MAX_PAIR_LABEL_BYTES);
    let title = truncate_display(&format!("翻译 · {pair}"), MAX_DETAIL_TITLE_BYTES);
    let subtitle = truncate_display(&format!("{pair} · 有道翻译"), MAX_DETAIL_SUBTITLE_BYTES);
    let scope_actions: Vec<DynamicDetailAction> = SCOPE_SWITCHES
        .iter()
        .map(|(label, scope)| DynamicDetailAction {
            spec: action_spec(label, "enter_scope", scope),
            primary: false,
        })
        .collect();
    let fixed_bytes = title.len()
        + subtitle.len()
        + "语种".len()
        + pair.len()
        + scope_actions
            .iter()
            .map(|action| spec_bytes(&action.spec))
            .sum::<usize>()
        + PRIMARY_LABEL.len()
        + "copy_text".len();

    let full_translation_chunks = split_chunks(translation, MAX_DETAIL_VALUE_BYTES);
    let full_original_chunks = split_chunks(original, MAX_DETAIL_VALUE_BYTES);
    let full_chunk_count = full_translation_chunks.len() + full_original_chunks.len();
    let full_content_bytes = chunks_cost(&full_translation_chunks)
        + chunks_cost(&full_original_chunks)
        + translation.len();
    let (translation_text, original_text, primary_value, truncated) =
        if fixed_bytes + full_content_bytes <= MAX_DETAIL_BYTES
            && full_chunk_count <= MAX_DETAIL_TOTAL_CHUNKS
        {
            (
                translation.to_owned(),
                original.to_owned(),
                translation.to_owned(),
                false,
            )
        } else {
            allocate_detail_text(translation, original, fixed_bytes + TRUNCATION_NOTICE.len())
        };

    let translation_chunks = split_chunks(&translation_text, MAX_DETAIL_VALUE_BYTES);
    let original_chunks = split_chunks(&original_text, MAX_DETAIL_VALUE_BYTES);
    let mut blocks = Vec::with_capacity(translation_chunks.len() + original_chunks.len() + 2);
    for chunk in &translation_chunks {
        blocks.push(DetailBlock::Copyable {
            label: "译文".to_owned(),
            text: chunk.clone(),
        });
    }
    for chunk in &original_chunks {
        blocks.push(DetailBlock::Copyable {
            label: "原文".to_owned(),
            text: chunk.clone(),
        });
    }
    blocks.push(DetailBlock::KeyValue {
        key: "语种".to_owned(),
        value: pair,
        copyable: false,
    });
    if truncated {
        blocks.push(DetailBlock::Notice {
            tone: NoticeTone::Info,
            text: TRUNCATION_NOTICE.to_owned(),
        });
    }
    debug_assert!(blocks.len() <= MAX_DETAIL_BLOCKS);
    let mut actions = Vec::with_capacity(1 + scope_actions.len());
    actions.push(DynamicDetailAction {
        spec: action_spec(PRIMARY_LABEL, "copy_text", &primary_value),
        primary: true,
    });
    actions.extend(scope_actions);
    let detail = DynamicDetail {
        title,
        subtitle,
        blocks,
        actions,
    };
    debug_assert!(
        validate_detail(&detail).is_ok(),
        "translation detail must satisfy SDK limits: {:?}",
        validate_detail(&detail).err()
    );
    detail
}

#[cfg(test)]
mod tests {
    use super::*;
    use pipit_plugin_sdk::{
        MAX_DETAIL_ACTIONS, MAX_DETAIL_COPYABLE_LABEL_CHARS, MAX_DETAIL_NOTICE_BYTES,
        MAX_DYNAMIC_ACTION_LABEL_CHARS, MAX_DYNAMIC_SECONDARY_ACTIONS, validate_query_items,
    };
    use std::cell::RefCell;

    type MockResponse = Result<(u16, Vec<u8>), String>;

    struct MockHttp {
        calls: RefCell<Vec<(String, String)>>,
        responses: RefCell<Vec<MockResponse>>,
    }

    impl MockHttp {
        fn new(response: MockResponse) -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                responses: RefCell::new(vec![response]),
            }
        }

        fn sequence(responses: Vec<MockResponse>) -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                responses: RefCell::new(responses),
            }
        }

        fn calls(&self) -> Vec<(String, String)> {
            self.calls.borrow().clone()
        }

        fn call_count(&self) -> usize {
            self.calls.borrow().len()
        }
    }

    impl HttpTransport for MockHttp {
        fn post_form(&self, url: &str, body: &str) -> Result<(u16, Vec<u8>), String> {
            self.calls
                .borrow_mut()
                .push((url.to_owned(), body.to_owned()));
            let mut responses = self.responses.borrow_mut();
            if responses.len() > 1 {
                responses.remove(0)
            } else {
                responses
                    .first()
                    .cloned()
                    .unwrap_or_else(|| Err("no mock response".to_owned()))
            }
        }
    }

    fn settings() -> TranslateSettings {
        TranslateSettings {
            app_key: Some("app-key".to_owned()),
            app_secret: Some("app-secret".to_owned()),
            default_target: Some("smart".to_owned()),
        }
    }

    fn request(scope: &str, query: &str) -> QueryRequest {
        QueryRequest {
            scope_id: scope.to_owned(),
            query: query.to_owned(),
            limit: 8,
        }
    }

    fn ok_payload(translation: &[&str], language: Option<&str>) -> Vec<u8> {
        let mut value = serde_json::json!({
            "errorCode": "0",
            "translation": translation,
        });
        if let Some(language) = language {
            value["l"] = Value::String(language.to_owned());
        }
        serde_json::to_vec(&value).unwrap()
    }

    fn ok_response(translation: &[&str], language: Option<&str>) -> MockResponse {
        Ok((200, ok_payload(translation, language)))
    }

    fn form_fields(body: &str) -> Vec<(String, String)> {
        body.split('&')
            .filter_map(|pair| pair.split_once('='))
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect()
    }

    fn form_value(body: &str, key: &str) -> String {
        form_fields(body)
            .into_iter()
            .find(|(field, _)| field == key)
            .map(|(_, value)| value)
            .unwrap_or_else(|| panic!("missing form field {key}"))
    }

    fn assert_item_limits(item: &QueryItem) {
        validate_query_items(std::slice::from_ref(item)).expect("item must satisfy SDK v4 limits");
        assert!(
            item.title.len() <= 256,
            "title too long: {}",
            item.title.len()
        );
        assert!(item.subtitle.len() <= 512);
        assert!(item.action_value.len() <= MAX_DYNAMIC_ACTION_VALUE_BYTES);
        assert!(item.secondary_actions.len() <= MAX_DYNAMIC_SECONDARY_ACTIONS);
        for action in &item.secondary_actions {
            assert!(action.label.chars().count() <= MAX_DYNAMIC_ACTION_LABEL_CHARS);
            assert!(!action.label.chars().any(char::is_control));
            assert_eq!(action.action_argument, "");
        }
        if let Some(detail) = &item.detail {
            validate_detail(detail).expect("detail must satisfy SDK limits");
            assert!(detail.encoded_bytes() <= MAX_DETAIL_BYTES);
            assert!(detail.blocks.len() <= MAX_DETAIL_BLOCKS);
            assert!(detail.actions.len() <= MAX_DETAIL_ACTIONS);
            assert!(
                detail
                    .actions
                    .iter()
                    .filter(|action| action.primary)
                    .count()
                    <= 1
            );
            assert!(detail.title.len() <= MAX_DETAIL_TITLE_BYTES);
            assert!(detail.subtitle.len() <= MAX_DETAIL_SUBTITLE_BYTES);
            for action in &detail.actions {
                assert!(action.spec.label.chars().count() <= MAX_DYNAMIC_ACTION_LABEL_CHARS);
            }
            for block in &detail.blocks {
                match block {
                    DetailBlock::Copyable { label, text } => {
                        assert!(!label.trim().is_empty());
                        assert!(label.chars().count() <= MAX_DETAIL_COPYABLE_LABEL_CHARS);
                        assert!(!text.trim().is_empty());
                        assert!(text.len() <= MAX_DETAIL_VALUE_BYTES);
                    }
                    DetailBlock::KeyValue { key, value, .. } => {
                        assert!(!key.trim().is_empty());
                        assert!(!value.trim().is_empty());
                    }
                    DetailBlock::Notice { text, .. } => {
                        assert!(!text.trim().is_empty());
                        assert!(text.len() <= MAX_DETAIL_NOTICE_BYTES);
                    }
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            hex_sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn sign_input_keeps_short_and_truncates_long_by_chars() {
        assert_eq!(sign_input("hello"), "hello");
        let exactly_twenty = "a".repeat(20);
        assert_eq!(sign_input(&exactly_twenty), exactly_twenty);

        let twenty_one = "abcdefghijklmnopqrstu";
        assert_eq!(sign_input(twenty_one), "abcdefghij21lmnopqrstu");

        let emoji_twenty = "😀".repeat(20);
        assert_eq!(sign_input(&emoji_twenty), emoji_twenty);
        let emoji_twenty_one = "😀".repeat(21);
        let expected = format!("{}{}{}", "😀".repeat(10), 21, "😀".repeat(10));
        assert_eq!(sign_input(&emoji_twenty_one), expected);

        let long_q = "abcdefghij中文测试一二三四五六七八九十尾";
        assert_eq!(sign_input(long_q), "abcdefghij25二三四五六七八九十尾");
    }

    #[test]
    fn signature_matches_fixed_vectors() {
        assert_eq!(
            compute_sign("hello", "testKey", "testSecret", "12345", 1_700_000_000),
            "494cf55ca1ef6084139caf29a3a237d6ea589397a52a134b183b21f9e20cd295"
        );
        let long_q = "abcdefghij中文测试一二三四五六七八九十尾";
        assert_eq!(
            compute_sign(long_q, "ak", "sk", "s1", 42),
            "fce43c8f256c6f1ae33ae4b108581dc19ec787d7d456e0b5036df6bb0a505b7a"
        );
    }

    #[test]
    fn url_encode_keeps_unreserved_and_uppercases_utf8_bytes() {
        assert_eq!(url_encode("Az09-_.~"), "Az09-_.~");
        assert_eq!(url_encode("a b"), "a%20b");
        assert_eq!(url_encode("你好"), "%E4%BD%A0%E5%A5%BD");
        assert_eq!(url_encode("😀"), "%F0%9F%98%80");
        assert_eq!(url_encode("&=+/?%"), "%26%3D%2B%2F%3F%25");
        assert_eq!(url_encode("\n\t"), "%0A%09");
    }

    #[test]
    fn form_body_encodes_q_after_signing_and_never_contains_secret() {
        let body = build_form_body(
            "你好 world&x=1",
            "auto",
            "en",
            "my-key",
            "my-secret",
            "salt-1",
            1_700_000_000,
        );
        assert_eq!(form_value(&body, "q"), url_encode("你好 world&x=1"));
        assert_eq!(form_value(&body, "from"), "auto");
        assert_eq!(form_value(&body, "to"), "en");
        assert_eq!(form_value(&body, "appKey"), "my-key");
        assert_eq!(form_value(&body, "salt"), "salt-1");
        assert_eq!(form_value(&body, "signType"), "v3");
        assert_eq!(form_value(&body, "curtime"), "1700000000");
        let expected = compute_sign(
            "你好 world&x=1",
            "my-key",
            "my-secret",
            "salt-1",
            1_700_000_000,
        );
        assert_eq!(form_value(&body, "sign"), expected);
        assert_eq!(expected.len(), 64);
        assert!(!body.contains("my-secret"));
    }

    #[test]
    fn salts_are_unique_and_non_empty() {
        let first = next_salt();
        let second = next_salt();
        assert!(!first.is_empty());
        assert!(!second.is_empty());
        assert_ne!(first, second);
    }

    #[test]
    fn scope_resolution_covers_every_scope_and_smart_detection() {
        assert_eq!(
            resolve_languages("translate", Some("smart"), "你好"),
            Some(("auto", "en"))
        );
        assert_eq!(
            resolve_languages("translate", Some("smart"), "hello"),
            Some(("auto", "zh-CHS"))
        );
        assert_eq!(
            resolve_languages("translate", None, "hello"),
            Some(("auto", "zh-CHS"))
        );
        assert_eq!(
            resolve_languages("translate", Some("bogus"), "你好"),
            Some(("auto", "en"))
        );
        assert_eq!(
            resolve_languages("translate", Some("ja"), "你好"),
            Some(("auto", "ja"))
        );
        assert_eq!(
            resolve_languages("translate", Some("zh-CHS"), "hello"),
            Some(("auto", "zh-CHS"))
        );
        assert_eq!(
            resolve_languages("translate", Some("FR"), "hello"),
            Some(("auto", "fr"))
        );
        assert_eq!(
            resolve_languages("translate", Some("smart"), "こんにちは"),
            Some(("auto", "zh-CHS"))
        );
        assert_eq!(
            resolve_languages("translate", Some("smart"), "𠀀"),
            Some(("auto", "en"))
        );

        let expected = [
            ("to-zh", ("auto", "zh-CHS")),
            ("to-en", ("auto", "en")),
            ("to-ja", ("auto", "ja")),
            ("to-ko", ("auto", "ko")),
            ("to-fr", ("auto", "fr")),
            ("to-es", ("auto", "es")),
            ("zh-en", ("zh-CHS", "en")),
            ("en-zh", ("en", "zh-CHS")),
            ("zh-ja", ("zh-CHS", "ja")),
            ("ja-zh", ("ja", "zh-CHS")),
            ("zh-ko", ("zh-CHS", "ko")),
            ("ko-zh", ("ko", "zh-CHS")),
        ];
        for (scope, pair) in expected {
            assert_eq!(resolve_languages(scope, Some("fr"), "hello"), Some(pair));
        }
        assert_eq!(resolve_languages("missing", Some("smart"), "hello"), None);
    }

    #[test]
    fn language_pair_labels_map_known_codes_and_keep_unknown() {
        assert_eq!(
            language_pair_label(Some("EN2zh-CHS"), "auto", "en"),
            "英语 → 中文"
        );
        assert_eq!(
            language_pair_label(Some("zh-CHS2en"), "auto", "en"),
            "中文 → 英语"
        );
        assert_eq!(
            language_pair_label(Some("auto2ja"), "auto", "en"),
            "自动检测 → 日语"
        );
        assert_eq!(
            language_pair_label(Some("KO2fr"), "auto", "en"),
            "韩语 → 法语"
        );
        assert_eq!(language_pair_label(Some("xx2yy"), "auto", "en"), "xx → yy");
        assert_eq!(
            language_pair_label(None, "auto", "zh-CHS"),
            "自动检测 → 中文"
        );
        assert_eq!(
            language_pair_label(Some("broken"), "en", "zh-CHS"),
            "英语 → 中文"
        );
        assert_eq!(language_pair_label(Some("2en"), "en", "ja"), "英语 → 日语");
    }

    #[test]
    fn request_uses_signed_form_and_parses_success_result() {
        let mock = MockHttp::new(ok_response(&["你好", "世界"], Some("EN2zh-CHS")));
        let mut cache = TranslationCache::new();
        let items = query_inner(
            request("en-zh", "  hello  "),
            &settings(),
            &mock,
            1_700_000_000,
            &mut cache,
        );
        assert_eq!(mock.call_count(), 1);
        let calls = mock.calls();
        let (url, body) = &calls[0];
        assert_eq!(url, API_URL);
        assert_eq!(form_value(body, "q"), url_encode("hello"));
        assert_eq!(form_value(body, "from"), "en");
        assert_eq!(form_value(body, "to"), "zh-CHS");
        assert_eq!(form_value(body, "appKey"), "app-key");
        assert_eq!(form_value(body, "signType"), "v3");
        assert_eq!(form_value(body, "curtime"), "1700000000");
        let salt = form_value(body, "salt");
        assert!(!salt.is_empty());
        assert_eq!(
            form_value(body, "sign"),
            compute_sign("hello", "app-key", "app-secret", &salt, 1_700_000_000)
        );
        assert!(!body.contains("app-secret"));

        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_item_limits(item);
        assert_eq!(item.id, "translation");
        assert_eq!(item.title, "你好 世界");
        assert_eq!(item.subtitle, "英语 → 中文");
        assert_eq!(item.icon_kind, "convert");
        assert_eq!(item.action_kind, "copy_text");
        assert_eq!(item.action_value, "你好\n世界");
        assert_eq!(item.action_argument, "");
        let labels: Vec<&str> = item
            .secondary_actions
            .iter()
            .map(|action| action.label.as_str())
            .collect();
        assert_eq!(
            labels,
            vec![
                "复制原文",
                "切换为英文",
                "切换为中文",
                "切换为日文",
                "切换为韩文"
            ]
        );
        assert_eq!(item.secondary_actions[0].action_kind, "copy_text");
        assert_eq!(item.secondary_actions[0].action_value, "hello");
        for (action, scope) in item.secondary_actions[1..]
            .iter()
            .zip(["to-en", "to-zh", "to-ja", "to-ko"])
        {
            assert_eq!(action.action_kind, "enter_scope");
            assert_eq!(action.action_value, scope);
        }

        let detail = item.detail.as_ref().expect("success carries detail");
        assert!(detail.title.starts_with("翻译 · 英语 → 中文"));
        assert_eq!(detail.subtitle, "英语 → 中文 · 有道翻译");
        let blocks = &detail.blocks;
        assert!(matches!(
            &blocks[0],
            DetailBlock::Copyable { label, text } if label == "译文" && text == "你好\n世界"
        ));
        assert!(matches!(
            &blocks[1],
            DetailBlock::Copyable { label, text } if label == "原文" && text == "hello"
        ));
        assert!(matches!(
            &blocks[2],
            DetailBlock::KeyValue { key, value, copyable: false } if key == "语种" && value == "英语 → 中文"
        ));
        assert_eq!(detail.actions.len(), 5);
        assert!(detail.actions[0].primary);
        assert_eq!(detail.actions[0].spec.label, "复制译文");
        assert_eq!(detail.actions[0].spec.action_kind, "copy_text");
        assert_eq!(detail.actions[0].spec.action_value, "你好\n世界");
        assert!(detail.actions[1..].iter().all(|action| !action.primary));
        assert!(
            detail.actions[1..]
                .iter()
                .all(|action| action.spec.action_kind == "enter_scope")
        );
    }

    #[test]
    fn parsed_success_accepts_numeric_error_code_and_falls_back_to_requested_languages() {
        let body = br#"{"errorCode":0,"translation":["hello"],"l":"EN2zh-CHS"}"#;
        let parsed = parse_api_response(body, "auto", "zh-CHS").unwrap();
        assert_eq!(parsed.translation, "hello");
        assert_eq!(parsed.pair_label, "英语 → 中文");

        let body = br#"{"errorCode":"0","translation":["hello"]}"#;
        let parsed = parse_api_response(body, "auto", "zh-CHS").unwrap();
        assert_eq!(parsed.pair_label, "自动检测 → 中文");

        let body = br#"{"errorCode":0,"translation":["a","b","c"],"l":"JA2ko"}"#;
        let parsed = parse_api_response(body, "auto", "zh-CHS").unwrap();
        assert_eq!(parsed.translation, "a\nb\nc");
        assert_eq!(parsed.pair_label, "日语 → 韩语");
    }

    #[test]
    fn empty_query_limit_zero_unknown_scope_and_overlong_never_send_http() {
        let mock = MockHttp::new(ok_response(&["never"], Some("en2zh-CHS")));
        let mut cache = TranslationCache::new();
        assert!(
            query_inner(
                request("translate", "   \t\n"),
                &settings(),
                &mock,
                1,
                &mut cache
            )
            .is_empty()
        );
        let mut zero_limit = request("translate", "hello");
        zero_limit.limit = 0;
        assert!(query_inner(zero_limit, &settings(), &mock, 1, &mut cache).is_empty());
        assert!(
            query_inner(
                request("unknown", "hello"),
                &settings(),
                &mock,
                1,
                &mut cache
            )
            .is_empty()
        );
        assert_eq!(mock.call_count(), 0);

        let five_thousand = "你".repeat(5000);
        let items = query_inner(
            request("to-en", &five_thousand),
            &settings(),
            &mock,
            1,
            &mut cache,
        );
        assert_eq!(mock.call_count(), 1);
        assert_item_limits(&items[0]);

        let too_long = "你".repeat(5001);
        let items = query_inner(
            request("to-en", &too_long),
            &settings(),
            &mock,
            1,
            &mut cache,
        );
        assert_eq!(mock.call_count(), 1, "overlong query must not send HTTP");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "翻译失败：文本过长");
        assert_eq!(items[0].subtitle, TOO_LONG_SUBTITLE);
        assert_eq!(items[0].action_kind, "retry_query");
        assert_eq!(items[0].action_value, "");
        assert!(items[0].detail.is_none());
        assert_item_limits(&items[0]);
    }

    #[test]
    fn missing_or_blank_credentials_return_guide_without_network() {
        let mock = MockHttp::new(ok_response(&["never"], None));
        let mut cache = TranslationCache::new();
        let variants = [
            TranslateSettings::default(),
            TranslateSettings {
                app_key: Some("   ".to_owned()),
                app_secret: Some("secret".to_owned()),
                default_target: Some("smart".to_owned()),
            },
            TranslateSettings {
                app_key: Some("key".to_owned()),
                app_secret: Some(String::new()),
                default_target: Some("smart".to_owned()),
            },
            TranslateSettings {
                app_key: None,
                app_secret: None,
                default_target: None,
            },
        ];
        for variant in &variants {
            let items = query_inner(request("translate", "hello"), variant, &mock, 1, &mut cache);
            assert_eq!(mock.call_count(), 0);
            assert_eq!(items.len(), 1);
            let item = &items[0];
            assert_item_limits(item);
            assert_eq!(item.id, "translation-setup");
            assert_eq!(item.title, "未配置翻译密钥");
            assert_eq!(item.subtitle, GUIDE_TEXT);
            assert_eq!(item.icon_kind, "convert");
            assert_eq!(item.action_kind, "copy_text");
            assert_eq!(item.action_value, GUIDE_TEXT);
            assert!(item.detail.is_none());
            assert!(
                !item.title.contains("secret")
                    && !item.subtitle.contains("secret")
                    && !item.action_value.contains("secret")
            );
        }
    }

    #[test]
    fn error_codes_map_to_categories_and_retry_actions() {
        let cases: [(&str, &str, bool); 21] = [
            ("102", "不支持该语种组合", false),
            ("103", "文本过长", false),
            (
                "108",
                "密钥或应用配置有误，请检查 AppKey/AppSecret 与服务绑定",
                true,
            ),
            (
                "110",
                "密钥或应用配置有误，请检查 AppKey/AppSecret 与服务绑定",
                true,
            ),
            (
                "111",
                "密钥或应用配置有误，请检查 AppKey/AppSecret 与服务绑定",
                true,
            ),
            (
                "112",
                "密钥或应用配置有误，请检查 AppKey/AppSecret 与服务绑定",
                true,
            ),
            (
                "202",
                "密钥或应用配置有误，请检查 AppKey/AppSecret 与服务绑定",
                true,
            ),
            (
                "203",
                "密钥或应用配置有误，请检查 AppKey/AppSecret 与服务绑定",
                true,
            ),
            (
                "205",
                "密钥或应用配置有误，请检查 AppKey/AppSecret 与服务绑定",
                true,
            ),
            (
                "206",
                "密钥或应用配置有误，请检查 AppKey/AppSecret 与服务绑定",
                true,
            ),
            (
                "207",
                "密钥或应用配置有误，请检查 AppKey/AppSecret 与服务绑定",
                true,
            ),
            ("401", "账户余额不足", false),
            ("411", "请求过于频繁，请稍后重试", false),
            ("412", "请求过于频繁，请稍后重试", false),
            ("301", "翻译服务暂时不可用", false),
            ("302", "翻译服务暂时不可用", false),
            ("303", "翻译服务暂时不可用", false),
            ("304", "翻译服务暂时不可用", false),
            ("999", "翻译服务暂时不可用", false),
            ("0x", "翻译服务暂时不可用", false),
            ("", "翻译服务暂时不可用", false),
        ];
        for (code, category, credential) in cases {
            let payload = serde_json::json!({ "errorCode": code }).to_string();
            let mock = MockHttp::new(Ok((200, payload.into_bytes())));
            let mut cache = TranslationCache::new();
            let items = query_inner(request("to-en", "hello"), &settings(), &mock, 1, &mut cache);
            assert_eq!(mock.call_count(), 1, "code {code}");
            assert_eq!(items.len(), 1, "code {code}");
            let item = &items[0];
            assert_item_limits(item);
            assert_eq!(item.title, format!("翻译失败：{category}"), "code {code}");
            assert_eq!(item.subtitle, DEFAULT_ERROR_SUBTITLE);
            assert_eq!(item.icon_kind, "convert");
            assert_eq!(item.action_kind, "retry_query");
            assert_eq!(item.action_value, "");
            assert!(item.detail.is_none());
            assert_eq!(item.secondary_actions[0].label, "重试");
            assert_eq!(item.secondary_actions[0].action_kind, "retry_query");
            if credential {
                assert_eq!(item.secondary_actions.len(), 2, "code {code}");
                assert_eq!(item.secondary_actions[1].label, "检查密钥");
                assert_eq!(
                    item.secondary_actions[1].action_kind,
                    "open_plugin_settings"
                );
            } else {
                assert_eq!(item.secondary_actions.len(), 1, "code {code}");
            }
            assert!(!item.title.contains("app-secret"));
        }
    }

    #[test]
    fn transport_http_and_payload_failures_return_normal_retry_items() {
        let cases: Vec<MockResponse> = vec![
            Err("connect timed out".to_owned()),
            Ok((500, br#"{"errorCode":"0","translation":["x"]}"#.to_vec())),
            Ok((403, Vec::new())),
            Ok((200, b"not json".to_vec())),
            Ok((200, br#"{"translation":["missing code"]}"#.to_vec())),
            Ok((200, br#"{"errorCode":"0","translation":[]}"#.to_vec())),
            Ok((200, br#"{"errorCode":"0","translation":["   "]}"#.to_vec())),
            Ok((200, br#"{"errorCode":"0","translation":[1]}"#.to_vec())),
            Ok((200, br#"{"errorCode":"0"}"#.to_vec())),
        ];
        for (index, response) in cases.into_iter().enumerate() {
            let mock = MockHttp::new(response);
            let mut cache = TranslationCache::new();
            let items = query_inner(request("to-en", "hello"), &settings(), &mock, 1, &mut cache);
            assert_eq!(mock.call_count(), 1, "case {index}");
            assert_eq!(items.len(), 1, "case {index}");
            let item = &items[0];
            assert_item_limits(item);
            let expected = if index == 0 {
                "翻译失败：无法连接翻译服务"
            } else {
                "翻译失败：翻译服务暂时不可用"
            };
            assert_eq!(item.title, expected, "case {index}");
            assert_eq!(item.subtitle, DEFAULT_ERROR_SUBTITLE);
            assert_eq!(item.action_kind, "retry_query");
            assert_eq!(item.action_value, "");
            assert!(item.detail.is_none());
            assert_eq!(item.secondary_actions.len(), 1);
            assert_eq!(item.secondary_actions[0].label, "重试");
            assert_eq!(item.secondary_actions[0].action_kind, "retry_query");
        }
    }

    #[test]
    fn title_sanitizes_control_characters_and_truncates_on_utf8_boundary() {
        let long = format!("{}你", "a".repeat(254));
        let title = title_line(&long, 256);
        assert_eq!(title.len(), 256);
        assert!(title.ends_with('…'));
        assert_eq!(title.chars().filter(|ch| *ch == '…').count(), 1);

        let emoji = "😀".repeat(100);
        let title = title_line(&emoji, 256);
        assert!(title.len() <= 256);
        assert!(title.ends_with('…'));
        assert!(title.chars().all(|ch| ch == '😀' || ch == '…'));

        let item = success_item(
            "原文\n第一行",
            "第一行\n第二行\t第三行\r\n第四行",
            "英语 → 中文",
        );
        assert_item_limits(&item);
        assert_eq!(item.title, "第一行 第二行 第三行 第四行");
        assert_eq!(item.action_value, "第一行\n第二行\t第三行\n第四行");
    }

    #[test]
    fn long_translation_truncates_detail_but_keeps_full_copy_in_list_action() {
        let original = "中".repeat(5000);
        let translation = "a".repeat(20_000);
        let item = success_item(&original, &translation, "中文 → 英语");
        assert_item_limits(&item);
        assert_eq!(item.action_value, translation);
        assert!(item.title.len() <= 256);
        assert!(item.title.ends_with('…'));
        let detail = item.detail.as_ref().unwrap();
        assert!(detail.encoded_bytes() <= MAX_DETAIL_BYTES);
        assert!(detail.encoded_bytes() > 0);
        assert!(detail.blocks.iter().any(|block| matches!(
            block,
            DetailBlock::Notice { text, .. } if text == TRUNCATION_NOTICE
        )));
        let primary = &detail.actions[0];
        assert!(primary.primary);
        assert!(!primary.spec.action_value.is_empty());
        assert!(primary.spec.action_value.len() < translation.len());
        assert_eq!(item.secondary_actions[0].action_value, original);
    }

    #[test]
    fn long_translation_action_value_is_truncated_to_protocol_limit() {
        let original = "中".repeat(5000);
        let translation = "译".repeat(30_000);
        let item = success_item(&original, &translation, "中文 → 英语");
        assert_item_limits(&item);
        assert!(item.action_value.len() <= MAX_DYNAMIC_ACTION_VALUE_BYTES);
        assert_eq!(item.action_value.len(), 21_845 * 3);
        assert!(item.action_value.chars().all(|ch| ch == '译'));
        let detail = item.detail.as_ref().unwrap();
        assert!(detail.encoded_bytes() <= MAX_DETAIL_BYTES);
        assert!(detail.blocks.iter().any(|block| matches!(
            block,
            DetailBlock::Notice { text, .. } if text == TRUNCATION_NOTICE
        )));
    }

    #[test]
    fn long_original_and_translation_stay_within_detail_budget_with_chunks() {
        let original = "原".repeat(5000);
        let translation = format!("{}😀{}", "译".repeat(4000), "终".repeat(1000));
        let item = success_item(&original, &translation, "中文 → 英语");
        assert_item_limits(&item);
        assert_eq!(item.secondary_actions[0].action_value, original);
        assert_eq!(item.action_value, translation);
        let detail = item.detail.as_ref().unwrap();
        assert!(detail.encoded_bytes() <= MAX_DETAIL_BYTES);
        assert!(detail.blocks.len() <= MAX_DETAIL_BLOCKS);
        let mut translation_chunks = 0;
        let mut original_chunks = 0;
        for block in &detail.blocks {
            if let DetailBlock::Copyable { label, text } = block {
                assert!(!text.trim().is_empty());
                assert!(text.len() <= MAX_DETAIL_VALUE_BYTES);
                match label.as_str() {
                    "译文" => translation_chunks += 1,
                    "原文" => original_chunks += 1,
                    other => panic!("unexpected copyable label {other}"),
                }
            }
        }
        assert!(translation_chunks >= 1);
        assert!(original_chunks >= 1);
        assert!(detail.blocks.iter().any(|block| matches!(
            block,
            DetailBlock::Notice { text, .. } if text == TRUNCATION_NOTICE
        )));
    }

    #[test]
    fn detail_budget_handles_empty_original_and_large_pair_labels() {
        let detail = build_detail(&"原".repeat(5000), &"译".repeat(5000), &"英".repeat(1000));
        assert!(validate_detail(&detail).is_ok());
        assert!(detail.encoded_bytes() <= MAX_DETAIL_BYTES);
        assert!(detail.title.len() <= MAX_DETAIL_TITLE_BYTES);
        assert!(detail.subtitle.len() <= MAX_DETAIL_SUBTITLE_BYTES);
        assert!(detail.actions.len() <= MAX_DETAIL_ACTIONS);
        assert!(detail.blocks.len() <= MAX_DETAIL_BLOCKS);
    }

    #[test]
    fn cache_hits_by_trimmed_query_and_language_pair_with_five_minute_ttl() {
        let mock = MockHttp::new(ok_response(&["你好"], None));
        let mut cache = TranslationCache::new();
        let first = query_inner(
            request("en-zh", " hello "),
            &settings(),
            &mock,
            1000,
            &mut cache,
        );
        assert_eq!(mock.call_count(), 1);
        let hit = query_inner(
            request("en-zh", "hello"),
            &settings(),
            &mock,
            1299,
            &mut cache,
        );
        assert_eq!(mock.call_count(), 1, "cache hit must not issue HTTP");
        assert_eq!(first[0].action_value, hit[0].action_value);
        assert_eq!(first[0].subtitle, hit[0].subtitle);

        let other_scope = query_inner(
            request("to-zh", "hello"),
            &settings(),
            &mock,
            1299,
            &mut cache,
        );
        assert_eq!(
            mock.call_count(),
            2,
            "different language pair is a separate key"
        );
        assert_eq!(other_scope[0].subtitle, "自动检测 → 中文");

        let expired = query_inner(
            request("en-zh", "hello"),
            &settings(),
            &mock,
            1300,
            &mut cache,
        );
        assert_eq!(mock.call_count(), 3, "entry expires at 300 seconds");
        assert_item_limits(&expired[0]);
    }

    #[test]
    fn cache_does_not_store_errors() {
        let mock = MockHttp::sequence(vec![
            Err("network down".to_owned()),
            ok_response(&["hello"], Some("zh-CHS2en")),
        ]);
        let mut cache = TranslationCache::new();
        let first = query_inner(
            request("zh-en", "你好"),
            &settings(),
            &mock,
            1000,
            &mut cache,
        );
        assert_eq!(first[0].action_kind, "retry_query");
        let second = query_inner(
            request("zh-en", "你好"),
            &settings(),
            &mock,
            1000,
            &mut cache,
        );
        assert_eq!(mock.call_count(), 2);
        assert_eq!(second[0].action_kind, "copy_text");
        assert_eq!(second[0].action_value, "hello");
        let third = query_inner(
            request("zh-en", "你好"),
            &settings(),
            &mock,
            1001,
            &mut cache,
        );
        assert_eq!(mock.call_count(), 2, "successful result is cached");
        assert_eq!(third[0].action_value, "hello");
    }

    #[test]
    fn cache_enforces_ttl_capacity_and_byte_limits() {
        let mut cache = TranslationCache::new();
        let value = |text: &str| CachedTranslation {
            translation: text.to_owned(),
            pair_label: "英语 → 中文".to_owned(),
        };

        cache.put("q", "auto", "en", value("answer"), 10);
        assert!(
            cache
                .get("q", "auto", "en", 10 + CACHE_TTL_SECS - 1)
                .is_some()
        );
        assert!(cache.get("q", "auto", "en", 10 + CACHE_TTL_SECS).is_none());
        assert_eq!(cache.entries.len(), 0);
        assert_eq!(cache.total_bytes, 0);

        let mut cache = TranslationCache::new();
        for index in 0..17 {
            cache.put(&format!("q{index}"), "auto", "en", value("v"), 100);
        }
        assert_eq!(cache.entries.len(), CACHE_MAX_ENTRIES);
        assert!(cache.get("q0", "auto", "en", 100).is_none());
        assert!(cache.get("q1", "auto", "en", 100).is_some());
        assert!(cache.get("q16", "auto", "en", 100).is_some());
        assert!(cache.total_bytes <= CACHE_MAX_BYTES);

        let mut cache = TranslationCache::new();
        let big = "x".repeat(100_000);
        for index in 0..4 {
            cache.put(&format!("big{index}"), "auto", "en", value(&big), 100);
            assert!(cache.total_bytes <= CACHE_MAX_BYTES);
            assert!(cache.entries.len() <= CACHE_MAX_ENTRIES);
        }
        assert_eq!(cache.entries.len(), 2);
        assert!(cache.get("big0", "auto", "en", 100).is_none());
        assert!(cache.get("big1", "auto", "en", 100).is_none());
        assert!(cache.get("big2", "auto", "en", 100).is_some());
        assert!(cache.get("big3", "auto", "en", 100).is_some());

        let mut cache = TranslationCache::new();
        let oversized = "y".repeat(CACHE_MAX_BYTES);
        cache.put("huge", "auto", "en", value(&oversized), 100);
        assert_eq!(cache.entries.len(), 0);
        assert_eq!(cache.total_bytes, 0);
        assert!(cache.get("huge", "auto", "en", 100).is_none());

        let mut cache = TranslationCache::new();
        cache.put("dup", "auto", "en", value("one"), 100);
        cache.put("dup", "auto", "en", value("two"), 200);
        assert_eq!(cache.entries.len(), 1);
        assert_eq!(
            cache.get("dup", "auto", "en", 200).unwrap().translation,
            "two"
        );
        assert!(cache.total_bytes <= CACHE_MAX_BYTES);
    }

    #[test]
    fn handle_query_uses_process_level_cache_with_injected_time() {
        let mock = MockHttp::new(ok_response(
            &["handle global cache probe"],
            Some("en2zh-CHS"),
        ));
        let settings = settings();
        let query = "__pipit_translate_handle_query_global_cache_probe__";
        let first = handle_query(request("en-zh", query), &settings, &mock, 5000);
        assert_item_limits(&first[0]);
        assert_eq!(mock.call_count(), 1);
        let second = handle_query(request("en-zh", query), &settings, &mock, 5001);
        assert_eq!(mock.call_count(), 1);
        assert_eq!(second[0].action_value, "handle global cache probe");
        assert_eq!(second[0].id, "translation");
    }

    #[test]
    fn guide_and_error_items_never_contain_credentials_or_query_text() {
        let mut cache = TranslationCache::new();
        let mock = MockHttp::new(ok_response(&["ok"], None));
        let guide = query_inner(
            request("to-en", "secret query text"),
            &TranslateSettings {
                app_key: Some("top-secret-key".to_owned()),
                app_secret: None,
                default_target: None,
            },
            &mock,
            1,
            &mut cache,
        );
        assert_item_limits(&guide[0]);
        assert!(!guide[0].title.contains("top-secret-key"));
        assert!(!guide[0].subtitle.contains("secret query text"));
        assert!(!guide[0].action_value.contains("top-secret-key"));

        let failing = MockHttp::new(Ok((200, br#"{"errorCode":"108"}"#.to_vec())));
        let error = query_inner(
            request("to-en", "secret query text"),
            &settings(),
            &failing,
            1,
            &mut cache,
        );
        assert_item_limits(&error[0]);
        assert!(!error[0].title.contains("secret query text"));
        assert!(!error[0].subtitle.contains("secret query text"));
        assert!(!error[0].title.contains("app-secret"));
        assert_eq!(error[0].secondary_actions.len(), 2);
    }
}
