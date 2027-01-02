# Pipit

**轻快一步，即刻抵达。**

Pipit 是一个给 Windows 用的桌面启动器：按一下快捷键，输入几个字，回车就能打开你想要的东西——应用、文件、系统设置、计算结果、之前复制过的文字，以及装好的插件。它用 Rust 编写，不打包浏览器，所以很小、很快、很安静。macOS Apple Silicon 和 Linux x86_64 也有实验性版本，能做什么、还缺什么，见下方安装说明。

## 能帮你做什么

按 `Alt + Space` 唤起 Pipit（macOS 为 `Option + Space`），开始打字；`↑` `↓` 选择，`Enter` 执行，`Esc` 隐藏。Linux 版目前还不能注册全局快捷键，需要直接运行程序打开窗口。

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
- **轻**：Windows 安装包约 10 MB，安装后整个程序（含 6 个内置插件）约 25 MB；隐藏在后台待命时内存约 7 MB（v0.4.0 实测，不包含正在使用的插件）。
- **安静**：不后台轮询；不会偷偷下载或安装任何东西（Windows 应用内自动更新已暂时停用，macOS 仅检查是否有新版本，见下方说明）；插件用完 30 秒自动退出，下次用到时再启动。
- **离线可用**：核心功能不联网也能用；不需要注册账号，也不会上传使用数据。

## 和其他启动器比一比

| | Pipit | 其他启动器（典型值） |
|---|---|---|
| 安装包体积 | 安装程序约 10 MB（安装后约 25 MB） | 通常数百 MB |
| 常驻内存 | 约 7 MB（隐藏待命，实测） | 通常上百 MB |
| 是否依赖浏览器运行时 | 不依赖：原生程序，不打包浏览器内核 | 通常依赖：自带 Chromium 浏览器内核与 Node.js 运行时 |

注：右列是公开的常见水平（典型值，不是在同一台机器上的实测），不同版本和插件差异很大；Pipit 的体积数字来自 v0.12.0 发布准备的实测（安装程序约 9.8 MB、安装后 27 个文件合计 26,320,639 字节，文中近似写作约 10 MB 与 25 MB，其中安装后体积按 Windows 常用的 MiB 口径约 25.1 MB），内存数字来自本仓库 `docs/benchmarks/` 的实测记录。

一句话：Pipit 不打包一整套浏览器，所以装得小、驻得稳。

## 安装与开始使用

### Windows 11 x64

**推荐：用安装程序**

1. 到 GitHub Release 下载 `Pipit-v0.13.7-windows-x64-Setup.exe`（约 10 MB）。
2. 双击运行，跟着中文安装向导一步步操作：只为你当前的 Windows 用户安装，不需要管理员权限；默认装到 `%LOCALAPPDATA%\Programs\Pipit\`，并创建开始菜单快捷方式。向导里可以勾选是否创建桌面快捷方式、是否开机自动启动（默认开启），以及装完后是否立即运行 Pipit。
3. 装好后按 `Alt + Space` 唤起，开始输入。

Windows 版目前没有代码签名，第一次运行安装程序时 SmartScreen 可能会提示，点“更多信息 → 仍要运行”即可。

**卸载**：打开 Windows 的「设置 → 应用 → 已安装的应用」，找到 Pipit 点卸载（也可以运行安装目录里的 `unins000.exe`）。卸载只删除程序，你的设置、常用度和插件数据仍保留在 `%LOCALAPPDATA%\Pipit\`；想彻底清空的话，卸载后手动删除这个文件夹即可。

本版发布页提供 Windows 安装程序、macOS 磁盘映像和 Linux 压缩包（以及 GitHub 自动生成的源码压缩包），不再发布 Windows 便携 zip、单独的二进制文件、插件包、更新清单或校验表。想核对下载的文件，可以对照发布说明中列出的 SHA-256（Windows 可在 PowerShell 里执行 `Get-FileHash <文件> -Algorithm SHA256`）。

**第一次用，记住这几件事：**

- 默认快捷键是 `Alt + Space`，可在「设置 → 常规」里换成 `Ctrl + Space`、`Ctrl + Alt + Space`、`Alt + Q`，或者自己录一个组合键。
- 安装版默认开机自动启动（在后台隐藏待命），可以在安装向导里取消，也可以之后在「设置 → 常规」里关掉。
- 设置页在窗口内，分为「常规 / 外观 / 搜索 / 插件 / 性能监控」。
- 托盘图标可以「显示 Pipit」或「退出 Pipit」；再次启动程序只会唤醒已经开着的那个窗口，不会多开。
- 所有设置和你的使用记录都保存在本机 `%LOCALAPPDATA%\Pipit\`，不会上传。

### macOS Apple Silicon（实验性）

到 GitHub Release 下载 `Pipit-v0.13.7-macOS-arm64.dmg`（发布说明中列出其 SHA-256，可用 `shasum -a 256` 核对）。DMG 打开后把 `Pipit.app` 拖进「应用程序」文件夹，然后在终端执行一次：

```bash
xattr -dr com.apple.quarantine /Applications/Pipit.app
```

再按 `Option + Space` 唤起（如果提示权限不足，在命令前加 `sudo`）。macOS 版目前是实验性的：只做了临时签名（ad-hoc）、没有经过苹果公证；如果跳过上面的命令，第一次打开需要在「系统设置 → 隐私与安全性」里点「仍要打开」。每次用浏览器重新下载 DMG 覆盖 `Pipit.app` 后，新文件会重新带上隔离属性，需要再执行一次该命令（或在设置里允许）。

**为什么每次更新都要重新授权？** 当前发布包是临时签名（`codesign -s -`），每次构建的代码签名（CDHash）都不同；macOS 的隐私权限（辅助功能、输入监控、屏幕录制、文件与文件夹等，由 TCC 管理）绑定在应用的代码签名要求上，所以覆盖安装后系统会把新版本当作另一个应用，重新请求授权。要跨版本保留权限，需要所有版本使用同一份稳定的代码签名证书：Apple Developer ID Application（并完成公证）最彻底；也可以固定使用同一份自签名代码签名证书。本地/CI 构建可用 `PIPIT_SIGN_IDENTITY=<证书名>` 复用稳定签名身份。

功能上暂未随附翻译插件；支持检查新版本并提示下载，暂不支持应用内自动安装（更新时手动下载新版 DMG 覆盖 `Pipit.app`）。配置和记录保存在 `~/Library/Application Support/Pipit`。

### Linux x86_64（实验性）

到 GitHub Release 下载 `Pipit-v0.13.7-linux-x86_64.tar.gz`（发布说明中列出其 SHA-256，可用 `sha256sum` 核对）。这是一份免安装压缩包，解开后目录里要同时有 `pipit`、`pipit-plugin-host` 和 `plugin-packages`，不要只拷走其中一个文件。

```bash
tar -xzf Pipit-v0.13.7-linux-x86_64.tar.gz
cd Pipit-v0.13.7-linux-x86_64
./pipit
```

需要带图形界面的桌面（X11 或 Wayland），以及系统里常见的字体和窗口库。当前 Linux 版还不能注册全局快捷键，启动后会直接打开窗口，状态栏会提示热键不可用。关掉窗口后，再运行一次 `./pipit` 即可。

Linux 版目前能打开搜索窗口、改设置、使用开发者工具，以及处理随附插件的安装和查询。下面这些还做不到，或只能做到一半：

- 全局快捷键、托盘、开机自动启动、单实例唤醒。
- 扫描并打开已安装应用；打开文件、文件夹和网页时，系统侧的打开动作也还没接上。
- 剪贴板历史监听、窗口切换和窗口布局、结束进程、锁屏/睡眠/关机等系统动作。
- 翻译插件不随附。IDE 项目和浏览器历史目前只查找 Windows、macOS 上的数据位置，在 Linux 上通常搜不到本机记录。
- 不检查、也不安装更新。需要新版本时，重新下载压缩包并替换整个目录。

配置在 `~/.config/pipit`，数据和日志在 `~/.local/share/pipit`，缓存位于 `~/.cache/pipit`。删掉程序目录不会自动清除这些数据。

## 更新

从本版起，发布页提供 Windows 安装程序（`Pipit-v0.13.7-windows-x64-Setup.exe`）、macOS 磁盘映像（`Pipit-v0.13.7-macOS-arm64.dmg`）和 Linux 压缩包（`Pipit-v0.13.7-linux-x86_64.tar.gz`），不再发布更新清单与便携更新包：

- **Windows**：应用内自动更新暂时停用。「关于 Pipit」会显示「自动更新暂不可用，请到 GitHub Releases 下载安装程序」，检查/下载按钮禁用；启动时不检查更新。命令行 `pipit update check` / `pipit update install` 返回同样的提示。
- **macOS**：支持检查是否有新版本。「关于 Pipit」里可点「检查更新」（默认也会在启动时检查，可在设置里关闭）；发现新版本时提示「前往下载」，点击后打开 GitHub Releases 下载页，下载新版 DMG 覆盖 `Pipit.app` 即可。暂不支持应用内自动下载或安装。命令行 `pipit update check` 会输出版本与下载页链接，`pipit update install` 会提示暂不支持应用内安装。
- **Linux**：不检查更新，也不支持应用内安装。需要新版本时，下载新的压缩包，解开后替换原来的程序目录。
- 需要更新时，下载新版安装程序直接运行（Windows）、下载新版 DMG 覆盖应用（macOS），或替换 Linux 程序目录即可；设置、插件状态与历史数据保存在本机，不受影响。
- 更新器代码与测试仍保留在仓库中，等发布资产重新包含 `update-manifest.txt` 与便携包时可在 `crates/kernel/src/update.rs` 重新启用。

## 隐私与安全

- **本地优先**：不联网也能正常搜索、计算、打开应用和文件；除 macOS 更新检查（见下）外，只有你主动使用网页搜索、打开网页、触发翻译，或使用需要联网的插件时才会联网。Linux 版目前不会做更新检查。
- **无账号、无遥测**：不需要注册，没有云同步，不会上传你的搜索内容或使用数据。
- **剪贴板历史默认关闭**：开启后在搜索框下方切到「剪贴板」标签即可浏览（最多 100 条文本），短文本直接展示、长文本或图片点击预览；可在剪贴板标签工具栏或设置里一键开启「持久保存」（文本明文写入本机数据目录，不加密，重启后保留；图片仅当前会话）；系统标记为敏感的内容会跳过，也不会写进日志。
- **插件互相隔离**：插件始终在独立进程里运行，不会加载进主程序，一个插件卡死或崩溃不会拖慢主搜索。第三方 WASM 插件运行在受限沙箱中，不能直接访问文件、进程或注册表；需要联网、读文件、启动程序等能力时，都要经过主程序检查，联网也只允许插件声明的域名。内置和受信的原生插件同样以独立进程运行，权限由主程序把关。
- **更新检查与下载**：Windows 本版不会自动请求或下载更新；macOS 在启用「启动时自动检查更新」时会于启动时请求 GitHub Releases 公共 Atom 订阅以比较版本号，或在你手动点击「检查更新」/运行 `pipit update check` 时请求；发现新版本只会提示并打开下载页，由你手动下载安装，不会在后台下载或安装任何东西，也不会上传本机数据。

## 插件

Pipit 可以用插件扩展能力：在「设置 → 插件」里管理，开关、配置或卸载都很方便。目前还没有在线插件市场，第三方插件需要以本地安装包（`.pipitpkg`）的方式安装；插件开发请见下方文档。

随程序内置的插件（打开即用，无需另外安装）：

- **Agent 会话**：搜索 Codex、Claude Code、OpenCode 的真实会话，一键恢复或打开。
- **开发者工具**：算数、单位换算、文本转换、JSON / Diff 工具等（就是上面那些“随手算”背后的功能）。
- **IDE 项目**：搜索 15 款 IDE 的最近项目，按对应 IDE 打开。
- **系统工具**：系统设置各项的快速入口。
- **网页搜索**：浏览器历史搜索（`历史` / `history`）与搜索引擎前缀（`g:`、`b:`、`bd:`、`gh:`、`wiki:`），网页链接只在显式前缀或「网页」作用域出现。
- **翻译**（仅 Windows，属于可选内置插件，默认启用，可停用或卸载）：需要自己填写有道智云的 AppKey / AppSecret，只有你主动进入翻译时才会联网；macOS 和 Linux 暂不随附。

## 常见问题

- **快捷键和别的软件冲突了怎么办？** 到「设置 → 常规」换一个预设，或者自己录一个组合键；Pipit 不会悄悄改掉你的键，遇到冲突时会说明原因并保留原来的热键。
- **插件需要另外安装吗？** 内置插件会在第一次启动时自动准备好并启用，不用手动安装；macOS 和 Linux 版内置 5 个，不含翻译。Linux 请保持 `plugin-packages` 和 `pipit` 在同一目录。
- **剪贴板历史会一直记录吗？** 默认关闭，需要你在设置里手动开启；开启后在「剪贴板」标签里浏览和筛选，关闭或清空会删除已保存的内容；开启「持久保存」后文本历史以明文保存在本机数据目录，重启后保留。Linux 版目前还不能监听系统剪贴板。
- **我的数据存在哪里？** Windows 在 `%LOCALAPPDATA%\Pipit\`，macOS 在 `~/Library/Application Support/Pipit`，Linux 的配置在 `~/.config/pipit`、数据在 `~/.local/share/pipit`。这些都不会上传；卸载或删除程序不会自动清掉这些数据，想彻底清空的话，再手动删除对应文件夹即可。
- **怎么关掉开机自动启动？** 到「设置 → 常规」关掉「开机自动启动」即可（安装向导里也可以取消勾选）。Linux 版目前没有开机自动启动。

## 给想深入了解的人

日常使用看到这里就够了。想看更多细节，文档都在 `docs/` 里：

- 产品想法与需求：[docs/product-brief.md](docs/product-brief.md)
- 架构与设计：[docs/architecture-and-mvp.md](docs/architecture-and-mvp.md)
- 当前状态与决策记录：[docs/status.md](docs/status.md)、[docs/decisions.md](docs/decisions.md)
- 性能测试数据（含原始记录）：[docs/benchmarks/](docs/benchmarks/)
- 版本更新说明：[docs/release-notes/](docs/release-notes/)（本版见 [v0.13.7](docs/release-notes/v0.13.7.md)）
- 插件开发：[docs/plugin-sdk-guide.md](docs/plugin-sdk-guide.md)、[docs/plugin-package-spec.md](docs/plugin-package-spec.md)

**从源码构建（Windows）**：需要 Rust 1.100.1 的 `x86_64-pc-windows-gnu` 目标，以及 MinGW-w64 的 `dlltool.exe` / `windres.exe`。在仓库根目录运行：

```powershell
cargo test --workspace
cargo build --release -p pipit -p pipit-plugin-host
```

生成的文件在 `target\release\pipit.exe` 和 `target\release\pipit-plugin-host.exe`，需要放在同一目录。macOS 可用 `./tools/build-macos.sh` 构建实验性应用包。Linux 可用 `./tools/build-linux.sh` 打出 `dist/Pipit-v<版本>-linux-x86_64.tar.gz`，构建前需要 Rust 1.100.1，以及 `pkg-config`、`libfontconfig1-dev`、`libfreetype6-dev`、`libxkbcommon-dev`、`libwayland-dev`、`libxcb1-dev` 等开发包。仓库里的 `tools/install.ps1` 和 `tools/uninstall.ps1` 是给本地开发和自动化测试用的开发脚本（`uninstall.ps1 -RemoveData` 可一并删除 `%LOCALAPPDATA%\Pipit\` 下的数据），普通用户请使用上面的安装程序。

## 许可证

界面使用 Slint 1.19.1，插件宿主使用 wasmi 2.0.6，翻译插件另使用 `sha2 0.10.9` 等 RustCrypto 组件。第三方许可与署名义务见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 和 [LICENSES/](LICENSES/)。
