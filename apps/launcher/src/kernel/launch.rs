//! Launch policy resolution: how an app/process launch or file open should
//! behave (focus existing instance vs open new) and which process names to
//! match. Pure policy over settings and current results.

use crate::commands::SearchResult;
use crate::settings::{AppSettings, LaunchBehavior};

pub(crate) fn launch_policy_for_program(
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

pub(crate) fn launch_policy_for_path(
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
