# Pipit 插件独立开发指南（给开发者与 AI Agent）

本指南说明如何在**完全不修改 Pipit 主仓代码**的前提下，独立开发、校验、打包并安装以下两类插件：

1. **声明式插件 / 主题插件**（`runtime = declarative`）：纯文本或 ZIP `.pipitpkg`，零编译。
2. **动态 WASM 插件**（`runtime = wasm`）：使用 `sdk/rust`（`pipit-plugin-sdk`）编译为 `wasm32-unknown-unknown`，在独立沙箱进程 `pipit-plugin-host` 中运行，通过宿主 Capability Broker 按权限访问网络、KV 存储、通知、剪贴板与设置。

## 快速开始

### 1. 初始化脚手架

```powershell
# 声明式插件目录
pipit plugin init my-plugin

# WASM 动态插件目录
pipit plugin init my-wasm-plugin --wasm
```

### 2. 打包与校验

```powershell
pipit plugin pack my-plugin --out my-plugin.pipitpkg
pipit plugin validate my-plugin.pipitpkg
pipit plugin install my-plugin.pipitpkg
```

ZIP 包根目录结构：

```text
my-plugin/
├── manifest.pipit        # 必填：PIPIT-PLUGIN-V3 清单
├── assets/icon.png       # 可选：≤ 128 KiB PNG（宿主自动规范化为 48×48）
└── plugin.wasm           # runtime = wasm 时必填：≤ 1 MiB WASM 模块
```

## 动态 WASM 插件开发（Rust SDK）

1. 添加依赖（路径或拷贝 `sdk/rust`）：

```toml
[lib]
crate-type = ["cdylib"]

[dependencies]
pipit-plugin-sdk = { path = "path/to/pipit/sdk/rust" }
```

2. 实现 `PipitPlugin` 并导出：

```rust
use pipit_plugin_sdk::{
    ActionRequest, ActionResponse, PipitPlugin, QueryItem, QueryRequest, export_plugin, host,
};

#[derive(Default)]
struct MyPlugin;

impl PipitPlugin for MyPlugin {
    fn query(&mut self, req: QueryRequest) -> Vec<QueryItem> {
        vec![QueryItem {
            id: "greet".into(),
            title: format!("Hello, {}", req.query),
            subtitle: "来自隔离 WASM 插件".into(),
            icon_kind: "code".into(),
            action_kind: "copy_text".into(),
            action_value: format!("Hello, {}", req.query),
        }]
    }

    fn execute(&mut self, req: ActionRequest) -> ActionResponse {
        let _ = host::storage_set("last_arg", &req.argument);
        ActionResponse {
            status: format!("已执行: {}", req.command_id),
            copy_text: Some(req.argument),
            ..Default::default()
        }
    }
}

export_plugin!(MyPlugin);
```

3. 编译为 WASM 并打包：

```powershell
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown
Copy-Item target\wasm32-unknown-unknown\release\my_plugin.wasm my-plugin\plugin.wasm
pipit plugin pack my-plugin --out my-plugin.pipitpkg
pipit plugin install my-plugin.pipitpkg
```

## 安全与限额（宿主强制执行）

- **进程隔离**：每个激活的 WASM 插件独占一个 `pipit-plugin-host` 子进程；空闲 30 秒自动退出，异常连续 3 次触发熔断。
- **CPU / 内存**：单次调用燃料预算 `50_000_000`；线性内存上限 `16 MiB`；查询超时 `2s`，动作超时 `5s`。
- **权限门控**（`[permissions]`）：
  - `network`：精确域名或 `*.domain` 白名单，强制阻断 `localhost` / 私网 / 链路本地 / 元数据 IP（防 SSRF）；单响应 ≤ `256 KiB`、超时 `5s`。
  - `storage`：独立 KV 文件（≤ `64` 键、单值 ≤ `4 KiB`、总计 ≤ `256 KiB`）；卸载自动清理。
  - `notify`：每 10 秒最多 5 条通知。
  - `clipboard_write`：单次 ≤ `64 KiB`。
- **禁止行为**：第三方插件不得声明 `inline` 全局搜索面，不得直接访问文件系统、进程或注册表。

## 任务栏 / 菜单栏快捷入口注入（`[tray.<id>]`）

插件可在清单中声明托盘/菜单栏快捷入口，用户可在「设置 → 常规 → 任务栏 / 菜单栏快捷入口」自由开关：

```ini
[tray.open_workbench]
title = 打开研发工作台
action = open_page
value = workbench
default_enabled = true
```

支持的 `action`：`open_url`、`copy_text`、`fill_query`、`open_page`、`notify`（需 `notify = true`）、`wasm_command`（需 `runtime = wasm`）。

## 完整示例

- 声明式 v3 综合示例：[dev-workbench.pipitpkg](file:///d:/code/pipit/plugins/examples/dev-workbench.pipitpkg)
- WASM 插件模板：[plugins/examples/wasm-hello/](file:///d:/code/pipit/plugins/examples/wasm-hello/)
- 规范文档：[plugin-package-spec.md](file:///d:/code/pipit/docs/plugin-package-spec.md)
- WIT 接口定义：[pipit-plugin.wit](file:///d:/code/pipit/wit/pipit-plugin.wit)
