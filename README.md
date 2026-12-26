# Pipit

**轻快一步，即刻抵达。**

Pipit 是一个桌面键盘启动器，默认以 Windows `Alt + Space` / macOS `Option + Space` 作为全局唤起快捷键：搜索已安装应用、常用目录文件、系统命令与网页，支持即时计算和可选的剪贴板历史。主程序、界面和后台服务均使用 Rust，不依赖 Node、WebView 或 Chromium。Windows 11 x64 为一等支持，macOS Apple Silicon 为实验性支持（ad hoc 临时签名、未公证，可能触发 Gatekeeper 提示）。

## 当前版本

当前是 **v0.7.0**（2026-12-26），同时提供 Windows 11 x64（一等支持）与 macOS Apple Silicon（实验性支持，ad hoc 临时签名、未公证）。v0.7.0 汇总 v0.6.2 之后的变更：Windows/macOS 独立物理修饰键与本地录制、Settings/About 内嵌的单顶层窗口路由、搜索框视觉收敛、OpenCode 会话与 IDE 最近项目（含 VS Code `state.vscdb` / `sharedStorage`）只读适配，以及 `com.pipit.ide-projects` 0.4.0 按需加载 Zed 稳定版与 Sublime Text 本地项目。四个首方插件继续随应用打包并在启动/CLI 前自动同步，插件中心标记“随附首方”、可停用且不可误卸载。macOS 继续使用 Slint Skia/WGPU 渲染器，Windows 保持软件渲染器；插件清单 V4、`host_api = ^2`、RPC 与权限语义不变，`filesystem_read` 上限由 16 提为 24。界面采用紧凑的 Raycast 式单列命令面板：

- 720×490 逻辑像素无边框深色窗口，顶部搜索框、单列结果列表、建议/结果分组和底部一行键盘提示。
- `↑` / `↓` 循环选择并自动滚动到可见区域，`Enter` 执行，`Esc` 隐藏。
- `Ctrl + K` 打开动作面板：打开、在资源管理器中显示、复制路径/名称、终端打开、管理员运行、移到回收站、结束进程与窗口布局等。
- 中文拼音与首字母搜索：`wx` 匹配“微信”，`jsb` 匹配“打开记事本”；应用与系统命令优先于同名缓存文件。
- 搜索匹配顺序可在设置中调整（完全匹配、精确关键词、拼音、前缀、分词首字母、包含、关键词、分类说明）；文件细分文件夹 / 名称 / 内容，超出预览条数时显示“查看全部”，方向键可在输入框、分类栏与结果区之间往返，`←`/`→` 在当前所在分类层级切换。
- 设置页按“常规 / 外观 / 搜索 / 插件 / 性能监控”分区，并在常规与搜索页提供页内 Tab；液态玻璃、磨砂与动态高光会跟随主题，关闭动效后保持静态可读层次。
- 图标缓存按格式版本隔离并自动迁移旧缓存，容量满时淘汰旧项；升级后不再因旧格式占满配额而反复调用 Shell 提取图标，隐藏驻留内存显著降低。
- `Alt + Space`（macOS 为 `Option + Space`）在任意应用中显示或隐藏；可在设置中选择平台预设（Windows：`Alt + Space` / `Ctrl + Space` / `Ctrl + Alt + Space` / `Alt + Q`；macOS：`Option + Space` / `Control + Option + Space` / `Option + Q` / `Control + Option + Q`）或录制自定义组合键。注册冲突时保留原热键并显示原因，不会静默改成其他键；macOS 上 `Command + Space` 通常由 Spotlight 占用，Pipit 不修改系统设置，冲突时会提示到「系统设置 → 键盘 → 键盘快捷键 → 聚焦」手动关闭/更改，或改用 `Option + Space` / `Control + Option + Space`。失焦自动隐藏。
- 托盘菜单提供「显示 Pipit」与「退出 Pipit」；Windows 上重复启动会唤醒已有实例，不会产生第二个进程（macOS 尚未实现单实例唤醒）。
- 主分类栏为 `全部 / 应用 / 文件 / 工具 / 剪贴板 / 系统 / 网页`，可隐藏空分类并调整顺序；设置窗为 `常规 / 外观 / 搜索 / 插件 / 性能监控`。
- 支持声明式、WASM 与受信原生插件：`.pipitpkg` v4（兼容 v1–v3）、Rust SDK（含 `pipit_plugin_sdk::context` 固定 JSON 上下文动作参数与严格解码）、`pipit plugin init/pack/validate/install`；WASM 在独立 `pipit-plugin-host.exe` 中运行，原生 Rust worker 也始终独立进程，不加载进主程序。V4 静态上下文动作仅 `native`/`wasm` 可声明，每插件最多 16 个，不启动 worker。
- **随附首方插件**：四个首方插件（Agent 会话、开发者工具、IDE 项目、系统工具）随 Windows 安装目录 `plugin-packages/` 与 macOS `Pipit.app/Contents/Resources/plugin-packages/` 提供；首次启动或运行 `pipit plugin list/smoke/install/uninstall` 等命令时自动同步到用户插件目录并默认启用，无需手工 `pipit plugin install`。插件中心标记“随附首方”，可停用但不可卸载；用户停用状态跨升级保留，已有更高本地版本或同版本文件不会被覆盖；`plugin list` 末列显示 `source=bundled|user`，显式 `plugin install` 对随附插件仅接受严格更高版本。裸开发 exe 不自动加载随附包。
- **Agent 会话插件**：一级「Agent 会话」与二级 Codex / Claude Code / OpenCode 两级分类，只按真实会话名称搜索；每个 Agent 可独立配置终端精确恢复、IDE 打开项目或桌面端仅启动，桌面端不声称锚定会话。
- **IDE 项目插件**：`com.pipit.ide-projects` 0.4.0 独立原生 worker 覆盖 VS Code、VS Code Insiders、VSCodium、IntelliJ IDEA、PyCharm、WebStorm、GoLand、CLion、Rider、RustRover、PhpStorm、DataGrip、RubyMine、Zed（稳定版）与 Sublime Text 共 15 个 IDE，提供 `ide-projects`、`vscode`、`idea`、`jetbrains`、`zed`、`sublime` 6 个 scope；支持本地最近项目搜索与 15 个静态文件夹上下文动作，优先聚焦唯一匹配的已打开窗口，否则按 provider 候选启动结构化 CLI；按 scope 仅加载对应来源（每来源独立 5 秒缓存），只返回本地仍存在的项目。`vscode_program=auto` 默认按产品选择命令，`idea_program` 只影响 IntelliJ IDEA。
- **文件/文件夹上下文动作**：动作面板固定按“宿主动作 → 插件上下文动作 → 辅助动作”排序，动作按优先级/插件/ID 排列；超过 9 项时分页（每页 8 项并带更多/返回），弹层列表可滚动且标题固定。执行前重新校验选中结果、目标、插件版本/名称/权限与动作声明快照，失效时提示“目标或插件已变化，请重试”；宿主只向受信文件/文件夹目标提供参数，目标路径 ≤2048 字节（协议字段上限 4096 字节）。
- **macOS Apple Silicon 实验性支持**：平台适配器包含 AppKit / Accessibility / Keychain / Carbon 热键与 `LaunchAgents` 开机自启，`tools/build-macos.sh` 可构建并打包 `Pipit.app`；发布包为 ad hoc 临时签名且未公证，首次打开可能触发 Gatekeeper 提示。插件 `process_spawn` 支持常见可执行目录与已知 `.app`（以 Launch Services 文档方式打开项目，终端模式经 Terminal 安全执行命令）；真实 Mac 上的 GUI/IDE 聚焦与启动仍待人工验收。
- 系统工具和开发者工具已拆为独立 `.pipitpkg`，与外部插件使用同一安装、scope、动作和权限契约；旧宿主入口暂仍双轨保留。
- 原生 Windows 输入法上下文，微软拼音的 preedit、提交、取消与候选窗位置已实测。
- 空查询只显示前 10 条建议；输入查询后显示完整匹配结果。真实 Shell 图标优先，提取失败时使用低饱和字母/汉字回退图标。
- 提供 `cargo run -p pipit-ui --example render_preview -- <out.png>` 离屏渲染工具，便于无桌面时检查界面像素。

## 已实现能力

| 能力 | 说明 |
|---|---|
| 应用搜索 | 后台扫描当前用户和系统 Start Menu 的 `.lnk` / `.url`，使用真实 Shell 图标并启动应用 |
| 文件搜索 | 后台建立桌面、文档、下载、图片、视频、音乐、OneDrive 的有界快照；`%LOCALAPPDATA%\\Pipit\\folders.txt` 可追加自定义绝对目录，唤出时后台补充并过滤缓存/临时目录 |
| 网页搜索 | `g` Google、`b` Bing、`gh` GitHub、`yt` YouTube、`w` 维基百科；无本地结果时回退 Bing |
| 即时计算 | `+ - * / ^`、括号、百分号、`sqrt`、`abs`，支持全角运算符；`Enter` 复制结果。文本动作可生成二维码（本地 SVG，不上传） |
| 单位换算 | 长度、质量、温度、数据、速度、时间与体积，支持 `10 km to mi`、`20°C 转 华氏` |
| 剪贴板历史 | 默认关闭；命令开启后事件驱动记录文本，`clip` 或内容关键词搜索，`Enter` 再次复制；条目可固定、删除。可选用当前 Windows 用户 DPAPI 加密保存到本地（最多 100 条 / 512 KiB），关闭或清空即删除 |
| 窗口与进程 | `win 名称` 切换窗口；`最大化窗口` 等调整当前/所选窗口；`kill 名称` 经确认后结束进程 |
| 个人快捷链接 | `link add 关键词 URL模板`、`link remove 关键词`、`link edit`；保存在本地 `quicklinks.tsv` |
| 系统与文件夹 | Windows 设置各页、记事本、计算器、资源管理器、PowerShell、任务管理器、控制面板、下载/文档/桌面；清空回收站、睡眠、重启、关机、注销 |
| 常用度 | 只保存条目标识、次数和时间到 `%LOCALAPPDATA%\Pipit\frecency.tsv`，不保存查询文本 |
| 托盘与单实例 | Windows：隐藏后保持热键监听；托盘可显示或退出；再次启动只唤醒已有窗口。macOS 尚未实现单实例唤醒 |
| 插件与主题 | 声明式/主题/混合 `.pipitpkg`（v1 兼容、v2、v3、v4），支持类型化配置（含 DPAPI 加密密钥）、多动作、宿主渲染页面、作用域、主题覆写、V4 静态上下文动作与严格 JSON 参数契约；统一插件中心管理内置与第三方插件 |
| WASM 动态插件 | 独立 `pipit-plugin-host.exe` + wasmi 运行时；权限代理限制网络白名单、KV 存储、通知与剪贴板写入；燃料/内存限额、超时强杀、空闲 30 秒回收与熔断；Rust SDK 与 WIT 定义位于 `sdk/rust`、`wit/` |
| 系统集成 | 当前用户开机自启（Windows `HKCU\...\Run`，macOS `LaunchAgents`）、可配置任务栏托盘/菜单栏快捷入口（插件可注入）与 Windows 通知 |

### 快捷入口

```text
g 查询        使用 Google 搜索
b 查询        使用 Bing 搜索
gh 查询       搜索 GitHub 仓库
yt 查询       搜索 YouTube
w 查询        搜索中文维基百科
clip          查看本次会话的剪贴板历史
clip 关键词   筛选剪贴板历史
clipboard persist  开启剪贴板历史（DPAPI 加密保存）
Ctrl + K      打开当前条目的动作面板
win 关键词    切换已打开窗口
maximize      最大化前台窗口；left/right/top left/top right/center 同理
kill 进程名   经确认后结束进程
link add docs https://example.com/?q={query}
link remove docs
```

普通查询会同时匹配内置命令、已安装应用、已索引文件和已开启的剪贴板历史；输入明确算式时只显示计算结果。

## 安装

### Windows 11 x64

从 GitHub Release 下载 `Pipit-v0.7.0-windows-x64.zip`，解压后运行 `pipit.exe`；压缩包内已包含 `pipit-plugin-host.exe`、四个首方插件包、README、第三方声明、许可证和插件文档。也可分别下载 `pipit.exe`、`pipit-plugin-host.exe` 与所需 `.pipitpkg` 放在同一目录，并用 `SHA256SUMS.txt` 核对（PowerShell 中执行 `Get-FileHash <文件> -Algorithm SHA256`）。Windows 当前未代码签名，SmartScreen 首次运行时可能显示提示。

也可在仓库目录运行本地安装脚本：

```powershell
powershell -ExecutionPolicy Bypass -File .\tools\install.ps1
```

默认安装 `pipit.exe`、`pipit-plugin-host.exe` 与 `plugin-packages/` 下四个 `.pipitpkg` 到 `%LOCALAPPDATA%\Programs\Pipit\`，创建开始菜单快捷方式、配置开机隐藏驻留并启动；首次启动会自动把四个随附首方插件同步到 `%LOCALAPPDATA%\Pipit\installed-plugins\` 并默认启用。可选参数：

- `-NoStartWithWindows`：不创建当前用户的启动文件夹快捷方式。
- `-DesktopShortcut`：创建桌面快捷方式。
- `-NoLaunch`：安装后不立即启动。
- `-SkipBuild`：直接安装已有的 `target\release\pipit.exe`、`target\release\pipit-plugin-host.exe` 与 `artifacts\plugin-packages\` 中四个现成 `.pipitpkg`；缺少任一构建产物时会明确报错。

卸载：

```powershell
powershell -ExecutionPolicy Bypass -File .\tools\uninstall.ps1
```

加入 `-RemoveData` 可同时删除常用度数据。安装和卸载都不需要管理员权限。

### macOS Apple Silicon（实验性）

从 GitHub Release 下载 `Pipit-v0.7.0-macOS-arm64.zip` 与 `SHA256SUMS-macOS-arm64.txt`，在 macOS 终端中校验并解压：

```bash
shasum -a 256 -c SHA256SUMS-macOS-arm64.txt
unzip Pipit-v0.7.0-macOS-arm64.zip
```

打开解压目录中的 `Pipit.app`；系统要求 Apple Silicon（arm64），配置与历史位于 `~/Library/Application Support/Pipit`。应用包内 `Contents/Resources/plugin-packages/` 随附四个首方插件，首次启动自动同步并默认启用；裸 `dist/pipit` 不加载随附包。该包仅使用 ad hoc 临时签名，未经 Developer ID 签名与 Apple 公证，首次打开可能触发 Gatekeeper 提示：可在 Finder 中右键 `Pipit.app` 选择「打开」，或到「系统设置 → 隐私与安全性」中允许打开；它不是正式签名或已通过 Apple 认证的发行版。macOS 上的窗口/辅助功能权限、终端与 IDE 打开等交互仍属实验性，插件 HTTP 与部分电源操作尚未适配。

### 插件与宿主升级顺序

V4 上下文动作要求宿主先升级：请先退出旧版 Pipit 与 `pipit-plugin-host` 并安装支持 V4 的宿主（当前 v0.7.0；V4 自 v0.6.0 引入），再安装或更新 `com.pipit.ide-projects` 0.4.0（v0.7.0 的 Windows/macOS 发布 ZIP 已包含该插件包；单独下载时运行 `pipit plugin install <目录>/com.pipit.ide-projects.pipitpkg`）。`com.pipit.ide-projects` 0.3.0/0.4.0 的 `filesystem_read` 精确路径超过旧宿主 16 条上限，必须搭配 v0.7.0 宿主（上限 24）；v0.7.0 宿主继续兼容 V1–V3 插件与旧的 16 条及以下权限清单。IDE 静态动作不会按本机是否安装对应 IDE 动态隐藏；Zed 需安装官方 `zed` CLI，Sublime Text 需官方 `subl` helper；Remote / SSH / WSL / Dev Container 工作区不参与本地最近项目匹配；JetBrains Toolbox 可能需要启用 Shell scripts；Zed Preview、Cursor/Windsurf 等其他 fork 与自定义数据目录不在支持范围；macOS 真机 GUI/IDE 聚焦与启动仍需人工验收。

## 从源码构建

### macOS（实验性，Apple Silicon）

v0.7.0 提供 macOS Apple Silicon 实验性构建（使用 Slint Skia/WGPU 渲染器修复弹窗透明合成）。安装 Xcode 和适用于本机的 Rust 稳定工具链（本次使用 1.100.1）；`tools/build-macos.sh` 优先使用 `target/toolchain/bin/cargo`，否则沿用已设置的 `RUSTUP_TOOLCHAIN` 或 rustup 默认/当前活动工具链。在仓库根目录运行 `./tools/build-macos.sh`：脚本会构建启动器、WASM 宿主和四个第一方原生插件，在隔离 HOME 中完成插件安装、查询与卸载验证，再输出 ad hoc 临时签名的 `dist/Pipit.app`、包含插件包与文档的 `Pipit-v0.7.0-macOS-arm64.zip` 及校验和清单。推送 `v*` tag 会触发 `Release package` 工作流，同时构建 Windows x64 与 macOS arm64，并在两个构建都成功后统一发布资产（含 `Pipit-v0.7.0-macOS-arm64.zip` 与 `SHA256SUMS-macOS-arm64.txt`）；也可手动运行 `Build macOS package` 工作流，在 `macos-latest` arm64 runner 上仅构建并上传 artifact，不覆盖 Release。

- 用 Option + 空格显示或隐藏。macOS 上 `Command + Space` 通常默认由 Spotlight 占用；若在设置中录制该组合键，Pipit 不会修改系统设置或做占用预查询，注册冲突时会保留原热键并提示到「系统设置 → 键盘 → 键盘快捷键 → 聚焦」手动关闭/更改，或改用 `Option + Space` / `Control + Option + Space`。失焦自动隐藏默认关闭，可在设置中开启。
- 搜索「窗口管理」后可进入辅助功能设置授权分屏。剪贴板历史默认关闭，按需在「设置 → 插件」中开启。可选加密保存使用 macOS 钥匙串和 CryptoKit。
- 配置与历史位于 `~/Library/Application Support/Pipit`。原生插件只选择与当前 Rust target 匹配的执行文件，不能运行 Windows 的 `plugin.exe`；插件 HTTP 和部分电源操作仍未适配。当前仅是 ad hoc 临时签名，未进行 Developer ID 签名与 Apple 公证，真机上的交互与权限行为仍属实验性。详见[功能和验证记录](docs/status.md#本地-macos-arm64-构建)。

### Windows

Windows 发布构建固定使用 Rust 1.100.1（`x86_64-pc-windows-gnu`，使用 `rust-lld`）；本地 Windows 构建前可用 `rustup override set 1.100.1-x86_64-pc-windows-gnu` 选择该工具链。构建期 PATH 需要包含提供 `dlltool.exe` / `windres.exe` 的 MinGW-w64 binutils；生成的可执行文件只依赖 Windows 系统 DLL。

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p pipit -p pipit-plugin-host
```

release 程序位于 `target\release\pipit.exe`，WASM 插件宿主位于 `target\release\pipit-plugin-host.exe`；Windows 版本信息、应用图标与托盘图标均已嵌入。发布包必须同时携带两个可执行文件，它们需要位于同一目录。

## 隐私与安全边界

- 剪贴板历史必须由用户主动执行「开启剪贴板历史」；只读取 `CF_UNICODETEXT`。
- 带 `ExcludeClipboardContentFromMonitorProcessing` 或禁止历史标记的剪贴板内容会被跳过；不读取图片、文件列表或富文本。
- 默认剪贴板历史仅保存在内存，最多 100 条且总量不超过 512 KiB；退出即清空，不写日志。
- 只有主动执行「开启剪贴板历史（加密保存）」才会用当前 Windows 用户的 DPAPI 写入 `%LOCALAPPDATA%\\Pipit\\clipboard.dat`；关闭或清空会删除该文件，明文不落盘。
- 网页只在用户选择结果并按 `Enter` 后交给默认浏览器；计算、应用与文件搜索不访问网络。
- WASM 插件在独立 `pipit-plugin-host.exe` 进程中运行，不能直接访问文件系统、进程或注册表；网络仅允许清单声明的域名白名单（并阻断本地/私网地址），存储、通知和剪贴板写入均经 Capability Broker 校验。原生 Rust 插件是用户明确安装的受信代码，通过独立 worker 与宿主 RPC 通信，不享受 WASM 隔离保证。
- 不包含账号、云同步、遥测上传、在线市场或远程核心依赖。

## 当前边界

- 应用和文件图标提取到 32×32 有界缓存；复杂 UWP 或权限受限项会回退到字母/汉字图标。
- 文件搜索不是完整 NTFS 索引；覆盖常用目录与 `folders.txt` 中最多 32 个绝对目录，唤出时后台补充新文件，也可执行“刷新文件索引”。
- 窗口/进程列表只在唤出时刷新，不做后台轮询。
- 插件市场、图形化 Quicklink 表单、OCR、AI 与账号同步尚未实现；第三方 WASM 插件暂不支持声明自定义页面。
- IDE 静态文件夹上下文动作不按本机是否安装对应 IDE 动态隐藏；窗口标题匹配与聚焦是 best-effort，Remote / SSH / WSL / Dev Container 工作区不参与本地最近项目匹配，JetBrains Toolbox 可能需要启用 Shell scripts。Zed 仅支持稳定版（不纳入 Preview），Sublime Text 按官方优先级读取 ST4 或 ST3 数据目录；Sublime session 为私有格式，布局变化时可能无结果；不恢复 Zed 多根分组，映射网络盘无法保证 50ms 返回。宿主上下文目标路径上限为 2048 字节，协议字段上限为 4096 字节。
- macOS Apple Silicon 仍为实验性支持：ad hoc 临时签名且未公证，真实 GUI/IDE 窗口聚焦与启动仍需人工验收。
- `protocol` / `catalog` / `capability-broker` / `plugin-supervisor` 已拆分；`kernel` / `storage` 仍未独立。

设计文档仍是长期架构依据；交付范围与权衡记录在 `docs/decisions.md`（ADR-0009 起，最新到 ADR-0045），当前状态与实测见 `docs/status.md` 和 `docs/benchmarks/`。插件开发请见 `docs/plugin-sdk-guide.md` 与 `docs/plugin-package-spec.md`，各版本变更见 `docs/release-notes/`。

## 许可证

UI 使用 Slint 1.19.1，WASM 插件宿主使用 wasmi 2.0.6。第三方许可与发布前署名义务见 `THIRD_PARTY_NOTICES.md` 和 `LICENSES/`。
