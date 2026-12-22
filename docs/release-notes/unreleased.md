> **未发布草稿（main 开发中）**：本文件记录 v0.5.0 之后尚未发布的改动，不是已发布版本的说明；已发布 v0.5.0 的说明见 [`v0.5.0.md`](v0.5.0.md)。

**Pipit {{TAG}}**（未发布草稿）基于已发布的 v0.5.0 与随后尚未发布的改动：当前源码构建覆盖 Windows 11 x64 与实验性的 macOS Apple Silicon。v0.5.0 已包含受信原生 Rust 插件、插件协议 v3、可组合的两级作用域，以及 Agent 会话搜索、系统工具和开发者工具三个可独立安装的 `.pipitpkg`；本草稿记录之后新增的平台边界与 macOS、IDE 项目插件等未发布变更。

## 安装与更新

- **推荐**：下载 `Pipit-{{TAG}}-windows-x64.zip`，解压后运行 `pipit.exe`；压缩包内已包含 `pipit-plugin-host.exe`、四个首方插件包、README、第三方声明、许可证和插件文档。
- **单文件**：同时下载 `pipit.exe`、`pipit-plugin-host.exe` 与所需 `.pipitpkg`，放在同一目录后运行 `pipit.exe`；运行 `pipit plugin install <包路径>` 即可安装插件。
- 从旧版本更新前请退出正在运行的 Pipit 与 `pipit-plugin-host`，替换为新版可执行文件。用户设置与数据仍保存在 `%LOCALAPPDATA%\Pipit`。
- 系统要求：Windows 11 x64。当前版本尚未代码签名，Windows SmartScreen 首次运行时可能显示提示。

## 主要更新

### 原生插件协议 v3

- **受信原生 Rust worker**：`runtime = native` 的包按 `native/<target-triple>/plugin[.exe]` 携带目标可执行文件，通过监督器与版本化 RPC 和宿主通信，不加载进主进程；WASM 插件继续运行在隔离的 `pipit-plugin-host.exe`。
- **能力边界**：新增有界文件读取、结构化进程启动、窗口控制、进程控制和系统动作；路径、程序名、目标窗口、进程与设置 URI 都经过宿主校验，危险动作保留确认。
- **两级组合导航**：插件子 scope 可挂到本插件父 scope 或受控的宿主 scope；动态查询移到服务线程，支持取消、超时、generation 丢弃和结果缓存，不再同步阻塞 UI。
- **安装与升级**：原生 worker 按内容摘要独立落盘，可覆盖升级并保留运行中的旧 worker，之后清理不再引用的版本。

### 平台边界与 macOS

- 平台实现拆为 `pipit-platform-windows`、`pipit-platform-macos` 与公共的 `pipit-platform` 入口；启动器和 UI 不再直接依赖 Windows crate，配置、缓存和插件目录统一经平台路径服务解析。
- macOS 的 AppKit、Accessibility、Keychain、Carbon 热键与 LaunchAgent 实现在独立 crate；Linux 使用明确的未实现适配器，为后续扩展保留编译边界。
- `tools/build-macos.sh` 在真实 Mac 上构建启动器、WASM 宿主和四个原生插件，完成隔离安装与查询验证后生成 ZIP、`Pipit.app` 和 SHA-256 清单；GitHub Actions 的 `Build macOS package` 工作流在 `macos-latest` arm64 runner 上重复这一流程并上传 artifact。
- macOS 插件 `process_spawn` 会补充常见可执行目录并把已知 GUI 程序解析为 `/Applications` 或 `~/Applications` 下的 `.app`（路径作为 Launch Services 文档参数交给 `/usr/bin/open -a`，`-` 开头选项经 `--args` 传递；无参数桌面启动优先 `.app`，IntelliJ 支持带版本号的 `.app` 与 JetBrains Toolbox 子目录）；终端模式打开 Terminal 并在指定工作目录执行经安全转义的命令。

### Agent 会话搜索

- **两级分类**：一级「Agent 会话」，二级 Codex / Claude Code / OpenCode；分类由插件清单注入，不硬编码进主程序。
- **只按会话名称搜索**：Codex 读取 `session_index.jsonl` 的 `thread_name`，Claude Code 优先 `customTitle` / `summary`，OpenCode 读取 `title`；不匹配会话 ID、ID 片段、项目目录或 Agent 名称。
- **独立打开方式**：每个 Agent 可分别配置 `terminal`、`ide`、`desktop` 及对应程序。终端模式精确恢复会话，IDE 模式打开项目，桌面端只启动应用且不声称锚定会话。
- **扫描与排序**：支持多词加权、最近会话优先、UTF-8 字节上限、跳过注入上下文，并修复长中文标题 RPC 溢出及大文件漏扫。

### 首方插件独立包

- `com.pipit.agent-sessions`：Agent 会话搜索与打开。
- `com.pipit.developer-tools`：计算、JSON、Diff、编码、单位和 UUID 等 6 个工具 scope，复用独立核心 crate。
- `com.pipit.ide-projects`：在 Windows 与 macOS 搜索 VS Code / VSCodium 与 IntelliJ IDEA 最近项目，回车打开；已打开时优先切换到对应窗口。
- `com.pipit.system-tools`：窗口、进程、布局、系统设置、电源与清理等 5 个 scope，通过能力代理执行。
- 系统工具和开发者工具的旧宿主入口暂仍双轨保留；卸载新包不会移除旧入口，移除旧入口将在单独 GUI 回归后完成。

## 验证

- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings` 通过。
- `cargo test --workspace`：389 项通过（Windows；含 macOS 插件程序解析、桌面 `.app` 优先、参数转义与调用构造的单元测试，macOS 专用逻辑已通过 `aarch64-apple-darwin` 目标 Clippy 编译检查）。
- `scripts/validate-first-party-plugins.ps1`：四个 Windows `.pipitpkg` 在隔离 profile 中完成构建、打包、校验、安装、查询和卸载；覆盖会话名索引、拒绝按会话 ID 查询、超长中文标题、34 MiB 会话，以及 VS Code / IntelliJ IDEA 最近项目夹具。
- `scripts/validate-first-party-plugins.sh` 与 macOS 打包工作流在 Apple Silicon 上执行同等安装、查询和卸载验证，并检查 PE/Mach-O 目标选择与可执行权限。
- 安装版 GUI 确认两级 Agent scope、真实会话名显示和稳定切换；自动化未触发真实 Agent、IDE、终端或系统危险动作。

## 文件校验（SHA-256）

| 文件 | SHA-256 |
| --- | --- |
| `Pipit-{{TAG}}-windows-x64.zip` | `{{ZIP_SHA256}}` |
| `pipit.exe` | `{{EXE_SHA256}}` |
| `pipit-plugin-host.exe` | `{{PLUGIN_HOST_SHA256}}` |
| `com.pipit.agent-sessions.pipitpkg` | `{{AGENT_SESSIONS_SHA256}}` |
| `com.pipit.developer-tools.pipitpkg` | `{{DEVELOPER_TOOLS_SHA256}}` |
| `com.pipit.ide-projects.pipitpkg` | `{{IDE_PROJECTS_SHA256}}` |
| `com.pipit.system-tools.pipitpkg` | `{{SYSTEM_TOOLS_SHA256}}` |

也可下载 `SHA256SUMS.txt`，并在 PowerShell 中执行 `Get-FileHash <文件> -Algorithm SHA256` 核对。

## 当前边界

- 原生 Rust 插件是用户明确安装的受信代码，不等同于 WASM 沙箱隔离。
- 桌面端没有稳定的会话定位协议，只保证启动应用；Claude/OpenCode 的真实恢复动作仍需在对应软件和数据环境验收。
- IDE 项目插件只读取 VS Code 与 JetBrains 的最近项目状态，不执行全盘扫描；macOS 上启动依赖可用的 `code` / `idea` 命令行启动器，或已在 `/Applications` / `~/Applications`（含 JetBrains Toolbox 子目录）安装的对应 `.app`（如 `Visual Studio Code.app`、`IntelliJ IDEA*.app`）。
- 系统工具和开发者工具的旧宿主入口仍双轨存在，彻底退场需要后续迁移。
- Windows 当前版本未代码签名；macOS 包使用临时签名且未公证，仍会触发 Gatekeeper 提示，不能作为正式签名发行版。
- 更多说明见 `README.md`、`docs/status.md`、`docs/plugin-sdk-guide.md` 与 `docs/decisions.md`（ADR-0029、ADR-0033、ADR-0034）。
