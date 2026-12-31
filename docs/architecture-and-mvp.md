# Pipit：架构与 MVP 设计方案

版本：v1.0  
状态：可进入技术验证和原型开发  
产品名：Pipit

> **实现状态说明（2026-12-27，分支 `feat/inline-first-party`，v0.9.0 + `pipit-kernel`）**
> §1–§14 保留 v1.0 目标设计与验收门槛，不删除目标愿景。当前仓库的真实 crate 划分、依赖方向、kernel 端口、插件运行时与存储格式见 §0；各节中的差异以 **【实现状态】** 注记标明。最新实测与决策见 `docs/status.md` 与 `docs/decisions.md`（尤其 ADR-0029、ADR-0046–ADR-0053）。

## 0. 实现状态（2026-12-27，对照 `feat/inline-first-party`）

### 0.1 目标与当前实现对照

| 主题 | v1.0 目标（本文 §1–§14） | 当前 `main` 实现 | 状态 |
|---|---|---|---|
| 主进程 UI | Slint 统一 UI，封装在 `crates/ui` | `crates/ui`（Slint 1.19.1）+ `apps/launcher/src/shell/`；Windows 软件渲染，macOS 实验性 Skia/WGPU | 已实现，macOS 实验性 |
| Kernel 边界 | 独立于 UI 与平台的内核 | 独立 crate `crates/kernel`（`pipit-kernel`）；通过 `host::KernelHost` 与 `kernel::effects::ActionEffects` 两个编译器强制端口连接宿主；`apps/launcher/src/shell/` 实现端口；`main.rs` 仅启动/接线/事件循环（815 行） | 已实现 |
| 第三方插件运行时 | Rust SDK + WIT/WebAssembly Component Model + Wasmtime | 原始二进制 ABI v3/v4（guest 可选导出 `pipit_abi_version()` 探测，v4 为当前）；`wasmi 2.0.6`，独立 `workers/plugin-host`（`pipit-plugin-host`）；`wit/pipit-plugin.wit` 仅为契约文档，不参与构建；SDK v4 位于 `sdk/rust`；宿主↔native worker 按清单版本协商 RPC v3（V1–V4）或 v4（V5） | 部分实现，技术选型不同 |
| 原生 worker | 受信原生 Provider 独立 Rust Worker | `runtime = native` 首方插件作为独立进程运行（`serve_native` + RPC v3/v4）；原生可执行文件从已校验包释放到 `plugin-workers/<id>.<digest>[.exe]`；不是安全沙箱，权限由宿主 API 检查 | 已实现（首方） |
| 内置插件 | `plugins/builtin/*` 以 `builtin.*` 打包并走注册流程 | 无 `plugins/builtin/*`；应用/文件/网页/剪贴板/窗口/进程/系统等仍是宿主内置模块（`crates/kernel/src/plugins.rs` 的 `BuiltinPluginId`）；计算/换算/转换与系统设置的内联求值/目录路径已按 ADR-0053 退役，纯求值器归 `plugins/first-party/*` 的独立 `.pipitpkg` 原生 worker；随附受信首方插件通过 V5 scope `inline` 参与全局异步内联搜索；JSON/Diff 交互页面保留为启动器静态页面 | 不同，宿主内置模块 + 首方包 + 受信 inline |
| 剪贴板 | 独立 `workers/builtin-clipboard` 原生 Worker | 宿主内置：平台事件驱动 `ClipboardWatcher` + kernel 有界条目（内存默认 100 条 / 512 KiB）+ 可选明文 `clipboard.dat` 跨重启保存（`PIPITC03`，ADR-0069）；剪贴板历史内联在「剪贴板」标签下（不再有二级页面）；默认关闭，不写日志 | 不同，功能已实现 |
| 存储 | SQLite WAL `metadata.db` + `crates/storage` + 内容寻址对象存储 | 无 `crates/storage`，无宿主 SQLite 数据库；持久化为配置文件/TSV/二进制（见 §0.4）；`rusqlite` 仅链接进 `agent-sessions`、`ide-projects` 首方 worker 以只读上游会话/IDE 数据库 | 目标未实现（按文件存储替代） |
| 插件包签名 | 发布者密钥签名、普通/开发模式区别 | `.pipitpkg` 校验容器/清单/目标/大小与哈希，但**未实现签名与发布者密钥校验**，也无开发模式警告 | 目标未实现 |
| 声明式 View | 任意组合的 List/Grid/Detail/Form/Confirm/Toast/Table/Markdown/Code/Image 组件树 | 声明式 `[page.*]` 仅 list/detail；动态结果可带内嵌详情（6 种纯文本块，见 §0.3）；设置项表单由宿主渲染；插件不能提交任意 View 树 | 部分实现（模型更窄） |
| 能力权限 | `storage`/`http`/`clipboard.write`/`open`/`notify`/`secrets`/`ui`/`scheduler` 等 | 实际权限字段：`network`、`storage`、`secrets`、`clipboard_write`、`open`、`notify`、`filesystem_read`、`process_spawn`、`window_control`、`process_control`、`system_actions`；`ui`/`scheduler`/结构化存储未实现 | 部分实现并扩展（native 信任边界见 §6.5） |
| 构建/打包工具 | `tools/xtask` | `tools/*.ps1`/`.sh`/`.swift` 脚本 + `crates/kernel/src/cli.rs`（`pipit plugin pack/validate/install/smoke/uninstall`）；无 `xtask` crate | 不同 |

### 0.2 真实 crate map 与依赖方向（19 个 workspace 成员）

```text
apps/launcher（pipit）             启动、接线、事件循环（main.rs 815 行）、benchmark、IME 日志、
                                   plugin 页面、QR 预览、session、Windows 指标；shell/ 适配 Slint/平台句柄与端口
crates/kernel（pipit-kernel）      宿主域逻辑：搜索编排、热目录视图组装、作用域、动作规划、
                                   设置快照、页面模型、插件包/运行时域逻辑、host 端口、ActionEffects 端口
crates/ui（pipit-ui）              Slint 视图与渲染适配（含 render_preview 示例）
crates/protocol（pipit-protocol）  清单 V1–V5、RPC 帧 v3/v4、.pipitpkg 归档读取、动态详情/动作白名单、
                                   视图类型、hotkey 与 hotkey_presentation；#![forbid(unsafe_code)]
crates/catalog（pipit-catalog）    搜索文本规范化/拼音与 frecency 排序
crates/capability-broker           权限检查、网络白名单+SSRF 阻断、独立 KV 存储、密钥、文件读取、
                                   进程启动、窗口/进程/系统动作、通知
crates/plugin-supervisor           进程外 worker 生命周期：每插件有界 lane、超时强杀、空闲 30s 回收、熔断
crates/platform-api                平台无关的路径、能力状态与热键契约
crates/platform（pipit-platform）  目标选择的宿主服务门面（显式白名单重导出；Linux 走显式未支持回退）
crates/platform-windows            Windows 热键/窗口/剪贴板/应用枚举/图标/DPAPI/HTTP/通知/自启/单实例
crates/platform-macos              macOS AppKit/Accessibility/Keychain/热键/剪贴板/图标/自启/通知（实验性）
crates/processes                   进程枚举、搜索与受保护进程终止规则
workers/plugin-host（pipit-plugin-host）  wasmi 2.0.6，每进程一个激活的 WASM 插件实例，
                                   原始 ABI v3/v4，燃料/内存/宿主调用限额
sdk/rust（pipit-plugin-sdk）       插件作者 SDK（零宿主/运行时内部依赖）：PipitPlugin、QueryItem、
                                   detail、context、native::serve_native、host 能力调用
plugins/first-party/*              5 个原生首方插件包：agent-sessions 0.2.1、developer-tools 0.2.0、
                                   ide-projects 0.4.0、system-tools 0.2.0（Required）、translate 0.1.0
                                   （Optional，仅 Windows 随附）；macOS 随附 4 个、不含 translate；
                                   developer-tools 的纯求值器（engine/）与 system-tools 的系统设置
                                   目录（catalog/）由各自插件拥有，kernel 不再用 #[path] 包含；
                                   launcher 仅通过 apps/launcher/src/devtools.rs 包含 JSON/Diff 引擎
plugins/examples/                  声明式 .pipitpkg 示例与 wasm-hello WASM 示例（V3）
```

依赖方向（当前）：

```text
apps/launcher -> pipit-kernel, pipit-ui, pipit-platform, pipit-protocol, pipit-processes
                 （以及 slint、arboard、pinyin、qrcode）
pipit-kernel -> pipit-protocol, pipit-catalog, pipit-capability-broker, pipit-plugin-supervisor,
                pipit-processes
pipit-ui -> pipit-protocol, pipit-platform, slint, raw-window-handle
pipit-platform -> pipit-platform-api, pipit-protocol
  cfg(windows) -> pipit-platform-windows；cfg(macos) -> pipit-platform-macos；其余 -> 显式未支持回退
pipit-plugin-supervisor -> pipit-protocol, pipit-capability-broker
pipit-catalog -> pinyin
workers/plugin-host -> pipit-protocol, wasmi
plugins/first-party/agent-sessions、ide-projects 另依赖 rusqlite（只读上游数据库）
sdk/rust -> 无外部依赖
```

约束现状：`pipit-kernel` 不依赖 `slint`、`pipit-ui`、任何 `pipit-platform*` 或 `apps/launcher`，也不依赖/源码包含已删除的 `pipit-devtools-core`、`pipit-system-settings`（§0.2 依赖列表即全部直接依赖）；`pipit-protocol` 仅依赖 `miniz_oxide`；Slint 类型只出现在 `crates/ui` 与 `apps/launcher`。当前没有 `crates/storage`、`crates/devtools-core`、`crates/system-settings`、`workers/builtin-*`、`plugins/builtin/*` 或 `tools/xtask`。

### 0.3 Kernel 端口与插件运行时（当前）

- `pipit_kernel::host::KernelHost`：kernel 访问 OS 服务的唯一出口——路径解析、密钥保护（Windows DPAPI / macOS Keychain）、图标提取/解码、进程指标采样、HTTP、通知、剪贴板写入、进程/终端启动、窗口/进程枚举与控制、确认框、系统动作、系统设置 URI，以及原子文件替换/可执行权限。启动器在 `run()` 起始安装 `ShellHost`；未安装时使用纯 std 且 OS 能力 fail-closed 的 `DefaultHost`（单元测试/嵌入调用）。
- `pipit_kernel::kernel::effects::ActionEffects`：kernel 决定动作对应的 effect、参数、确认文案、启动策略与记录，shell 的 `ShellActionEffects` 执行 Slint 视图反馈与平台 OS 调用；视图/页面/导航/状态变更分支仍在 shell。
- 插件运行时：`plugin_runtime` 管理懒启动的进程外 worker；每个激活插件一个 worker（WASM 为 `pipit-plugin-host`，native 为释放后的独立可执行文件），经 stdin/stdout 长度前缀二进制帧通信（RPC 帧上限 512 KiB、Init 帧 2 MiB）。最多 4 个活跃 lane（每 lane 独立线程 + 有界邮箱）、全局排队上限 64、空闲 30 秒回收；连续 3 次失败/30 秒熔断；查询超时默认 2 秒（V5 `query_timeout_ms` 1000..=8000，>2000 需声明 `network`）。WASM 实例内存上限 16 MiB、燃料预算 50,000,000、单次调用最多 32 次宿主能力；动态 scope 输入防抖 250–300 ms（`DYNAMIC_QUERY_DEBOUNCE = 300 ms`），会话缓存仅内存（8 项、总字节 ≤256 KiB、TTL 60 秒）。
- 动态导航/查询：manifest 的 scope 树构成静态入口；所有已启用一级/二级 Tab 始终显示为入口（0 命中不显示计数），进入动态 scope 后才提交 query；generation/request ID/插件/scope/query 校验丢弃旧结果；第三方动态 Provider 只使用 `suggest`/`scoped`，不参与全局 `inline`。默认「全部」只搜索默认来源（应用/开发者工具/系统设置/网页与快捷链接/命令），文件、内容、窗口、进程、Agent 会话、IDE 项目、浏览器历史默认仅在对应 Tab 或显式开启来源时检索（ADR-0071）。
- 可信首方 inline 通道：仅当 V5 `[scope.<id>] inline = true` 属于已启用、随附且校验通过的固定首方插件（`InstalledPlugin.bundled` + bundled policy，非声明式；`bundled` 要求已安装包字节与随附包逐字节一致，同 ID 伪造安装不获得信任）时才生效；第三方同名声明在解析/安装后于路由与接受阶段被忽略。全局未锁定 `all` query 先同步计算本地结果，再按防抖/缓存/有界批量向启用的首方 inline scope 异步提交 `DynamicQueryRequest`（同一插件多 scope 批量至多 16 项，单次会话最多 64 slot、每 scope 20 条）；缺失 `required` 设置或停用插件跳过且不启动 worker；结果必须匹配 generation/request ID/plugin/scope/query 才接受，过期丢弃、错误不入缓存，成功结果合并在本地结果之前。
- 动态结果限制：每条结果最多 6 个次要动作；内嵌详情 `DynamicDetail { title, subtitle, blocks ≤24, actions ≤6 }` ≤16 KiB，纯文本块类型 `heading`/`paragraph`/`key_value`/`list`/`copyable`/`notice`；每查询最多 16 条带详情结果、总详情字节 ≤64 KiB；动态动作白名单为 `copy_text`/`open_url`/`notify`/`enter_scope`/`retry_query`/插件设置引导/`plugin_command`。查询结果最多 256 项。

### 0.4 存储格式（当前，替代目标 SQLite/对象存储）

| 数据 | 位置（Windows `%LOCALAPPDATA%\Pipit\`；macOS `~/Library/Application Support/Pipit/`，缓存 `~/Library/Caches/Pipit/`） | 格式 |
|---|---|---|
| 设置 | `settings.conf` | 文本 `key=value`，首行 `schema_version=1`，≤64 KiB；无版本键的旧格式按 v0 读取，未来版本回退默认值 |
| 快捷链接 | `quicklinks.tsv` | `keyword<TAB>title<TAB>url-template` 文本 |
| 文件搜索目录 | `folders.txt` | 每行一个绝对目录（最多 32 个） |
| 常用度 | `frecency.tsv` | 条目 ID/次数/最后使用时间；最多 500 条；写盘合并间隔 5 秒，退出/清空刷新；不保存查询文本 |
| 搜索历史 | `search-history.tsv` | 文本记录（有界） |
| 剪贴板历史（可选持久保存） | `clipboard.dat` | 默认仅内存；显式开启持久保存后以明文 `PIPITC03` 保存文本（不加密，ADR-0069）；≤100 条且 ≤512 KiB；关闭/清空即删除 |
| 图标缓存 | `icons/<schema>/` | 磁盘缓存（按格式 schema 隔离并迁移旧缓存） |
| 已安装插件 | `installed-plugins/` | 校验后的 `.pipitpkg` 包；`state.conf` 启用/停用与 Optional 卸载墓碑（必需插件不写卸载墓碑） |
| 插件设置与密钥 | `plugin-data/` | `<id>.conf` 非密钥设置（key=value，≤32 KiB）；`<id>.secrets.dat` 平台密钥保护（DPAPI/Keychain） |
| 插件 KV 存储 | `plugin-data/<id>.kv.dat` | 二进制 `PIPKV01\0`；键名 ≤64 字节、值 ≤4 KiB、键数 ≤64、总量 ≤256 KiB；原子写入；卸载时按策略清除 |
| 插件 native worker | `plugin-workers/<id>.<digest>[.exe]` | 从包释放的已校验可执行文件，按内容摘要命名，升级不覆盖运行中旧文件；清理陈旧版本 |

宿主持久化是直接且同步的文件读写（设置/TSV/二进制），无后台持久化线程、无外键/迁移框架；frecency 写盘防抖 5 秒。`capability-broker` 负责插件 KV 配额与卸载清理，`platform-api` 定义路径。

## 1. 一页结论

产品定义为：**一个可插件化的统一搜索宿主**。

核心只提供搜索框、结果列表、动作面板、通用页面容器、搜索编排和插件运行机制。应用、计算器、剪贴板、网页搜索等能力都由 Provider 提供；内置 Provider 遵守同样的逻辑契约，但可以选择更快的物理实现。

输入 `A` 时，默认结果来自本地应用和宿主热目录。启用的其他搜索源只显示轻量入口，例如「在剪贴板中搜索 A」。用户选中入口后，才启动对应 Provider 并进入该来源的结果页。输入 `clip A` 可直接进入剪贴板搜索。

### 1.1 已冻结的关键决策

| 决策 | v1 方案 |
|---|---|
| 首个平台 | Windows 11 x64；macOS 通过共享 Core 在后续版本接入 |
| UI | Slint 统一 UI，UI 逻辑使用 Rust；`.slint` 视图编译进 Rust 程序 |
| 内核 | Rust，不依赖任何 WebView、Node、Chromium 或 JavaScript Runtime |
| 第三方插件 | Rust SDK 编写，编译为 WASM Component，通过 WIT 调用宿主 |
| 插件进程模型 | 每个被激活的第三方插件使用独立 Worker；空闲超时后退出 |
| 内置重型能力 | 独立 Rust Worker，例如剪贴板采集与数据库查询 |
| 内置热能力 | 受信任的原生 Provider，可静态链接进主进程 |
| 全局搜索 | 只查询宿主热目录与受信任即时求值器，不调用第三方插件 |
| 第三方动态搜索 | 默认使用 `suggest` 或 `scoped`，用户激活来源后才执行 |
| 数据 | 本地优先；SQLite WAL 保存元数据，大对象按内容寻址存磁盘 |
| 账号与云 | MVP 不支持账号、同步、在线市场和团队空间 |
| 旧生态兼容 | MVP 不做 Raycast/uTools 兼容层 |

**【实现状态】** 上表为冻结的 v1.0 目标决策。当前实现的差异：第三方插件是 Rust SDK 编译为 `wasm32-unknown-unknown` 的原始二进制 ABI v3/v4（由 `wasmi` 解释执行，非 WebAssembly Component/WIT 构建）；数据使用配置文件/TSV/二进制文件（见 §0.4），没有 SQLite WAL；macOS Apple Silicon 已作为实验性支持落地（ad hoc 签名、未公证），Windows 11 x64 仍是一等目标；Slint 1.19.1 仍在 `crates/ui`，Windows 使用软件渲染器、macOS 使用 Skia/WGPU；无在线市场/账号/同步。

UI 框架由 `crates/ui` 完全封装。M0 必须确认 Slint 许可证、中文输入法、内存和首帧指标。若许可证不适合闭源产品，改用 Iced；若跨平台 UI 架构无法达到硬指标，再改用两套原生 Rust Shell，Core 与协议均不改变。

## 2. 产品原则

1. **搜索是唯一主界面。** 所有功能从搜索进入，结果可以继续进入声明式详情、表单或动作面板。
2. **逻辑插件不等于动态加载插件。** 内置高频能力可以静态链接，但仍通过统一注册、描述、结果和动作模型接入。
3. **主搜索不等待插件。** 插件只能在受监管的会话中运行，永远没有 UI 同步回调入口。
4. **搜索结果按需深化。** 全局搜索先展示已知对象和来源入口；动态搜索由用户明确激活。
5. **能力按需授予。** 插件默认没有文件、网络、剪贴板和进程权限。
6. **空闲即轻。** 常驻程序只保留热目录和必要服务，第三方插件 Worker 不常驻；内置常驻服务单独设置固定预算。
7. **本地优先。** 无账号也能完整使用，默认不收集搜索内容。

## 3. 非目标

以下内容不属于 v0.1：

- 任意 HTML、DOM、JavaScript 或 Electron 插件兼容。
- 插件自带任意像素 UI、原生窗口或 OpenGL/WebGPU 画布。
- 全盘正文索引、OCR、团队同步、在线插件商店、AI 服务。
- Linux 和移动端。
- 窗口管理器、截图、提醒、翻译等完整工具集合。
- 与 uTools 或 Raycast 的二进制、账号或插件市场兼容。

## 4. 总体架构

以下为 v1.0 目标形态示意；当前 `main` 的真实 crate 图、端口与进程见 §0。

```text
┌────────────────────────── Rust 主进程 ──────────────────────────┐
│ UI Shell（Slint）                                                │
│ 搜索框 · IME · 分组列表 · 预览 · ActionPanel · Form/Detail       │
├──────────────────────────────────────────────────────────────────┤
│ Kernel                                                           │
│ QuerySession · Scope Router · Hot Catalog · Ranker               │
│ Result Merger · Action Engine · View Stack · Frame Scheduler      │
├──────────────────────────────────────────────────────────────────┤
│ Host Services                                                    │
│ Storage · Secrets · Permissions · Scheduler · Capability Broker  │
│ Open/Copy/Notify · Builtin Service Registry · Plugin Supervisor   │
└───────────────┬──────────────────────────────┬───────────────────┘
                │ named pipe / binary RPC      │ native RPC
      ┌─────────▼──────────┐        ┌──────────▼──────────────┐
      │ plugin-host.exe    │        │ builtin clipboard host  │
      │ Wasmtime + 一个     │        │ 以及后续 indexer/OCR     │
      │ Rust WASM 插件实例  │        │ 独立 Rust Worker         │
      └────────────────────┘        └─────────────────────────┘
```

**【实现状态】** 图中 `Wasmtime` 与 `builtin clipboard host` 不是当前实现：WASM 宿主是 `pipit-plugin-host`（wasmi 2.0.6，单插件实例）；剪贴板是宿主内置模块 + 平台 `ClipboardWatcher`，没有 `workers/builtin-clipboard`；没有 SQLite/对象存储服务；`Storage/Secrets` 能力由 `capability-broker` 与 `KernelHost` 提供；UI/事件循环与 kernel 已拆为 `crates/ui`、`crates/kernel`、`apps/launcher/src/shell`。

### 4.1 主进程

主进程负责：

- 原生面板、输入法上下文、焦点、绘制和虚拟列表。
- 搜索状态机、热目录、排序、查询取消和结果合并。
- 注册表、权限、插件安装与监管。
- 存储、密钥、系统打开动作和后台调度。

主进程不加载第三方机器码。`unsafe` 尽量限制在平台绑定和必要 FFI 边界，Kernel 可通过 `#![forbid(unsafe_code)]` 约束。

**【实现状态】** 主进程当前由 `apps/launcher`（Slint 句柄、平台句柄、事件循环、`shell/` 端口实现）、`crates/ui`（Slint 视图与渲染适配）、`crates/kernel`（宿主域逻辑）组成。`pipit-kernel` 通过 `KernelHost` 与 `ActionEffects` 端口隔离 OS/视图调用，并由 Cargo 依赖图强制不依赖 Slint/`pipit-ui`/`pipit-platform*`；kernel 当前未声明 `#![forbid(unsafe_code)]`，`pipit-protocol`、`pipit-capability-broker`、`pipit-plugin-supervisor`、`pipit-platform` 已声明。主进程不加载任何第三方机器码（包括 native worker，均在独立进程运行）。

### 4.2 逻辑插件与物理形态

| 物理形态 | 用途 | 查询执行位置 | 是否允许第三方 |
|---|---|---|---|
| Declarative | 快捷链接、网页搜索、静态目录、简单配置 | 宿主直接执行或查热目录 | 是 |
| Native In-Process | 应用搜索、计算器等短小纯计算能力 | 主进程同步求值，设置微秒级预算 | 仅首方受信任代码 |
| Native Worker | 剪贴板、文件索引、OCR 等 | 独立 Rust 进程 | 仅首方受信任代码 |
| WASM Worker | 第三方动态 Provider、命令和 View 逻辑 | 独立 `plugin-host` 进程 | 是 |

内置应用、计算器、剪贴板和网页搜索都注册为 `builtin.*` 插件，不写进 Kernel 业务分支。Kernel 只知道 Provider 接口、热目录记录和结果模型。

**【实现状态】** 上表是目标形态。当前：`Declarative`（manifest 驱动命令/scope/page/theme）与 `Native Worker`/`WASM Worker` 已实现；`Native In-Process` 的“首方热能力”实际上就是宿主内置模块（`crates/kernel` 等），使用 `BuiltinPluginId` 描述符（`builtin_plugins()` 当前返回 10 个：`builtin.apps`、`builtin.files`、`builtin.calculator`、`builtin.units`、`builtin.transforms`、`builtin.web`、`builtin.clipboard`、`builtin.windows`、`builtin.processes`、`builtin.system`；其中 calculator/units/transforms 描述符及 `builtin.system_settings.*` 枚举变体仅保留设置/解析兼容，宿主内联求值与系统设置页目录路径已退役），不是 `.pipitpkg` 包；随附首方插件是 `plugins/first-party/*` 的 `runtime = native` 独立 worker（必需：agent-sessions、developer-tools、ide-projects、system-tools；Windows 可选：translate）。计算/换算/转换/JSON/Diff/系统设置由随附首方插件拥有并可通过 V5 scope `inline` 参与全局异步内联搜索（JSON/Diff 交互页面仍由启动器静态命令/页面承载）；`pipit-kernel` 不再 `#[path]` 编译插件引擎或目录源码。剪贴板是宿主内置 + 平台事件监听，不是独立 `builtin-clipboard` worker。WASM 首方插件不在随附包中，示例为 `plugins/examples/wasm-hello`（V3）。

### 5.1 Provider 描述

Provider 的静态描述由 Manifest 生成，安装或启用后进入宿主注册表：

```text
ProviderDescriptor
  id
  title
  description
  icon
  keywords[] / aliases[]
  surfaces[]: suggest | scoped | inline
  input_hint
  priority_class
  permissions[]
```

宿主读取描述不需要启动插件。`surfaces` 中每项是一个展示入口，可以组合使用。例如剪贴板同时声明 `suggest` 和 `scoped`。第三方插件只能使用 `suggest` 和 `scoped`。

### 5.2 Provider 模式

| 入口 | 行为 | 默认使用者 |
|---|---|---|
| `suggest` | 全局结果下方显示「在 X 中搜索当前文本」入口 | 所有动态搜索源 |
| `scoped` | 输入关键词直接进入，如 `clip A`、`f report` | 所有搜索源 |
| `inline` | 动态结果经防抖/缓存/有界异步查询并入全局结果流 | 仅随附受信首方插件（`InstalledPlugin.bundled` 随附包字节一致 + 固定 ID + V5 scope `inline = true`）；第三方声明被忽略 |

这些入口不是互斥枚举。例如 Provider 可以同时提供 `suggest` 和 `scoped`。`inline` 是额外的受信任能力，不阻塞即时结果：Kernel 先同步提交本地热结果，然后经防抖/缓存/有界批量异步查询随附受信首方插件的 `inline = true` scope，完成后按 `generation`/request ID/插件/scope/query 校验并合并在本地结果之前；停用、缺失 `required` 设置或第三方已声明 `inline` 的插件不参与。

### 5.3 全局查询流程

1. 热键显示已预热面板，提交空查询初始 Frame。
2. 输入变化进入 `QuerySession`，先规范化 Unicode、大小写和搜索字段。
3. Scope Router 匹配关键词、别名和显式前缀。
4. 全局模式同步查询热目录（按默认来源过滤，默认不扫文件/窗口/进程），得到应用、静态对象、命令和宿主本地结果；未锁定 `all` query 随后经防抖/缓存/有界批量向默认来源已开启的随附受信首方插件 `inline = true` scope 异步发起查询（默认开发者工具/系统设置；缺失 `required` 设置或停用插件跳过），成功结果校验 generation/request ID/插件/scope/query 后合并在本地结果之前。深度来源只在对应 Tab 进入后走 scoped 动态查询与按需刷新。
5. Kernel 根据启用状态、固定状态、最近使用和来源提示生成一至三个轻量「在其他来源中搜索」入口。
6. 用户选择提示后进入 Provider 作用域，输入文本继续保留。
7. Supervisor 启动或复用该 Provider 的 Worker，异步返回结果批次。
8. 每个请求携带递增 `generation`；取消、过期或超时结果直接丢弃。
9. 动作执行由 Action Engine 统一调度，结果以 toast、确认框或新的 View 返回。

### 5.4 排序与分区

- 匹配质量分为精确、前缀、词首、包含、模糊和拼音匹配。
- 热排序由匹配分、固定、本地 frecency 和来源先验组成，相同输入得到确定性顺序。
- 应用和显式命令优先于外部来源提示。
- 每个动态 Provider 每次最多返回有限结果，不能挤占即时结果。
- 用户可固定、隐藏、设置别名和重置学习数据。
- 空查询只显示固定项、最近使用和已启用的来源入口，不显示运营内容。

### 5.5 激活示例

```text
A
最佳匹配
  A 应用
应用
  A Studio
在其他来源搜索
  在剪贴板中搜索 “A”

选择剪贴板提示后：

[剪贴板] A
  剪贴板记录 1
  剪贴板记录 2
```

## 6. 插件系统

### 6.1 插件贡献

插件可以贡献：

- `catalog`：静态或后台刷新的对象、命令、别名和关键词。
- `provider`：带描述的作用域搜索源。
- `action`：执行逻辑、进度、确认和反馈。
- `view`：声明式列表、网格、详情、表单、表格、Markdown、代码和图片。
- `background`：宿主调度的任务或可订阅事件。

View 不是任意 UI 树。宿主限制节点类型、数量、嵌套深度和文本大小，并由自身负责虚拟化、键盘导航、主题和可访问性。

### 6.2 Rust SDK 与 ABI

- 插件使用官方 Rust SDK 编写。
- 接口用 WIT 定义，编译为 WebAssembly Component Model。
- 宿主固定支持一组 WIT 包版本，插件 Manifest 声明兼容范围。
- 插件发布 `.wasm`、`manifest.toml`、图标和资源，不要求用户安装 Rust 工具链。
- 禁止以动态库方式把 Rust 插件加载到主进程。
- 外部 RPC 使用版本化二进制协议，不使用 localhost HTTP。

**【实现状态】** 当前未使用 WIT/Component Model/Wasmtime。WASM 插件由 Rust SDK v4 编译为 `wasm32-unknown-unknown`，通过原始二进制 ABI（当前 v4，兼容 v3；guest 可用可选导出 `pipit_abi_version()` 返回 4 探测）与 `pipit-plugin-host` 交互；宿主↔native worker 按清单版本协商 RPC v3（V1–V4）或 v4（V5），宿主↔`pipit-plugin-host` 固定 v4。`wit/pipit-plugin.wit` 仅为契约文档，不参与构建；`sdk/rust` 不依赖任何宿主/运行时内部 crate。SDK/协议统一 512 KiB 帧上限、256 条结果上限；编码必须显式指定版本。

### 6.3 Manifest 基本字段

```toml
[plugin]
id = "com.example.search"
name = "示例搜索"
version = "0.1.0"
host_api = "^1"
runtime = "wasm"

[[providers]]
id = "example"
title = "示例来源"
keywords = ["ex", "示例"]
surfaces = ["suggest", "scoped"]

[permissions]
network = ["api.example.com"]
storage = true
```

最终字段以 `crates/protocol` 和 WIT 文件为准。

**【实现状态】** 上面的 TOML 是目标示意，不是当前解析格式。当前清单是行式文本，首行魔数为 `PIPIT-PLUGIN-V5`（兼容 V1–V4），字段以 `[plugin]`、`[permissions]`、`[scope.*]`、`[command.*]`、`[page.*]`、`[setting.*]`、`[theme]`、`[tray.*]`、`[context_action.*]` 分节；完整字段与 V5 增补见 `docs/plugin-package-spec.md`。V5 配对 RPC v4/SDK v4/WASM ABI v4，并新增 scope 级 `surfaces = suggest`、`suggest_label`、`suggest_priority`、`[setting.*] required`、`[plugin] query_timeout_ms`；V1–V4 旧包继续解析，V5 拒绝 command 级 `surfaces`。

### 6.4 生命周期

```text
install -> validate -> index descriptors -> disabled
-> activated on demand -> running -> idle -> terminated
-> update/uninstall
```

插件启用后，宿主只读取 Manifest 和已发布目录。第三方 WASM Worker 和按需原生 Worker 仅在命令、Provider 或 View 真正需要时启动。WASM Worker 默认空闲 30 秒退出；存在运行中的用户任务时可延长，任务结束重新计时。需要持续接收系统事件的内置服务单独定义常驻预算，不能借此变成第三方插件的默认能力。

**【实现状态】** 懒启动、空闲 30 秒回收、连续失败熔断（3 次/30 秒冷却）、超时强杀已实现；当前每插件一个 worker 进程/有界 lane（最多 4 个活跃 lane、全局排队上限 64，队列满时拒绝/降级）。启用/停用与 Optional 卸载墓碑写入 `installed-plugins/state.conf`；必需随附插件可停用不可卸载，Optional 可停用/卸载并清除包、worker、设置、密钥与 KV 存储。清单的静态 scope/命令/页面只描述能力，不启动 worker。

### 6.5 能力权限

**【实现状态】以下为 v1.0 目标能力集；当前实际权限字段见本节末尾注记。**

MVP 提供最小能力集：

- `storage`：独立 KV、结构化存储和配额。
- `http`：宿主代理的网络请求，按域名授权。
- `clipboard.write`：写入剪贴板，读取能力只授予受信内置插件。
- `open`：打开 URL、文件或应用。
- `notify`：系统通知。
- `secrets`：保存 API Key 到系统凭据库。
- `ui`：Toast、确认框和声明式 View。
- `scheduler`：宿主调度的后台任务。

MVP 不向第三方插件开放通用文件系统遍历、原始进程执行、全局热键监听或剪贴板监听。这些能力在接口和威胁模型完成后再逐项增加。

**【实现状态】** 当前 `[permissions]` 实际字段（`crates/protocol/src/plugin.rs` 的 `PluginPermissions`）：`network`（域名白名单，最多 16 个，SSRF 阻断）、`storage`（独立 KV，配额见 §6.6）、`secrets`（DPAPI/Keychain 保护）、`clipboard_write`（写剪贴板，≤64 KiB）、`open`、`notify`、`filesystem_read`（按精确根授权、单次有界读取，上限 24 个根）、`process_spawn`（可执行文件名/结构化 argv，不经 shell 拼接）、`window_control`、`process_control`、`system_actions`（逐项声明）。`http` 对应 `network` 能力；`scheduler`、通用 `ui` 与结构化插件存储尚未实现。对 WASM 插件这些检查是执行边界；对 native（首方/受信原生）插件是宿主 API 合约与审计点，**不是安全沙箱**——恶意原生代码可绕过宿主 API 直接调用 OS；原生插件安装即信任决策。

### 6.6 隔离与配额

v0.1 默认值，后续通过基准调整：

| 项目 | v0.1 目标默认限制 | 当前实现（2026-12-26） |
|---|---|---|
| 每插件进程 | 一个被激活第三方插件对应一个 Worker | 每激活插件一个 worker 进程；每插件有界 lane（全局最多 4 个活跃 lane、排队上限 64）、空闲 30 秒回收 |
| WASM 线性内存 | 32 MB，可由用户在明确提示后提高到 64 MB | `wasmi` StoreLimits 16 MiB（更严，无用户上调入口） |
| Host 进程内存 | 软限制 96 MB，硬限制 128 MB | 未实现 Job Object 或 96/128 MB 主机进程限制；WASM 16 MiB + 超时强杀 + 熔断 |
| 单次查询 CPU | 默认 50 ms；超限可中断 | 燃料预算 50,000,000/调用，单次最多 32 次宿主能力调用；无 50 ms 墙钟上限 |
| 单次本地查询墙钟 | 300 ms | 查询超时默认 2000 ms（V5 `query_timeout_ms` 1000..=8000，>2000 需声明 `network`），超时强杀 worker |
| 网络请求 | 独立超时，可取消，不计为 CPU 阻塞 | 5 秒超时；请求 ≤64 KiB、响应 ≤256 KiB；受查询剩余预算约束；Windows 传输不跟随重定向；SSRF/白名单校验 |
| 单批结果 | 最多 10 条，单批不超过 256 KiB | RPC 单次结果最多 256 项（超限解码拒绝），帧上限 512 KiB |
| 单次查询总结果 | 默认最多 50 条，继续加载需要用户操作 | 协议上限 256 项；本地结果条数由设置控制（10–50，建议 3–20） |
| View 限制 | 2000 个节点、深度 32、单字符串 64 KiB | 无任意 View 树；声明式页面最多 8 页/64 项/6 动作、正文 ≤16 KiB；动态详情 ≤24 块/16 KiB/详情、≤6 动作、每查询 ≤16 条带详情且总量 ≤64 KiB |
| 更新频率 | 最多 20 次/秒，由宿主合并到渲染帧 | 动态查询防抖 300 ms；会话缓存仅内存（8 项、≤256 KiB、60 秒）；无显式 20 次/秒上限 |
| 存储配额 | 默认 50 MB，敏感和大对象由宿主管理 | 仅独立 KV：≤64 键、键 ≤64 字节、值 ≤4 KiB、总量 ≤256 KiB；无结构化存储/大对象配额 |
| 静态目录贡献 | 默认每插件最多 2000 条，超出的内容必须通过动态 Provider 查询 | 无第三方静态目录贡献 API；清单静态项上限：16 scope、64 command、16 setting、8 page、8 tray、16 context action（插件总数 ≤64） |

超过硬限制立即终止 Worker。连续超时进入慢插件状态，只保留直接作用域访问；重复崩溃或超限后暂停并通知用户。

**【实现状态】** 当前落地的是上表右列的参数化限制：超时/熔断/强杀/燃料与内存限额/帧与结果上限/详情与 KV 配额已实现；Job Object、96/128 MB 主机进程限制、用户可调 WASM 内存、20 次/秒合并上限与 50 MB 结构化存储配额未实现（目标项）。

### 6.7 安装包与签名

插件包包含 `manifest.toml`、`plugin.wasm`、图标资源和校验清单。宿主在安装时校验版本、WIT 兼容范围、文件大小和签名。普通模式只接受由已导入发布者密钥签名的包；开发模式允许加载本地未签名包并持续显示警告。MVP 不建设在线市场，只支持内置安装和本地安装。

**【实现状态】** 实际容器为 `.pipitpkg`：单文件 UTF-8 文本包（≤256 KiB，首行 `PIPIT-PLUGIN-V5`，兼容 V1–V4）或 ZIP 归档（≤8 MiB、总解压 ≤8 MiB、≤64 条目、Stored/Deflate + CRC-32，拒绝目录穿越/重复/加密条目）；根清单为 `manifest.pipit`/`manifest.txt`/`manifest.ini`，可选 `plugin.wasm`、`assets/icon.png`、`native/<target-triple>/plugin[.exe]`（旧根 `plugin.exe` 仅作 Windows 兼容）。安装校验清单/版本/运行时/目标架构/归档与字段上限；**签名校验、发布者密钥导入与开发模式警告未实现**。当前只支持随附安装与本地 `pipit plugin install`，无在线市场。

## 7. UI 与交互

### 7.1 单一窗口

- 全局热键显示或隐藏面板，支持多显示器按鼠标所在屏或上次屏打开。
- 窗口失焦默认隐藏，用户正在执行确认或长任务时保持状态。
- 面板可调整宽高，记住每个显示器的位置和尺寸。
- 搜索框使用系统输入法上下文，不自行模拟中文 IME。
- 列表只创建可见行和少量缓冲行。

### 7.2 键盘模型

| 按键 | 行为 |
|---|---|
| `↑` / `↓` | 移动选择 |
| `Enter` | 执行默认动作；选中来源提示时进入来源 |
| `Ctrl/Cmd+K` | 打开动作面板 |
| `Ctrl/Cmd+Enter` | 执行次级动作，存在时 |
| `Backspace` 在空作用域输入时 | 返回全局搜索 |
| `Esc` | 返回上一层；根页面隐藏面板 |

平台专属键位在平台适配层映射为语义事件，Core 不直接识别系统扫描码。

### 7.3 页面模型

根页面是搜索。插件只能通过 `ViewHost` 推入详情、表单、表格、选择器和确认页面。View 栈由 Kernel 管理，任何页面都能通过 `Esc` 返回上一层或根搜索。

**【实现状态】** 当前页面模型由 kernel（`crates/kernel/src/kernel/pages.rs`、`navigation.rs`）与 shell 共同管理，插件页面仅支持清单声明式 `list`/`detail` 页（最多 8 页、每页 64 项、最多 6 个页面动作，正文 ≤16 KiB）及动态结果的纯文本详情块（`heading`/`paragraph`/`key_value`/`list`/`copyable`/`notice`）；没有通用 `ViewHost` 组件树、表单/表格/Markdown/图片插件视图。设置页、插件中心、确认框、Toast 由宿主 Slint 渲染。

## 8. 数据与存储

### 8.1 宿主数据

- `metadata.db`：设置、插件注册、启用状态、权限、frecency、固定项。
- SQLite 使用 WAL、外键和迁移版本，页缓存设置上限。
- 图标和缩略图不直接常驻内存，使用磁盘缓存和固定大小内存 LRU。
- 搜索历史和剪贴板内容不进入普通日志。

**【实现状态】** 没有 `metadata.db`、SQLite WAL、外键或迁移框架，也没有 `crates/storage`；当前使用配置文件/TSV/二进制文件与平台密钥保护，完整清单见 §0.4。`rusqlite` 只被 `agent-sessions`、`ide-projects` 两个首方原生 worker 链接，用于只读上游 Agent/IDE 数据库，不属于宿主元数据存储。

### 8.2 插件数据

插件只通过 `storage` 能力访问自己的命名空间。卸载时默认询问是否保留数据；禁用插件不删除数据，但立即停止 Worker、后台任务和搜索贡献。

**【实现状态】** 当前只有独立 KV（`plugin-data/<id>.kv.dat`，二进制 `PIPKV01\0`，键/值/总量配额见 §6.6），没有结构化存储或多命名空间对象存储；禁用插件保留数据并停止 worker/贡献；卸载（含 Optional 内置卸载）按流程删除 KV 与 `.conf`/`.secrets.dat`；无“卸载时询问保留数据”的 UI。

### 8.3 敏感数据

剪贴板插件默认关闭，首次启用明确说明记录范围。默认忽略 Window 标记为敏感或禁止剪贴板监听的格式，并允许用户暂停记录。MVP 数据保存在当前用户 ACL 保护的应用目录，不进入云同步；静态加密列为后续安全增强项。

**【实现状态】** 已实现默认关闭、敏感格式/禁止历史标记跳过、暂停/清空、只读 `CF_UNICODETEXT`、不写日志；可选文本持久保存以明文 `PIPITC03` 写入 `clipboard.dat`（≤100 条/512 KiB，含固定状态；图片仅会话内），关闭或清空即删除；剪贴板历史内联显示在「剪贴板」标签下，短文本行内展示，长文本/图片按需弹出预览对话框（ADR-0069）。插件密钥 `secrets` 仍使用 DPAPI/Keychain 保护写入 `plugin-data/<id>.secrets.dat`，不回显、不进入日志。

## 9. 仓库结构

**【实现状态】** 下面的目录树是 v1.0 目标结构，其中 `crates/storage`、`workers/builtin-clipboard`、`plugins/builtin/*`、`tools/xtask`、`docs/wit` 当前**均不存在**；真实结构见 §0.2（19 个 workspace 成员：`apps/launcher`、11 个 `crates/*`、`workers/plugin-host`、`sdk/rust`、`plugins/first-party` 下 5 套原生插件；`plugins/examples` 为示例包；`tools/` 仅脚本；`wit/` 为契约文档）。

```text
apps/
  launcher/                 主程序入口
crates/
  ui/                       Slint 界面、Frame 渲染和平台输入适配
  kernel/                   查询会话、作用域、排序、动作、View 栈
  catalog/                  热目录、拼音字段、frecency、固定项
  protocol/                 Manifest、Frame/Event、RPC、WIT 绑定
  storage/                  SQLite、迁移、对象存储、配额
  platform-api/             无操作系统依赖的路径与能力契约
  platform/                 按目标系统选择宿主适配器
  platform-windows/         Windows 热键、窗口、剪贴板、应用枚举、系统动作
  platform-macos/           macOS AppKit、Accessibility、Keychain、Carbon 与系统动作
  plugin-supervisor/        安装、进程管理、健康状态、熔断
  capability-broker/        权限、HTTP、Secrets、Open、Notify
workers/
  plugin-host/              Wasmtime 与单个 WASM 插件实例
  builtin-clipboard/        剪贴板采集、索引和查询
plugins/
  builtin/apps/
  builtin/calculator/
  builtin/web/
  builtin/clipboard/
  builtin/system/
  builtin/plugins/
  builtin/devkit/
  examples/
sdk/
  rust/                     Provider、View、Capability 的 Rust SDK
docs/
  wit/                      接口定义与兼容规则
tools/
  xtask/                    构建、打包、签名、基准和一致性测试
```

内置插件使用 `builtin.*` 命名空间，和第三方注册流程一致。应用与计算器可以是静态链接的 `Native In-Process` 实现；剪贴板是原生 Worker；DevKit 用 Rust/WASM 构建，作为 WASM 链路的金丝雀插件。

**【实现状态】** 当前 `builtin.*` 命名空间是宿主内置模块的描述符（`crates/kernel/src/plugins.rs`），不是 `.pipitpkg` 包，也不走第三方安装流程；随附首方插件使用 `com.pipit.*` ID，位于 `plugins/first-party/*`（原生 worker）。WASM 金丝雀示例为 `plugins/examples/wasm-hello`（V3），不是随附 `builtin.devkit` 包。

## 10. MVP 初始功能

### 10.1 核心功能

| 编号 | 功能 | 验收标准 |
|---|---|---|
| C1 | 全局热键与原生面板 | 热键可在运行中修改；隐藏/显示无闪烁；面板不创建浏览器引擎 |
| C2 | 统一搜索与热目录 | 应用、命令、静态对象可合并排序；输入后下一渲染帧出现热结果 |
| C3 | 来源提示与作用域 | 输入 A 可显示「在剪贴板中搜索 A」；选择后保留查询并进入来源；支持 `clip A` |
| C4 | 结果与动作 | 默认动作、动作面板、确认、Toast、错误隔离和返回根页面 |
| C5 | 声明式 View | 至少支持列表、详情、表单、确认和图片；宿主负责键盘导航与虚拟化 |
| C6 | 插件管理与安全 | 本地安装、启用、禁用、卸载、权限查看、健康状态和数据清理 |
| C7 | 数据与诊断 | 设置、frecency、索引可迁移；可导出本地诊断信息，默认不上传 |

### 10.2 首发内置插件

| 插件 | v0.1 功能 | 物理形态 |
|---|---|---|
| 应用搜索 `builtin.apps` | 枚举已安装应用、稳定图标、启动、显示位置、固定；名称、别名、拼音和首字母匹配 | Native In-Process |
| 计算与转换 `builtin.calculator` | 四则运算、括号、百分比、幂；常见长度、重量、温度、时间换算 | Native In-Process，短预算即时求值 |
| 网页搜索与快捷链接 `builtin.web` | 预置 `g`、`b` 等可编辑快捷链接；自定义 URL 模板；打开默认浏览器 | Declarative |
| 剪贴板历史 `builtin.clipboard` | 默认关闭；启用后记录文本，去重、搜索、固定、复制、删除、清空、暂停；显示「在剪贴板中搜索」来源 | Native Worker；启用期间保留事件驱动的轻量监听，查询和整理按需执行 |
| 系统动作 `builtin.system` | 锁屏、打开 Windows 设置、打开应用数据目录、退出 Pipit；破坏性动作必须确认 | Native static actions |
| 插件中心 `builtin.plugins` | 已安装/内置插件、启停、权限、搜索源入口排序、健康指标、索引重建、重置学习数据 | System View |
| 开发者工具箱 `builtin.devkit` | Base64、URL 编解码、UUID、时间戳；命令和表单；作为 WASM SDK 一致性样本 | Rust/WASM |

剪贴板 v0.1 只记录文本。图片、文件列表、富文本和 OCR 放到后续版本，避免首版存储、加密和缩略图复杂度拖慢主线。

**【实现状态】** 上表是 v0.1 目标清单，当前实现已扩展并部分调整形态：
- 宿主内置模块描述符（`builtin_plugins()` 共 10 个）：`builtin.apps`、`builtin.files`、`builtin.calculator`、`builtin.units`、`builtin.transforms`、`builtin.web`、`builtin.clipboard`、`builtin.windows`、`builtin.processes`、`builtin.system`；其中 calculator/units/transforms 描述符仅为既有设置 UI/列表兼容保留，宿主内联求值与系统设置页目录路径已退役（ADR-0053），`BuiltinPluginId::SystemSettings*` 枚举变体仍可解析但不再由 `builtin_plugins()` 返回。剪贴板不是 `builtin.clipboard` 独立 worker；**DevKit（`builtin.devkit`）未作为内置模块或随附包实现**。
- 插件中心（原 `builtin.plugins`）以设置页「插件」呈现（安装/启停/卸载 Optional/权限/顺序/恢复内置），不是 `BuiltinPluginId` 或独立包。
- 随附首方插件包（`plugins/first-party/*`，全部 `runtime = native`）：Required `agent-sessions` 0.2.1、`developer-tools` 0.2.0（V5，6 个 scope `inline = true`）、`ide-projects` 0.4.0、`system-tools` 0.2.0（V5，`settings` scope `inline = true`）；Optional `translate` 0.1.0（仅 Windows 随附）。macOS 随附 4 个 Required、不含 translate。
- 示例：`plugins/examples/` 下声明式 `.pipitpkg`（dev-workbench、hello-tools 与 6 套主题）和 `wasm-hello`（V3 WASM 示例）。WASM 动态插件示例未随应用发布为必需首方包。
- 文件搜索是常用目录 + `folders.txt` 的有界快照（非完整 NTFS 索引）；OCR、完整文件索引 worker、图片剪贴板等仍为目标/后续项。

### 10.3 明确延后

| 版本方向 | 功能 |
|---|---|
| v0.2 | 文件名搜索与独立索引 Worker、文本片段、剪贴板图片/缩略图、更多系统动作 |
| v0.3 | macOS UI 与平台服务、窗口管理、OCR/截图、脚本命令 |
| 后续 | 笔记、提醒、翻译/AI、在线插件市场、可选账号同步、受控文件系统与进程能力 |

文件搜索延后不等于架构不支持。它会作为 `builtin.files` Provider 和独立索引 Worker 接入，不修改 Kernel。

## 11. 性能与体验门槛

### 11.1 M0 必须通过

| 指标 | 目标 |
|---|---|
| 主进程隐藏私有内存 | ≤35 MB；第三方 WASM Worker 和按需原生 Worker 全部退出 |
| 面板可见附加内存 | 总进程树 ≤65 MB，不含用户主动打开的动态插件；内置常驻服务按自身预算计入 |
| 热键事件到面板首帧 | P95 ≤30 ms |
| 输入到下一帧热结果 | P95 ≤16 ms |
| 20,000 条热目录匹配计算 | P95 ≤4 ms，单线程 |
| 空闲 CPU | 10 分钟平均 <0.1%，事件驱动，无持续轮询 |
| 静态命令内存 | 增加 1000 条静态对象不明显增加空闲私有内存 |
| 后台工作 | 索引、缓存整理和预取在查询期间主动让路 |

这些是构建门槛，不是宣传数字。若 Slint 统一 UI 无法达到，先记录基线和差距，再决定优化、更换渲染后端或切换到原生 Rust Shell。

**【实现状态】** 基准采样与记录在 `apps/launcher/src/benchmark.rs`、`windows_metrics.rs`，历史结果位于 `docs/benchmarks/`（含 M0-01、v0.1、v0.4.0 内存、macOS arm64、translate 等记录）；本轮文档对齐未重跑基准，当前门槛验证边界见 `docs/status.md`。

### 11.2 插件性能与故障门槛

- UI 线程等待第三方 RPC 的次数必须为 0。
- 每按一次普通字符，启动第三方 Worker 的次数必须为 0。
- 启用剪贴板插件时，其事件监听服务隐藏常驻内存 ≤12 MB；未启用时为 0，查询 Worker 空闲后仍退出。
- 死循环插件在到达 CPU 硬上限后被终止，热搜索延迟不出现可测退化。
- 内存炸弹插件在达到线性内存或进程硬上限后被终止，主进程不增长。
- 10 个同时启用的第三方 Provider 不会在安装或空闲时各保留一个 Worker。
- Worker 被杀后不丢配置和持久数据，下一次激活可以恢复。
- 连续超时或崩溃的插件进入降级状态，不影响其他 Provider。

### 11.3 与 uTools 的对比方式

对外宣称「降低一个数量级」前，必须在同一台机器、同一系统、相同剪贴板和启用功能下测量完整进程树：

- 安装后不打开插件，隐藏稳定 5 分钟和 30 分钟。
- 冷启动、热启动、热键唤起各测至少 30 次。
- 内置搜索、文件查询和等价动态插件分开统计。
- Windows 记录私有工作集、提交内存和 GPU 资源。
- 比较必须包含 Worker；Worker 已退出时单列，不能把冷启动成本隐藏掉。

## 12. 测试与发布

### 12.1 自动化测试

- Kernel 和 Catalog 的无界面单元测试、属性测试和确定性排序测试。
- WIT 版本兼容测试及 Rust SDK 示例插件。
- 插件故障注入：死循环、内存炸弹、崩溃、消息洪泛、超大 View、网络挂起。
- UI 自动化：中文输入、键盘导航、多显示器、DPI、高对比度和最小窗口尺寸。
- 持续基准：热键首帧、按键到帧、热目录规模、内存水位、空闲唤醒和泄漏。
- 24 小时运行与重复 10,000 次查询测试，内存不能持续增长。

### 12.2 里程碑

时间参考按 1–2 名熟悉 Rust 和 Windows 客户端开发的工程师估算，不含云服务、在线市场和旧插件兼容。

| 里程碑 | 时间参考 | 交付和出口条件 |
|---|---|---|
| M0 性能骨架 | 4 周 | 工程骨架、Slint 面板、热键、热目录、应用搜索、计算器、来源提示、基准工具；通过 11.1 |
| M1 可运行 MVP | 第 5–10 周 | 插件协议、WASM Worker、插件中心、网页快捷链接、剪贴板、系统动作、DevKit；通过故障隔离测试 |
| M2 v0.1 发布 | 第 11–14 周 | 安装包、首次运行、权限说明、迁移、恢复、性能与泄漏测试、SDK 示例、发布说明 |
| v0.2 | 后续 | 文件搜索、文本片段、图片剪贴板、索引 Worker 和稳定性增强 |
| v0.3 | 后续 | macOS、窗口管理、OCR、脚本能力和更多首方插件 |

**【实现状态】** §12.2 的里程碑/时间表是 2026 年 12 月中的 v1.0 计划记录；实际里程碑与验证结果（v0.9.0 已发布、kernel crate 提取、首方插件包、macOS 实验性支持等）以 `docs/status.md` 与 `docs/decisions.md` 为准。本表保留为目标历史，不代表当前未完成项清单。

### 12.3 v0.1 发布定义

满足以下条件才发布：

1. 全新安装无需配置即可通过热键搜索并启动应用。
2. 输入普通查询不会启动任何第三方 Worker。
3. 启用剪贴板插件后，全局查询出现来源提示，`clip 查询` 可直接进入。
4. DevKit 作为完整 Rust/WASM 插件完成安装、作用域查询、存储、表单、权限拒绝和卸载流程。
5. 故障注入插件不会让主界面无响应，且可被自动降级或暂停。
6. 性能门槛、24 小时运行和内存泄漏测试通过。
7. 无账号、无云端依赖，卸载可清理主程序和用户选择删除的插件数据。

## 13. 主要风险与应对

| 风险 | 应对 |
|---|---|
| Slint 的性能或许可证不适合产品 | UI 边界独立；M0 阶段验证；准备 Iced 和原生 Rust Shell 两条后备路线 |
| 中文 IME、焦点和窗口行为出现平台问题 | M0 就测试真实输入法，不用英文键盘事件模拟代替 |
| 统一 UI 导致空闲内存高于预期 | 选择最低内存渲染后端，避免常驻 GPU 场景和大缓存；M0 以实际进程树决定 |
| 第三方插件冷启动慢 | 静态描述不启动 Worker；先显示作用域加载态；预编译 WASM；空闲即退出 |
| 插件滥用资源 | 独立进程、WASM 限额、CPU 中断、超时、消息限额、熔断和健康页面 |
| 剪贴板包含敏感内容 | 默认关闭、敏感格式忽略、暂停、清空和本地隔离；后续增加静态加密 |
| MVP 被文件索引和 OCR 拖大 | 首版聚焦热目录、声明式来源、剪贴板文本和一个 WASM 金丝雀，文件/OCR 后置 |

## 14. 架构验收场景

以下场景全部通过，才能说明架构按设计工作：

1. 输入 `A`，应用结果在下一帧出现；剪贴板 Provider 只贡献一行提示，不启动 Worker。
2. 选中提示进入剪贴板来源，Worker 加载期间主列表仍可按键和返回。
3. 输入 `clip 密码` 直接进入剪贴板来源，旧查询结果不会覆盖新查询。
4. 一个 WASM 插件进入死循环，达到 CPU 上限后 Worker 被终止，主界面热键和输入延迟不退化。
5. 一个 WASM 插件尝试创建超大字符串或无限结果批次，被内存、消息和结果配额阻止。
6. 停用剪贴板插件后，来源提示立即消失，后台记录停止，数据按用户选择保留或删除。
7. 安装新静态插件后，其命令进入热目录；普通查询无需启动该插件 Worker。
8. 所有外部 Worker 退出并隐藏 30 分钟后，主程序内存回到 M0 规定范围。

## 2026-12-20 架构增补：受信原生 worker 与动态首方包

本增补与 ADR-0029 一起解释当前实现；早期只列 WASM worker 的段落不再代表完整边界。

| 运行时 | 代码位置 | 隔离边界 | 能力约束 |
| --- | --- | --- | --- |
| 进程内受信核心 | Pipit 主进程 | 无独立隔离，属于产品代码 | 直接 Rust API |
| 声明式插件 | 数据载入主进程 | 无代码执行；不支持的动态页面/脚本 | manifest 白名单动作 |
| WASM worker | 独立 `pipit-plugin-host` | Wasmi 内存/CPU/超时/进程崩溃隔离 | 宿主强制 capability，不能绕过 |
| 原生 worker | 独立 `plugin` / `plugin.exe` | 独立进程、超时、强杀、熔断；不是安全沙箱 | 走宿主 API 时有权限/目标检查；恶意原生代码可绕过 |

宿主把 `.pipitpkg` 作为分发单位，把 `plugin.wasm` 或 `native/<target-triple>/plugin[.exe]` 作为执行单位，并按当前系统的目标和架构选择原生文件。原生 worker 从已校验归档释放到按内容摘要命名的文件，升级不会覆盖运行中的旧可执行文件。插件主进程从不 `dlopen`/链接插件库。

动态导航和查询分成两件事：manifest 的 scope 树立即构成静态一级/二级 tab；进入动态 scope 后才向插件服务提交 query。`parent = host:<scope>` 让独立包把子 scope 注入宿主已有分类，而不要求宿主 provider 预先知道插件。查询在独立服务线程执行，服务邮箱只保留最新待执行查询和动作并优先卸载；UI 用 request ID/generation 接收结果，取消、超时和旧结果丢弃均不依赖 UI 线程。

Agent 会话插件是这条链路的首个完整样例：宿主只提供有界文件读取与结构化进程启动，插件自己理解 Codex/Claude/OpenCode 的私有存储格式并生成恢复参数。桌面端只启动配置应用，不伪造无法保证的会话锚定；终端端按 Agent 的参数格式恢复指定 ID；IDE 端只打开工作目录。

## 能力与威胁边界

- `capability-broker` 对 WASM 调用是执行边界，对原生调用是宿主 API 合约和审计点。不能据此声称原生插件被沙箱隔离。
- `filesystem_read` 是按根授权和单次有界读取，不是文件系统虚拟化；若授予用户主目录或授予可执行任意脚本的进程，实际风险会接近授予该用户权限本身。安装时必须把权限摘要当作信任决策。
- 结构化进程启动避免把插件参数拼成 cmd/PowerShell 命令，但允许的 CLI 自身仍可能读写文件；`process_spawn` 是高能力权限。
- 窗口/进程采用 HWND+标题、PID+名称双重 guard，危险系统动作由用户再次确认；这些措施防误操作和界面中的陈旧目标，不防已受信原生代码直接调用 Windows API。

## 验收架构

协议和 broker 用纯 Rust round-trip/拒绝/配额测试覆盖；系统动作映射用 mock `SystemHost` 覆盖，禁止自动化触发真实锁屏或关机。首方包通过 `scripts/validate-first-party-plugins.ps1` 在临时 `LOCALAPPDATA`/`USERPROFILE` 中构建、打包、校验、安装、造会话文件、执行 `pipit plugin smoke` 并卸载，证明包不依赖宿主编译期链接即可运行。

## 2026-12-26 架构增补：V5 来源提示、动态详情与有界插件执行

本增补与 ADR-0046 至 ADR-0050 一起解释当前设计；早期只列 `inline`、单插件服务线程或四个随附首方的段落不再代表完整边界。

### 内置 Optional 随附插件

随附插件分两类：`Required`（现有四个首方：Agent 会话、开发者工具、IDE 项目、系统工具）与 `Optional`（白名单仅 `com.pipit.translate`，当前仅 Windows 随附）。两类在已安装包字节与随附包逐字节一致时满足 `bundled=true`，可信身份仍只来自随附目录中通过校验的固定 ID（同 ID 但来源不同的安装按用户插件处理）。`Optional` 可停用、可卸载；卸载写入 `state.conf` 的 `<id>=uninstalled` 墓碑并删除包、worker、设置、密钥与 KV 存储，启动/CLI 同步遇到墓碑跳过自动安装/升级；设置页「恢复内置插件」或显式安装随附包可恢复，恢复后默认启用且需重新配置密钥。macOS 构建、安装包与便携 zip 继续只有四个随附包，不注册翻译 scope/来源提示；待 `platform-macos` 原生 HTTP 实现后再放开。`plugin list` 新增 `bundled=required|optional|none` 列，末列保持 `source=bundled|user`。

### 清单 V5、来源提示与动态详情

- `PIPIT-PLUGIN-V5` 允许 `[scope.<id>] surfaces = suggest`、`suggest_label`、`suggest_priority`，`[setting.<key>] required`（仅 String/Secret），以及 `[plugin] query_timeout_ms`；V5 拒绝 command 级 `surfaces`，V1–V4 旧包继续解析但宿主不消费。
- 宿主仅基于静态清单与设置缓存生成来源提示：本地结果优先，入口追加在「在其他来源」分组末尾，最多 3 条（每插件最多 1 条），不启动 worker、不联网、不占结果数量上限、不进入“查看全部”、不受 `hide_empty_tabs` 影响。本地无结果时默认选中首条提示（Enter 直接进入翻译 scope）；有本地结果时需 `↓` 选中，或用 `fy 你好`/翻译 tab。进入 scope 保留当前输入并立即查询；设置项 `search.source_hints` 默认开启。
- V5 动态结果可携带 `secondary_actions`（≤6）与内嵌 `detail`：`DynamicDetail { title, subtitle, blocks ≤24, actions ≤6 }`，编码总大小 ≤16 KiB；每条查询最多 16 个结果带 detail、总 detail 字节 ≤64 KiB，RPC 帧上限保持 512 KiB。块类型限定 `heading`、`paragraph`、`key_value`、`list`、`copyable`、`notice`，全部为纯文本，禁止 HTML、Markdown 链接、图片或任意视图树；宿主用既有声明式页面/主题渲染并处理滚动、复制与键盘。
- 动态动作白名单：`copy_text`、`open_url`（仅安全 http/https）、`notify`、`enter_scope`（只能指向同插件已声明 scope，保留 query）、`retry_query`（绕过缓存重查当前 scope/query）、`open_plugin_settings`（只能打开当前插件设置）、`plugin_command`。未知 kind 在 V5 中拒绝。带 detail 的结果指针单击打开应用内详情（`single_click_open=false` 时双击），Enter 执行默认动作；无 detail 结果行为不变。

### 版本协商与执行边界

- 版本协商：宿主↔native worker 按清单版本发送 RPC v3（V1–V4）或 v4（V5）；SDK v4 native 从 Init 帧读取版本并同时支持 v3/v4；旧 SDK v3 worker 继续可用；宿主↔随包 `pipit-plugin-host` 统一使用 v4；WASM guest 用可选导出 `pipit_abi_version() == 4` 探测，无导出按 v3 解码；`host_api = ^3` 为 V5 兼容元数据。V5 包只能由支持 V5 的新宿主加载。
- `pipit-plugin-service` 从单一共享线程改为每插件有界 lane：每 lane 独立线程拥有该插件 worker/supervisor 与有界邮箱，全局活跃上限 4、空闲 30 秒回收、全局调度队列有界；unload/shutdown 广播并取消在途调用。`query_timeout_ms` 范围 1000..=8000、默认 2000，超过 2000 仅允许声明了 `network` 的插件；HTTP 超时 5 秒、响应 ≤256 KiB、请求 ≤64 KiB 不变。动态 scope 输入采用 250–300 ms 单次防抖，进入 scope/切语种/重试立即查询；会话缓存仅内存（8 项、总字节 ≤256 KiB、60 秒），不落盘。网络/业务错误由插件作为普通结果返回，不计熔断；取消不计熔断；真正 worker 超时/协议错误按现有 3 次/30 秒规则熔断。
