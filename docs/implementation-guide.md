# Pipit v0.1 实现指南

本文把 `architecture-and-mvp.md` 转化为实现约束。它不是逐行设计稿；当细节未定时，优先保持边界、预算和可测试性，并把最终决策写回文档。

> **实现状态说明（2026-12-26，`main`，v0.9.0 + `pipit-kernel`）**
> 下文保留 v0.1 目标实现约束，不删除目标设计。当前已落地/未落地的差异见 §0 与各节 **【实现状态】** 注记；完整 crate map、端口与存储格式见 `docs/architecture-and-mvp.md` §0，实测见 `docs/status.md`，决策见 `docs/decisions.md`（ADR-0051）。

## 0. 实现状态（2026-12-26，对照当前 `main`）

- **已实现**：Rust workspace（21 个成员）；`crates/ui` 的 Slint 1.19.1 界面与渲染适配（Windows 软件渲染器，macOS 实验性 Skia/WGPU）；`crates/protocol`（`#![forbid(unsafe_code)]`；清单 V1–V5、RPC v3/v4、归档读取、动态详情/动作校验、视图类型、hotkey 与 `hotkey_presentation`）；`crates/catalog`（拼音/搜索文本规范化、frecency）；`crates/kernel`（`pipit-kernel` 宿主域逻辑，经 `KernelHost` 与 `ActionEffects` 两个端口隔离 OS/视图）；`crates/capability-broker`；`crates/plugin-supervisor`；`crates/platform-api`、`crates/platform`（显式白名单门面）、`crates/platform-windows`、`crates/platform-macos`（以及 Linux 显式未支持回退）；`crates/processes`、`crates/system-settings`、`crates/devtools-core`；`workers/plugin-host`（`wasmi 2.0.6`，原始二进制 ABI v3/v4）；`sdk/rust`（SDK v4，无宿主/运行时内部依赖）；`plugins/first-party/*` 首方原生插件包；`plugins/examples/*` 声明式与 wasm-hello 示例；基准采样（`apps/launcher/src/benchmark.rs`、`windows_metrics.rs`）。
- **目标未实现 / 与设计不同**：`crates/storage` 与 SQLite WAL `metadata.db`、迁移、对象存储（当前用配置文件/TSV/二进制文件）；Wasmtime + WebAssembly Component Model + WIT 生成与绑定（当前 wasmi + 原始 ABI，`wit/pipit-plugin.wit` 仅契约文档）；`workers/builtin-*`、`plugins/builtin/*`、`tools/xtask`；插件包签名/发布者密钥/开发模式警告；`scheduler` 与通用 `ui` 能力、结构化插件存储（当前仅 KV）；插件提交的完整 View 组件树（当前仅声明式 list/detail 页面 + 动态纯文本详情块）；Windows Job Object 与 96/128 MB 主机进程限制；50 MB 存储配额。详见 `docs/architecture-and-mvp.md` §0。
- **技术形态差异**：插件运行时是 `wasmi` 原始二进制 ABI（v4 当前，兼容 v3；guest 可选 `pipit_abi_version()` 探测），宿主↔native worker 按清单版本协商 RPC v3（V1–V4）/v4（V5）；清单是行式文本 `PIPIT-PLUGIN-V5`（不是 TOML）；宿主持久化为同步文件读写（无 SQLite、无独立持久化线程；`rusqlite` 仅由 `agent-sessions`/`ide-projects` 首方 worker 读取上游数据库）。

## 1. 实现顺序

不要同时铺开所有 crate。按以下垂直顺序推进：

1. Cargo Workspace 与最小 Slint 窗口。
2. `protocol` 的 Frame/Event 与 `kernel` 的内存查询状态机。
3. 热目录、应用 Provider、计算器 Provider。
4. 来源提示、作用域和返回。
5. Windows 热键、面板焦点、后台应用枚举。
6. 剪贴板原生插件和持久化。
7. WASM 插件主机与 DevKit。
8. 故障注入、基准和打包。

每个阶段必须有可运行程序和可测指标，不用空壳模块表示“架构已经完成”。

**【实现状态】** 这是目标推进顺序的历史约束。当前 1–7 阶段已有可运行实现（workspace、Slint 窗口、协议/kernel 查询、热目录/应用/计算器、作用域/来源提示、Windows 平台适配、剪贴板、WASM 宿主与示例、首方原生插件），8 阶段的打包/基准/隔离验证已部分落地（脚本、CLI、基准、故障/隔离测试）；签名、完整 DevKit 金丝雀与 `crates/storage` 未实现。

## 2. 依赖方向

以下第一块为 v1.0 目标依赖方向（含未创建的 `storage`、Wasmtime/WIT 与 `plugins/builtin/*`）；第二块为当前 `main` 真实依赖。

```text
apps/launcher
  -> ui
  -> kernel
  -> platform
  -> plugin-supervisor
  -> storage

ui              -> kernel public view models
kernel          -> catalog, protocol, storage traits, capability traits
catalog         -> protocol, storage traits
platform          -> platform-api; Windows/macOS adapter selected by target
platform-windows -> protocol, platform-api, capability traits
platform-macos   -> protocol, platform-api, macOS host services
plugin-supervisor -> protocol, capability-broker client, storage
worker/plugin-host -> protocol wire, Wasmtime, WIT guest bindings
sdk/rust         -> WIT guest bindings
plugins/builtin/* -> SDK or internal provider traits
```

**当前真实依赖方向（`main`）：**

```text
apps/launcher（pipit）
  -> pipit-kernel, pipit-ui, pipit-platform, pipit-protocol, pipit-processes,
     pipit-system-settings, pipit-devtools-core（以及 slint、arboard、pinyin、qrcode）

pipit-kernel -> pipit-protocol, pipit-catalog, pipit-capability-broker,
                pipit-plugin-supervisor, pipit-processes, pipit-system-settings,
                pipit-devtools-core
pipit-ui -> pipit-protocol, pipit-platform, slint, raw-window-handle
pipit-platform -> pipit-platform-api, pipit-protocol
  cfg(windows) -> pipit-platform-windows；cfg(macos) -> pipit-platform-macos
  其余目标 -> platform/src/linux.rs（标准路径可用，桌面能力显式报未支持）
pipit-plugin-supervisor -> pipit-protocol, pipit-capability-broker
pipit-catalog -> pinyin
pipit-protocol -> miniz_oxide
workers/plugin-host -> pipit-protocol, wasmi
sdk/rust -> 无外部依赖（零宿主/运行时内部类型）
plugins/first-party/agent-sessions、ide-projects -> pipit-plugin-sdk, rusqlite（只读上游数据库）, serde/serde_json
plugins/first-party/developer-tools -> pipit-plugin-sdk, pipit-devtools-core
plugins/first-party/system-tools -> pipit-plugin-sdk, pipit-system-settings, serde/serde_json
plugins/first-party/translate -> pipit-plugin-sdk, serde_json, sha2
crates/processes、crates/system-settings、crates/devtools-core -> 无外部 crate 依赖（共享纯数据/求值器）
```

当前没有 `crates/storage`；持久化路径经 `KernelHost`（路径、密钥、原子写入）与 `capability-broker`（插件 KV）落到平台适配 crate。`pipit-kernel` 不依赖 `slint`/`pipit-ui`/`pipit-platform*`/`apps/launcher`；`pipit-protocol`、`pipit-capability-broker`、`pipit-plugin-supervisor`、`pipit-platform` 已声明 `#![forbid(unsafe_code)]`。`sdk/rust` 不暴露 wasmi、Host 进程内部类型或主程序内核类型。

禁止依赖（目标约束，部分由 Cargo/`#![forbid(unsafe_code)]` 强制）：

- `kernel`、`catalog`、`protocol`、`storage` 依赖 Slint、Winit 或平台窗口类型。
- `sdk/rust` 暴露 Wasmtime、Host 进程内部类型或主程序内核类型。
- 插件直接依赖具体平台适配器（`platform-windows` / `platform-macos`）或 `storage` 的内部实现。
- `ui` 直接查询 SQLite、启动 Worker 或决定 Provider 排序。

只创建实际使用的 crate。当前产品入口依赖统一的 `platform`，具体系统适配器放在独立 crate；新增操作系统时不得在启动器或 UI 中直接选择实现。

## 3. 核心数据契约

具体类型名可以调整，语义不能丢失。

### 3.1 查询和 Frame

```rust
struct QueryRequest {
    session_id: u64,
    generation: u64,
    text: String,
    scope: Option<ProviderId>,
}

struct SearchFrame {
    session_id: u64,
    generation: u64,
    text: String,
    scope: Option<ProviderDescriptor>,
    sections: Vec<ResultSection>,
    selected_key: Option<ResultKey>,
    status: FrameStatus,
}

struct ResultSection {
    id: SectionId,
    title: Option<String>,
    source: ResultSource,
    items: Vec<ResultItem>,
    status: SectionStatus,
}

struct ResultItem {
    key: ResultKey,
    title: String,
    subtitle: Option<String>,
    icon: IconRef,
    badges: Vec<Badge>,
    default_action: Option<ActionRef>,
    actions: Vec<ActionRef>,
    preview: Option<PreviewRef>,
}
```

约束：

- `generation` 在每次输入、进入作用域或返回全局时递增。
- UI 只渲染 Frame；选择、分区和当前意图由 Kernel 持有。
- Frame 只包含可见和缓冲需要的字符串，不包含整个候选集合。
- 原地流式更新通过新的不可变 Frame 或明确的 diff 提交，不在 UI 线程同步等待 Provider。
- 字符串和 ID 在热循环中复用；候选匹配阶段不逐项克隆标题。

**【实现状态】** 上面的字段名是目标示意，不是当前代码类型的逐字签名。当前视图契约在 `crates/protocol/src/view.rs`（`LauncherItem`、`LauncherPage`、`IconImage`、`SettingsSnapshot`/`SettingsUiSnapshot` 等），kernel 状态与查询在 `crates/kernel/src/kernel/state.rs`、`query.rs`；动态查询请求（`DynamicQueryRequest`）与防抖/缓存常量在 `crates/kernel/src/dynamic_query.rs`。generation/request ID 取消、丢弃旧结果与过期响应校验已实现（插件 RPC 响应按 generation 校验，会话缓存仅内存）。

### 3.2 UI 事件

Core 接收语义事件，不接收平台扫描码：

```rust
enum UiEvent {
    TextCommitted(String),
    SelectDelta(i32),
    SelectKey(ResultKey),
    InvokeDefault,
    InvokeAction(ActionId),
    OpenActions,
    Back,
    Dismiss,
    ViewEvent { view_id: u64, event: ViewEvent },
    FocusLost,
}
```

中文 IME 的 preedit 由 UI/平台文本输入上下文管理。只有提交后的文本更新核心查询；需要搜索拼音组合串时由输入法提交结果决定，不能把原始按键序列当普通文本处理。

**【实现状态】** 实际 `UiEvent` 定义在 `crates/ui/src/lib.rs`（`LauncherWindow` 的 Slint 回调映射），由 `apps/launcher/src/shell/events/` 分发到各域 handler；它包含 `QueryEdited`、`RowSelected`、`RowActivated`、`PageAction`、`ScopeSelected`、`PluginQueryFinished`、`Settings*` 等具体事件，不是上面目标枚举的逐字实现。IME 的 preedit/提交由系统输入法与 Slint 文本输入处理，kernel 只接收提交后的查询文本；另外 `apps/launcher/src/ime_log.rs` 提供可选的 IME 诊断日志。

### 3.3 Provider 描述

```rust
struct ProviderDescriptor {
    id: ProviderId,
    plugin_id: PluginId,
    title: String,
    description: Option<String>,
    icon: IconRef,
    keywords: Vec<String>,
    surfaces: SurfaceSet,
    input_hint: Option<String>,
    priority_class: PriorityClass,
}

struct SurfaceSet {
    suggest: bool,
    scoped: bool,
    inline_trusted: bool,
}
```

- 第三方插件的 `inline_trusted` 必须由安装器强制为 false。
- 同一 Provider 可以同时拥有 `suggest` 和 `scoped`。
- 关键词冲突由宿主决定：保留词优先、已绑定用户快捷键其次、先安装者最后；设置页必须允许改绑。
- `priority_class` 只影响受限槽位，不允许插件指定任意高分覆盖精确匹配。

**【实现状态】** 当前没有 `ProviderDescriptor`/`SurfaceSet` 结构体；插件侧由清单 `[scope.<id>]`（V5）或旧 command 的 `surfaces` 表达入口，`PluginSurface` 只含 `suggest`、`scoped`（V5 scope 仅接受 `suggest` 且拒绝 `inline`；V1–V4 command 的旧 `inline` 可解析但宿主不消费）。`inline` 不向第三方开放，全局搜索只查宿主热目录与受信任即时求值器。内置来源是 `crates/kernel/src/plugins.rs` 的 `BuiltinPluginId` 描述符。`priority_class` 的独立字段/槽位模型未落地；来源提示按 `suggest_priority`（V5）与静态清单顺序/启用状态生成。

### 3.4 动作和 View

- 动作分为即时宿主动作和插件 RPC 动作。
- 覆盖文件、删除记录、执行脚本、关机等破坏性动作必须声明 confirmation。
- 一个动作同一时刻只有一个活跃实例；重复调用返回当前状态或拒绝。
- View 顶层必须带 `view_id`、`revision` 和返回栈语义。
- 插件提交新 revision 时，宿主丢弃旧 revision；不能乱序应用。

MVP 组件：

| 组件 | 必要字段 |
|---|---|
| List | items、selection、empty state |
| Grid | items、selection、empty state |
| Detail | title、metadata、markdown/code/image sections |
| Form | fields、validation errors、submit/cancel |
| Confirm | title、message、danger flag、buttons |
| Toast | level、message、short lifetime |
| Table | columns、rows、loading/empty |
| Markdown/Code/Image | 只读内容和访问限制 |

组件字段须有大小限制，文本最终由宿主绘制。图片由宿主解码和缩放，插件不直接提交像素缓冲区。

**【实现状态】** 当前只落地了目标组件集的子集，且模型更窄：动作执行规划在 `crates/kernel/src/kernel/actions.rs`、`effects.rs`（OS/视图 effect 经 `ActionEffects` 交给 shell）；清单声明式页面只有 `list`/`detail`（`PluginPageSpec`，最多 8 页、64 项、6 个页面动作、正文 ≤16 KiB）；动态结果可带 `DynamicDetail`（`crates/protocol/src/detail.rs`：6 种纯文本块 `heading`/`paragraph`/`key_value`/`list`/`copyable`/`notice`，≤24 块、≤16 KiB、≤6 动作）与最多 6 个动态次要动作（白名单：`copy_text`/`open_url`/`notify`/`enter_scope`/`retry_query`/插件设置引导/`plugin_command`）。Grid/Form/Table/Markdown/Code/Image 作为插件可提交组件树、任意 `ViewUpdate` revision 协议未实现；确认框、Toast、设置表单由宿主渲染。图片仅用于宿主图标/二维码预览，不允许插件提交像素缓冲。

## 4. 并发与线程模型

先使用小型固定线程模型，不把 Tokio 多线程运行时引入热路径。

| 执行者 | 职责 | 禁止 |
|---|---|---|
| UI 线程 | 输入、IME、绘制、调用 O(小) Kernel 热查询、提交 Frame | SQLite 慢查询、启动进程、网络、等待插件 |
| Kernel 调度线程 | Worker 会话、RPC 读写、超时、取消、结果合并 | 阻塞等待第三方响应、持有 UI 锁 |
| 持久化线程 | 设置写入、frecency 合并、目录更新、导入导出 | 阻塞输入查询 |
| Supervisor 线程 | 启动/终止 Worker、健康状态、签名检查 | 在 UI 线程做进程等待 |
| OS 服务线程 | 热键、剪贴板事件、消息窗口、系统事件 | 在回调里执行重查询或数据库写入 |

原则：

- 热目录是不可变快照。更新在后台构建新快照后原子替换查询句柄。
- 跨线程通道全部有界；满时按优先级拒绝、合并或降级，不能无限堆积。
- 查询取消是非阻塞请求。Supervisor 先通知 Worker，再按宽限时间终止失控 Worker。
- 每 Provider 默认同时只允许一个查询会话；新的作用域查询取消旧会话。
- 持久化采用合并写入和事务批处理，输入时不做逐键落盘。
- 不在持有全局互斥锁时调用用户代码、平台 API 或执行 I/O。

**【实现状态】** 上表是目标线程模型；当前实现（无线程池/Tokio/async runtime）：
- UI 线程：Slint 视图与 `apps/launcher/src/shell/` 事件分发；同步调用 kernel 的热查询/动作规划；不启动进程、不做网络、不等待插件 RPC；插件/文件索引结果通过 `UiEvent` 回到 UI 线程。
- 插件运行时（`crates/kernel/src/plugin_runtime.rs`）：每插件一条有界 lane（独立线程 + 有界邮箱，持有该插件 worker/supervisor）；全局最多 4 个活跃 lane、排队上限 64；只保留最新待查询/动作，卸载/关闭广播取消；空闲 30 秒回收。
- Worker 进程（`crates/plugin-supervisor`）：每个 worker 一个 `pipit-plugin-host` 或已释放的 native 可执行文件；每 worker 一个长驻读取线程 + 有界通道；超时/取消直接强杀子进程并回收读取线程；连续 3 次失败/30 秒打开熔断。
- 宿主能力调用：在 worker 的 I/O 线程内由 `capability-broker` 同步执行并受剩余查询预算约束（HTTP 超时取 `min(5s, 剩余预算)`）；平台 HTTP/通知/剪贴板等经 `KernelHost` 落到平台 crate。
- 后台工作：文件索引刷新线程（经 `ActionEffects::refresh_file_index` 启动）；平台事件回调（热键、剪贴板监听）只投递轻量事件。宿主持久化为同步有界文件写入（frecency 5 秒写盘合并、退出刷新）；没有独立的持久化线程或数据库线程；设置/TSV 写入不逐键落盘。
- 边界：当前无 Windows Job Object 进程树管理，终止 worker 为直接结束子进程；`windows_metrics.rs` 用于采样当前进程指标。

## 5. 搜索与排序

### 5.1 热目录

每条可搜索对象包含：

```text
key                 全局稳定且可去重
source_kind         app | command | static_item | trusted_inline
title
subtitle
keywords[]
normalized_title
pinyin_full
pinyin_initials
icon_ref
default_action_id
action_ids[]
provider_weight
updated_at
```

实现建议：

- 规范化在目录构建时完成，查询时只规范化输入。
- 按字段生成紧凑匹配视图和偏移数组，避免每个候选创建 `String`。
- 目标规模 20,000 条时完整结构化数据保持在可控的几 MB 级。
- 对应用名、别名和拼音首字母预计算；不要按键时在线转换一整库汉字。
- 图标不跟随热目录常驻，只保存引用。

### 5.2 匹配等级

等级顺序明确，便于测试：

1. 精确关键词、别名或命令名。
2. 标题精确匹配。
3. 标题前缀或完整拼音首字母精确匹配。
4. 单词/中文词首匹配。
5. 标题连续子串匹配。
6. 别名、副标题、路径或拼音包含匹配。
7. 有界模糊匹配，例如允许少量跳过字符或编辑距离。

排序先比较等级，再在同一等级内比较固定、frecency、上下文和来源权重。任何加权都不能让明显更差的匹配越过精确等级。模糊匹配必须有相似度门槛，不能用空泛高分填满结果。

### 5.3 来源提示

普通全局查询最多显示三个外部来源提示，规则：

1. 用户固定来源优先。
2. 最近使用且启用 `suggest` 的来源其次。
3. 来源关键词与查询有明确关系时提示。
4. 其余收进“更多来源”，不把每个启用插件都列在首页。

提示行由 Kernel 构造，例如 `SearchInProvider { provider_id, template, query }`。它不是插件返回的结果条目。

### 5.4 Frecency

- 只在真正执行默认动作时记录，不因高亮或输入字符记录。
- 记录包含对象 key、次数、最后使用时间，可按来源区分。
- 使用简单时间衰减函数并设上限，具体公式由测试校准。
- 用户可固定、隐藏、重置；隐藏不是删除数据。
- 查询计算中不得为每个候选读一次数据库。

### 5.5 作用域

- 输入前缀 `clip ` 进入剪贴板作用域，发送给 Provider 的查询是去掉作用域 token 后的文本。
- 从来源提示进入时保留原查询文本。
- 作用域为空时显示该 Provider 最近项目、提示或占位页。
- 空作用域内再按 `Backspace` 返回全局搜索；有文本时先编辑文本。

**【实现状态】** 搜索与排序已实现于 `crates/catalog`（`search_text` 拼音/规范化、`frecency`）与 `crates/kernel`（`kernel/query.rs`、`commands.rs`、`scopes.rs`、`source_hints.rs`、`dynamic_query.rs`）。实际匹配优先级可在设置中调整，共 9 类：`exact`、`keyword_exact`、`pinyin_full`、`pinyin_initials`、`prefix`、`word_initials`、`substring`、`keyword`、`context`。V5 来源提示基于静态清单与设置缓存生成：本地结果之后追加「在其他来源」分组，最多 3 条（每插件最多 1 条），不启动 worker、不联网；`search.source_hints` 默认开启；本地无结果时默认选中首条提示。Frecency 最多 500 条、文件 `frecency.tsv`、5 秒写盘合并、只记录默认动作执行且不保存查询文本。作用域关键词可由设置覆写；`clip`、`fy` 等入口随内置模块/首方插件声明。

## 6. UI 与 Slint 边界

### 6.1 最小验证

M0 必须实际验证：

- Slint 与许可证/署名要求是否可接受。
- Windows 11 中文拼音 IME 的组合、提交、取消和候选窗位置。
- 高 DPI、多显示器和 125%/150%/200% 缩放。
- 1000 条虚拟列表连续更新时不重建全部行。
- 窗口隐藏后内存能回到门槛附近。
- 首个可交付程序可打包为单个应用目录，不依赖开发环境。

选择最低内存且文字质量合格的 Slint 渲染后端。不要因为 WGPU 更“现代”就直接选择它。

### 6.2 UI 状态

Slint 模型持有：

- 当前 Frame 的展示字段。
- 可见行及少量缓冲行。
- preedit 文本。
- 图标/字形缓存句柄。
- 焦点和滚动位置。

Slint 不持有：

- 完整热目录。
- Provider Worker 句柄。
- 数据库连接。
- 权限或插件业务状态。

### 6.3 局部更新

- 用稳定 key 标识结果行，避免更新时丢失选择和滚动。
- 每个渲染帧最多应用一个合并后的 Frame revision。
- 大列表只填充可见范围；预览内容在打开后加载。
- 动画只用于短状态变化，不为静态界面持续触发重绘。

### 6.4 窗口与焦点

- 面板作为轻量工具窗口，不进入任务栏或普通 Alt-Tab 序列。
- 为接收键盘和 IME，面板必须真正获得键盘焦点；不能使用阻止文本输入的无激活标志替代焦点管理。
- 关闭面板时恢复调用前的应用窗口。
- 副作用动作在执行后关闭面板，表单动作保留到明确完成或取消。
- 窗口位置按显示器工作区和 DPI 保存，显示器移除后回落到主屏。

**【实现状态】** 当前 UI 位于 `crates/ui`（`ui/*.slint` 视图 + `src/lib.rs` Slint/Rust 适配，依赖 `pipit-protocol`、`pipit-platform`、`slint` 1.19.1、`raw-window-handle`），可运行 `cargo run -p pipit-ui --example render_preview -- <out.png>` 离屏渲染预览。Slint 模型只持有展示字段、选中/滚动等视图状态；完整热目录、worker 句柄、数据库/文件路径与插件业务状态在 kernel/shell。窗口/焦点/热键/托盘等句柄由 `apps/launcher`（`AppState`）与 `shell/` 持有。Windows 使用软件渲染器，macOS 实验性使用 Skia/WGPU；中文 IME、高 DPI、无边框窗口、托盘与单实例已在 Windows 验证（macOS 部分仍属实验性，见 `docs/status.md`）。

## 7. Windows 平台实现

### 7.1 全局热键

- M0 使用一个用户可配置的热键组合，事件由系统热键机制注册。
- 注册冲突必须显式报告并引导修改，不能悄悄失败。
- 双击修饰键、CapsLock 触发等扩展开关后置，避免首版引入常驻低级键盘钩子。
- 热键回调只发送轻量事件，不执行搜索或启动进程。

### 7.2 应用枚举

- 后台线程枚举开始菜单快捷方式和已安装的打包应用。
- 解析显示名、目标、图标位置、AppUserModelID/启动标识。
- 图标由 Shell API 读取，后台缓存为固定尺寸；目录只保存引用。
- 启动时先读取数据库快照，再后台刷新差异并原子替换热目录。
- 避免为了枚举每次启动都调用 PowerShell。COM 初始化只在工作线程中进行。
- 应用卸载或目标失效时从快照移除；用户别名和 frecency 按稳定 key 保留或归档。

### 7.3 剪贴板

- 使用原生剪贴板监听机制，由消息窗口接收变化，不轮询。
- 在锁失败时有限重试，不能阻塞 UI 线程。
- 忽略系统或密码管理器标记为“不监视/不记录”的格式。
- 读取后先写内存队列，再由后台持久化去重。
- 文本规范化只用于索引字段，原文按用户配置保留。
- 暂停、清空、退出和卸载时停止或清理任务必须可验证。
- 图片、文件列表和富文本不在 v0.1 中读取和持久化。

### 7.4 系统动作

MVP 只实现：

- 锁屏。
- 打开 Windows 设置。
- 打开 Pipit 数据目录。
- 退出 Pipit。

不要通过拼接 shell 字符串执行系统动作。需要系统 API 的动作直接调用 API；后续关机、重启等破坏性操作单独做权限与确认设计。

**【实现状态】** 平台适配在 `crates/platform-windows/src/`（`apps`、`autostart`、`clipboard`、`clipboard_store`、`dpapi`、`hotkey_capture`、`http`、`icons`、`instance`、`notify`、`windows_shell`）与 `crates/platform-macos/src/`（对应模块，实验性）；`crates/platform` 是按目标选择并显式白名单重导出的门面；Linux 走 `platform/src/linux.rs` 显式未支持回退（标准路径可用，桌面能力返回错误）。kernel 经 `KernelHost` 端口调用这些能力。当前实现：系统热键注册/冲突报错与捕获、事件驱动剪贴板监听（非轮询）、应用枚举/图标缓存、系统设置页、系统动作（含锁屏/回收站/睡眠/重启/关机/注销/设置 URI）且破坏性动作经确认；剪贴板历史是宿主内置事件监听 + kernel 条目 + 可选 DPAPI/Keychain `clipboard.dat` 存储，不是独立 worker；系统动作只通过平台 API（无 shell 字符串拼接）。

## 8. 存储

**【实现状态】** 本节 8.1–8.3 是 v1.0 目标存储设计（SQLite WAL、迁移、对象存储），**当前均未实现**，也没有 `crates/storage`；请勿按本节的表结构或数据库 API 编码。当前真实存储格式：

| 数据 | 位置（Windows：`%LOCALAPPDATA%\Pipit\`；macOS：`~/Library/Application Support/Pipit/`，缓存 `~/Library/Caches/Pipit/`） | 格式与配额 |
|---|---|---|
| 宿主设置 | `settings.conf` | `key=value` 文本，`schema_version=1`，≤64 KiB；无版本键按旧格式读取；未来版本回退默认值 |
| 快捷链接 | `quicklinks.tsv` | `keyword<TAB>title<TAB>url-template` |
| 文件搜索目录 | `folders.txt` | 每行一个绝对目录，最多 32 个 |
| 常用度 | `frecency.tsv` | 条目 ID/次数/最后时间；≤500 条；写盘合并 5 秒；不保存查询文本 |
| 搜索历史 | `search-history.tsv` | 文本记录，有界 |
| 剪贴板历史 | `clipboard.dat` | 默认仅内存（≤100 条、≤512 KiB）；用户显式开启后用 DPAPI/Keychain 保存；关闭/清空删除 |
| 图标缓存 | `icons/<schema>/` | 磁盘缓存，按格式版本隔离并迁移旧缓存 |
| 已安装插件 | `installed-plugins/` | 校验后的 `.pipitpkg`；`state.conf`（启停/Optional 卸载墓碑；必需插件不写卸载墓碑） |
| 插件设置与密钥 | `plugin-data/` | `<id>.conf` 非密钥设置（≤32 KiB）；`<id>.secrets.dat` DPAPI/Keychain 保护 |
| 插件 KV | `plugin-data/<id>.kv.dat` | 二进制 `PIPKV01\0`；键名 ≤64 字节、值 ≤4 KiB、键数 ≤64、总量 ≤256 KiB；原子写入；卸载按策略清除 |
| 原生 worker | `plugin-workers/<id>.<digest>[.exe]` | 从包释放的可执行文件，按内容摘要命名，清理陈旧版本 |

宿主持久化是直接同步的文件读写（无 SQLite、无数据库连接、无独立持久化线程）；`rusqlite` 仅链接进 `agent-sessions`、`ide-projects` 两个首方 native worker，用于只读上游 Agent/IDE 数据库。插件无结构化存储、无对象存储、无 50 MB 配额；插件凭据只通过 `secrets` 能力经 `KernelHost` 保护保存。

### 8.1 宿主数据库

建议最小表：

```text
schema_migrations(version, applied_at)
settings(key, value, updated_at)
plugins(id, version, package_hash, enabled, trusted, installed_at, manifest_json)
providers(plugin_id, provider_id, title, keywords_json, surfaces, priority_class, enabled)
permissions(plugin_id, capability, scope_json, granted_at)
catalog_items(plugin_id, item_id, payload_json, updated_at)
frecency(item_key, use_count, last_used_at, source_kind)
pins(item_key, position, created_at)
hiddens(item_key, created_at)
plugin_kv(plugin_id, key, value, updated_at)
```

要求：

- `metadata.db` 使用 WAL、外键和显式迁移。
- 页缓存和 WAL 大小有上限；关闭或空闲时执行 checkpoint。
- 热目录加载用单次有序读取或紧凑缓存，不做 N+1 查询。
- 配置写入去抖并批量提交。
- `manifest_json` 是安装时已验证的原始快照，目录更新不能越过权限。
- 插件数据路径由宿主根据 ID 计算并校验，插件不能传入任意路径。

### 8.2 内置剪贴板存储

剪贴板插件拥有独立数据库或宿主提供的隔离命名空间：

```text
entries(id, content, content_hash, created_at, last_used_at, pinned, byte_len)
```

- 相同文本以规范化哈希去重，保留最近来源时间。
- 默认保留条数和字节总量有上限，超限按“未固定最旧”淘汰。
- 搜索字段与展示内容分离，可在后续版本引入分词索引。
- 数据不进日志、崩溃转储附加信息或诊断导出。
- 静态加密属于后续增强；首版必须默认关闭、显式启用并忽略敏感格式。

### 8.3 对象存储

图标缓存、将来图片和附件使用内容寻址对象目录。对象大小上限、配额和孤儿清理由宿主执行；插件不能直接选择对象路径。

## 9. 插件运行时

**【实现状态】** 本节 9.1–9.5 为 v0.1 目标协议与流程；当前实现为 `wasmi` 原始二进制 ABI（v3/v4），不是 WIT/Component/Wasmtime。实际链路：
- 包装与 CLI：`.pipitpkg`（v5 当前，兼容 v1–v4；字段见 `docs/plugin-package-spec.md`）由 `pipit plugin init/pack/validate/install/list/smoke/uninstall` 管理（`crates/kernel/src/cli.rs`、`kernel/plugin_cli.rs`、`plugin_packages.rs`）。
- Worker：WASM 由 `workers/plugin-host`（`wasmi 2.0.6`）执行，每进程一个激活插件实例；native 由 `plugins/first-party/*` 经 `sdk/rust::native::serve_native` 编译为独立可执行文件，从已校验包释放到 `plugin-workers/<id>.<digest>[.exe]`。两者都经 stdio 长度前缀二进制帧（RPC v3/v4）通信。
- 清单/协议版本：`PIPIT-PLUGIN-V5` 配对 RPC v4、SDK v4、WASM ABI v4；宿主↔native worker 对 V1–V4 走 RPC v3、V5 走 v4；宿主↔`pipit-plugin-host` 固定 v4，guest 用可选导出 `pipit_abi_version() == 4` 探测否则按 v3 解码。
- 执行限制：WASM 16 MiB 内存 + 燃料 50,000,000/调用 + 单次最多 32 次宿主能力调用；查询默认超时 2 秒（V5 `query_timeout_ms` 1000..=8000，>2000 需声明 `network`）/动作 5 秒；空闲 30 秒回收；连续 3 次失败/30 秒熔断；每插件有界 lane（最多 4 活跃、排队 ≤64）。
- 能力：宿主代理走 `crates/capability-broker`，权限字段与 native 信任边界见 `docs/architecture-and-mvp.md` §6.5。
- 未实现：WIT 生成/绑定、Component Model、Wasmtime、插件包签名/发布者密钥/开发模式警告、Windows Job Object、`scheduler`/通用 `ui` 能力。

### 9.1 安装流程

1. 解包到受限临时目录，检查路径穿越、符号链接和文件数量。
2. 解析 Manifest，校验 ID、版本、保留命名空间和字段范围。
3. 校验 WIT/ABI 兼容范围、文件哈希和签名。
4. 在独立进程执行最小实例化测试，确认组件能加载和执行握手。
5. 原子移动到插件目录，写入注册表和静态贡献。
6. 默认不启动 Worker，不授予未声明或未同意的权限。

**【实现状态】** 已实现：容器/路径/大小/条目/CRC 检查、清单解析与 ID/版本/保留命名空间/字段上限校验、当前目标 native 可执行文件选择、`plugin.wasm`/`native/.../plugin[.exe]` 校验、原子安装到 `installed-plugins/`、写入 `state.conf` 与静态贡献、默认不启动 worker、未声明权限拒绝。未实现：签名/发布者密钥校验、WIT/ABI 兼容范围安装期校验（当前按清单版本做 RPC 协商 + ABI 探测）；步骤 4 的最小实例化不是自动安装步骤，可用 `pipit plugin smoke <id> <scope>` 显式验证。

### 9.2 Worker 模式

- v0.1 每次只为一个第三方插件启动一个 `plugin-host` 进程。
- 主进程通过子进程匿名管道使用长度前缀二进制帧通信，不开放 TCP/localhost 端口。
- `plugin-host` 只加载指定插件的组件和 WIT 包，不扫描其他插件目录。
- Worker stdout 只能输出协议帧；日志通过独立日志帧传输。调试输出不得破坏协议。
- Windows 使用 Job Object 管理进程树、内存硬限制和主进程退出时的清理；WASM 层另有线性内存限制。
- Worker 一次只执行一个重任务。查询期间的新查询先取消旧任务；取消超时后直接重启 Worker。

**【实现状态】** 已实现：每激活插件一个进程（WASM 为 `pipit-plugin-host`，native 为释放的 exe）；stdin/stdout 长度前缀二进制帧，无 TCP/localhost 端口；每 worker 一个长驻读取线程 + 有界通道；worker 一次一个重任务，新查询取消旧任务、过期 generation 响应丢弃，超时直接强杀并回收读取线程；`plugin-host` StoreLimits 16 MiB。未实现/不同：Windows Job Object 进程树/内存硬限制；WIT 组件与 WIT 包加载（当前加载原始 ABI 的 WASM 模块）；stdout 仅承载协议帧，错误/诊断走 stderr（无独立日志帧）。

### 9.3 消息集

```text
Host -> Worker:
  Hello(host_version, limits)
  Load(plugin_package)
  RunProvider(request_id, provider_id, generation, query)
  Cancel(request_id)
  InvokeAction(request_id, action_id, args)
  ViewEvent(request_id, view_id, revision, event)
  CapabilityResult(call_id, result | error)
  Shutdown(deadline)

Worker -> Host:
  Ready(plugin_id, version)
  ProviderBatch(request_id, generation, items, done)
  ActionStatus(request_id, state)
  ViewUpdate(view_id, revision, node)
  CapabilityCall(call_id, capability, args)
  Log(level, message)
  Error(code, message, retryable)
```

每个帧有协议版本和最大字节数。未知消息或版本不兼容在握手阶段拒绝，不在运行中猜测。

**【实现状态】** 上面的消息名是目标示意。实际消息集在 `crates/protocol/src/rpc.rs`：
- `WorkerRequest`：`Init { plugin_id, wasm_bytes, permissions, settings }`、`InitNative { plugin_id, permissions, settings }`、`Query { generation, scope_id, query, limit }`、`Execute { generation, command_id, argument }`、`HostResult { call_id, result }`、`Shutdown`。
- `WorkerResponse`：`Ready`、`QueryResult { generation, items }`、`ExecuteResult { generation, outcome }`、`HostCall { call_id, call }`、`Error { generation, code, message }`。
- 帧格式：u32 LE 长度前缀 + 启动版本头（v3/v4）；Init 帧 ≤2 MiB，其余帧 ≤512 KiB；查询结果最多 256 项（超限拒绝而非截断）；版本协商规则见 §9 开头注记。

### 9.4 能力调用

- 插件能力调用都是异步请求，带 `call_id` 和截止时间。
- `http` 只连接 Manifest 声明且用户同意的域名。重定向后的最终主机也要在范围内。
- 能力参数和结果有大小限制；错误只返回稳定错误码和经过裁剪的说明。
- `open` 只打开经过解析和安全检查的 URL、文件或应用。
- `storage` 由宿主在持久化线程执行，插件不持有数据库连接。
- `secrets` 返回短期句柄或直接由宿主用于请求，尽量不把长期密钥暴露给 guest。
- 所有能力都检查插件启用状态；禁用后新调用立即失败。

**【实现状态】** 已实现于 `crates/capability-broker`：每次宿主能力调用带 call_id，在 worker I/O 线程内同步处理并受查询剩余预算约束；未声明权限返回 `Denied`；HTTP 域名白名单与 SSRF 阻断、5 秒超时、请求 ≤64 KiB、响应 ≤256 KiB、Windows 传输禁止重定向；通知限流 5 条/10 秒、标题 ≤64 字符/正文 ≤256 字符；剪贴板写入 ≤64 KiB；`filesystem_read` 按授权根、单次 ≤256 KiB、最多 24 根；`process_spawn` 白名单 + 结构化 argv（≤32 参数、参数 ≤2048 字节、不含 NUL）；窗口/进程/系统动作有目标 guard 与确认；KV 存储配额见 §8。未实现：`scheduler`、通用 `ui` 能力与结构化存储；`storage` 是同步原子写 KV 文件（无独立持久化线程）。

### 9.5 生命周期和健康

状态：

```text
Installed/Disabled
Starting -> Ready -> Busy -> Idle -> Stopping -> Exited
                     \-> Failed/Suspended
```

- 默认空闲 30 秒退出；用户正在交互的 View 可延长租约。
- 运行时状态、调度队列和日志环形缓冲有上限。
- 取消后未在宽限期退出，视为一次超时。
- 查询超时只影响该 Provider；硬内存、非法协议或反复崩溃暂停插件。
- 插件降级时，来源提示仍可显示“已暂停”，或按策略从全局提示中移除。

**【实现状态】** 生命周期由 `crates/kernel/src/plugin_runtime.rs` 与 `crates/plugin-supervisor` 实现：懒启动（首次查询/动作才启动 worker）、空闲 30 秒回收、每插件有界 lane（最多 4 活跃、排队上限 64，满时拒绝/降级）、查询/动作超时强杀、连续 3 次失败/30 秒熔断（冷却 30 秒）、禁用/卸载取消在途调用并回收；持久化状态在 `installed-plugins/`（包、`state.conf`、设置、密钥）与 `plugin-data/`（KV），worker 被杀不丢配置/数据，下次激活重建实例。未实现：目标中的细粒度“慢插件状态”/独立健康页面；Windows Job Object 与 96/128 MB 主机进程限制。

## 10. 内置插件实现要点

**【实现状态】** 本节 10.1–10.7 是 v0.1 目标中 `builtin.*` 插件包的要点；当前 `builtin.*` **不是独立 `.pipitpkg` 包**，而是宿主内置模块描述符（`crates/kernel/src/plugins.rs` 的 `BuiltinPluginId`），实现位于 `crates/kernel`、`crates/devtools-core` 与平台适配层：
- 10.1 应用搜索：宿主内置 `builtin.apps`（平台应用枚举 + 图标缓存 + 启动策略）。
- 10.2 计算器：宿主内置 `builtin.calculator`，另有 `builtin.units`（单位/汇率换算）、`builtin.transforms`（Base64/URL/JSON/Diff/时间戳/UUID/颜色/二维码）；求值器在 `crates/devtools-core`。
- 10.3 网页搜索：宿主内置 `builtin.web`（预置快捷链接 + `quicklinks.tsv` 自定义模板；不在全局查询时联网）。
- 10.4 剪贴板：宿主内置 `builtin.clipboard`（kernel 条目 + `platform::ClipboardWatcher` 事件监听 + 可选加密存储），不是 `workers/builtin-clipboard` 独立 worker。
- 10.5 系统动作：宿主内置 `builtin.system`（锁屏/设置/回收站/电源/注销等，破坏性动作经确认）；另有 `builtin.windows`、`builtin.processes`、`builtin.system_settings.*` 与随附首方原生包 `com.pipit.system-tools`。
- 10.6 插件中心：以设置页「插件」呈现（`crates/ui` 设置视图 + kernel 设置逻辑），不是 `BuiltinPluginId`；支持本地安装、启停、卸载 Optional、恢复内置、权限展示与来源提示顺序。
- 10.7 DevKit：**未实现** `builtin.devkit` / 随附 DEVKIT WASM 包；WASM 示例为 `plugins/examples/wasm-hello`（V3），另有 `pipit plugin init --wasm` 模板。首方 `com.pipit.developer-tools` 是原生 worker，提供转换/计算命令。
- 文件搜索：`builtin.files` 是常用目录 + `folders.txt`（≤32 个绝对目录）的有界快照，不是完整 NTFS 索引或独立 indexer worker。

### 10.1 `builtin.apps`

- 原生目录贡献者，不执行第三方代码。
- M0 可在启动时后台刷新，MVP 再加文件系统监听和变更去抖。
- 启动动作由宿主平台服务执行，App Provider 不自己拼命令行。
- 稳定 key 优先使用 AppUserModelID 或规范化目标路径。

### 10.2 `builtin.calculator`

- 纯本地、无 I/O、无分配爆炸的受限表达式解析器。
- 输入必须是受支持的算式/转换模式，普通英文单词不应被误判成计算。
- 数字范围、幂和长度有上限；错误不产生结果。
- 作为受信任即时求值器在同一查询帧返回，不调用外部服务。

### 10.3 `builtin.web`

- 声明式快捷链接，提交 `g AI`、`b Rust` 等动作。
- URL 模板必须包含受控查询占位符，展开时正确编码。
- 预设可以禁用或删除；浏览器选择交给系统默认程序。
- 不在全局查询时联网获取搜索建议。

### 10.4 `builtin.clipboard`

- 默认关闭；启用后由原生监听服务接收事件。
- 监听服务是唯一允许常驻的剪贴板部分，查询/整理 Worker 空闲后退出。
- 查询来源提供 `suggest` 和 `scoped`，关键词至少包含 `clip` 和用户配置别名。
- 固定项、复制、删除、清空、暂停都是宿主可审计动作。

### 10.5 `builtin.system`

- 仅包含锁屏、打开设置、打开数据目录、退出。
- 退出时不等待插件取消，先保存必要状态，再通知 Worker 并在硬截止时间终止。
- 动作不依赖 shell 字符串拼接。

### 10.6 `builtin.plugins`

- 展示内置和本地安装插件、启用状态、权限、Provider surfaces、健康记录。
- 支持本地安装、卸载、启用/禁用、重建应用目录和重置 frecency。
- 配置页面使用同一套声明式 View 组件。
- 设置页要能显示搜索源提示顺序和“更多来源”管理。

### 10.7 `builtin.devkit`

- 必须只用公开 Rust SDK 和 WIT 能力，不访问内部 crate。
- 提供 Base64、URL 编解码、UUID、时间戳查询/命令。
- 至少覆盖一个 scoped Provider、一个动态结果页、一个 Form、一个持久设置。
- 用作 WIT 兼容和第三方隔离的端到端测试夹具。

## 11. 基准与诊断

### 11.1 记录内容

每条基准记录至少包含：

- 日期、提交、CPU、内存、GPU、系统版本、电源模式和显示刷新率。
- 数据规模：热目录条目、图标数量、剪贴板记录和启用插件数量。
- 进程树私有工作集、提交内存、CPU 时间和 Worker 数量。
- 原始样本、P50/P95/P99，不只记录平均值。

### 11.2 计时点

- `hotkey_received`：平台热键回调进入。
- `query_started` / `hot_results_ready`：输入事件到热结果计算出。
- `frame_committed`：Kernel 提交可用 Frame。
- `render_submitted`：UI 发出绘制。若框架不能证明像素已呈现，不能把它标成“呈现延迟”。
- 真正上屏延迟使用外部高速摄像或系统级呈现证据，不能用内部计时替代。

### 11.3 内存

- 使用 Windows 进程 API 读取进程树，不仅看任务管理器主进程。
- 主进程、平台服务、常驻内置服务和所有存活 Worker 都计入。
- Worker 已空闲退出时列出退出时间；仍在运行时必须纳入总数。
- 显式区分私有工作集、提交内存、GPU 资源和共享 DLL；不要用单一数字掩盖差异。

### 11.4 故障注入

测试插件至少包含：

- 无限计算循环。
- 无限递归或线性内存持续增长。
- 立即崩溃、握手中崩溃、响应中崩溃。
- 每秒发送大量结果和超大 View。
- 永久不返回的本地计算和网络请求。
- 返回重复 key、乱序 generation、未知动作和非法路径。

所有用例都必须验证主搜索延迟无显著退化、错误可见、Worker 可回收且设置可恢复。

**【实现状态】** 基准与诊断工具已落地为 `apps/launcher/src/benchmark.rs`（记录注入→回调→模型提交→重绘请求的分段耗时与内存采样）与 `windows_metrics.rs`（当前进程指标）；原始测量与机器信息记录在 `docs/benchmarks/`（含 M0-01、v0.1、v0.4.0、macOS arm64、translate 记录）。计时点按上述边界区分“模型提交/重绘请求”与真正上屏，不冒充外部呈现延迟；故障注入/配额/隔离测试分布在 `crates/protocol`、`crates/plugin-supervisor`、`crates/kernel`、`workers/plugin-host` 的单元测试与隔离验证脚本中。本轮文档对齐未重跑基准。

## 12. 常见错误实现

以下做法直接违反本方案：

- 在按键回调中 `spawn` 所有启用插件并等待结果。
- 用一把全局锁保护 Kernel 状态，并在持锁时等 Worker。
- 为每个插件常驻一个解释器或窗口。
- 让插件直接返回 Rust 闭包、宿主指针、SQLite 连接或 Slint 模型。
- 把动态库加载进主进程来“省一次 IPC”。
- 把应用、剪贴板、计算器写死在 Kernel 分支，只在界面显示成插件。
- 为了统一 UI 引入 WebView、响应式浏览器布局或任意 HTML。
- 把索引数据库整库加载进内存，或让页缓存无上限增长。
- 将内部计时“结果生成”冒充用户看到结果的时间。
- 在实现文件搜索、OCR 或市场之前先做它们需要的通用抽象。

## 原生插件与首方包实现流程

新增会读写本地数据或启动外部程序的插件时，按以下顺序实现和验证：

1. 先在 SDK 的 `PipitPlugin::query` 中只生成候选，不执行副作用；外部动作放到 `execute`，并由结构化 `action_argument` 携带目标。
2. 在 manifest 声明最小权限。文件读只写精确根（如 `~/.codex/sessions`），不要声明整个用户目录；进程只写必要可执行文件名；系统动作逐项声明。
3. 查询中只使用 `host::list_files` 与 `host::read_file` 的有界操作，先排序再截断，避免为了找最新一条而全量读取。上游文件格式解析和标题清洗放纯函数并写 fixture 单测。
4. 动作中分别构造终端、IDE、桌面模式。终端恢复参数按具体 Agent 生成；IDE 只传项目目录；桌面只启动应用。不要把用户可控字符串拼进 shell。
5. 用 `pipit_plugin_sdk::native::serve_native::<P>()` 生成独立 worker，把 manifest 与二进制按 `native/<target-triple>/plugin[.exe]` 放置，再 `pipit plugin pack`。宿主会按当前目标选择并校验对应可执行格式、运行时与归档上限；旧根目录 `plugin.exe` 仅作为 Windows 兼容布局。
6. 先跑 crate 单测，再跑 `pipit plugin validate`、安装和 `pipit plugin smoke <id> <raw-scope>`。隔离验收应改写临时 `LOCALAPPDATA`/`USERPROFILE` 并创建假上游数据，不依赖开发者真实会话。
7. 对危险动作建立 trait 边界（例如 `SystemHost`）并用 mock 验证传入的参数和 guard；自动化只执行查询，不执行真实系统动作。
8. 最后运行全工作区 fmt、clippy、tests，并在 `docs/status.md` 记录包路径、结果与未覆盖边界。

`scripts/validate-first-party-plugins.ps1` 是这组步骤的可执行参考。它当前覆盖全部五个首方 `.pipitpkg`：`com.pipit.agent-sessions`、`com.pipit.developer-tools`、`com.pipit.ide-projects`、`com.pipit.system-tools`、`com.pipit.translate`（macOS 侧由 `tools/build-macos.sh` 在隔离 HOME 中验证四个 Required 包）；系统动作只验证 query 与 mock 映射，真实上游数据与 GUI 交互仍需人工验收（见 `docs/status.md`）。
