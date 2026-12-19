# Pipit

**轻快一步，即刻抵达。**

Pipit 是一个以 `Alt + Space` 唤起的 Windows 键盘启动器：搜索已安装应用、常用目录文件、系统命令与网页，支持即时计算和可选的剪贴板历史。主程序、界面和后台服务均使用 Rust，不依赖 Node、WebView 或 Chromium。

## 当前版本

当前是 **v0.1 本地可用版**，已在本机完成安装与实测。界面采用紧凑的 Raycast 式单列命令面板：

- 720×490 逻辑像素无边框深色窗口，顶部搜索框、单列结果列表、建议/结果分组和底部一行键盘提示。
- `↑` / `↓` 循环选择并自动滚动到可见区域，`Enter` 执行，`Esc` 隐藏。
- `Ctrl + K` 打开动作面板：打开、在资源管理器中显示、复制路径/名称、终端打开、管理员运行、移到回收站、结束进程与窗口布局等。
- 中文拼音与首字母搜索：`wx` 匹配“微信”，`jsb` 匹配“打开记事本”；应用与系统命令优先于同名缓存文件。
- `Alt + Space` 在任意应用中显示或隐藏；失焦自动隐藏。
- 托盘菜单提供「显示 Pipit」与「退出 Pipit」；重复启动会唤醒已有实例，不会产生第二个进程。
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
| 托盘与单实例 | 隐藏后保持热键监听；托盘可显示或退出；再次启动只唤醒已有窗口 |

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

在仓库目录运行：

```powershell
powershell -ExecutionPolicy Bypass -File .\tools\install.ps1
```

默认安装到 `%LOCALAPPDATA%\Programs\Pipit\pipit.exe`，创建开始菜单快捷方式、配置开机隐藏驻留并启动。可选参数：

- `-NoStartWithWindows`：不创建当前用户的启动文件夹快捷方式。
- `-DesktopShortcut`：创建桌面快捷方式。
- `-NoLaunch`：安装后不立即启动。
- `-SkipBuild`：直接安装已有的 `target\release\pipit.exe`。

卸载：

```powershell
powershell -ExecutionPolicy Bypass -File .\tools\uninstall.ps1
```

加入 `-RemoveData` 可同时删除常用度数据。安装和卸载都不需要管理员权限。

## 从源码构建

当前锁定的工具链为 Rust 1.100.1（`x86_64-pc-windows-gnu`，使用 `rust-lld`）。构建期 PATH 需要包含提供 `dlltool.exe` / `windres.exe` 的 MinGW-w64 binutils；生成的可执行文件只依赖 Windows 系统 DLL。

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p pipit
```

release 程序位于 `target\release\pipit.exe`，Windows 版本信息、应用图标与托盘图标均已嵌入。

## 隐私与安全边界

- 剪贴板历史必须由用户主动执行「开启剪贴板历史」；只读取 `CF_UNICODETEXT`。
- 带 `ExcludeClipboardContentFromMonitorProcessing` 或禁止历史标记的剪贴板内容会被跳过；不读取图片、文件列表或富文本。
- 默认剪贴板历史仅保存在内存，最多 100 条且总量不超过 512 KiB；退出即清空，不写日志。
- 只有主动执行「开启剪贴板历史（加密保存）」才会用当前 Windows 用户的 DPAPI 写入 `%LOCALAPPDATA%\\Pipit\\clipboard.dat`；关闭或清空会删除该文件，明文不落盘。
- 网页只在用户选择结果并按 `Enter` 后交给默认浏览器；计算、应用与文件搜索不访问网络。
- 不包含账号、云同步、遥测上传、在线市场或远程核心依赖。

## 当前边界

- 应用和文件图标提取到 32×32 有界缓存；复杂 UWP 或权限受限项会回退到字母/汉字图标。
- 文件搜索不是完整 NTFS 索引；覆盖常用目录与 `folders.txt` 中最多 32 个绝对目录，唤出时后台补充新文件，也可执行“刷新文件索引”。
- 窗口/进程列表只在唤出时刷新，不做后台轮询。
- 第三方 WASM 插件、市场、图形化 Quicklink 表单、OCR、AI 与账号同步尚未实现。
- `kernel` / `catalog` / `storage` 仍未独立；插件扩展前需要完成模块化。

设计文档仍是长期架构依据；本轮用户导向交付的范围与权衡记录在 `docs/decisions.md` 的 ADR-0009、视觉重做的 ADR-0010 与剪贴板持久化的 ADR-0011，当前状态与实测见 `docs/status.md` 和 `docs/benchmarks/2026-12-19-pipit-v0.1-windows.md`。

## 许可证

UI 使用 Slint 1.19.1。第三方许可与发布前署名义务见 `THIRD_PARTY_NOTICES.md` 和 `LICENSES/`。
