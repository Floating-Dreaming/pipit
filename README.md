# Pipit

**轻快一步，即刻抵达。**

Pipit 是一个给 Windows 用的桌面启动器：按一下快捷键，输入几个字，回车就能打开你想要的东西——应用、文件、系统设置、计算结果、之前复制过的文字，以及装好的插件。它用 Rust 编写，不打包浏览器，所以很小、很快、很安静。（macOS Apple Silicon 也有实验性版本，详见下方安装说明。）

## 能帮你做什么

按 `Alt + Space` 唤起 Pipit（macOS 为 `Option + Space`），开始打字；`↑` `↓` 选择，`Enter` 执行，`Esc` 隐藏。

**打开应用和文件**
输入 `wx` 打开微信，输入 `jsb` 打开记事本——中文、拼音、拼音首字母都能匹配。桌面、文档、下载、图片、视频、音乐、OneDrive 里的文件也能直接搜到，`Enter` 打开，`Ctrl + K` 还能复制路径、在资源管理器里显示、移到回收站、用管理员身份运行等。

**算数、换算，随手出结果**
输入 `(12+8)*3` 直接看到结果 `60`，回车复制；`10 km to mi`、`20°C 转 华氏` 也能换算长度、重量、温度、数据、速度、时间和体积。

**找回刚刚复制的内容**
开启剪贴板历史后，输入 `clip` 或内容关键词，就能翻到之前复制过的文字，回车再次复制；重要的条目可以固定。这个功能默认关闭，需要你主动开启。

**跳到 IDE 项目**
输入项目名，直接用 VS Code、IntelliJ IDEA、PyCharm、WebStorm、Zed、Sublime Text 等 15 款 IDE 打开最近项目；已经开着的窗口会优先切过去。

**接着用 Agent 会话**
搜索 Codex、Claude Code、OpenCode 的会话，一键在终端里恢复、在 IDE 里打开，或启动桌面端。

**打开系统设置和各种系统动作**
输入“显示设置”“网络状态”等直接跳到对应设置页；也能打开记事本、计算器、任务管理器、PowerShell，或者清空回收站、睡眠、重启、关机、注销。

**网页搜索和快捷入口**
`g 关键词` 用 Google，`b` 用 Bing，`gh` 搜 GitHub，`yt` 搜 YouTube，`w` 搜维基百科。常用网址可以用 `link add docs https://example.com/?q={query}` 存成自己的关键词，下次输入 `docs 关键词` 直接打开。

其他顺手的小命令：

```text
win 关键词    切换到已打开的窗口
maximize      打开窗口管理页（最大化、分屏、居中等）
kill 进程名   结束后台进程（会先确认）
clip 关键词   搜索剪贴板历史
link remove docs   删除自定义快捷入口
```

## 为什么用它

- **快**：搜索在你自己的电脑上完成，不用等联网，也不用等插件加载，边打字边出结果。
- **轻**：Windows 安装包约 10 MB（便携版 zip 约 13 MB），安装后整个程序（含 5 个内置插件）约 25 MB；隐藏在后台待命时内存约 7 MB（v0.4.0 实测，不包含正在使用的插件）。
- **安静**：不后台轮询；自动更新只在启动时检查一次（可在设置中关闭），不会偷偷下载或安装；插件用完 30 秒自动退出，下次用到时再启动。
- **离线可用**：核心功能不联网也能用；不需要注册账号，也不会上传使用数据。

## 和其他启动器比一比

| | Pipit | 其他启动器（典型值） |
|---|---|---|
| 安装包体积 | 安装程序约 10 MB，便携版 zip 约 13 MB（安装后约 25 MB） | 通常数百 MB |
| 常驻内存 | 约 7 MB（隐藏待命，实测） | 通常上百 MB |
| 是否依赖浏览器运行时 | 不依赖：原生程序，不打包浏览器内核 | 通常依赖：自带 Chromium 浏览器内核与 Node.js 运行时 |

注：右列是公开的常见水平（典型值，不是在同一台机器上的实测），不同版本和插件差异很大；Pipit 的体积数字来自 v0.12.0 发布准备的实测（安装程序 9,726,376 字节、便携 zip 12,650,466 字节、安装后 27 个文件合计 26,320,639 字节，文中近似写作约 10 MB、13 MB 与 25 MB，其中安装后体积按 Windows 常用的 MiB 口径约 25.1 MB），内存数字来自本仓库 `docs/benchmarks/` 的实测记录。

一句话：Pipit 不打包一整套浏览器，所以装得小、驻得稳。

## 安装与开始使用

### Windows 11 x64

**推荐：用安装程序**

1. 到 GitHub Release 下载 `Pipit-v0.12.0-windows-x64-Setup.exe`（约 10 MB）。
2. 双击运行，跟着中文安装向导一步步操作：只为你当前的 Windows 用户安装，不需要管理员权限；默认装到 `%LOCALAPPDATA%\Programs\Pipit\`，并创建开始菜单快捷方式。向导里可以勾选是否创建桌面快捷方式、是否开机自动启动（默认开启），以及装完后是否立即运行 Pipit。
3. 装好后按 `Alt + Space` 唤起，开始输入。

Windows 版目前没有代码签名，第一次运行安装程序时 SmartScreen 可能会提示，点“更多信息 → 仍要运行”即可。

**卸载**：打开 Windows 的「设置 → 应用 → 已安装的应用」，找到 Pipit 点卸载（也可以运行安装目录里的 `unins000.exe`）。卸载只删除程序，你的设置、常用度和插件数据仍保留在 `%LOCALAPPDATA%\Pipit\`；想彻底清空的话，卸载后手动删除这个文件夹即可。

**便携版（免安装）**：也可以下载 `Pipit-v0.12.0-windows-x64.zip`（约 13 MB），解压到任意文件夹，双击 `pipit.exe` 运行。压缩包里已经带了所需的全部组件和 5 个内置插件，设置和记录同样保存在 `%LOCALAPPDATA%\Pipit\`。

想核对下载的文件，可以对照发布页的 `SHA256SUMS.txt`（正式发布资产共 6 个，校验表覆盖其中的安装程序、Windows 便携版 zip、macOS DMG、macOS zip 与 `update-manifest.txt`；在 PowerShell 里执行 `Get-FileHash <文件> -Algorithm SHA256` 即可对比）。

**第一次用，记住这几件事：**

- 默认快捷键是 `Alt + Space`，可在「设置 → 常规」里换成 `Ctrl + Space`、`Ctrl + Alt + Space`、`Alt + Q`，或者自己录一个组合键。
- 安装版默认开机自动启动（在后台隐藏待命），可以在安装向导里取消，也可以之后在「设置 → 常规」里关掉。
- 设置页在窗口内，分为「常规 / 外观 / 搜索 / 插件 / 性能监控」。
- 托盘图标可以「显示 Pipit」或「退出 Pipit」；再次启动程序只会唤醒已经开着的那个窗口，不会多开。
- 所有设置和你的使用记录都保存在本机 `%LOCALAPPDATA%\Pipit\`，不会上传。

### macOS Apple Silicon（实验性）

到 GitHub Release 下载 `Pipit-v0.12.0-macOS-arm64.dmg`（推荐）或 `Pipit-v0.12.0-macOS-arm64.zip`，对照同一个 `SHA256SUMS.txt` 核对校验值。DMG 打开后把 `Pipit.app` 拖进「应用程序」文件夹；zip 解压后打开 `Pipit.app`。然后用 `Option + Space` 唤起。macOS 版目前是实验性的：只做了临时签名、没有经过苹果公证，第一次打开可能需要在“隐私与安全性”里允许；功能上暂未随附翻译插件，自动更新也暂不支持（更新时手动替换 `Pipit.app`）。配置和记录保存在 `~/Library/Application Support/Pipit`。

## 自动更新

Windows 版从 v0.11.0 起支持自动更新；v0.12.0 改成先下载一个新版的更新包，再只替换其中有变化的文件：

- 打开「关于 Pipit」，点「检查更新」；发现新版本后点「下载并安装」，完成后点「重启以更新」即可。
- 每次会下载一个新版的更新包（约 13 MB），但只替换其中真正有变化的文件——版本没变的插件包会原样保留。下载的更新包和每个要替换的文件都会校验大小与 SHA-256；旧文件会保留备份，升级失败会自动回滚。
- 启动时默认会自动检查更新，但只会在关于页提示，不会偷偷安装；也可以在「设置 → 常规」里关掉「启动时自动检查更新」。
- 喜欢命令行的话，`pipit update check` 和 `pipit update install` 提供同样的功能。

**从旧版本升级**：v0.11.0 及更早版本用的是旧的更新清单格式，遇到 v0.12.0 的新清单时会提示清单格式/头无效，没法直接自动升级。手动运行一次 v0.12.0 的安装程序（`Pipit-v0.12.0-windows-x64-Setup.exe`）即可，设置和数据不受影响；装好 v0.12.0 之后，后续版本就能继续自动更新了。macOS 版暂不支持自动更新，仍需手动替换应用。

## 隐私与安全

- **本地优先**：不联网也能正常搜索、计算、打开应用和文件；除了启动时默认开启的 GitHub 更新检查（可在设置里关闭），只有你主动使用网页搜索、打开网页、触发翻译，或使用需要联网的插件时才会联网。
- **无账号、无遥测**：不需要注册，没有云同步，不会上传你的搜索内容或使用数据。
- **剪贴板历史默认关闭**：开启后只保存在内存里（最多 100 条），可选加密保存到本机；系统标记为敏感的内容会跳过，也不会写进日志。
- **插件互相隔离**：插件始终在独立进程里运行，不会加载进主程序，一个插件卡死或崩溃不会拖慢主搜索。第三方 WASM 插件运行在受限沙箱中，不能直接访问文件、进程或注册表；需要联网、读文件、启动程序等能力时，都要经过主程序检查，联网也只允许插件声明的域名。内置和受信的原生插件同样以独立进程运行，权限由主程序把关。
- **自动更新只连 GitHub**：启动时的自动检查默认开启，发现新版本只在「关于 Pipit」里提示，不会自动下载或安装；在设置里关掉后启动不再请求，但手动点「检查更新」「下载并安装」或运行 `pipit update check` / `pipit update install` 时仍会连接 GitHub Releases。

## 插件

Pipit 可以用插件扩展能力：在「设置 → 插件」里管理，开关、配置或卸载都很方便。目前还没有在线插件市场，第三方插件需要以本地安装包（`.pipitpkg`）的方式安装；插件开发请见下方文档。

随程序内置的插件（打开即用，无需另外安装）：

- **Agent 会话**：搜索 Codex、Claude Code、OpenCode 的真实会话，一键恢复或打开。
- **开发者工具**：算数、单位换算、文本转换、JSON / Diff 工具等（就是上面那些“随手算”背后的功能）。
- **IDE 项目**：搜索 15 款 IDE 的最近项目，按对应 IDE 打开。
- **系统工具**：系统设置各项的快速入口。
- **翻译**（仅 Windows，属于可选内置插件，默认启用，可停用或卸载）：需要自己填写有道智云的 AppKey / AppSecret，只有你主动进入翻译时才会联网；macOS 暂不随附。

## 常见问题

- **快捷键和别的软件冲突了怎么办？** 到「设置 → 常规」换一个预设，或者自己录一个组合键；Pipit 不会悄悄改掉你的键，遇到冲突时会说明原因并保留原来的热键。
- **插件需要另外安装吗？** 内置插件会在第一次启动时自动准备好并启用，不用手动安装；macOS 版内置 4 个，不含翻译。
- **剪贴板历史会一直记录吗？** 默认关闭，需要你在设置里手动开启；开启后随时可以在设置里关闭或清空，关闭即删除已保存的内容。
- **我的数据存在哪里？** 都在本机 `%LOCALAPPDATA%\Pipit\`（macOS 为 `~/Library/Application Support/Pipit`），不会上传；卸载 Pipit 不会删除这些数据，想彻底清空的话，卸载后手动删除这个文件夹即可。
- **怎么关掉开机自动启动？** 到「设置 → 常规」关掉「开机自动启动」即可（安装向导里也可以取消勾选）。

## 给想深入了解的人

日常使用看到这里就够了。想看更多细节，文档都在 `docs/` 里：

- 产品想法与需求：[docs/product-brief.md](docs/product-brief.md)
- 架构与设计：[docs/architecture-and-mvp.md](docs/architecture-and-mvp.md)
- 当前状态与决策记录：[docs/status.md](docs/status.md)、[docs/decisions.md](docs/decisions.md)
- 性能测试数据（含原始记录）：[docs/benchmarks/](docs/benchmarks/)
- 版本更新说明：[docs/release-notes/](docs/release-notes/)（本版见 [v0.12.0](docs/release-notes/v0.12.0.md)）
- 插件开发：[docs/plugin-sdk-guide.md](docs/plugin-sdk-guide.md)、[docs/plugin-package-spec.md](docs/plugin-package-spec.md)

**从源码构建（Windows）**：需要 Rust 1.100.1 的 `x86_64-pc-windows-gnu` 目标，以及 MinGW-w64 的 `dlltool.exe` / `windres.exe`。在仓库根目录运行：

```powershell
cargo test --workspace
cargo build --release -p pipit -p pipit-plugin-host
```

生成的文件在 `target\release\pipit.exe` 和 `target\release\pipit-plugin-host.exe`，需要放在同一目录。macOS 可用 `./tools/build-macos.sh` 构建实验性应用包。仓库里的 `tools/install.ps1` 和 `tools/uninstall.ps1` 是给本地开发和自动化测试用的开发脚本（`uninstall.ps1 -RemoveData` 可一并删除 `%LOCALAPPDATA%\Pipit\` 下的数据），普通用户请使用上面的安装程序。

## 许可证

界面使用 Slint 1.19.1，插件宿主使用 wasmi 2.0.6，翻译插件另使用 `sha2 0.10.9` 等 RustCrypto 组件。第三方许可与署名义务见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 和 [LICENSES/](LICENSES/)。
