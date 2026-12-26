use pipit_plugin_sdk::{
    ActionRequest, ActionResponse, PipitPlugin, QueryItem, QueryRequest, export_plugin, host,
};

#[derive(Default)]
struct WasmHello;

impl PipitPlugin for WasmHello {
    fn query(&mut self, req: QueryRequest) -> Vec<QueryItem> {
        let count = host::storage_get("visits")
            .ok()
            .flatten()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0)
            + 1;
        let _ = host::storage_set("visits", &count.to_string());

        let text = if req.query.trim().is_empty() {
            "Hello from WASM!".to_owned()
        } else {
            format!("Hello, {}!", req.query.trim())
        };
        vec![QueryItem {
            id: "hello".into(),
            title: text.clone(),
            subtitle: format!("隔离 WASM 插件 · 第 {count} 次调用"),
            icon_kind: "code".into(),
            action_kind: "copy_text".into(),
            action_value: text,
            action_argument: String::new(),
            secondary_actions: Vec::new(),
            detail: None,
        }]
    }

    fn execute(&mut self, req: ActionRequest) -> ActionResponse {
        let arg = if req.argument.trim().is_empty() {
            "world"
        } else {
            req.argument.trim()
        };
        let msg = format!("已执行 {}({arg})", req.command_id);
        let _ = host::notify("WASM Hello", &msg);
        ActionResponse {
            status: msg.clone(),
            copy_text: Some(msg),
            ..Default::default()
        }
    }
}

export_plugin!(WasmHello);
