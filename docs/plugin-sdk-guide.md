# Pipit 插件独立开发指南（给开发者与 AI Agent）

本指南说明如何在**完全不修改 Pipit 主仓代码**的前提下，独立开发、校验、打包并安装以下两类插件：

1. **声明式插件 / 主题插件**（`runtime = declarative`）：纯文本或 ZIP `.pipitpkg`，零编译。
2. **动态插件 worker**：使用 `sdk/rust`（`pipit-plugin-sdk`）编译为 `wasm32-unknown-unknown`（强制 capability 沙箱）或受信原生进程（`runtime = native`），均在 Pipit 主进程之外运行，并通过宿主 API 使用声明的能力。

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
├── manifest.pipit        # 必填：PIPIT-PLUGIN-V5 清单（兼容 V4–V1）
├── assets/icon.png       # 可选：≤ 128 KiB PNG（宿主自动规范化为 48×48）
├── plugin.wasm           # runtime = wasm 时必填：≤ 1 MiB WASM 模块
└── native/<target-triple>/plugin[.exe]  # runtime = native 时至少携带一个匹配目标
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
            action_argument: String::new(),
            secondary_actions: Vec::new(),
            detail: None,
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
- **CPU / 内存**：单次调用燃料预算 `50_000_000`；线性内存上限 `16 MiB`；查询超时默认 `2s`（V5 可由 `[plugin] query_timeout_ms` 设为 1000..=8000），动作超时 `5s`。
- **权限门控**（`[permissions]`）：
  - `network`：精确域名或 `*.domain` 白名单，强制阻断 `localhost` / 私网 / 链路本地 / 元数据 IP（防 SSRF）；单响应 ≤ `256 KiB`、超时 `5s`。
  - `storage`：独立 KV 文件（≤ `64` 键、单值 ≤ `4 KiB`、总计 ≤ `256 KiB`）；卸载自动清理。
  - `notify`：每 10 秒最多 5 条通知。
  - `clipboard_write`：单次 ≤ `64 KiB`。
- **禁止行为**：第三方插件不得参与全局 `inline` 搜索：V5 虽可解析 `[scope.<id>] inline = true`，但宿主只对随附受信首方插件（固定 bundled ID、已启用、非声明式）消费该字段，第三方声明在路由与结果接受阶段被忽略；也不得直接访问文件系统、进程或注册表。

## 任务栏 / 菜单栏快捷入口注入（`[tray.<id>]`）

插件可在清单中声明托盘/菜单栏快捷入口，用户可在「设置 → 常规 → 任务栏 / 菜单栏快捷入口」自由开关：

```ini
[tray.open_workbench]
title = 打开研发工作台
action = open_page
value = workbench
default_enabled = true
```

支持的 `action`：`open_url`、`copy_text`、`fill_query`、`open_page`、`notify`（需 `notify = true`）、`plugin_command`（需 `runtime = wasm` 或 `native`）。

## 完整示例

- 声明式 v3 综合示例：[dev-workbench.pipitpkg](../plugins/examples/dev-workbench.pipitpkg)
- WASM 插件模板：[plugins/examples/wasm-hello/](../plugins/examples/wasm-hello/)
- 规范文档：[plugin-package-spec.md](plugin-package-spec.md)
- WIT 契约定义：[pipit-plugin.wit](../wit/pipit-plugin.wit)（当前构建不直接消费）

## 原生 Rust worker 与协议 v3 补充

原生包与 WASM 包共用 `pipit_plugin_sdk::PipitPlugin`，区别只在入口和信任边界：

- WASM：`export_plugin!(MyPlugin)`，编译为 `wasm32`，由 `pipit-plugin-host` 强制隔离并执行 capability。
- 原生：`pipit_plugin_sdk::native::serve_native::<MyPlugin>()`，编译为独立可执行文件，并按目标三元组放入 `native/<target-triple>/plugin`（Windows 为 `plugin.exe`）。宿主仍通过父进程监督、硬超时、熔断和二进制 RPC 管理它，但恶意原生代码可以绕过宿主 API；安装原生包等同授予其“受信程序”地位。

最小 Cargo 配置：

```toml
[package]
name = "my-native-plugin"
version = "0.1.0"
edition = "2024"

[[bin]]
name = "my-native-plugin"
path = "src/main.rs"

[dependencies]
pipit-plugin-sdk = { path = "../../sdk/rust" }
```

入口：

```rust
use pipit_plugin_sdk::{ActionRequest, ActionResponse, PipitPlugin, QueryItem, QueryRequest};

#[derive(Default)]
struct MyPlugin;

impl PipitPlugin for MyPlugin {
    fn query(&mut self, req: QueryRequest) -> Vec<QueryItem> {
        vec![QueryItem {
            id: "demo".into(),
            title: format!("{}: {}", req.scope_id, req.query),
            subtitle: "native worker".into(),
            icon_kind: "code".into(),
            action_kind: "copy_text".into(),
            action_value: req.query,
            action_argument: String::new(),
            secondary_actions: Vec::new(),
            detail: None,
        }]
    }

    fn execute(&mut self, req: ActionRequest) -> ActionResponse {
        ActionResponse {
            status: format!("ran {}", req.command_id),
            ..ActionResponse::default()
        }
    }
}

fn main() -> Result<(), String> {
    pipit_plugin_sdk::native::serve_native::<MyPlugin>()
}
```

manifest 需要 `runtime = native`，并把可执行文件放入匹配当前目标三元组的 `native/<target-triple>/` 后打包：

```ini
PIPIT-PLUGIN-V4
[plugin]
id = com.example.native-demo
name = Native Demo
version = 0.1.0
author = Example
description = Native worker example
runtime = native
host_api = ^2

[permissions]
filesystem_read = ~/.my-agent/sessions
process_spawn = my-agent

[scope.sessions]
label = Agent Sessions
parent = host:tools
```

```bash
cargo build --release --manifest-path ./Cargo.toml
mkdir -p package/native/aarch64-apple-darwin
cp target/release/my-native-plugin package/native/aarch64-apple-darwin/plugin
cp manifest.pipit package/manifest.pipit
pipit plugin pack ./package --out my-native-plugin.pipitpkg
pipit plugin validate my-native-plugin.pipitpkg
pipit plugin install my-native-plugin.pipitpkg
pipit plugin smoke com.example.native-demo sessions --query demo
```

Windows 使用 `native/x86_64-pc-windows-gnu/plugin.exe`（或实际构建使用的 `x86_64-pc-windows-msvc`）；其他 macOS/Linux 目标只需替换目录名为对应的 Rust target triple。旧根目录 `plugin.exe` 布局仍可读取，但新包应使用目标目录。

宿主能力 API：

```rust
use pipit_plugin_sdk::host;

let entries = host::list_files("~/.my-agent/sessions", 4, 500)?;
let prefix = host::read_file(&entries[0].path, 0, 64 * 1024)?;
let database = host::resolve_read_path("~/.local/share/opencode/opencode.db")?;
let host_home = host::resolve_home_path()?;
host::spawn_process(
    "my-agent",
    &["resume".into(), "session-id".into()],
    Some(r"D:\work\project"),
    true,
)?;

let windows = host::list_windows(100)?;
host::control_window(
    windows[0].hwnd,
    &windows[0].title,
    host::WindowAction::Focus,
)?;
host::system_action(host::SystemAction::Settings, Some("ms-settings:display"))?;
```

能力调用规则：

- `filesystem_read` 的路径必须先声明根；API 在根内规范化并限制单次读取/枚举规模。读取会话 JSONL 时应只读有界前缀，不要整文件加载。
- `host::resolve_read_path(path)` 只把已由 `filesystem_read` 覆盖的路径解析为宿主 canonical 路径，不打开文件、不授予额外读取，也不让宿主执行 SQL；`host::resolve_home_path()` 返回宿主与权限根展开共用的 canonical HOME，不新增文件/网络/进程权限。两者先通过 `pipit.host.path_service == "1"` 探测；旧宿主不会收到未知调用，插件应保留自己的旧版回退路径。SQLite 等数据库读取仍由声明了精确路径权限的受信插件 worker 完成，不能借这两个调用绕过 `filesystem_read`。
- `spawn_process` 只接受权限中声明的程序名，不把参数拼成 shell 命令。终端模式由宿主启动 Windows Terminal；IDE 模式通常传项目目录，不能假定可定位到原会话；桌面程序模式只启动应用。
- 用户设置可以切换打开模式或选择已声明的程序，但不能在运行时扩大 `process_spawn` 白名单；需要让用户选择多个候选程序时，必须在 manifest 中预先列出它们。
- 窗口动作必须携带从 `list_windows` 得到的 HWND 与标题 guard；进程结束必须携带 PID 与名称 guard。宿主会再次核对，并对危险动作弹确认框。
- `plugin_command` 的 `execute` 通过 `ActionRequest::argument` 接收查询项的 `action_argument`。原生 SDK 中要用结构化 JSON 反序列化并拒绝命令与参数类型不匹配，不要把该字符串拼进 shell。
- RPC v3 不兼容旧的 `wasm_command` 布尔布局；WASM、原生包与宿主必须一起升级并重新打包。

## 上下文动作（清单 V4 与 SDK `context` 模块）

清单头 `PIPIT-PLUGIN-V4` 允许 `runtime = native` 或 `runtime = wasm` 插件声明静态上下文动作 `[context_action.<id>]`（最多 16 个；`declarative` 会被拒绝）。静态声明不会启动 worker、不会授予额外权限，也不会因本机未安装目标程序而动态隐藏；用户选择动作且宿主重验通过后，宿主才调用插件的 `execute`。

`pipit_plugin_sdk::context` 提供宿主约定的固定 JSON 契约，native 与 WASM 插件通用：

- `ContextActionArgument::decode_json(&req.argument)`：解析宿主传入的 JSON；严格拒绝缺失、未知、重复或类型错误的字段，拒绝尾随内容/逗号、超过 8192 字节的整段输入、`schema_version != 1`、非法 `action_id`/`selection.source`、空或超长字段。
- `ContextActionArgument::encode_json()`：校验并以固定字段顺序输出紧凑 JSON，用于测试或构造参数；`ContextActionArgument::new(...)` 会写入 `schema_version = 1`。
- 字段上限：`action_id` 1–48 字节小写 ASCII（字母/数字/`.`/`-`/`_`）；`target.kind` 为 `file` 或 `folder`；`target.path` 非空且字段上限 4096 字节；`selection.item_key` 非空且最多 256 字节；`selection.source` 1–64 字节小写 ASCII（字母/数字/`.`/`_`/`-`/`:`）。**宿主实际只提供 ≤2048 字节的本地文件/文件夹目标**，因此插件最好按 2048 字节上限再检查 `target.path`。
- `selection` 只是宿主提供的关联元数据。允许路径的唯一来源是 `target.path`；不得从 `selection.item_key`、`selection.source`、结果标题或窗口标题反推路径，也不得持久化 selection 作为权限判断依据。

声明示例：

```ini
PIPIT-PLUGIN-V4
[plugin]
id = com.example.context-tool
name = Context Tool
version = 0.1.0
runtime = native
host_api = ^2

[permissions]
process_spawn = my-tool

[context_action.open_my_tool]
label = Open in My Tool
command = open_from_context
targets = folder
platforms = windows, macos
priority = 70
```

`command` 不需要额外声明为 `[command.<id>]` 搜索命令；执行时它会作为 `ActionRequest.command_id` 传给 worker。最小 native 处理示例：

```rust
use std::path::Path;

use pipit_plugin_sdk::{
    ActionRequest, ActionResponse, PipitPlugin,
    context::{ContextActionArgument, ContextActionTargetKind},
    host,
};

#[derive(Default)]
struct ContextTool;

impl PipitPlugin for ContextTool {
    fn execute(&mut self, req: ActionRequest) -> ActionResponse {
        if req.command_id != "open_from_context" {
            return ActionResponse {
                status: format!("unknown command: {}", req.command_id),
                ..ActionResponse::default()
            };
        }
        let argument = match ContextActionArgument::decode_json(&req.argument) {
            Ok(argument) => argument,
            Err(error) => {
                return ActionResponse {
                    status: format!("invalid context argument: {error}"),
                    ..ActionResponse::default()
                };
            }
        };
        if argument.action_id != "open_my_tool"
            || argument.target.kind != ContextActionTargetKind::Folder
        {
            return ActionResponse {
                status: "unsupported context action or target".into(),
                ..ActionResponse::default()
            };
        }
        let path = &argument.target.path;
        if path.is_empty()
            || path.len() > 2048
            || path.chars().any(char::is_control)
            || path.split(['/', '\\']).any(|part| part == "..")
            || !Path::new(path).is_absolute()
        {
            return ActionResponse {
                status: "invalid context target path".into(),
                ..ActionResponse::default()
            };
        }
        // 只信任宿主提供的 target.path；不要使用 selection.item_key/source 或标题推导路径。
        // 只把路径作为单个 argv 传给白名单程序，不拼 shell。
        match host::spawn_process("my-tool", &[path.clone()], None, false) {
            Ok(()) => ActionResponse {
                status: format!("opened {path}"),
                ..ActionResponse::default()
            },
            Err(error) => ActionResponse {
                status: error,
                ..ActionResponse::default()
            },
        }
    }
}

fn main() -> Result<(), String> {
    pipit_plugin_sdk::native::serve_native::<ContextTool>()
}
```

执行前宿主已重验选中项、目标与插件元数据（清单/版本/名称/权限/动作声明未变化），失效时显示“目标或插件已变化，请重试”且不调用 worker；插件仍必须校验 `action_id` 精确映射、`target.kind` 与 `target.path`，不要因未知 action 回退到其他命令，也不要把目标路径拼进 shell 字符串。宿主与协议细节见 [plugin-package-spec.md](plugin-package-spec.md) 的 V4 增补。

发布前至少验证：`cargo test`、`pipit plugin validate`、隔离安装、`pipit plugin smoke` 查询，以及卸载后的文件清理。任何会锁屏、关机、重启、清空回收站或结束进程的路径都应使用 mock 宿主测试，不用自动化真实触发；上下文动作另需覆盖清单解析、严格 JSON 解码、目标路径上限与执行前重验。

## SDK v4 增补（2026-12-26）

> 本节对应清单 `PIPIT-PLUGIN-V5`、RPC v4 与 WASM ABI v4；完整包格式与上限见 `plugin-package-spec.md` 的「V5 清单增补（2026-12-26）」。旧 V1–V4 插件与旧 SDK v3 二进制继续可用。

### `QueryItem`、动态辅助动作与详情

SDK v4 的 `QueryItem` 在原有字段之后增加：

```rust
pub struct DynamicActionSpec {
    pub label: String,
    pub action_kind: String,
    pub action_value: String,
    pub action_argument: String,
}

pub enum DetailBlock {
    Heading { text: String },
    Paragraph { text: String },
    KeyValue { key: String, value: String, copyable: bool },
    List { title: Option<String>, items: Vec<String> },
    Copyable { label: String, text: String },
    Notice { tone: NoticeTone, text: String }, // info / warning / error
}

pub struct DynamicDetailAction {
    pub spec: DynamicActionSpec,
    pub primary: bool,
}

pub struct DynamicDetail {
    pub title: String,
    pub subtitle: String,
    pub blocks: Vec<DetailBlock>,
    pub actions: Vec<DynamicDetailAction>,
}

pub struct QueryItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub icon_kind: String,
    pub action_kind: String,
    pub action_value: String,
    pub action_argument: String,
    pub secondary_actions: Vec<DynamicActionSpec>, // 最多 6 项
    pub detail: Option<DynamicDetail>,             // 总编码 ≤16 KiB
}
```

- 所有文本块均为纯文本，禁止 HTML、Markdown 链接、图片或任意 UI 树；`DetailBlock` 允许 `heading`/`paragraph`/`key_value`/`list`/`copyable`/`notice`，宿主统一渲染负责滚动、复制与键盘导航。
- 上限：`blocks` ≤24；`detail` 大小按 `encoded_bytes()` 口径（所有文本字段 UTF-8 字节合计，不含线上结构开销）≤16 KiB；`actions` ≤6 且至多 1 个 `primary`；`list` ≤16 项且总文本 ≤4096 字节；`title` ≤256 字节、`subtitle` ≤512 字节；单条查询最多 16 个结果带 detail，所有 detail 的 `encoded_bytes()` 合计 ≤64 KiB。SDK 必须复用协议同款 `encoded_bytes()` 口径，不要自写线上 wire-size 计算。宿主解码器拒绝未知块/动作、超限数量、超长字段、控制字符与尾随字节。
- 块文本字段（heading/paragraph/key_value/list item/copyable text/notice）trim 后必须非空，允许 `\n`/`\t`、拒绝其它控制字符与 NUL；`key_value.key`、`copyable.label` 为单行非空约束；`list.title` 存在时非空（允许 `\n`/`\t`）；`detail.title`/`subtitle` 允许为空。
- 动态动作白名单：`copy_text`、`open_url`（仅安全 http/https）、`notify`、`enter_scope`（`action_value` 必须是同插件清单中的 raw scope id）、`retry_query`、`open_plugin_settings`、`plugin_command`。`label` 单行；`action_value`/`action_argument` 为文本载荷，允许 `\n`/`\t`、拒绝其它控制字符与 NUL；`enter_scope` 的 scope id 单行。未知 kind 在 V5 中拒绝，不要依赖旧的“未知降级为复制”行为。
- 结果行为：带 `detail` 的项，单击（`single_click_open=false` 时双击）打开应用内详情，Enter 执行默认动作；`secondary_actions` 进入 `Ctrl+K`/右键动作面板。无 `detail` 的结果保持既有行为。

示例（V5 翻译结果片段）：

```rust
QueryItem {
    id: "translation".into(),
    title: translation_line.clone(),
    subtitle: format!("{} → {}", source_label, target_label),
    icon_kind: "convert".into(),
    action_kind: "copy_text".into(),
    action_value: full_translation.clone(),
    action_argument: String::new(),
    secondary_actions: vec![
        DynamicActionSpec {
            label: "复制原文".into(),
            action_kind: "copy_text".into(),
            action_value: query.clone(),
            action_argument: String::new(),
        },
        DynamicActionSpec {
            label: "切换为英文".into(),
            action_kind: "enter_scope".into(),
            action_value: "to-en".into(),
            action_argument: String::new(),
        },
    ],
    detail: Some(DynamicDetail {
        title: "翻译".into(),
        subtitle: format!("{} → {}", source_label, target_label),
        blocks: vec![
            DetailBlock::Copyable { label: "原文".into(), text: query.clone() },
            DetailBlock::Copyable { label: "译文".into(), text: full_translation.clone() },
            DetailBlock::KeyValue {
                key: "语种".into(),
                value: format!("{} → {}", source_label, target_label),
                copyable: false,
            },
        ],
        actions: vec![DynamicDetailAction {
            spec: DynamicActionSpec {
                label: "复制译文".into(),
                action_kind: "copy_text".into(),
                action_value: full_translation.clone(),
                action_argument: String::new(),
            },
            primary: true,
        }],
    }),
}
```

### HTTP 能力：带 Content-Type 的表单请求

SDK v4 新增：

```rust
// 发送 POST，自动设置 Content-Type: application/x-www-form-urlencoded
pub fn http_post_form(url: &str, body: &str) -> Result<(u16, Vec<u8>), String>;

// 指定受控 Content-Type；拒绝 CR/LF、超长值与非白名单值
pub fn http_request_with_content_type(
    method: &str,
    url: &str,
    body: &[u8],
    content_type: &str,
) -> Result<(u16, Vec<u8>), String>;
```

- 仍受既有 `[permissions] network` 域名白名单、SSRF 阻断、请求 ≤64 KiB、响应 ≤256 KiB、超时 5 秒与禁止私网地址约束；HTTP 传输不跟随重定向。
- Content-Type 精确白名单（大小写敏感、≤64 字节、无控制字符/CR/LF）：`application/x-www-form-urlencoded`、`application/json`；SDK 与宿主都会在任何网络传输前校验并拒绝非法值。
- 现有 `host::http_get` / `host::http_post` / `host::http_request` 保持原语义与无 Content-Type 行为不变。
- 插件调用有道时应在签名**之后**再对表单字段做 URL 编码，发送到 `https://openapi.youdao.com/api`；不要把签名原文、AppSecret 或请求体写入日志/错误提示。

### V5 清单示例（翻译 scope、来源提示、必填密钥、超时）

```ini
PIPIT-PLUGIN-V5
[plugin]
id = com.pipit.translate
name = 翻译
version = 0.1.0
author = Pipit
description = 使用有道智云在应用内翻译文本；需要用户填写自己的 AppKey 与 AppSecret。
icon = convert
runtime = native
host_api = ^3
query_timeout_ms = 8000

[permissions]
network = openapi.youdao.com
secrets = true

[setting.app_key]
label = 有道智云 AppKey
description = 在 ai.youdao.com 控制台创建应用并绑定文本翻译服务后查看；未配置时显示配置引导。
required = true
placeholder = 填写应用 ID（AppKey）

[setting.app_secret]
label = 有道智云 AppSecret
description = 仅经当前用户系统密钥加密保存，不写入配置文件或回显。
type = secret
required = true
placeholder = 填写应用密钥

[setting.default_target]
label = 默认目标语言
type = select
options = smart, zh-CHS, en, ja, ko, fr, es
default = smart

[scope.translate]
label = 翻译
keywords = fy, fanyi, translate, 翻译
pinned = false
surfaces = suggest
suggest_label = 翻译 “{query}”
suggest_priority = 60
placeholder = 输入要翻译的文本，或切换语种…
```

说明：

- `surfaces = suggest` 只允许写在 `[scope.<id>]`；V5 禁止在 `[command.<id>]` 写 `surfaces`。`suggest_label` 只支持 `{query}`，`suggest_priority` 为 0..=100。
- V5 `[scope.<id>] inline = true|false`（缺省 `false`）只对随附受信首方插件参与全局 `all` 未锁定查询的防抖/缓存/有界异步内联搜索生效；它不是 `surfaces` 的取值（`surfaces = inline` 仍被拒绝）。第三方或未随附插件可解析该字段但宿主忽略；停用/缺失 `required` 设置的插件不查询也不启动 worker。插件 SDK 的 `QueryRequest` 契约不变（仍为 `scope_id` / `query` / `limit`），无需为 inline 增加额外导出或字段。
- `required = true` 只允许用于 `string`/`secret`；缺值时宿主显示配置引导并打开插件设置页，不启动 worker。
- `query_timeout_ms` 范围 1000..=8000，默认 2000；超过 2000 必须同时声明 `[permissions] network`。
- 翻译插件通过静态子 scope 切换语种（示例：根 `translate` + 目标/互译对子 scope，总数 ≤16）；子 scope 不需要 `surfaces`。

### 版本协商（清单 V5 ↔ RPC v4 ↔ ABI v4）

- 清单 V5 是硬门：旧宿主会在清单头阶段拒绝 V5 包。V5 包必须使用 SDK v4；升级顺序为先升级宿主，再安装/更新 V5 包。
- 宿主↔native worker：`manifest_version < 5` 发送 RPC v3，`>= 5` 发送 RPC v4。SDK v4 的 `native::serve_native` 从 Init 帧读取版本并同时支持 3/4，按相同版本回复；旧 SDK v3 worker 继续只接受 v3，可在新宿主运行 V1–V4 包。
- 宿主↔随包 `pipit-plugin-host` 统一使用 RPC v4；WASM guest ABI 由可选导出 `pipit_abi_version()` 探测，返回 `4` 使用 v4 布局（含 `secondary_actions`/`detail`），无导出按 v3 解码兼容旧 WASM 插件。
- `host_api = ^3` 为 V5 兼容元数据；实际能力由清单头与宿主版本决定。`wit/pipit-plugin.wit` 已同步为 `0.2.0` 作为契约文档，但当前构建不直接消费 WIT。
- 源码升级注意：SDK v4 的 `QueryItem` 增加了字段，旧源码中的结构体字面量需补 `secondary_actions: Vec::new()` 与 `detail: None`；旧 SDK v3 已编译的 native/WASM 二进制无需重建即可继续被新宿主加载。

### 错误处理约定（避免误熔断）

- 网络超时、HTTP 非 2xx、响应解析失败与有道业务 `errorCode != 0` 应作为**正常的 `Vec<QueryItem>` 结果**返回（例如一项错误说明，`action_kind = "retry_query"` 或 `open_plugin_settings`），不要返回 `WorkerResponse::Error`/worker 协议错误。只有这样才不会计入连续失败熔断。
- 取消、用户切换 query/scope 或离开 scope 由宿主丢弃过期结果，不计熔断；只有真正 worker 协议错误、崩溃、强杀或超过 `query_timeout_ms` 才按 3 次/30 秒规则熔断。
- 未配置 required 设置时宿主会在调用 worker 前显示配置引导；插件自身在 `query`/`smoke` 路径也应安全返回引导项，不得尝试发起网络请求或读取不存在的密钥。
