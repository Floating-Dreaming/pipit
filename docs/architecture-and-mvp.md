# Pipit：架构与 MVP 设计方案

版本：v1.0  
状态：可进入技术验证和原型开发  
产品名：Pipit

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

### 4.1 主进程

主进程负责：

- 原生面板、输入法上下文、焦点、绘制和虚拟列表。
- 搜索状态机、热目录、排序、查询取消和结果合并。
- 注册表、权限、插件安装与监管。
- 存储、密钥、系统打开动作和后台调度。

主进程不加载第三方机器码。`unsafe` 尽量限制在平台绑定和必要 FFI 边界，Kernel 可通过 `#![forbid(unsafe_code)]` 约束。

### 4.2 逻辑插件与物理形态

| 物理形态 | 用途 | 查询执行位置 | 是否允许第三方 |
|---|---|---|---|
| Declarative | 快捷链接、网页搜索、静态目录、简单配置 | 宿主直接执行或查热目录 | 是 |
| Native In-Process | 应用搜索、计算器等短小纯计算能力 | 主进程同步求值，设置微秒级预算 | 仅首方受信任代码 |
| Native Worker | 剪贴板、文件索引、OCR 等 | 独立 Rust 进程 | 仅首方受信任代码 |
| WASM Worker | 第三方动态 Provider、命令和 View 逻辑 | 独立 `plugin-host` 进程 | 是 |

内置应用、计算器、剪贴板和网页搜索都注册为 `builtin.*` 插件，不写进 Kernel 业务分支。Kernel 只知道 Provider 接口、热目录记录和结果模型。

## 5. 搜索模型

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
| `inline` | 动态结果直接并入全局结果流 | 仅首方原生 Provider 或用户明确授权来源 |

这些入口不是互斥枚举。例如 Provider 可以同时提供 `suggest` 和 `scoped`。`inline` 是额外的受信任能力，不阻塞即时结果：Kernel 立即提交热结果，然后在后台启动有配额和截止时间的 Provider，完成后按 `generation` 合并。

### 5.3 全局查询流程

1. 热键显示已预热面板，提交空查询初始 Frame。
2. 输入变化进入 `QuerySession`，先规范化 Unicode、大小写和搜索字段。
3. Scope Router 匹配关键词、别名和显式前缀。
4. 全局模式同步查询热目录，得到应用、静态对象、命令和内置即时求值结果。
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

### 6.4 生命周期

```text
install -> validate -> index descriptors -> disabled
-> activated on demand -> running -> idle -> terminated
-> update/uninstall
```

插件启用后，宿主只读取 Manifest 和已发布目录。第三方 WASM Worker 和按需原生 Worker 仅在命令、Provider 或 View 真正需要时启动。WASM Worker 默认空闲 30 秒退出；存在运行中的用户任务时可延长，任务结束重新计时。需要持续接收系统事件的内置服务单独定义常驻预算，不能借此变成第三方插件的默认能力。

### 6.5 能力权限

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

### 6.6 隔离与配额

v0.1 默认值，后续通过基准调整：

| 项目 | 默认限制 |
|---|---|
| 每插件进程 | 一个被激活第三方插件对应一个 Worker |
| WASM 线性内存 | 32 MB，可由用户在明确提示后提高到 64 MB |
| Host 进程内存 | 软限制 96 MB，硬限制 128 MB |
| 单次查询 CPU | 默认 50 ms；超限可中断 |
| 单次本地查询墙钟 | 300 ms |
| 网络请求 | 独立超时，可取消，不计为 CPU 阻塞 |
| 单批结果 | 最多 10 条，单批不超过 256 KiB |
| 单次查询总结果 | 默认最多 50 条，继续加载需要用户操作 |
| View 限制 | 2000 个节点、深度 32、单字符串 64 KiB |
| 更新频率 | 最多 20 次/秒，由宿主合并到渲染帧 |
| 存储配额 | 默认 50 MB，敏感和大对象由宿主管理 |
| 静态目录贡献 | 默认每插件最多 2000 条，超出的内容必须通过动态 Provider 查询 |

超过硬限制立即终止 Worker。连续超时进入慢插件状态，只保留直接作用域访问；重复崩溃或超限后暂停并通知用户。

### 6.7 安装包与签名

插件包包含 `manifest.toml`、`plugin.wasm`、图标资源和校验清单。宿主在安装时校验版本、WIT 兼容范围、文件大小和签名。普通模式只接受由已导入发布者密钥签名的包；开发模式允许加载本地未签名包并持续显示警告。MVP 不建设在线市场，只支持内置安装和本地安装。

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

## 8. 数据与存储

### 8.1 宿主数据

- `metadata.db`：设置、插件注册、启用状态、权限、frecency、固定项。
- SQLite 使用 WAL、外键和迁移版本，页缓存设置上限。
- 图标和缩略图不直接常驻内存，使用磁盘缓存和固定大小内存 LRU。
- 搜索历史和剪贴板内容不进入普通日志。

### 8.2 插件数据

插件只通过 `storage` 能力访问自己的命名空间。卸载时默认询问是否保留数据；禁用插件不删除数据，但立即停止 Worker、后台任务和搜索贡献。

### 8.3 敏感数据

剪贴板插件默认关闭，首次启用明确说明记录范围。默认忽略 Window 标记为敏感或禁止剪贴板监听的格式，并允许用户暂停记录。MVP 数据保存在当前用户 ACL 保护的应用目录，不进入云同步；静态加密列为后续安全增强项。

## 9. 仓库结构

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

随附插件分两类：`Required`（现有四个首方：Agent 会话、开发者工具、IDE 项目、系统工具）与 `Optional`（白名单仅 `com.pipit.translate`，当前仅 Windows 随附）。两类都满足 `bundled=true`，可信身份仍只来自随附目录中通过校验的固定 ID。`Optional` 可停用、可卸载；卸载写入 `state.conf` 的 `<id>=uninstalled` 墓碑并删除包、worker、设置、密钥与 KV 存储，启动/CLI 同步遇到墓碑跳过自动安装/升级；设置页「恢复内置插件」或显式安装随附包可恢复，恢复后默认启用且需重新配置密钥。macOS 构建、安装器与发布资产继续只有四个随附包，不注册翻译 scope/来源提示；待 `platform-macos` 原生 HTTP 实现后再放开。`plugin list` 新增 `bundled=required|optional|none` 列，末列保持 `source=bundled|user`。

### 清单 V5、来源提示与动态详情

- `PIPIT-PLUGIN-V5` 允许 `[scope.<id>] surfaces = suggest`、`suggest_label`、`suggest_priority`，`[setting.<key>] required`（仅 String/Secret），以及 `[plugin] query_timeout_ms`；V5 拒绝 command 级 `surfaces`，V1–V4 旧包继续解析但宿主不消费。
- 宿主仅基于静态清单与设置缓存生成来源提示：本地结果优先，入口追加在「在其他来源」分组末尾，最多 3 条（每插件最多 1 条），不启动 worker、不联网、不占结果数量上限、不进入“查看全部”、不受 `hide_empty_tabs` 影响。本地无结果时默认选中首条提示（Enter 直接进入翻译 scope）；有本地结果时需 `↓` 选中，或用 `fy 你好`/翻译 tab。进入 scope 保留当前输入并立即查询；设置项 `search.source_hints` 默认开启。
- V5 动态结果可携带 `secondary_actions`（≤6）与内嵌 `detail`：`DynamicDetail { title, subtitle, blocks ≤24, actions ≤6 }`，编码总大小 ≤16 KiB；每条查询最多 16 个结果带 detail、总 detail 字节 ≤64 KiB，RPC 帧上限保持 512 KiB。块类型限定 `heading`、`paragraph`、`key_value`、`list`、`copyable`、`notice`，全部为纯文本，禁止 HTML、Markdown 链接、图片或任意视图树；宿主用既有声明式页面/主题渲染并处理滚动、复制与键盘。
- 动态动作白名单：`copy_text`、`open_url`（仅安全 http/https）、`notify`、`enter_scope`（只能指向同插件已声明 scope，保留 query）、`retry_query`（绕过缓存重查当前 scope/query）、`open_plugin_settings`（只能打开当前插件设置）、`plugin_command`。未知 kind 在 V5 中拒绝。带 detail 的结果指针单击打开应用内详情（`single_click_open=false` 时双击），Enter 执行默认动作；无 detail 结果行为不变。

### 版本协商与执行边界

- 版本协商：宿主↔native worker 按清单版本发送 RPC v3（V1–V4）或 v4（V5）；SDK v4 native 从 Init 帧读取版本并同时支持 v3/v4；旧 SDK v3 worker 继续可用；宿主↔随包 `pipit-plugin-host` 统一使用 v4；WASM guest 用可选导出 `pipit_abi_version() == 4` 探测，无导出按 v3 解码；`host_api = ^3` 为 V5 兼容元数据。V5 包只能由支持 V5 的新宿主加载。
- `pipit-plugin-service` 从单一共享线程改为每插件有界 lane：每 lane 独立线程拥有该插件 worker/supervisor 与有界邮箱，全局活跃上限 4、空闲 30 秒回收、全局调度队列有界；unload/shutdown 广播并取消在途调用。`query_timeout_ms` 范围 1000..=8000、默认 2000，超过 2000 仅允许声明了 `network` 的插件；HTTP 超时 5 秒、响应 ≤256 KiB、请求 ≤64 KiB 不变。动态 scope 输入采用 250–300 ms 单次防抖，进入 scope/切语种/重试立即查询；会话缓存仅内存（8 项、总字节 ≤256 KiB、60 秒），不落盘。网络/业务错误由插件作为普通结果返回，不计熔断；取消不计熔断；真正 worker 超时/协议错误按现有 3 次/30 秒规则熔断。
