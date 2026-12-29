pub mod engine;

use engine::{calculator, devtools, transform_tools, units};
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
        if req.scope_id == "convert"
            && let Some(guide) = units::currency_guide(query)
        {
            return vec![QueryItem {
                id: "convert:currency-guide".to_owned(),
                title: guide.title,
                subtitle: guide.detail,
                icon_kind: "code".to_owned(),
                action_kind: "fill_query".to_owned(),
                action_value: guide.example,
                action_argument: String::new(),
                secondary_actions: Vec::new(),
                detail: None,
            }];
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
        "generate" => evaluate_generate(query),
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

/// Encode/decode prefixes owned by the `encode` scope. They are matched
/// case-insensitively and may be followed directly by the payload (`b64d `,
/// `base64 `, `urlencode `, `hex ` ...).
fn is_encode_query(query: &str) -> bool {
    let lower = query.to_ascii_lowercase();
    lower.starts_with("base64")
        || lower.starts_with("b64")
        || lower.starts_with("unbase64")
        || lower.starts_with("url")
        || lower.starts_with("encodeuri")
        || lower.starts_with("decodeuri")
        || lower.starts_with("hex ")
        || lower.starts_with("unhex ")
}

fn evaluate_encode(query: &str) -> Option<ToolResult> {
    // The `encode` scope also runs as a global inline provider, so it must
    // only answer explicit encode/decode prefixes instead of base64-encoding
    // every unrelated global query.
    if !is_encode_query(query) {
        return None;
    }
    transform_tools::evaluate(query).map(|(output, detail, _)| ToolResult {
        id: "encoded",
        output,
        detail,
    })
}

fn evaluate_generate(query: &str) -> Option<ToolResult> {
    // The `generate` scope runs as a global inline provider next to `encode`.
    // Encode/decode prefixes belong to `encode` only, otherwise the same
    // answer (`base64 hello`, `b64d ...`, `urlencode ...`, `hex ...`) would be
    // returned from both scopes and appear twice in 全部.
    if is_encode_query(query) {
        return None;
    }
    transform_tools::evaluate(query).map(|(output, detail, _)| ToolResult {
        id: "generated",
        output,
        detail,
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
        "convert" => &[
            (
                "汇率 美元",
                "汇率换算",
                "支持美元/欧元/日元/英镑/港币等，回车填入示例",
            ),
            ("10 km to mi", "单位换算", "本地计算，不发送网络请求"),
        ],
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
        assert_eq!(
            evaluate("encode", "base64 hello").unwrap().output,
            "aGVsbG8="
        );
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
    fn generate_scope_does_not_duplicate_encode_prefix_answers() {
        for query in [
            "base64 hello",
            "b64d aGVsbG8=",
            "urlencode a b",
            "hex hi",
            "unhex 6869",
        ] {
            assert!(
                evaluate("encode", query).is_some(),
                "encode scope must answer {query}"
            );
            assert!(
                evaluate("generate", query).is_none(),
                "generate scope must not duplicate encode answer for {query}"
            );
        }
        assert!(evaluate("generate", "uuid").is_some());
        assert!(evaluate("generate", "ts").is_some());
        assert!(evaluate("generate", "color #ff8800").is_some());
    }

    #[test]
    fn currency_queries_return_fill_query_guide() {
        let items = DeveloperToolsPlugin.query(QueryRequest {
            scope_id: "convert".into(),
            query: "汇率".into(),
            limit: 10,
        });
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].action_kind, "fill_query");
        assert_eq!(items[0].action_value, "100 美元 转 人民币");
        assert!(items[0].title.contains("汇率"));

        let usd = DeveloperToolsPlugin.query(QueryRequest {
            scope_id: "convert".into(),
            query: "美元".into(),
            limit: 10,
        });
        assert_eq!(usd.len(), 1);
        assert!(usd[0].title.contains("美元"));
        assert!(usd[0].subtitle.contains("人民币"));
        assert_eq!(usd[0].action_value, "100 美元 转 人民币");

        // The filled example converts through the regular numeric path.
        assert!(evaluate("convert", &usd[0].action_value).is_some());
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

    #[test]
    fn manifest_scopes_answer_the_same_queries_as_the_shared_engine() {
        let manifest = include_str!("../manifest.pipit");
        let mut plugin = DeveloperToolsPlugin;
        let cases: &[(&str, &str, &str)] = &[
            ("encode", "base64 hello", "aGVsbG8="),
            ("encode", "b64d aGVsbG8=", "hello"),
            ("encode", "urlencode a b", "a%20b"),
            ("encode", "unhex 6869", "hi"),
            ("generate", "ts 0", "1970-01-01 00:00:00 UTC"),
            ("calculate", "1+2*3", "7"),
            ("calculate", "sqrt(9)", "3"),
            ("convert", "1 m in cm", "100 cm"),
            ("convert", "12 in to ft", "1 ft"),
            ("convert", "20°C 转 华氏", "68 °F"),
            ("json", "pretty {\"a\":1}", "{\n  \"a\": 1\n}"),
            ("json", "compact { \"a\": 1 }", "{\"a\":1}"),
        ];
        for (scope, query, expected) in cases {
            assert!(
                manifest.contains(&format!("[scope.{scope}]")),
                "manifest must declare scope {scope}"
            );
            let direct = evaluate(scope, query)
                .unwrap_or_else(|| panic!("{scope}: {query} should evaluate"));
            assert_eq!(&direct.output, expected, "{scope}: {query}");
            let items = plugin.query(QueryRequest {
                scope_id: (*scope).into(),
                query: (*query).into(),
                limit: 10,
            });
            assert_eq!(items.len(), 1, "{scope}: {query}");
            assert_eq!(items[0].id, format!("{scope}:{}", direct.id));
            assert_eq!(items[0].title, *expected);
            assert_eq!(items[0].subtitle, direct.detail);
            assert_eq!(items[0].action_kind, "copy_text");
            assert_eq!(items[0].action_value, *expected);
        }

        for (scope, query, expected_detail) in [
            ("json", "validate {\"a\":1}", "JSON · validate"),
            ("diff", "old || new", "Diff · +1 -1"),
        ] {
            assert!(manifest.contains(&format!("[scope.{scope}]")));
            let direct = evaluate(scope, query).expect("query should evaluate");
            let items = plugin.query(QueryRequest {
                scope_id: scope.into(),
                query: query.into(),
                limit: 10,
            });
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].title, direct.output);
            assert_eq!(items[0].subtitle, expected_detail);
            assert_eq!(items[0].action_value, direct.output);
        }

        // Time- and randomness-dependent generators cannot be compared byte
        // for byte across two calls; check output shape and action wiring.
        for (scope, query, check) in [
            (
                "generate",
                "uuid",
                (|output: &str| output.len() == 36 && output.chars().nth(14) == Some('4'))
                    as fn(&str) -> bool,
            ),
            ("generate", "ts", |output: &str| {
                output
                    .parse::<u64>()
                    .is_ok_and(|seconds| seconds > 1_700_000_000)
            }),
        ] {
            assert!(manifest.contains(&format!("[scope.{scope}]")));
            let direct = evaluate(scope, query).expect("query should evaluate");
            assert!(check(&direct.output), "{scope}: {query}");
            let items = plugin.query(QueryRequest {
                scope_id: scope.into(),
                query: query.into(),
                limit: 10,
            });
            assert_eq!(items.len(), 1);
            assert!(check(&items[0].title), "{scope}: {query}");
            assert_eq!(items[0].subtitle, direct.detail);
            assert_eq!(items[0].action_kind, "copy_text");
            assert_eq!(items[0].action_value, items[0].title);
        }

        if let Some(direct) = evaluate("generate", "color #ff8800") {
            assert!(manifest.contains("[scope.generate]"));
            let items = plugin.query(QueryRequest {
                scope_id: "generate".into(),
                query: "color #ff8800".into(),
                limit: 10,
            });
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].title, direct.output);
            assert_eq!(items[0].subtitle, direct.detail);
            assert_eq!(items[0].action_value, direct.output);
        } else {
            panic!("color #ff8800 should evaluate");
        }
    }
}
