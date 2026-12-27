# Pipit

**轻快一步，即刻抵达。**

Pipit 是一个桌面键盘启动器，默认以 Windows `Alt + Space` / macOS `Option + Space` 作为全局唤起快捷键：搜索已安装应用、常用目录文件、窗口与进程、系统命令与网页，支持中文拼音匹配、个人快捷链接、即时计算与单位换算，以及可选的剪贴板历史。主程序、界面和后台服务均使用 Rust 与 Slint，不依赖 Node、WebView 或 Chromium。Windows 11 x64 为一等支持，macOS Apple Silicon 为实验性支持（ad hoc 临时签名、未公证，可能触发 Gatekeeper 提示）。

## 目录

- [Pipit 解决什么问题](#pipit-解决什么问题)
- [已实现能力](#已实现能力)
- [性能对比（参考）](#性能对比参考)
- [性能数据](#性能数据)
- [当前版本](#当前版本)
- [安装](#安装)
- [从源码构建](#从源码构建)
- [隐私与安全边界](#隐私与安全边界)
- [当前边界](#当前边界)
- [许可证](#许可证)

## Pipit 解决什么问题

| 问题 | Pipit 的做法 |
|---|---|
| 启动应用、找文件、切窗口/结束进程、打开系统设置或网页要在多个入口间来回切换 | 一个全局热键唤起单列命令面板，主进程同步匹配应用、文件、窗口、进程、系统命令与网页模板；支持中文拼音与首字母（`wx` → 微信，`jsb` → 打开记事本），匹配顺序可在设置中调整 |
| 计算、换算、查系统设置适合「即输即得」，但为它们启动插件进程会拖慢按键响应 | 随附的受信首方插件（`developer-tools`、`system-tools`）通过清单 V5 的 scope `inline = true` 在全局搜索中异步返回结果（「内联结果」分组）；本地结果仍由主进程同步计算，普通按键不会启动第三方 worker |
| 启动器需要扩展，但 Electron/Node/WebView 类运行时会同时增加主进程与每个插件的常驻开销和攻击面 | 主程序、UI、worker 与插件 SDK 全部用 Rust，界面用 Slint；插件始终在进程外运行：WASM 在独立 `pipit-plugin-host.exe`（wasmi 2.0.6）中受能力沙箱约束，受信原生 Rust worker 也是独立进程，声明式/主题插件不含代码；插件按需懒启动，空闲 30 秒回收 |
| 插件死循环、内存炸弹或崩溃不应拖垮主搜索框 | 第三方插件查询异步、可取消、有界：每插件独立有界 lane、超时强杀、燃料/内存限额、连续失败熔断；generation / request ID / 插件 / scope / query 校验保证过期结果不覆盖新查询；主进程不等待插件 RPC |
| 输入法、剪贴板、搜索习惯属于个人隐私 | 本地优先：不要求账号，无云同步、无遥测上传、无在线市场后端、无远程核心依赖，核心功能离线可用；剪贴板历史默认关闭，可选择 DPAPI/Keychain 加密保存，不写日志 |
| 每次升级都要重新下载完整安装包 | v0.11.0 起（仅 Windows x64）提供基于 GitHub Releases 清单的文件级增量自动更新：比较本地文件 SHA-256，只下载缺失或变化的文件，校验后暂存、重启时应用，失败回滚 |

## 已实现能力

| 能力 | 说明 |
|---|---|
| 应用搜索 | 后台扫描当前用户和系统 Start Menu 的 `.lnk` / `.url`，使用真实 Shell 图标并启动应用 |
| 文件搜索 | 后台建立桌面、文档、下载、图片、视频、音乐、OneDrive 的有界快照；`%LOCALAPPDATA%\\Pipit\\folders.txt` 可追加自定义绝对目录，唤出时后台补充并过滤缓存/临时目录 |
| 网页搜索 | `g` Google、`b` Bing、`gh` GitHub、`yt` YouTube、`w` 维基百科；无本地结果时回退 Bing |
| 即时计算 | `+ - * / ^`、括号、百分号、`sqrt`、`abs`，支持全角运算符；`Enter` 复制结果。由随附 `developer-tools` 插件经 V5 inline 通道提供。文本动作可生成二维码（本地 SVG，不上传） |
| 单位换算 | 长度、质量、温度、数据、速度、时间与体积，支持 `10 km to mi`、`20°C 转 华氏`；由随附 `developer-tools` 插件经 V5 inline 通道提供 |
| 剪贴板历史 | 默认关闭；命令开启后事件驱动记录文本，`clip` 或内容关键词搜索，`Enter` 再次复制；条目可固定、删除。可选用当前 Windows 用户 DPAPI 加密保存到本地（最多 100 条 / 512 KiB），关闭或清空即删除 |
| 窗口与进程 | `win 名称` 切换窗口；`最大化窗口` 等调整当前/所选窗口；`kill 名称` 经确认后结束进程 |
| 个人快捷链接 | `link add 关键词 URL模板`、`link remove 关键词`、`link edit`；保存在本地 `quicklinks.tsv` |
| 系统与文件夹 | Windows 设置各页、记事本、计算器、资源管理器、PowerShell、任务管理器、控制面板、下载/文档/桌面；清空回收站、睡眠、重启、关机、注销 |
| 主题与外观 | 内置主题与主题覆写，液态玻璃、磨砂与动态高光跟随主题；关闭动效后保持静态可读层次；设置页按「常规 / 外观 / 搜索 / 插件 / 性能监控」分区 |
| 热键 | 平台预设（Windows：`Alt + Space` / `Ctrl + Space` / `Ctrl + Alt + Space` / `Alt + Q`；macOS：`Option + Space` / `Control + Option + Space` / `Option + Q` / `Control + Option + Q`）或自定义录制；注册冲突时保留原热键并说明原因 |
| 常用度 | 只保存条目标识、次数和时间到 `%LOCALAPPDATA%\Pipit\frecency.tsv`，不保存查询文本；连续使用时的写盘最多每 5 秒合并一次，退出/清空时立即刷新 |
| 托盘与单实例 | Windows：隐藏后保持热键监听；托盘可显示或退出；再次启动只唤醒已有窗口。macOS 尚未实现单实例唤醒 |
| 插件与主题 | 声明式/主题/混合 `.pipitpkg`（v1–v4 兼容、v5），支持类型化配置（含 DPAPI 加密密钥与 `required` 配置引导）、多动作、宿主渲染页面、作用域、主题覆写、V4 静态上下文动作与严格 JSON 参数契约、V5 动态详情/动态动作、`query_timeout_ms` 与 scope `inline` 字段；统一插件中心管理内置与第三方插件 |
| WASM 动态插件 | 独立 `pipit-plugin-host.exe` + wasmi 运行时（原始二进制 ABI v3/v4，非 Component Model）；权限代理限制网络白名单、KV 存储、通知与剪贴板写入；燃料/内存限额、超时强杀、空闲 30 秒回收与熔断；插件实例在 worker 生命周期内保持状态，guest 调用缓冲区每次复用（单次上限 2 MiB），宿主能力调用受查询剩余预算约束；Rust SDK 位于 `sdk/rust`，`wit/pipit-plugin.wit` 仅为契约文档、不参与构建 |
| 自动更新（Windows，v0.11.0） | 发布流水线生成并上传 `update-manifest.txt`；「关于 Pipit」展示当前版本并提供「检查更新」/「下载并安装」/「重启以更新」，设置页可开关 `update.auto_check`（默认开启，仅后台检查并在关于页提示，不自动安装）；`pipit update check\|install` 提供同等 CLI；只下载缺失或 SHA-256 变化的文件，校验字节数与 SHA-256 后暂存，重启/下次启动应用，失败回滚 `.old`；macOS 显示「当前平台暂不支持自动更新」 |
| 系统集成 | 当前用户开机自启（Windows `HKCU\...\Run`，macOS `LaunchAgents`）、可配置任务栏托盘/菜单栏快捷入口（插件可注入）与 Windows 通知 |

### 首方插件

首方插件是随附的独立原生 worker，与外部插件使用同一安装、scope、动作和权限契约（清单 V5）：

| 插件 | 版本 | 随附范围 | 能力 |
|---|---|---|---|
| `com.pipit.agent-sessions` | 0.2.1 | Windows / macOS 必需 | 搜索 Codex / Claude Code / OpenCode 真实会话，按 Agent 配置终端恢复、IDE 打开或启动桌面端 |
| `com.pipit.developer-tools` | 0.2.0 | Windows / macOS 必需 | 即时计算、单位换算、文本/编解码转换、JSON/Diff 等；声明 `inline = true` 参与全局搜索 |
| `com.pipit.ide-projects` | 0.4.0 | Windows / macOS 必需 | 15 个 IDE 的本地最近项目搜索与 15 个静态文件夹上下文动作；6 个 scope |
| `com.pipit.system-tools` | 0.2.0 | Windows / macOS 必需 | 系统设置各页目录；声明 `inline = true` 参与全局搜索 |
| `com.pipit.translate` | 0.1.0 | 仅 Windows 可选（可停用/卸载，macOS 不随附） | 有道智云官方文本翻译 API，需用户自备 AppKey/AppSecret，仅显式进入翻译 scope 时联网 |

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

普通查询会同时匹配内置命令、已安装应用、已索引文件和已开启的剪贴板历史；输入明确算式时只显示计算结果。开启来源提示（默认开启，`search.source_hints`）时，本地结果之后会追加「在其他来源」分组。

## 性能对比（参考）

本节只做数字与品类层面的对照，不点名任何具体产品。

### Pipit 实测与产品门槛

门槛来自 `docs/product-brief.md` §4 与 `docs/architecture-and-mvp.md` §11.1；实测的日期、机器与原始数据见下一节「性能数据」与 `docs/benchmarks/`。

| 指标 | 产品门槛 | Pipit 实测 | 状态 |
|---|---|---|---|
| 热键到首帧呈现 | P95 ≤ 30 ms | 未测量；M0-01 只测到 `show()` 返回（自 `main` 起 14.08 ms）等内部阶段耗时，不能证明像素上屏 | 未验收 |
| 输入到下一渲染帧呈现 | P95 ≤ 16 ms | 未测量；`callback -> model commit` 在 20k 真实目录压力下 P95 5.86 / 5.73 ms（2026-12-26），1000 项下 P95 1.31 ms（2026-12-19），不含键盘队列与绘制上屏 | 呈现未验收；内部状态提交低于门槛 |
| 20,000 条热目录匹配（单线程） | P95 ≤ 4 ms | 内核探针 17/18 个查询 ≤ 2.7 ms，`wj` 约 4.3 ms（best of 5，20k 真实+合成目录，2026-12-26） | 接近，未对全部查询严格达标 |
| 主进程隐藏私有内存 | ≤ 35 MB | 7.25 MB（v0.4.0 安装版真实配置，无活跃 worker，2026-12-20）；20k 压力场景 `after_model_loaded` 70.2 MiB（2026-12-26） | 默认配置达标；20k 压力场景超门槛 |
| 面板可见总进程树 | ≤ 65 MB | 34.79 MB 总工作集（v0.4.0，单进程，2026-12-20）；20k 压力场景 `visible_warm` 私有工作集 75.7 MiB（2026-12-26） | 默认配置达标（单进程）；20k 压力场景超门槛；未测含多个第三方 worker 的场景 |
| 空闲 CPU（10 分钟平均） | < 0.1% | 未测量；v0.1.0 有一次 15 秒内 CPU 时间增量为 0 的短样本（2026-12-19） | 未验收 |
| 包体与安装大小 | 无产品门槛 | `pipit.exe` 17.23 MiB、`pipit-plugin-host.exe` 1.42 MiB、5 个首方插件包共 6.26 MiB，安装 7 个文件合计 24.91 MiB，Windows ZIP 12.35 MiB（v0.11.0，2026-12-27） | 实测 |

### 与 Electron 系启动器（品类层面）的差异

右列的体积与内存是公开的典型区间 / 经验值，**不是本仓库实测**，也不是对任何具体产品的评测；不同版本、插件与启用功能差异很大。

| 维度 | Pipit | Electron 系启动器的典型画像 |
|---|---|---|
| 运行时 | 主程序、UI、worker 与插件 SDK 全部 Rust，界面由 Slint 原生渲染；发布二进制只导入 Windows 系统 DLL（v0.1 记录），不携带 Chromium、Node 或 WebView | 通常把 Chromium 渲染引擎与 Node.js 运行时打包进应用，插件也运行在同一浏览器/Node 环境中（品类共性） |
| 安装体积 | 安装 7 个文件合计 24.91 MiB（v0.11.0 实测） | 典型在数百 MB 量级（公开典型区间 / 经验值） |
| 常驻内存 | 隐藏常驻私有工作集 7.25 MB（v0.4.0 真实配置实测，无活跃 worker） | 典型在百 MB 量级或更高（公开典型区间 / 经验值） |
| 插件隔离与启动 | 插件始终进程外：WASM 在独立 `pipit-plugin-host.exe` 中受能力沙箱与燃料/内存/时间限额约束，受信原生 worker 为独立进程，声明式/主题插件无代码；插件按需懒启动、空闲 30 秒回收，普通按键不启动第三方 worker | 插件与宿主共享浏览器/Node 运行时（定性差异） |

无法给出可核验数字的维度只写定性差异：Pipit 不携带 Chromium/Node 运行时；发布形态是少量原生可执行文件（`pipit.exe`，按需配合独立的 WASM 宿主 `pipit-plugin-host.exe`），而不是打包一整套浏览器运行时；插件在进程外隔离运行，不加载进主进程。按 `docs/architecture-and-mvp.md` §11.3，若要对外宣称「常驻内存低一个数量级」等倍数结论，必须在同一台机器、同一系统、相同剪贴板和启用功能下测量完整进程树；目前尚未进行，因此本 README 不给出与任何具体产品的相对倍数。

## 性能数据

以下均来自仓库内 `docs/benchmarks/` 的实测记录与原始 CSV（发布日期见各行），也是当前唯一的性能依据；`docs/status.md` 在每次发布时引用同一批记录。

### 20,000 条热目录：Windows 11 x64 实测（2026-12-26）

- 机器：Windows 11 家庭版中文版 `10.0.26300` x64；AMD Ryzen 7 5800H（8 核 16 线程），约 13.87 GiB 内存；Rust 1.100.1（`x86_64-pc-windows-gnu`，`rust-lld`）；Slint 1.19.1 软件渲染器（winit）。
- 数据集：20,000 条（99 个真实应用 + 1,707 个真实文件 + 4 个真实窗口 + 300 个真实进程 + 合成应用/文件），其中 10,712 条含拼音标题；空插件、剪贴板关闭、无图标。
- 方法：每次运行 360 个样本（18 个固定查询 × 20 轮），两次独立运行；计时从 Slint `QueryEdited` 回调到 `set_rows`/`set_status` 返回，**不含** OS 键盘队列、IME、winit 调度、软件渲染绘制和上屏。来源：[`docs/benchmarks/2026-12-26-real-catalog-windows.md`](docs/benchmarks/2026-12-26-real-catalog-windows.md)。

| 指标 | 优化前 raw-run1 / raw-run2 | 优化后 after-run1 / after-run2 |
|---|---:|---:|
| 回调 → 模型提交 P50 | 13.37 / 14.88 ms | 3.68 / 3.69 ms |
| 回调 → 模型提交 P95 | 42.03 / 47.88 ms | 5.86 / 5.73 ms |
| 回调 → 模型提交 P99 | 47.99 / 55.92 ms | 6.16 / 6.47 ms |
| 纯 `Catalog::search_with_settings` 探针（18 个查询，best of 5） | 4.71–40.53 ms | 0.66–4.35 ms（17/18 ≤ 2.7 ms；`wj` 约 4.3 ms） |
| 空查询首页路径 P50 / P95 | 1.10 / 1.26 ms | 0.16 / 0.22 ms（run1） |
| 私有工作集 `after_model_loaded` | 94.86 / 94.76 MiB | 70.24 / 70.22 MiB |
| 私有工作集 `visible_warm` | 100.02 / 100.08 MiB | 75.68 / 75.60 MiB |
| 私有工作集 `after_query_sweep` | 105.78 / 105.62 MiB | 76.54 / 76.41 MiB |

说明：优化后的 `callback -> model commit` P95 低于 `keystroke -> next frame` P95 ≤ 16 ms 产品目标，但**只能证明热路径状态提交**，不能当作输入到上屏的呈现延迟；两次优化前运行期间同机有并行编译负载（run2 慢约 14%），优化后两次 P95 相差约 2%；18 个查询的可见结果行数优化前后一致。20k 全量压力场景的内存仍高于隐藏 ≤ 35 MB / 可见 ≤ 65 MB 门槛，产品默认文件索引上限为 6,000，该数据不等同于发布默认配置内存。

### 常驻内存与热路径（真实配置 / 小列表，2026-12-19 至 2026-12-26）

同一台开发机（AMD Ryzen 7 5800H，Windows 11 `10.0.26300` x64，release 构建）：

| 记录（日期） | 条件 | 实测 | 与门槛的关系 |
|---|---|---|---|
| v0.4.0（2026-12-20） | 安装版，真实 `settings.conf`，应用与文件插件开启，无活跃 worker，`--hidden`，命中迁移后的 `v2` 图标缓存 | 私有工作集 7.25 MB，私有提交 8.30 MB，总工作集 25.82 MB，222 句柄 | 隐藏私有 ≤ 35 MB ✓（单进程） |
| v0.4.0（2026-12-20） | 同上，显示主窗口 | 私有工作集 11.48 MB，总工作集 34.79 MB | 可见进程树 ≤ 65 MB ✓（单进程） |
| v0.3（2026-12-20，对照） | 同上，旧图标缓存每次未命中 | 隐藏私有工作集 23.30 MB，总工作集 51.57 MB | 图标缓存按格式版本隔离后降至上一行 |
| v0.1.0（2026-12-19） | 安装版，`--hidden` 隐藏常驻 | 私有工作集 5.89 MiB，工作集 33.56 MiB；15 秒内 CPU 时间增量 0 | 10 分钟空闲 CPU 未测 |
| v0.1.0（2026-12-19） | 可见空闲（1000 项基准） | 私有工作集 8.57 MiB，工作集 30.23 MiB | ✓ |
| M0-01（2026-12-19） | release，1000 项合成列表，可见稳定态 | 私有工作集 8.79 MiB，工作集 32.47 MiB；相对 0 项仅增加约 0.95 MiB 私有工作集 | ✓ |
| M0-01（2026-12-19） | 1000 项，200 次更新 | `callback -> model commit` P50 0.92 ms / P95 1.31 ms；注入 → 回调 P95 18 µs | 内部状态提交，非呈现延迟 |
| v0.7.0 烟测（2026-12-26） | 隔离 profile，10 条合成结果，10 个样本 | `visible_warm` 私有工作集 6.71 MiB / 工作集 27.82 MiB；回调 → 模型提交 28–160 µs | 仅烟测，非 P95 统计结论 |

来源：[`2026-12-20-pipit-v0.4.0-memory.md`](docs/benchmarks/2026-12-20-pipit-v0.4.0-memory.md)、[`2026-12-19-pipit-v0.1-windows.md`](docs/benchmarks/2026-12-19-pipit-v0.1-windows.md)、[`2026-12-19-m0-01-windows.md`](docs/benchmarks/2026-12-19-m0-01-windows.md)、[`2026-12-26-translate-windows.md`](docs/benchmarks/2026-12-26-translate-windows.md)。

### 启动与体积

- M0-01（2026-12-19，1000 项）：自 `main` 起 Slint 组件创建 12.34 ms、模型装入 13.31 ms、`show()` 返回 14.08 ms、事件循环 50 ms 探针 97.01 ms。这些是内部阶段耗时，**不是**热键到首帧的呈现延迟。
- v0.11.0 发布资产（2026-12-27，`docs/status.md`）：`pipit.exe` 18,067,456 字节（17.23 MiB）；`pipit-plugin-host.exe` 1,489,408 字节（1.42 MiB）；5 个首方插件包合计 6,563,291 字节（6.26 MiB）；安装目录 7 个文件合计 26,120,155 字节（24.91 MiB）；`Pipit-v0.11.0-windows-x64.zip` 12,955,073 字节（12.35 MiB）；`Pipit-v0.11.0-macos-arm64.zip` 16,672,925 字节（15.90 MiB）。
- 自动化测试（2026-12-27，Windows）：`cargo test --workspace --locked` 893 passed / 0 failed / 1 ignored（`docs/status.md`）。

### 产品性能门槛与当前差距

门槛来自 `docs/product-brief.md` §4 与 `docs/architecture-and-mvp.md` §11.1：

| 门槛 | 目标 | 当前状态 |
|---|---|---|
| 主进程隐藏私有内存 | ≤ 35 MB | 真实配置实测 7.25 MB（v0.4.0，无活跃 worker）✓；第三方 WASM/原生 worker 空闲后退出，未单独计入 |
| 面板可见时总进程树 | ≤ 65 MB | 单进程可见总工作集 34.79 MB（v0.4.0）✓；未测含多个第三方 worker 的场景 |
| 热键到首帧呈现 | P95 ≤ 30 ms | **未测量**（只测到 `show()` 返回，Slint API 不能证明像素上屏） |
| 输入到下一帧呈现 | P95 ≤ 16 ms | **未测量**；已测的 `callback -> model commit` 在 20k 压力下 P95 5.7–5.9 ms、1000 项下 1.31 ms，均不含键盘队列与绘制上屏 |
| 20,000 条热目录匹配（单线程） | P95 ≤ 4 ms | 接近但未对全部查询严格达标：内核探针 17/18 个查询 ≤ 2.7 ms，`wj` 约 4.3 ms（best of 5，单查询） |
| 空闲 CPU（10 分钟平均） | < 0.1% | **未测量**（仅 v0.1 有一次 15 秒 CPU 时间增量为 0 的短样本） |
| 20k 压力场景内存 | 隐藏 ≤ 35 MB / 可见 ≤ 65 MB | **高于门槛**：优化后 `after_model_loaded` 70.2 MiB、`visible_warm` 75.7 MiB；这是 20k 压力数据，不是默认配置 |

### 尚未测量 / 已知限制

- 热键到首帧呈现 P95 ≤ 30 ms、输入到真实上屏 P95 ≤ 16 ms：尚无外部呈现计时；现有全部数字都是进程内状态提交或启动阶段耗时。
- 空闲 10 分钟平均 CPU < 0.1%、24 小时泄漏与 10,000 次查询稳定性：尚未测量。
- 与 Electron 系启动器或其他同类产品的同机、同配置、含完整进程树的基线对比：尚未测量，因此不对外宣称内存或速度的相对倍数。
- 20k 基准使用大量合成数据（重复前缀多，与真实用户目录分布不同），真实应用 99 个、真实文件 1,707 个来自基准机；换机器绝对数字会变化，但 20,000 总数与 10,712 条拼音标题是确定性的。
- macOS 仅有合成 20,000 条、20 个样本的采样（`docs/benchmarks/2026-12-22-macos-arm64/README.md`），其计数器口径与 Windows 不同，记录本身声明不代表真实目录扫描或驻留性能，故不纳入上表。

## 当前版本

当前是 **v0.11.0**（2026-12-27），同时提供 Windows 11 x64（一等支持）与 macOS Apple Silicon（实验性支持，ad hoc 临时签名、未公证）。v0.11.0 的变更与验证详见 [`docs/release-notes/v0.11.0.md`](docs/release-notes/v0.11.0.md)，要点：

- **文件级增量自动更新（仅 Windows x64，ADR-0056）**：发布流水线在原有资产之外生成并发布 `update-manifest.txt`（头 `pipit-update-manifest v1`，UTF-8 无 BOM、LF，列出 `pipit.exe`、`pipit-plugin-host.exe` 与五个首方插件包的 SHA-256、字节数和发布资产名）；更新器通过 `https://github.com/Floating-Dreaming/pipit/releases/latest/download/update-manifest.txt` 发现正式新版本，比较本地文件 SHA-256 后只下载缺失或已变化的文件，下载时校验字节数与 SHA-256，先暂存在 `%LOCALAPPDATA%\Pipit\update\<version>\`，重启时应用并为旧文件保留 `.old` 备份（失败回滚，下次检查清理）；启动时也会校验并应用已暂存的较新更新。「关于 Pipit」页面提供「检查更新」/「下载并安装」/「重启以更新」并展示当前版本，设置页新增 `update.auto_check`（兼容旧别名 `update_auto_check`，默认开启；开启时启动后在后台检查，只在关于页提示，不会自动安装），CLI 提供 `pipit update check`（退出码 0 已是最新 / 2 可更新 / 1 错误）与 `pipit update install`（下载、校验、暂存并应用，不自动重启，GUI 运行时拒绝）。macOS 在拥有原生 HTTP 实现前显示「当前平台暂不支持自动更新」并禁用按钮。**v0.10.0 及更早版本的 Release 没有 `update-manifest.txt`，因此 v0.10.0 用户需要先手工安装一次 v0.11.0；从 v0.11.0 起，后续带清单的版本可在 Windows 上自动更新。**
- **兼容性**：插件清单 V5（兼容 V1–V4）、RPC v3/v4、SDK/ABI v4 兼容性、五个首方插件版本（`com.pipit.agent-sessions` 0.2.1、`com.pipit.developer-tools` 0.2.0、`com.pipit.ide-projects` 0.4.0、`com.pipit.system-tools` 0.2.0、`com.pipit.translate` 0.1.0）、Windows 五个首方插件包（4 Required + 1 Optional 翻译）与 macOS 四个首方包（不含翻译）均与 v0.10.0 相同；macOS 继续使用 Slint Skia/WGPU 渲染器，Windows 保持软件渲染器。v0.10.0 的 kernel 独立 crate 与端口、20k 搜索热路径优化、受信首方 inline 搜索通道及第二批评审修复详见 [`docs/release-notes/v0.10.0.md`](docs/release-notes/v0.10.0.md)。

界面采用紧凑的单列命令面板：

- 720×490 逻辑像素无边框深色窗口，顶部搜索框、单列结果列表、建议/结果分组和底部一行键盘提示。
- `↑` / `↓` 循环选择并自动滚动到可见区域，`Enter` 执行，`Esc` 隐藏。
- `Ctrl + K` 打开动作面板：打开、在资源管理器中显示、复制路径/名称、终端打开、管理员运行、移到回收站、结束进程与窗口布局等。
- 中文拼音与首字母搜索：`wx` 匹配“微信”，`jsb` 匹配“打开记事本”；应用与系统命令优先于同名缓存文件。
- 搜索匹配顺序可在设置中调整（完全匹配、精确关键词、拼音、前缀、分词首字母、包含、关键词、分类说明）；文件细分文件夹 / 名称 / 内容，超出预览条数时显示“查看全部”，方向键可在输入框、分类栏与结果区之间往返，`←`/`→` 在当前所在分类层级切换。
- 设置页按“常规 / 外观 / 搜索 / 插件 / 性能监控”分区，并在常规与搜索页提供页内 Tab；液态玻璃、磨砂与动态高光会跟随主题，关闭动效后保持静态可读层次。
- 图标缓存按格式版本隔离并自动迁移旧缓存，容量满时淘汰旧项；升级后不再因旧格式占满配额而反复调用 Shell 提取图标，隐藏驻留内存显著降低。
- `Alt + Space`（macOS 为 `Option + Space`）在任意应用中显示或隐藏；可在设置中选择平台预设（Windows：`Alt + Space` / `Ctrl + Space` / `Ctrl + Alt + Space` / `Alt + Q`；macOS：`Option + Space` / `Control + Option + Space` / `Option + Q` / `Control + Option + Q`）或录制自定义组合键。注册冲突时保留原热键并显示原因，不会静默改成其他键；macOS 上 `Command + Space` 通常由系统聚焦搜索（「聚焦」）占用，Pipit 不修改系统设置，冲突时会提示到「系统设置 → 键盘 → 键盘快捷键 → 聚焦」手动关闭/更改，或改用 `Option + Space` / `Control + Option + Space`。失焦自动隐藏。
- 托盘菜单提供「显示 Pipit」与「退出 Pipit」；Windows 上重复启动会唤醒已有实例，不会产生第二个进程（macOS 尚未实现单实例唤醒）。
- 主分类栏为 `全部 / 应用 / 文件 / 工具 / 剪贴板 / 系统 / 网页`，可隐藏空分类并调整顺序；设置窗为 `常规 / 外观 / 搜索 / 插件 / 性能监控`。
- 支持声明式、WASM 与受信原生插件：`.pipitpkg` v5（兼容 v1–v4）、Rust SDK v4（含 `pipit_plugin_sdk::context` 固定 JSON 上下文动作参数与严格解码、`pipit_plugin_sdk::detail` 动态详情类型、动态次要动作与 `http_post_form`/`http_request_with_content_type`）、`pipit plugin init/pack/validate/install`；WASM 在独立 `pipit-plugin-host.exe` 中运行，原生 Rust worker 也始终独立进程，不加载进主程序。V4 静态上下文动作仅 `native`/`wasm` 可声明，每插件最多 16 个，不启动 worker。V5 新增 scope 级 `inline = true|false`、`surfaces = suggest`、`[setting] required` 与 `[plugin] query_timeout_ms`；动态结果可带应用内详情（6 种纯文本块）与最多 6 个动态辅助动作（`copy_text`/`open_url`/`notify`/`enter_scope`/`retry_query`/配置引导/`plugin_command`）；V5 拒绝 command 级 `surfaces`；V1–V4 清单出现 `inline` 字段会被拒绝。
- **随附首方插件**：Windows 随附五个首方插件包（4 个 Required：Agent 会话、开发者工具、IDE 项目、系统工具；1 个 Optional：翻译 `com.pipit.translate`），macOS `Pipit.app/Contents/Resources/plugin-packages/` 保持四个 Required 包且不含翻译；Windows 安装目录 `plugin-packages/` 下的随附包在首次启动或运行 `pipit plugin list/smoke/install/uninstall` 等命令时自动同步到用户插件目录并默认启用，无需手工 `pipit plugin install`。插件中心区分“随附首方（必需）”与“随附可选（可卸载）”；Required 可停用但不可卸载；Optional 可停用/卸载，卸载写 `state.conf` 的 `uninstalled` 墓碑并清除包、worker、设置、密钥与缓存，重启或升级不自动重装，可在设置页「已卸载的内置插件」区域恢复或从随附目录显式 `pipit plugin install` 恢复。用户停用状态跨升级保留；已有更高本地版本保留；对随附首方插件，同版本但字节不同的已安装包会被随附包替换（字节相同的同版本保留），因此旧清单格式的 0.1.0 包会自动升级；`plugin list` 在 `source=bundled|user` 前新增 `bundled=required|optional|none` 列，显式 `plugin install` 对 Required 仅接受严格更高版本、对 Optional 接受任意有效版本并清除墓碑。裸开发 exe 不自动加载随附包、不写墓碑。
- **翻译插件（Windows 随附可选）**：`com.pipit.translate` 0.1.0 使用有道智云官方文本翻译 API（`openapi.youdao.com`，`signType=v3`），AppKey/AppSecret 由用户在插件设置中填写并以 `secret` 设置 + DPAPI 保存；提供 13 个 scope（根 `translate`、6 个自动目标、6 个固定互译对）。输入任意文字后结果下方「在其他来源」出现翻译入口，进入后 `Enter` 翻译、再 `Enter` 复制译文、单击打开应用内详情并可切换语种；未配置密钥时显示配置引导、不启动 worker、不联网；只有显式进入翻译 scope 才联网请求当前文本，不落盘译文/历史（仅内存缓存 16 条、TTL 5 分钟）。有道官方文本翻译 API 的 `basic`/`web` 词典字段已于 2024-04-22 下线，详情只展示原文、译文、语种与可复制块，不含音标、释义或例句。macOS 不随附该插件（macOS 原生 HTTP 未实现）。
- **来源提示与动态插件**：`search.source_hints` 默认开启，本地结果之后追加「在其他来源」分组（每插件最多 1 条、总上限 3 条）；本地结果优先，本地无结果时默认选中首条提示，`Enter`/点击进入目标 scope 并保留当前 query；有本地结果时需 `↓` 或 `fy 你好`/翻译 tab 进入。动态结果可带应用内详情与辅助动作：单击带详情结果打开详情页、`Enter` 执行默认动作（`single_click_open=false` 时单击选中、双击打开详情）；`required` 设置为空时显示配置引导行并打开插件设置页。
- **Agent 会话插件**：一级「Agent 会话」与二级 Codex / Claude Code / OpenCode 两级分类，只按真实会话名称搜索；每个 Agent 可独立配置终端精确恢复、IDE 打开项目或桌面端仅启动，桌面端不声称锚定会话。
- **IDE 项目插件**：`com.pipit.ide-projects` 0.4.0 独立原生 worker 覆盖 VS Code、VS Code Insiders、VSCodium、IntelliJ IDEA、PyCharm、WebStorm、GoLand、CLion、Rider、RustRover、PhpStorm、DataGrip、RubyMine、Zed（稳定版）与 Sublime Text 共 15 个 IDE，提供 `ide-projects`、`vscode`、`idea`、`jetbrains`、`zed`、`sublime` 6 个 scope；支持本地最近项目搜索与 15 个静态文件夹上下文动作，优先聚焦唯一匹配的已打开窗口，否则按 provider 候选启动结构化 CLI；按 scope 仅加载对应来源（每来源独立 5 秒缓存），只返回本地仍存在的项目。`vscode_program=auto` 默认按产品选择命令，`idea_program` 只影响 IntelliJ IDEA。
- **文件/文件夹上下文动作**：动作面板固定按“宿主动作 → 插件上下文动作 → 辅助动作”排序，动作按优先级/插件/ID 排列；超过 9 项时分页（每页 8 项并带更多/返回），弹层列表可滚动且标题固定。执行前重新校验选中结果、目标、插件版本/名称/权限与动作声明快照，失效时提示“目标或插件已变化，请重试”；宿主只向受信文件/文件夹目标提供参数，目标路径 ≤2048 字节（协议字段上限 4096 字节）。
- **macOS Apple Silicon 实验性支持**：平台适配器包含 AppKit / Accessibility / Keychain / Carbon 热键与 `LaunchAgents` 开机自启，`tools/build-macos.sh` 可构建并打包 `Pipit.app`；发布包为 ad hoc 临时签名且未公证，首次打开可能触发 Gatekeeper 提示。插件 `process_spawn` 支持常见可执行目录与已知 `.app`（以 Launch Services 文档方式打开项目，终端模式经 Terminal 安全执行命令）；真实 Mac 上的 GUI/IDE 聚焦与启动仍待人工验收。
- 系统工具和开发者工具已拆为独立 `.pipitpkg`，与外部插件使用同一安装、scope、动作和权限契约；宿主内置计算/换算/转换与系统设置目录已退役，改由随附受信首方插件通过清单 V5 `inline = true` 的全局 inline 通道提供（仅对与随附包字节一致且已启用的首方插件生效，结果显示在「内联结果」分组），JSON/Diff 静态页面由 `com.pipit.developer-tools` 启用状态门控。
- 原生 Windows 输入法上下文，微软拼音的 preedit、提交、取消与候选窗位置已实测。
- 空查询只显示前 10 条建议；输入查询后显示完整匹配结果。真实 Shell 图标优先，提取失败时使用低饱和字母/汉字回退图标。
- 提供 `cargo run -p pipit-ui --example render_preview -- <out.png>` 离屏渲染工具，便于无桌面时检查界面像素。

## 安装

### Windows 11 x64

从 GitHub Release 下载 `Pipit-v0.11.0-windows-x64.zip`，解压后运行 `pipit.exe`；压缩包内已包含 `pipit-plugin-host.exe`、五个首方插件包（4 Required + 1 Optional 翻译）、README、第三方声明、许可证和插件文档。也可分别下载 `pipit.exe`、`pipit-plugin-host.exe` 与所需 `.pipitpkg` 放在同一目录，并用 `SHA256SUMS.txt` 核对（PowerShell 中执行 `Get-FileHash <文件> -Algorithm SHA256`）。发布同时提供 `update-manifest.txt` 供 v0.11.0 起的自动更新器使用（不替代 `SHA256SUMS.txt`）；**v0.10.0 及更早版本没有更新清单，首次升级到 v0.11.0 需手工下载安装**。Windows 当前未代码签名，SmartScreen 首次运行时可能显示提示。

也可在仓库目录运行本地安装脚本：

```powershell
powershell -ExecutionPolicy Bypass -File .\tools\install.ps1
```

默认安装 `pipit.exe`、`pipit-plugin-host.exe` 与 `plugin-packages/` 下五个 `.pipitpkg`（4 Required + 1 Optional 翻译）到 `%LOCALAPPDATA%\Programs\Pipit\`，创建开始菜单快捷方式、配置开机隐藏驻留并启动；首次启动会自动把五个随附首方插件（4 Required + 1 Optional 翻译）同步到 `%LOCALAPPDATA%\Pipit\installed-plugins\` 并默认启用。可选参数：

- `-NoStartWithWindows`：不创建当前用户的启动文件夹快捷方式。
- `-DesktopShortcut`：创建桌面快捷方式。
- `-NoLaunch`：安装后不立即启动。
- `-SkipBuild`：直接安装已有的 `target\release\pipit.exe`、`target\release\pipit-plugin-host.exe` 与 `artifacts\plugin-packages\` 中五个现成 `.pipitpkg`（4 Required + 1 Optional 翻译）；缺少任一构建产物时会明确报错。

卸载：

```powershell
powershell -ExecutionPolicy Bypass -File .\tools\uninstall.ps1
```

加入 `-RemoveData` 可同时删除常用度数据。安装和卸载都不需要管理员权限。

### macOS Apple Silicon（实验性）

从 GitHub Release 下载 `Pipit-v0.11.0-macOS-arm64.zip` 与 `SHA256SUMS-macOS-arm64.txt`，在 macOS 终端中校验并解压：

```bash
shasum -a 256 -c SHA256SUMS-macOS-arm64.txt
unzip Pipit-v0.11.0-macOS-arm64.zip
```

打开解压目录中的 `Pipit.app`；系统要求 Apple Silicon（arm64），配置与历史位于 `~/Library/Application Support/Pipit`。应用包内 `Contents/Resources/plugin-packages/` 随附四个首方插件（不含翻译插件；macOS 原生 HTTP 未实现，翻译插件仅 Windows 随附），首次启动自动同步并默认启用；裸 `dist/pipit` 不加载随附包。该包仅使用 ad hoc 临时签名，未经 Developer ID 签名与 Apple 公证，首次打开可能触发 Gatekeeper 提示：可在 Finder 中右键 `Pipit.app` 选择「打开」，或到「系统设置 → 隐私与安全性」中允许打开；它不是正式签名或已通过 Apple 认证的发行版。macOS 上的窗口/辅助功能权限、终端与 IDE 打开等交互仍属实验性，插件 HTTP 与部分电源操作尚未适配。

### 插件与宿主升级顺序

v0.11.0 保持插件清单 V5（兼容 V1–V4）、RPC 版本（v3/v4）与 SDK/ABI 版本（v4），五个首方插件版本与 v0.10.0 相同（`com.pipit.agent-sessions` 0.2.1、`com.pipit.developer-tools` 0.2.0、`com.pipit.ide-projects` 0.4.0、`com.pipit.system-tools` 0.2.0、`com.pipit.translate` 0.1.0），可作为 v0.10.0 的直接升级：**由于 v0.10.0 的 Release 没有 `update-manifest.txt`，v0.10.0 用户需要先手工安装一次 v0.11.0**——退出旧版 Pipit 与 `pipit-plugin-host`，用 v0.11.0 的 `pipit.exe`/`pipit-plugin-host.exe` 替换旧文件（或使用 Windows ZIP），macOS 用 v0.11.0 的 `Pipit.app` 替换旧应用。从 v0.11.0 起，后续正式版本（Release 带 `update-manifest.txt`）在 Windows 上可通过「关于 Pipit」的「检查更新」/「下载并安装」/「重启以更新」或 `pipit update check|install` 自动更新：按清单比较本地文件 SHA-256，仅下载缺失或变化的文件（版本未变的插件包跳过），校验字节数与 SHA-256 后暂存，重启或下次启动时应用并保留 `.old` 回滚备份；自动更新信任链仅依赖 GitHub 与 HTTPS（发布包尚未代码签名）。macOS 暂不支持自动更新（原生 HTTP 未实现），仍需手工替换 `Pipit.app`；Windows 的 `pipit update install` 在 GUI 运行时会被拒绝。随附首方插件版本与属性沿用 v0.10.0：`com.pipit.developer-tools` 与 `com.pipit.system-tools` 的随附清单为 V5 并声明 `inline = true`，其全局 inline 能力只对与随附包逐字节一致的已安装包生效；已停用状态与 Optional 卸载墓碑跨升级保留；v0.10.0 已安装的 V5 0.2.0 包与随附包字节一致时保留（若字节不同按既有规则替换），旧 V3 0.1.0 包仍会自动升级为 V5 0.2.0。旧设置开关（`calculator`/`units`/`transforms`/`system_settings`）的一次性迁移规则保持不变。单独下载插件包时仍运行 `pipit plugin install <目录>/<插件>.pipitpkg`（例如 `com.pipit.ide-projects.pipitpkg`）。v0.11.0 宿主继续兼容 V1–V4 插件包、旧 RPC v3 native worker 与旧的 16 条及以下权限清单；`com.pipit.ide-projects` 0.3.0/0.4.0 的 `filesystem_read` 精确路径超过旧宿主 16 条上限，必须搭配 v0.7.0 及以上宿主（上限 24）。v0.11.0 的 Windows 发布 ZIP 随附五个首方包（4 Required + `com.pipit.translate` Optional），macOS 发布 ZIP 保持四个首方包且不含翻译。第三方 WASM 插件需注意：SDK v4 生成的 guest 在同一 worker 进程生命周期内复用同一个插件实例（状态跨 `query`/`execute` 调用保留，空闲回收或重启 worker 后重新创建），每次调用的 guest 缓冲区上限为 2 MiB，超出时 `pipit_alloc` 返回 `-1`；旧 RPC v3 guest 结果超过 256 条会作为解码错误返回，不再静默截断到 128 条；V5+ 插件动态结果中的未知 `action_kind` 返回明确的不可执行错误（`Action::Unsupported`），不再回退为复制文本，V4 及更早保持复制文本回退。IDE 静态动作不会按本机是否安装对应 IDE 动态隐藏；Zed 需安装官方 `zed` CLI，Sublime Text 需官方 `subl` helper；Remote / SSH / WSL / Dev Container 工作区不参与本地最近项目匹配；JetBrains Toolbox 可能需要启用 Shell scripts；Zed Preview、Cursor/Windsurf 等其他 fork 与自定义数据目录不在支持范围；macOS 真机 GUI/IDE 聚焦与启动仍需人工验收。

## 从源码构建

### macOS（实验性，Apple Silicon）

v0.11.0 提供 macOS Apple Silicon 实验性构建（继续使用 Slint Skia/WGPU 渲染器）。安装 Xcode 和适用于本机的 Rust 稳定工具链（本次使用 1.100.1）；`tools/build-macos.sh` 优先使用 `target/toolchain/bin/cargo`，否则沿用已设置的 `RUSTUP_TOOLCHAIN` 或 rustup 默认/当前活动工具链。在仓库根目录运行 `./tools/build-macos.sh`：脚本会构建启动器、WASM 宿主和四个第一方原生插件（不含翻译插件），在隔离 HOME 中完成插件安装、查询与卸载验证，再输出 ad hoc 临时签名的 `dist/Pipit.app`、包含插件包与文档的 `Pipit-v0.11.0-macOS-arm64.zip` 及校验和清单。推送 `v*` tag 会触发 `Release package` 工作流，同时构建 Windows x64（五个首方包，含翻译）与 macOS arm64（四个首方包，不含翻译），并在两个构建都成功后统一发布资产（含 `Pipit-v0.11.0-macOS-arm64.zip`、`SHA256SUMS-macOS-arm64.txt` 与 `update-manifest.txt`）；也可手动运行 `Build macOS package` 工作流，在 `macos-latest` arm64 runner 上仅构建并上传 artifact，不覆盖 Release。

- 用 Option + 空格显示或隐藏。macOS 上 `Command + Space` 通常默认由系统聚焦搜索（「聚焦」）占用；若在设置中录制该组合键，Pipit 不会修改系统设置或做占用预查询，注册冲突时会保留原热键并提示到「系统设置 → 键盘 → 键盘快捷键 → 聚焦」手动关闭/更改，或改用 `Option + Space` / `Control + Option + Space`。失焦自动隐藏默认关闭，可在设置中开启。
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
- 不包含账号、云同步、遥测上传、在线市场或远程核心依赖；自动更新仅在启动时（`update.auto_check` 开启，默认开启）请求 GitHub Releases 的 `update-manifest.txt` 并在用户确认后下载，关闭后不发起更新请求，核心功能离线可用。

## 当前边界

- 应用和文件图标提取到 32×32 有界缓存；复杂 UWP 或权限受限项会回退到字母/汉字图标。
- 文件搜索不是完整 NTFS 索引；覆盖常用目录与 `folders.txt` 中最多 32 个绝对目录，唤出时后台补充新文件，也可执行“刷新文件索引”。
- 窗口/进程列表只在唤出时刷新，不做后台轮询。
- 插件市场、图形化 Quicklink 表单、OCR、AI 与账号同步尚未实现；第三方 WASM 插件暂不支持声明自定义页面。
- 翻译插件仅 Windows 随附（macOS 不随附、不注册翻译 scope 与来源提示），使用有道智云官方文本翻译 API（需用户自备 AppKey/AppSecret，未显式进入翻译 scope 不联网、不落盘译文）；有道 `basic`/`web` 词典字段已于 2024-04-22 下线，详情不含音标、释义或例句。其他翻译/词典服务、TTS、OCR 文档翻译、剪贴板自动翻译与翻译历史不在本版范围；真实有道 API 与真实 Windows GUI 人工验收仍待完成。
- IDE 静态文件夹上下文动作不按本机是否安装对应 IDE 动态隐藏；窗口标题匹配与聚焦是 best-effort，Remote / SSH / WSL / Dev Container 工作区不参与本地最近项目匹配，JetBrains Toolbox 可能需要启用 Shell scripts。Zed 仅支持稳定版（不纳入 Preview），Sublime Text 按官方优先级读取 ST4 或 ST3 数据目录；Sublime session 为私有格式，布局变化时可能无结果；不恢复 Zed 多根分组，映射网络盘无法保证 50ms 返回。宿主上下文目标路径上限为 2048 字节，协议字段上限为 4096 字节。
- macOS Apple Silicon 仍为实验性支持：ad hoc 临时签名且未公证，不随附翻译插件（macOS 原生 HTTP 未实现），真实 GUI/IDE 窗口聚焦与启动仍需人工验收。
- 自动更新仅支持 Windows x64：macOS 在拥有原生 HTTP 实现前不支持（关于页显示「当前平台暂不支持自动更新」并禁用操作）；更新信任链仅依赖 GitHub 与 HTTPS，发布包尚无代码签名；v0.10.0 及更早版本没有 `update-manifest.txt`，需手工安装一次 v0.11.0 后才能使用后续版本的自动更新。
- `kernel` / `protocol` / `catalog` / `capability-broker` / `plugin-supervisor` 已拆为独立 crate；`crates/kernel`（`pipit-kernel`）通过 `KernelHost` 与 `ActionEffects` 端口隔离 OS/视图调用，`apps/launcher/src/shell/` 实现端口，`main.rs` 仅保留启动与接线（815 行）；原 `apps/launcher/src/kernel/` 与 19 个宿主域模块已迁入 `crates/kernel`，启动器以重导出保持调用路径。当前 workspace 共 19 个成员（`apps/launcher`、11 个 `crates/*`、`workers/plugin-host`、`sdk/rust`、5 个首方插件）；`pipit-devtools-core` 与 `pipit-system-settings` 已移除，共享引擎/目录源码归位首方插件 crate（`pipit-kernel` 不再通过 `#[path]` 包含插件源码）；`crates/storage` 尚未拆出，宿主元数据使用 `settings.conf`、`quicklinks.tsv`、`frecency.tsv`、`search-history.tsv`、`clipboard.dat` 与插件 KV `.kv.dat` 等文件而非 SQLite；没有 `workers/builtin-*` 或 `plugins/builtin/*`，`builtin.*` 是宿主内置模块描述符（`crates/kernel/src/plugins.rs`）。

设计文档仍是长期架构依据；交付范围与权衡记录在 `docs/decisions.md`（ADR-0009 起，最新到 ADR-0056），当前状态与实测见 `docs/status.md` 和 `docs/benchmarks/`。插件开发请见 `docs/plugin-sdk-guide.md` 与 `docs/plugin-package-spec.md`，各版本变更见 `docs/release-notes/`。

## 许可证

UI 使用 Slint 1.19.1，WASM 插件宿主使用 wasmi 2.0.6；翻译 worker 另使用 `sha2 0.10.9` 及其 RustCrypto 传递依赖（MIT OR Apache-2.0，`generic-array` 为 MIT），仅链接进 `pipit-plugin-translate`，主程序与其它 crate 不包含。第三方许可与发布前署名义务见 `THIRD_PARTY_NOTICES.md` 和 `LICENSES/`。
