# 项目状态

更新时间：2026-12-19

## 当前阶段

**Pipit 0.1 本地可用版已实现、安装并配置为开机隐藏驻留。**

```text
%LOCALAPPDATA%\Programs\Pipit\pipit.exe
```

登录后由启动文件夹中的 `--hidden` 快捷方式在托盘常驻；按 `Alt + Space` 显示或隐藏。

## 已实现

- Raycast 式单列深色命令面板（720×490 逻辑像素）：顶部搜索框、建议/结果分组、紧凑列表、低饱和图标回退、空结果引导和底部键盘提示；真实应用图标优先显示。
- `Alt + Space` 全局热键、失焦隐藏、`Esc` 隐藏并恢复之前窗口、`Enter` 执行、`Ctrl + Enter` 辅助动作、上下键循环选择与自动滚动。
- `Ctrl + K` 动作面板：按条目类型提供打开、资源管理器定位、复制路径/名称、终端打开、管理员运行、移到回收站、进程结束及窗口布局等动作；`↑`/`↓` 选择、`Enter` 执行、`Esc` 返回。
- 中文拼音与首字母搜索：`wx` 匹配“微信”、`jsb` 匹配“打开记事本”；应用与系统命令优先于同名缓存文件。
- 微软拼音原生 preedit、提交、取消与候选窗定位；preedit 期间不显示占位文字，长查询水平滚动。
- 后台扫描用户/系统 Start Menu 应用，提取真实 Shell 图标并支持 `.lnk` / `.url` 启动。
- 后台建立 Desktop、Documents、Downloads、Pictures、Videos、Music、OneDrive 的有界文件快照，提取真实文件图标并支持打开；`%LOCALAPPDATA%\Pipit\folders.txt` 可追加最多 32 个绝对目录，唤出时后台补充新文件并过滤缓存/临时目录。
- Google、Bing、GitHub、YouTube、维基百科前缀搜索与 Bing 回退。
- 无依赖安全计算器：四则运算、括号、幂、百分号、`sqrt`、`abs`、全角运算符，结果可复制。
- 无依赖单位换算：长度、质量、温度、数据、速度、时间、美制体积，支持中英文单位与连接词。
- 默认关闭的剪贴板文本历史：事件驱动、敏感格式过滤、内存有界、去重、`clip` 搜索与再次复制。另提供用户主动开启的 DPAPI 加密持久化：最多 100 条 / 512 KiB，关闭或清空即删除。
- 窗口管理：`win` 搜索/切换窗口；最大化、最小化、恢复、左右半屏、左右四分屏、居中。
- 进程管理：`kill 名称` / `process 名称` 搜索，经原生确认框确认后结束；拒绝 Pipit 与系统关键 PID。
- 系统动作：锁定工作站、打开回收站、清空回收站、睡眠、重启、关机、注销、退出确认、Windows 设置各页与常用文件夹；破坏性动作全部原生确认。
- 文件维护：`folders.txt` 自定义搜索目录、唤出时后台补充文件、手动“刷新文件索引”、过滤回收站/缓存/临时目录。
- 可编辑的个人快捷链接：`link add 关键词 URL模板`、`link remove`、`link edit`；默认提供 GitHub 模板。
- 文本动作可生成二维码：只在本机生成 SVG 临时预览并用默认浏览器打开，不上传内容。
- “关于 Pipit”窗口展示版本、Slint 官方 `AboutSlint` 署名与 slint.dev 入口；可从托盘菜单或命令面板 `关于 Pipit` 打开。
- 命令面板支持直接粘贴 URL 或绝对路径打开；`clip` 的关键词精确命中优先于相似应用名，已去除散落字母子序列误匹配。
- 新增独立设置窗口（`Ctrl + ,`、底部「设置」按钮、托盘「设置…」或搜索「Pipit 设置」）：支持配置首页建议分类与数量上限、全局快捷键即时重绑（含预设与自定义组合、冲突自动回滚）、内置插件开关（10 个 `builtin.*` 注册表）、自定义项目/搜索目录、快捷链接增删、单击直接打开/失焦隐藏行为与常用度重置；配置持久化到 `%LOCALAPPDATA%\Pipit\settings.conf`。
- 修复输入后回车打开第一项（查询变化时默认重置选中首项并显式路由 `Key::Return`）、默认单击直接打开结果，以及 Windows 11 无边框窗口四周白边（关闭 winit `undecorated_shadow` 并设置 DWM `DWMWCP_DONOTROUND` 与 `DWMWA_COLOR_NONE`）。
- 本地 frecency（只保存条目标识、次数、时间）与本地持久化。`Ctrl + K` 打开按条目类型生成的动作面板，支持键盘导航与执行。
- 系统托盘菜单、单实例互斥与二次启动唤醒；安装版默认开机隐藏驻留。
- 自包含 release：版本资源、应用图标和托盘图标均已嵌入，仅依赖 Windows 系统 DLL。
- 当前用户安装/卸载脚本，无需管理员权限。
- 跨平台进程搜索内置插件（ADR-0017）：新增 `pipit-processes` 核心 crate（Windows Toolhelp32 / macOS libproc + kill），`builtin.processes` 可按进程名或 PID 直接搜索，`kill`/`process` 前缀与「进程」作用域共用匹配评分；动作面板提供结束进程、复制进程名、复制 PID 与在资源管理器中显示，终止前校验自身与系统关键进程保护。
- macOS 目标可编译检查：`cargo check --workspace --tests --target aarch64-apple-darwin` 通过（未做 macOS 运行时验收，主程序仍为 Windows 优先）。
- 系统设置搜索内置插件（ADR-0018）：`crates/system-settings` 提供 Windows（`ms-settings:`，85 条）与 macOS（`x-apple.systempreferences:`，31 条）两份独立目录与插件描述，`active()` 按目标系统只注入一个插件（`builtin.system_settings.windows` / `builtin.system_settings.macos`）；全局搜索与 `settings`/`sz` 作用域可搜设置页，设置页「内置扩展」新增「系统设置搜索」开关；旧 `builtin.system` 保留锁屏/回收站/电源动作。
- 工具前缀 token、搜索历史与插件设置支持（ADR-0019）：`FillQuery` 以尾随空白结尾时进入工具参数模式（如 `base64 `、`b64d ` 或插件 `fill_query`），前缀显示为独立胶囊与分隔线，输入框只编辑参数并保持 UTF-8 字节光标；空参数 `Backspace`、点击胶囊 `×` 或 `Esc` 一次退出并恢复上次查询与作用域。首页「建议」按最常用、「最近」按最近使用（排除已在建议中的词）展示搜索历史，右键或 `Ctrl+K` 可删除单条记录；插件 `[command.*]` / `[scope.*]` 的 `fill_query` 共用该流程并展开 `{query}` / `{setting.<key>}`，未保存时自动回落到 `[setting.*] default`。

## 验证摘要

- `cargo fmt --all -- --check`：通过。
- `cargo clippy --workspace --all-targets -- -D warnings`：通过。
- `cargo test --workspace`：135 项通过（launcher 84、platform 40、UI 11）；`Ctrl+K`、拼音、DPAPI、动作选择与文件噪声过滤均有行为测试。
- release：Pipit 0.1.0，12,996,096 bytes；SHA-256 `791a4a776f5ea147f7e6ca6fe8713629a2ef0f67ebaa51f9c40c013aefd65e50`。
- 导入表只有 Windows 系统 DLL，没有 Node、WebView、V8 或 Chromium。
- `--hidden` 安装版隐藏常驻：约 5.89 MiB 私有工作集、33.56 MiB 工作集；15 秒观察 CPU 时间增量为 0。
- release 1000 项演示基准：稳定可见私有工作集 8.57 MiB、工作集 30.23 MiB；200 次更新到内部模型提交 P95 约 2.18 ms。
- 2026-12-19 的会话在最后界面检查前进入 Windows 锁屏；此前已实测热键、托盘、单实例、微软拼音、计算复制、剪贴板捕获/复用、应用与文件搜索打开。新增窗口管理/进程/快捷链接在锁屏前未完成整轮 GUI 操作验证，已由单元测试覆盖动作选择与路径，release 启动/隐藏驻留已验证。
- 本轮通过 `crates/ui/examples/render_preview.rs` 离屏渲染逐轮检查界面，并用 `PrintWindow` 抓取安装版实机窗口（150% DPI，1080×735 物理像素）确认单列布局、真实中文文案、选中态和底部提示；高 DPI 下窗口按固定逻辑尺寸 720×490 重设，避免沿用旧窗口大小。
- 桌面解锁后完成真实键盘回归：`Alt + Space` 唤出、输入 `wx` 命中微信、`Ctrl + K` 打开动作面板、方向键选中“复制路径”并回车，系统剪贴板得到微信快捷方式路径，`Esc` 返回并恢复前台窗口。
- 用真实 DPAPI 存储验证：`clipboard.dat` 只含 `PIPITC01` 密文头，明文不落盘；重启后加密历史自动恢复，状态栏显示加密保存。还实测了搜索 `Pipit验证文件`、用回车打开该文件到 Notepad。
- 回归中修复了明显排序问题：`clip` 现在优先命中“开启剪贴板历史”，Python 文档不再因散落字母子序列误匹配；窗口在真实 2560×1600、150% DPI 下按光标显示器工作区定位。
- ADR-0012 实机自测（2026-12-19，已安装 release）：
  - 直接输入 `12+34` 后按 `Enter` 直接复制 `46` 并隐藏窗口（通过）。
  - 输入 `7*8` 后单击第 1 行结果直接复制 `56` 并隐藏窗口（通过）。
  - `Ctrl + ,` 打开「Pipit 设置」，切换「最近文件」开关立即写入 `%LOCALAPPDATA%\Pipit\settings.conf`（已测开启并还原关闭）；切换全部 4 个页签（建议与常规、快捷键、插件、项目与链接）与 `Esc` 关闭均通过。
  - 通过 `CopyFromScreen` 实抓真实 DWM 合成画面（启动面板首页、查询态及设置页全部 4 个页签），确认四周白边已完全消除、圆角与暗色阴影过渡自然。
- ADR-0013 打磨与实机复核（2026-12-19）：
  - `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（150 通过：launcher 93、platform-windows 42、ui 15）、`cargo build --release -p pipit` 全部通过，已重新安装到 `%LOCALAPPDATA%\Programs\Pipit\pipit.exe`。
  - 真实桌面截图确认：首页向量图标清晰无马赛克、默认选中第 1 行、四周无白边；搜索结果按类别分组显示小节标题；右键结果行直接弹出操作菜单；`in: pipit` 后台内容搜索命中 `pipit-architecture-and-mvp-v1.md` 与 `Pipit验证文件.txt`；单击 `7*8` 立即复制 `56` 并隐藏（异步启动不阻塞 UI）；设置页 5 类结构（「常规与外观」「首页建议」「应用与启动」「搜索与扩展」「项目与数据」）及离屏预览均布局清晰、分隔线留白充足。
- ADR-0014 设置重构、最近使用、简写搜索、开发工具、独立网页搜索与 `.pipitpkg` 插件包（2026-12-19）：
  - `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（162 通过：launcher 105、platform-windows 42、ui 15）、`cargo build --release -p pipit` 全部通过，已重新安装到 `%LOCALAPPDATA%\Programs\Pipit\pipit.exe`。
  - 离屏渲染复核首页「最近使用」及设置页全部 4 个模块（常规、搜索、内置扩展及剪贴板/开发工具二级页、插件及详情二级页）均布局清晰、无截断、无「打开插件目录」按钮；`center_settings_window` 逻辑高度已对齐至 `576px`。
  - `pipit.exe plugin validate/install/list/disable/enable/uninstall` 已使用 `plugins/examples/hello-tools.pipitpkg` 实测全链路通过；规范文档见 `docs/plugin-package-spec.md`。
- ADR-0015 二级分类筛选、性能监控、明暗/系统主题与液态玻璃、悬浮滚动条与 `.pipitpkg` v2 主题插件（2026-12-19）：
  - `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（172 通过：launcher 114、platform-windows 43、ui 15）、`cargo build --release -p pipit` 全部通过，已安装到 `%LOCALAPPDATA%\Programs\Pipit\pipit.exe`。
  - 离屏渲染复核暗色/亮色液态玻璃启动器（含分类筛选胶囊与超细悬浮滚动条）、设置页 6 大模块（含「外观与主题」「插件」v2 详情与专属配置表单、「性能监控」仪表盘）均清晰无截断。
  - CLI 实测 `hello-tools.pipitpkg`、`nord-frost.pipitpkg`、`rose-glass.pipitpkg` 校验/安装/列表/卸载全链路通过。
- ADR-0016 统一可注册 `ScopeRegistry`、两级父子筛选、双向关键词路由、多全局作用域热键与 4 套新主题包（2026-12-19）：
  - `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（180 通过：launcher 120、platform-windows 45、ui 15）、`cargo build --release -p pipit` 全部通过，已安装到 `%LOCALAPPDATA%\Programs\Pipit\pipit.exe`。
  - 已校验并安装全部 6 套 `.pipitpkg` 主题插件包（`nord-frost`、`rose-glass`、`emerald-glass`、`obsidian-amber`、`matcha-milk`、`tokyo-neon`），保持默认当前主题不变（可在「设置 → 外观与主题」切换）。
  - 离屏渲染复核 4 套新主题（深翠琉璃、黑曜琥珀、抹茶牛乳、东京霓虹）、启动器锁定作用域徽章 + 两级子作用域演示（`OpenCode` / `Codex`）与设置页 Tab 2「搜索」布局均清晰无重叠；`docs/plugin-package-spec.md` 已补充 `[scope.*]` 契约规范。
  - 按要求暂未实现具体的本地 Agent 会话扫描插件（动态本地文件扫描待后续 Wasmtime `plugin-host` Worker 与能力代理就绪后接入）。

完整记录见 `docs/benchmarks/2026-12-19-pipit-v0.1-windows.md`。

- 进程搜索与系统设置插件功能回归（2026-12-19，本轮）：
  - `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（216 通过：launcher 143、platform-windows 46、processes 8、system-settings 4、ui 15）、`cargo build --release -p pipit` 全部通过；`cargo check --workspace --tests --target aarch64-apple-darwin` 通过（仅编译，未运行 macOS 二进制）。
  - 真机 GUI 截图（`--query 显示设置` / `--query settings`）：系统设置页出现在「命令与系统」分组，筛选栏出现「系统设置 1」胶囊；进程查询截图因桌面被并行会话抢占焦点、窗口失焦自动隐藏而未成功，改由端到端测试覆盖（真实 Toolhelp 枚举 64 个进程 → 目录搜索命中对应 `TerminateProcess`）。
  - CLI：`--version`、`--help`、7 个示例 `.pipitpkg` 的 `plugin validate` 全部通过。
  - 回归中修复：Windows 设置页「关于」与内置「关于 Pipit」短路冲突，标题改为「系统信息」（保留 about/关于/guanyu 关键词）；新增目录条目优先级压到 50 以下（仅 5 个旧设置项留在首页前 10），并新增测试锁定首页建议不被刷屏。

- 工具 token、搜索历史与插件设置回归（ADR-0019，2026-12-19）：
  - `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（227 通过：launcher 152、platform-windows 46、processes 8、system-settings 4、ui 17）、`cargo build --release -p pipit` 全部通过。
  - 离屏渲染复核工具参数态（`render_preview` `tool-demo` / `tool-demo-arg`）：胶囊、`×`、竖向分隔线、参数光标与底部 `Backspace 退出工具` 提示均无截断或重叠。
  - release：Pipit 0.1.0，15,309,824 bytes；SHA-256 `75b794e0b89d54e7c2cca703a92c4e4a7ffcb2638d3d04d3d20859d417f11ca3`；已通过 `tools/install.ps1 -SkipBuild -NoLaunch` 覆盖安装到 `%LOCALAPPDATA%\Programs\Pipit\pipit.exe`（安装文件哈希与 release 一致）并启动，窗口标题为 `Pipit`。

## 已知边界

- 图标提取缓存上限 256 个，复杂 UWP 或权限受限项会回退到字母/汉字图标。
- 文件索引不是完整 NTFS 索引；只覆盖常用目录与 `folders.txt` 中最多 32 个目录，超出预算的目录不会完整列出。
- 窗口与进程列表在唤出时刷新，不进行后台轮询；因此已打开的列表只保证本次唤出时刻的状态。
- 默认剪贴板历史仅内存保存；只有主动开启“加密保存”版本才会用当前用户 DPAPI 写入 `clipboard.dat`。
- Quicklink 目前通过命令和本地 TSV 编辑，没有图形化表单。
- 第三方 Rust/WASM 插件运行时、插件市场、OCR、AI、账号/同步尚未实现。
- 逻辑仍集中在 `apps/launcher`、`crates/ui`、`crates/platform-windows`；进入插件生态前需迁回 `kernel` / `catalog` / `storage` 边界。
- Slint Royalty-free 2.0 的署名条件已通过“关于 Pipit”窗口中的 `AboutSlint` 实现；公开发布前仍需完成完整第三方许可清单与签名流程。

## 下一步

1. 为文件/应用快照增加 OS 变更通知（当前为唤出时刷新与手动刷新）。
2. 将查询/排序/动作状态迁入 `kernel`，热目录迁入 `catalog`，持久化迁入 `storage`。
3. 在稳定契约上实现 WIT、Rust SDK、WASM Component 与独立 `plugin-host` Worker。
4. 增加图形化 Quicklink 编辑、OCR、24 小时泄漏与 10 分钟隐藏空闲验收。
5. 完成完整第三方许可清单、签名与正式安装包。

## 更新规则

- 功能或验证状态变化时更新本页与对应 benchmark 记录。
- 不把内部状态计时写成真实上屏延迟。
- UI 路线、安全边界或范围顺序变化时同步更新 `docs/decisions.md`。
