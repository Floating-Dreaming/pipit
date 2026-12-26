use pipit_devtools_core::{calculator, devtools, transform_tools, units};
use pipit_plugin_sdk::{ActionRequest, ActionResponse, PipitPlugin, QueryItem, QueryRequest};

const MAX_RESULT_BYTES: usize = 60 * 1024;

#[derive(Default)]
struct DeveloperToolsPlugin;

impl PipitPlugin for DeveloperToolsPlugin {
    fn query(&mut self, req: QueryRequest) -> Vec<QueryItem> {
        let query = req.query.trim();
        if query.is_empty() {
            return guide_items(&req.scope_id);
        }
        evaluate(&req.scope_id, query)
            .into_iter()
            .filter(|result| result.output.len() <= MAX_RESULT_BYTES)
            .map(|result| {
                let output = result.output;
                QueryItem {
                    id: format!("{}:{}", req.scope_id, result.id),
                    title: output.clone(),
                    subtitle: result.detail,
                    icon_kind: "code".to_owned(),
                    action_kind: "copy_text".to_owned(),
                    action_value: output,
                    action_argument: String::new(),
                    secondary_actions: Vec::new(),
                    detail: None,
                }
            })
            .collect()
    }

    fn execute(&mut self, _req: ActionRequest) -> ActionResponse {
        ActionResponse {
            status: "该工具结果通过回车直接复制，不需要执行外部进程".to_owned(),
            ..ActionResponse::default()
        }
    }
}

struct ToolResult {
    id: &'static str,
    output: String,
    detail: String,
}

fn evaluate(scope_id: &str, query: &str) -> Option<ToolResult> {
    match scope_id {
        "encode" => evaluate_encode(query),
        "generate" => transform_tools::evaluate(query).map(|(output, detail, _)| ToolResult {
            id: "generated",
            output,
            detail,
        }),
        "calculate" => calculator::evaluate(query).map(|calculation| ToolResult {
            id: "calculation",
            output: calculation.value,
            detail: format!("计算结果 · {}", calculation.expression),
        }),
        "convert" => units::convert(query).map(|conversion| ToolResult {
            id: "conversion",
            output: conversion.output,
            detail: conversion.detail,
        }),
        "json" => evaluate_json(query),
        "diff" => evaluate_diff(query),
        _ => None,
    }
}

fn evaluate_encode(query: &str) -> Option<ToolResult> {
    let lower = query.to_ascii_lowercase();
    if lower.starts_with("base64")
        || lower.starts_with("b64")
        || lower.starts_with("unbase64")
        || lower.starts_with("url")
        || lower.starts_with("encodeuri")
        || lower.starts_with("decodeuri")
        || lower.starts_with("hex ")
        || lower.starts_with("unhex ")
    {
        return transform_tools::evaluate(query).map(|(output, detail, _)| ToolResult {
            id: "encoded",
            output,
            detail,
        });
    }
    let encoded = transform_tools::evaluate(&format!("base64 {query}"))?;
    Some(ToolResult {
        id: "encoded",
        output: encoded.0,
        detail: encoded.1,
    })
}

fn evaluate_json(query: &str) -> Option<ToolResult> {
    let (operation, input) = if let Some(rest) = query.strip_prefix("pretty ") {
        ("pretty", rest)
    } else if let Some(rest) = query.strip_prefix("compact ") {
        ("compact", rest)
    } else if let Some(rest) = query.strip_prefix("validate ") {
        ("validate", rest)
    } else {
        ("pretty", query)
    };
    let output = match operation {
        "compact" => devtools::json_format(input, true),
        "validate" => devtools::json_validate(input),
        _ => devtools::json_format(input, false),
    }
    .ok()?;
    Some(ToolResult {
        id: "json",
        output,
        detail: format!("JSON · {operation}"),
    })
}

fn evaluate_diff(query: &str) -> Option<ToolResult> {
    let (left, right) = query.split_once(" || ")?;
    let left = left.replace("\\n", "\n");
    let right = right.replace("\\n", "\n");
    let diff = devtools::diff_text(&left, &right).ok()?;
    Some(ToolResult {
        id: "diff",
        output: diff.text,
        detail: format!("Diff · +{} -{}", diff.added, diff.removed),
    })
}

fn guide_items(scope_id: &str) -> Vec<QueryItem> {
    let guides: &[(&str, &str, &str)] = match scope_id {
        "encode" => &[
            ("base64", "Base64 编码", "输入文本并回车复制结果"),
            ("b64d ", "Base64 解码", "在参数位置粘贴 Base64 字符串"),
            ("urlencode ", "URL 编码", "使用 UTF-8 百分号编码"),
            ("unhex ", "Hex 解码", "解析十六进制字节串"),
        ],
        "generate" => &[
            ("uuid", "生成 UUID v4", "每次回车生成新的随机 UUID"),
            ("ts", "当前 Unix 时间戳", "同时显示 UTC 时间"),
            ("color #ff8800", "颜色格式转换", "显示 HEX、RGB 与 HSL"),
        ],
        "calculate" => &[("1+2*3", "算术计算", "支持括号、幂、百分比与 sqrt/abs")],
        "convert" => &[("10 km to mi", "单位与汇率换算", "本地计算，不发送网络请求")],
        "json" => &[
            ("pretty ", "格式化 JSON", "保留键顺序并缩进"),
            ("compact ", "压缩 JSON", "移除多余空白"),
            ("validate ", "校验 JSON", "报告语法错误位置"),
        ],
        "diff" => &[(
            "old line || new line",
            "生成逐行 Diff",
            "分隔符为两个竖线，使用 \\n 表示换行",
        )],
        _ => return Vec::new(),
    };
    guides
        .iter()
        .map(|(fill, title, subtitle)| QueryItem {
            id: format!("guide:{scope_id}:{fill}"),
            title: (*title).to_owned(),
            subtitle: (*subtitle).to_owned(),
            icon_kind: "code".to_owned(),
            action_kind: "fill_query".to_owned(),
            action_value: (*fill).to_owned(),
            action_argument: String::new(),
            secondary_actions: Vec::new(),
            detail: None,
        })
        .collect()
}

fn main() -> Result<(), String> {
    pipit_plugin_sdk::native::serve_native::<DeveloperToolsPlugin>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_evaluate_without_host_capabilities() {
        assert_eq!(evaluate("encode", "hello").unwrap().output, "aGVsbG8=");
        assert_eq!(evaluate("calculate", "1+2*3").unwrap().output, "7");
        assert!(
            evaluate("convert", "10 km to mi")
                .unwrap()
                .output
                .ends_with("mi")
        );
        assert_eq!(
            evaluate("json", "compact { \"a\": 1 }").unwrap().output,
            "{\"a\":1}"
        );
    }

    #[test]
    fn diff_scope_formats_added_and_removed_lines() {
        let result = evaluate("diff", "old || new").unwrap();
        assert!(result.output.contains("-old"));
        assert!(result.output.contains("+new"));
        assert_eq!(result.detail, "Diff · +1 -1");
    }

    #[test]
    fn empty_query_exposes_fill_query_guides() {
        let items = DeveloperToolsPlugin.query(QueryRequest {
            scope_id: "encode".into(),
            query: String::new(),
            limit: 10,
        });
        assert!(!items.is_empty());
        assert!(items.iter().all(|item| item.action_kind == "fill_query"));
    }
}
