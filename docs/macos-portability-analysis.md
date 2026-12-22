# Pipit macOS 与平台边界分析

> 分析日期：2026-12-22
> 分析基线：`4b3d4b6`。这是拉取 macOS 实验实现之前的诊断基线。
>
> 更新：远端 `47528a9` 已通过 ADR-0030/ADR-0031 补齐实验性 macOS 能力，随后平台边界重构已把 macOS 实现迁入独立的 `pipit-platform-macos` crate，并由 `pipit-platform` 按目标系统选择。因此下文“没有 macOS 实现”和“macOS 仍在 Windows crate 内”的记录只代表旧基线，不再代表当前行为；其中关于历史依赖方向、平台边界和 Linux 扩展成本的分析仍保留作背景。当前架构见 `docs/decisions.md` 的 ADR-0032。

## 1. 结论

当前版本不能在 macOS 上正常运行，不是 Rust、Slint 或搜索核心本身不支持 macOS，也不是最近一次改动引入的回归。它是三个独立问题叠加的结果：

1. **默认构建入口被锁在 Windows 主机工具链上。** `rust-toolchain.toml` 直接指定了 `1.100.1-x86_64-pc-windows-gnu`，macOS 上的 `cargo` / `rustc` 会选中 Windows 编译器和构建工具，不能原生执行。
2. **即使换用 macOS 本机工具链，程序也只“能编译”，不能完成启动器的主要工作。** `apps/launcher` 把 Windows 平台 crate 当作通用平台层调用；非 Windows 分支提供的是空集合、`false`、`None` 或“仅 Windows 可用”错误，而不是 macOS 实现。
3. **没有完整接入 macOS 应用生命周期和发布链路。** 当前产物是裸可执行文件，不是应用包；没有 macOS CI、签名、公证、菜单栏/辅助功能权限和应用生命周期实现。

设计文档所说的“Core 可移植、macOS 后续接入”是架构方向，不等于当前启动器已经支持 macOS。设计也明确把 Windows 11 x64 定为第一平台，把 macOS UI 和平台服务放到后续版本。现在的问题是：在实现迭代中，产品逻辑直接依赖了 `pipit-platform-windows`，使“未来可接入”的边界没有真正形成，而不是架构上必须写死 Windows。

## 2. 验证范围与结果

本次检查包括架构文档、工作区依赖、启动流程、平台适配、数据目录、剪贴板、进程、插件包格式、安装脚本和发布工作流。

| 检查层 | 结果 | 含义 |
|---|---|---|
| 默认 macOS 构建入口 | 被工具链配置阻塞 | `rust-toolchain.toml:2` 选择 Windows GNU 主机工具链 |
| Apple Silicon 目标类型检查 | 通过 | 在 Windows 主机执行 `cargo check --workspace --all-targets --target aarch64-apple-darwin --locked`，退出码为 0 |
| Apple Silicon Clippy 门槛 | 失败 | 同一组目标加 `-D warnings` 后，`pipit-platform-windows` 有 52 个库告警和 8 个测试目标告警 |
| macOS 原生链接、测试、启动 | 未验证 | 当前机器不是 macOS；交叉 `cargo check` 也不执行目标链接器和目标二进制 |
| 运行期产品能力 | 有明确阻塞 | 下面的平台服务和数据路径审计给出了调用链证据 |
| macOS 安装与发布 | 未实现 | 发布工作流只有一个 `windows-x64` 作业，产物是 `.exe` 和 Windows ZIP |

交叉检查证明协议、SDK、插件宿主和 UI 等代码有较好的目标可编译性。它不能证明默认工具链可用、本机链接成功或功能能够工作；构建脚本仍按 Windows 主机编译，也没有执行 macOS 测试和 GUI。

## 3. 平台边界为什么失效

架构决策 ADR-0017 的目标是让平台差异在单一注入点收敛。当前实现没有形成这个注入点，而是形成了以下结构：

```text
apps/launcher ──直接依赖──> pipit-platform-windows
crates/ui     ──Windows 条件依赖──> pipit-platform-windows
```

`apps/launcher/Cargo.toml:20` 无条件依赖 `pipit-platform-windows`。启动器源码中有 121 处对该 crate 的直接引用，集中在 `main.rs`、`plugin_runtime.rs` 等产品编排代码中；`crates/ui` 另有 10 处。

这个 crate 同时保存三类内容：

- Windows 的真实实现；
- macOS 的少量局部实现；
- 给其他系统使用的占位实现。

因此它在 macOS 上可以编译，却不代表功能可用。这个“可编译的空壳”掩盖了缺失的平台能力。

与此同时，设计中的 `crates/kernel` 和 `crates/storage` 还没有落地。查询、窗口状态、命令路由和行为规则仍主要位于启动器里，例如 `apps/launcher/src/main.rs` 约 7800 行、`commands.rs` 约 4700 行。平台调用因此很容易继续侵入产品逻辑。

这不是说所有启动器代码都要重写。协议、目录、开发工具、系统设置目录、macOS 进程枚举、Slint UI 主体和插件宿主的大部分代码都可以复用。需要重构的是平台服务与产品逻辑之间的边界。

## 4. macOS 上的运行阻塞

### 4.1 全局入口不可用

- 启动入口在 `apps/launcher/src/main.rs:557` 注册全局快捷键。
- 非 Windows 的 `register_spec` 在 `crates/platform-windows/src/lib.rs:917` 固定返回错误。
- 失败后程序仍可继续创建窗口，但启动器无法通过快捷键呼出；以 `--hidden` 启动后尤其没有可靠入口。
- `GlobalHotkeySet` 同样不可用，作用域和托盘快捷入口无法注册。

macOS 需要系统级热键实现，并明确处理辅助功能、输入监控等权限。仅有普通 UI 键盘事件不够。

### 4.2 结果不能执行

- 打开路径在 `crates/platform-windows/src/apps.rs:63` 调用平台入口，非 Windows 固定返回“仅 Windows 可用”。
- 打开 URL 在 `apps.rs:184` 走同一模式。
- “在 Finder 中显示”、以管理员身份启动、终端打开和回收站操作没有 macOS 对应实现。
- 文件选择器在非 Windows 返回 `None`，确认对话框固定返回 `false`。

计算、转换或目录搜索可以得到结果，但应用、文件、网页和多数系统动作不能完成，因此不能视为可用的启动器。

### 4.3 应用和图标来源仍是 Windows

- 应用扫描 `apps.rs:44` 扫描 Windows 开始菜单，没有扫描 `/Applications`、`~/Applications`，也没有接入 Launch Services 或 Spotlight 元数据。
- 图标提取 `crates/platform-windows/src/icons.rs:266` 在非 Windows 直接返回错误。
- 文件扫描 `apps/launcher/src/file_index.rs:77` 只从 `USERPROFILE` 推导桌面、文档、下载等目录，没有使用 macOS 的用户主目录和系统目录语义。

### 4.4 剪贴板、窗口和系统动作没有实现

- 非 Windows 的剪贴板监听器 `crates/platform-windows/src/clipboard.rs:571` 固定启动失败。Windows 的私有/敏感剪贴板格式过滤也不能直接套用到 `NSPasteboard`。
- 持久化剪贴板依赖 Windows DPAPI；其他平台没有等效的加密与密钥管理。
- 窗口枚举、聚焦、最大化、贴边、系统锁定、睡眠、重启等入口在 `crates/platform-windows/src/windows_shell.rs:863` 返回空值或错误。
- 部分进程搜索和终止已经迁到真正的跨平台 `pipit-processes`，macOS 也有 `libproc` / `kill` 实现；但 `apps/launcher/src/plugin_runtime.rs` 的系统动作适配仍直接走 Windows 平台层。这说明迁移已经开始，但尚未统一。

### 4.5 单实例和恢复焦点只是占位

- 非 Windows 单实例检查 `crates/platform-windows/src/instance.rs:222` 永远返回“成为主实例”，不会阻止重复启动，也不会唤醒已有实例。
- UI 的 `restore_external_foreground` 在 `crates/ui/src/lib.rs:1970` 只在 Windows 执行，macOS 关闭启动器后不会恢复原应用焦点。
- 非 Windows 的窗口定位直接使用显示器完整边界。macOS 上应考虑菜单栏、Dock 和 Stage Manager 提供的可用区域，不能假设整个屏幕都可放置无边框窗口。

### 4.6 路径和存储仍假设 Windows

`LOCALAPPDATA` 被直接用于设置、快捷链接、文件索引、最近使用、插件安装和运行数据、图标缓存、剪贴板存储等位置。相关入口包括：

- `apps/launcher/src/settings.rs:847`
- `apps/launcher/src/quicklinks.rs:237`
- `apps/launcher/src/file_index.rs:94`
- `apps/launcher/src/plugin_packages.rs:36`
- `crates/catalog/src/frecency.rs:111`

macOS 默认没有 `LOCALAPPDATA`。程序通常会退回默认设置、跳过持久化或找不到已安装插件，而不是崩溃；这会造成“窗口能出现，但每次启动都像全新安装，扩展和数据不可用”。

macOS 应分别使用用户 Application Support、Caches 和日志位置，不能把 Windows 环境变量改成 `HOME/.config` 来勉强复用。

## 5. 应用宿主和插件还缺什么

### 5.1 macOS 宿主

当前 UI 可以在非 Windows 进入通用 winit 路径，但缺少启动器型 macOS 应用的完整宿主行为：

- `.app` 包和 `Info.plist`；
- 是否显示 Dock 图标的激活策略；
- 菜单栏托盘的完整接入与退出语义；
- 应用激活、前台恢复和权限失败提示；
- 菜单栏/Dock 之外的可用窗口区域；
- 签名、Hardened Runtime、entitlements 与公证。

一个裸 Cargo 二进制可以进入部分窗口路径，但这不是可分发、可信任的 macOS 启动器形态。

### 5.2 插件系统

WASM 宿主和监管器是较有希望先跨平台的路径：监管器会按平台选择是否带 `.exe`，插件宿主的交叉类型检查也通过。真正的阻塞在它前面：插件安装目录仍依赖 `LOCALAPPDATA`，宿主动作能力又回到 Windows 平台层。

原生插件目前明确是 Windows 契约：

- `crates/protocol/src/archive.rs:19` 固定原生入口为 `plugin.exe`；
- 同一文件要求存在 Windows MZ 头；
- `crates/protocol/src/plugin.rs:656` 明确要求 Windows 可执行文件；
- 多个首方原生插件包含 `.exe`、PowerShell、`cmd.exe` 或 Windows 路径假设。

未来不能简单把 `plugin.exe` 改成 Mach-O。原生插件包必须按目标平台带版本化的入口描述和签名策略；WASM 插件应作为优先跨平台路径。

## 6. 为什么会形成“Windows 写死”

这是实现顺序造成的，并非架构原则要求：

1. 产品先以 Windows 11 x64 闭环为目标，这样最快验证搜索、窗口和 Win32 集成。
2. Windows 平台服务先放进一个 crate，但启动器没有改成“依赖平台契约”，而是直接依赖这个具体实现。
3. 为了保持其他目标可编译，给缺失能力补了返回空值或错误的占位实现。
4. 类型检查因此通过，但产品能力没有随之迁出；后续功能继续从启动器直接调用该 crate。

所以正确的修正方向不是重命名 crate，也不是加一个总开关，而是把“需要什么平台能力”和“某个系统如何实现”分开。

## 7. 建议的平台结构

“根据环境判断”应分成两个不同层面。

### 7.1 编译期选择操作系统实现

操作系统在编译期已经确定，应只在组合根选择实现：

```text
apps/launcher
  ├─ portable product/kernel contracts
  ├─ platform-api         平台无关契约、数据类型和能力状态
  ├─ platform-windows     仅在 Windows 目标和 Windows 构建依赖中启用
  ├─ platform-macos       仅在 macOS 目标启用
  └─ platform-linux       后续仅在 Linux 目标启用
```

启动器通过 `cfg(target_os = "...")` 一次创建当前平台实现，再把平台无关的接口交给业务代码。业务函数不应搜索 `cfg!(windows)`，更不能在每次查询时判断操作系统。

Linux 已经说明为什么不能只做运行时字符串判断：Linux 上全局热键、窗口管理和托盘还取决于 X11、Wayland 会话及桌面门户，往往需要运行时探测。但这是在 `platform-linux` 内部选择具体后端，不是在启动器和 UI 中散落平台分支。

不要做一个包含所有系统调用的大 `Platform` trait。按用途拆成小契约更稳妥：

- 启动器宿主：全局热键、显示/隐藏、前台激活、单实例；
- 桌面集成：应用发现、打开、定位、图标、文件选择；
- 剪贴板：事件源、隐私过滤、可选持久化；
- 系统动作：窗口、进程、电源、系统设置；
- 应用路径：配置、缓存、日志、插件数据；
- 系统集成：开机启动、通知、密钥。

契约只使用平台无关类型和不透明句柄；Win32、AppKit、X11/Wayland 类型留在各自 crate 中，Slint 类型也不能进入这些契约。

### 7.2 运行期上报“当前是否可用”

编译通过不代表用户已经授权。平台实现应在运行时返回能力状态，例如：

- 可用；
- 缺口令、辅助功能或输入监控权限；
- 当前 Wayland 合成器不支持全局热键；
- 当前桌面会话没有系统托盘；
- 该平台版本未实现此动作。

UI 据此隐藏或禁用动作并显示原因。无实现的目标可以提供显式的 `Unsupported` 适配器帮助类型检查，但不能再伪装成“调用失败”，也不能把空集合当成成功的搜索结果。

## 8. 建议的迁移顺序

### 阶段 0：先恢复“能在目标系统正常开发”

- 去掉工具链文件中的 Windows 主机三元组，让 rustup 按宿主选择编译器；Windows 链接器设置继续只作用于 Windows 目标。
- 增加真正的 macOS CI：格式、Clippy、测试、链接、启动冒烟和打包。交叉 `cargo check` 只作为补充。
- 先消除非 Windows 目标上的条件编译告警，否则项目自己的 `-D warnings` 门槛无法通过。

### 阶段 1：建立平台契约并迁移路径

- 建立 `platform-api`，先抽应用路径、能力状态和明确的不可用错误。
- 把设置、缓存、日志、插件数据从 `LOCALAPPDATA` 迁到平台路径服务。
- 让当前 Windows 实现实现这些契约；启动器不再直接依赖具体 Windows crate。
- 把现有占位适配器改成显式的 `Unsupported` 能力，便于测试和 UI 展示。

### 阶段 2：拆出桌面与 UI 宿主

- 抽出热键、窗口激活、应用发现、打开、图标、单实例、剪贴板和系统动作契约。
- 先保持 Windows 行为不变，用适配器包住现有实现。
- 移除 `apps/launcher` 和 `crates/ui` 对 `pipit-platform-windows` 的具体依赖。

### 阶段 3：实现 macOS

- 增加 `platform-macos`：AppKit/Launch Services/`NSPasteboard`/Keychain/系统权限接入。
- 增加 `.app` 宿主、菜单栏行为和签名后的 LaunchAgent。
- 先让 WASM 插件完整工作，再定义版本化的 macOS 原生插件包。

### 阶段 4：为 Linux 留出正确边界

- 增加 `platform-linux`，在内部区分 X11、Wayland 和桌面门户支持。
- 全局热键、窗口控制、托盘和剪贴板按会话能力降级，不要求所有发行版提供同一能力。

## 9. macOS 可运行的最低验收条件

在宣称“支持 macOS 开发预览”之前，至少应同时满足：

- 不带 Windows 三元组的工具链可在本机执行 `fmt`、`clippy -D warnings`、测试和构建；
- 启动器、UI 和产品逻辑不直接依赖 `pipit-platform-windows`；
- 普通启动能显示窗口，全局热键能呼出和隐藏，退出后能恢复原应用焦点；
- 能发现并启动 macOS 应用、打开文件和 URL，缺失权限时有明确提示；
- 设置、最近使用和插件数据写入正确的 macOS 目录并可跨重启保留；
- 单实例会唤醒已有窗口；剪贴板只采集支持且允许的类型；
- 未授权或当前桌面环境不支持的窗口、热键和系统动作在 UI 中显式不可用；
- 产物是经过签名和公证的 `.app`，插件宿主位于包内且可被正确发现；
- 有一台真实 macOS 运行器持续执行构建和行为测试，而不是只做交叉类型检查。
