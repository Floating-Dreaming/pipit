# 架构决策记录

## ADR-0073：Linux 发布包使用免安装 tar.gz，并允许用 workflow_dispatch 重建已有 tag

**状态：** 已接受（2027-01-02）。

**背景：** v0.13.7 已打 tag，但当时的 `Release package` 只产出 Windows 安装程序和 macOS 磁盘映像。Linux 启动器按「可执行文件旁边的 `plugin-packages`」发现随附插件，仓库里也还没有 Linux 安装器。tag 触发的工作流会使用 tag 上的旧 YAML；`workflow_dispatch` 则使用所选分支上的工作流文件，但仍应按 tag 检出源码。

**决策：**
- Linux 发布资产定为 `Pipit-<tag>-linux-x86_64.tar.gz`，内含 `pipit`、`pipit-plugin-host`、五个 Required 随附插件、README 与许可文件。不随附 Windows 专用的翻译插件。
- Linux 打包步骤放在 `tools/build-linux.sh`。发布作业从工作流提交检出该脚本，从 tag 检出源码，这样已有 tag 可以在不改 tag 的情况下补打 Linux 包。
- `publish-release` 从工作流提交读取发布说明，以便 `workflow_dispatch` 使用 tag 之后补写的说明和 Linux 校验和占位符。
- 已发布 tag 的重建走 main 上的 `workflow_dispatch`，不移动、不重打 tag。

**后果：** 合并后要发布 v0.13.7 的三平台资产，应在 main 上手动运行 `Release package` 并填入 `v0.13.7`。重跑 tag 当时失败的那次工作流仍会使用旧 YAML，不会产出 Linux 包。Linux 包仍是实验性的：全局快捷键和多数桌面能力尚未实现。

## ADR-0072：插件中心按用户功能分组，不暴露宿主与插件包装拆分

**状态：** 已接受（2027-01-02）。

**背景：** 插件中心同时渲染宿主内置卡片和已安装 `.pipitpkg` 列表，导致「开发者工具」「系统工具」在「全部」中重复出现，随应用提供的首方插件还会进入「第三方」。网页搜索与浏览器历史共用「网页搜索」名称，窗口/进程/电源开关的归属也不清楚。

**决策：** 用户可见分类改为「基础功能」「可选功能」「第三方插件」。基础功能保留应用、文件、网页搜索与快捷链接、剪贴板、系统工具五张卡片；开发者工具与其余随应用提供的功能归入可选功能；第三方列表只显示非随附插件。系统工具卡片继续作为窗口、进程、电源与系统设置搜索的统一入口，详情页分别说明开关归属。进程隔离、随附同步与旧设置迁移路径保持不变。

**后果：** 设置页不再展示 `builtin.*` / `com.pipit.*` 内部 ID。CLI 与清单仍使用原插件 ID。验证以工作区 fmt/clippy/test 与 Linux 开发构建为准。

## ADR-0071：默认搜索分层、深度来源按 Tab 懒加载与可配置默认来源

**状态：** 已接受（2027-01-01；Windows 11 x64 门禁与 real-catalog 20k 基准；macOS 仅单测/未真机验证）。

**背景：** 用户反馈默认搜索连具体文件/文件名/进程都一起搜，且每输入一次就会触发进程/窗口枚举、隐式文件内容扫描和首方插件 worker 唤醒；同时希望 Agent 会话等深度插件只在进入对应 Tab（及其二级 Tab）后才启动插件查询，并允许配置哪些来源参与默认「全部」搜索；文件/文件夹/应用更新后也需要在进入对应范围或再次唤出时反映最新状态。

**决策：**

- **默认来源配置**（`crates/kernel/src/settings.rs`）：`AppSettings` 新增 `default_search_sources: HashMap<String, bool>`，持久化为 `search.default_source.<key>=true|false`（最多 32 条已知 key 覆盖，未知 key 忽略）。`DEFAULT_SEARCH_SOURCES` 定义并默认开启热来源：**应用、开发者工具、系统设置、网页与快捷链接**；默认关闭深度来源：**文件与文件夹、文件内容、运行中窗口、运行中进程、Agent 会话、IDE 项目、浏览器历史**。`default_search_enabled_for_plugin_scope` 将首方插件 scope 映射到这些 key（未知插件 inline scope 默认不参与）。
- **宿主目录按来源过滤**（`crates/kernel/src/commands.rs`）：`Catalog::search_with_source_policy` / `browse_with_source_policy` 接受 `CatalogSourcePolicy { apps, files, windows, processes }`；全局 `全部` 只按默认来源开关启用来源，锁定的内置/插件 Tab 只启用自身来源（文件 Tab 仅文件、系统工具 › 进程/窗口 Tab 仅对应枚举、Agent/IDE 等插件 Tab 不搜宿主应用/文件/进程）。保留旧 `search_with_settings` 为全来源以便测试/基准。
- **插件 inline 分流**（`crates/kernel/src/kernel/plugins.rs`、`query.rs`）：全局 `全部` 仅向默认来源开启的受信首方 inline scope 建 slot（默认开发者工具、系统设置参与；Agent 会话、IDE 项目、浏览器历史不参与）；显式 `g:`/网页工具前缀传 `scope_filter` 仍可查询浏览器历史。锁定任意非 `全部` Tab 时不再维护全局 inline lane，而是取消 inline 批次并走 scoped dynamic 查询；某来源在设置里重新开启后下一次刷新恢复 inline。
- **深度来源按需刷新**（`crates/kernel/src/kernel/query.rs`、`apps/launcher/src/shell/*`）：
  - 启动仅在默认来源开启时后台扫描文件索引；默认关闭时不读/不扫文件，也不枚举窗口/进程。
  - 进入文件/文件夹/内容 Tab 时强制后台全量替换刷新文件索引（冷却 10s 与在途去重，删除/改名的条目会消失）；隐式内容扫描仅在 `files` / `files:content` 或显式开启「文件内容」默认来源时以 650ms debounce 启动，显式 `in:`/`find:`/`内容:` 始终可用。
  - 窗口/进程只在 `com.pipit.system-tools:windows` / `processes` 子 Tab（或显式开启默认来源）枚举；进入通用「系统工具」顶层 Tab 或设置子 Tab 不再触发进程/窗口枚举；隐藏时清空 volatile，并在文件/内容未作为默认来源时释放文件快照与内容命中。
  - 应用索引保持热来源：初始化带缓存加载，之后在唤出/进入应用 Tab 时经 10s 冷却后台重扫（开始菜单 + 桌面 + `AppsFolder`）；新装应用无需重启即可出现。
- **Tab 始终作为入口**（`crates/kernel/src/scopes.rs`、`crates/ui/ui/launcher.slint`）：`ScopeView::compute` 不再按命中数/阈值隐藏一级或二级入口 Tab；所有已启用顶层 scope 及其可用子 scope 始终返回 chip，0 命中以 `empty=true` 表示且 UI 不显示计数、不灰掉激活项。`hide_empty_tabs` / `scope_tabs_min_results` 保留解析兼容但不再隐藏入口；设置页移除对应旧控件。空白首页也显示一级 Tab，「最近使用」标题与结果区随之下移（122px）。顶栏/二级栏在窄数量下仍由 UI `length > 2` / `> 1` 决定是否绘制。
- **设置 UI 与协议**（`crates/protocol/src/view.rs`、`crates/ui/*`、`apps/launcher/src/shell/events/settings.rs`）：新增 `SettingsDefaultSourceItem` / `SettingsSnapshot.default_search_sources` 与 `SettingsDefaultSourceRow`；搜索 → 分类管理新增「默认搜索范围（全部）」列表（每个来源一个开关），切换后保存设置、清空作用域缓存并刷新当前视图，必要时立即启动对应来源的按需刷新（文件/内容/窗口/进程/应用）。
- **缓存键**：`KernelState` 新增 `full_results_scope`，查询缓存按「查询文本 + resolved scope」复用，避免从 `全部` 切到深度 Tab 时复用错误来源集合的结果；旧测试手工写入 query-only 缓存时保持一次性兼容并在首次消费后锁定 scope。

**后果：** 默认输入不再枚举进程/窗口、不扫描文件/内容、不唤醒 Agent/IDE/浏览器历史 worker，只保留应用、系统设置、开发者工具与本地命令/快速链接的热路径；用户仍可通过常驻一级/二级 Tab 或关键词进入深来源，并在设置中逐项把来源加入默认搜索。`settings.conf` 向后兼容（缺少新 key 时使用上述默认值）。验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **1142 passed / 0 failed / 2 ignored**；真实 20k 目录基准见 `docs/benchmarks/2027-01-01-default-search-windows.md`（P95 0.456 ms，本机扫描 166 个应用）。**未验证边界：** macOS 真机行为未验证；旧 `hide_empty_tabs`/`scope_tabs_min_results` 配置不再影响 Tab 可见性。

## ADR-0070：Windows 应用发现扩展、浏览器历史空查询、跨平台 Agent 会话路径与插件权限缺失自动停用

**状态：** 已接受（2026-12-30；Windows 11 x64 本机验证；macOS 仅交叉/单测）。

**背景：** 用户反馈 Windows 搜索微信及很多软件搜不到、浏览器历史记录搜不出、macOS Agent 会话搜不到，并提出插件缺少系统权限时应在插件页提醒并停用插件。现实现状：Windows 只扫描开始菜单 `.lnk/.url`，漏掉 UWP/MSIX/Store 应用与部分桌面快捷方式，且不支持常见英文品牌别名（如 `wechat`、`vscode`）；`web-search` 的 `history` scope 空查询直接返回空，运行中的浏览器锁库时直接返回空；`agent-sessions` 只读取 Linux 风格的 OpenCode 路径 `~/.local/share/opencode`；插件缺少系统权限（如 macOS 完全磁盘访问权限）时静默返回 0 条结果。

**决策：**

- **Windows 应用发现**（`crates/platform-windows/src/apps.rs`、`crates/kernel/src/commands.rs`）：在开始菜单之外扫描用户/公共桌面快捷方式，并通过 Shell `AppsFolder` 枚举补齐 UWP/MSIX/打包 Win32 应用；虚拟条目以合成路径 `shell:AppsFolder\<AppUserModelID>` 表示，`open_path` 仅对这种受校验前缀调用 `explorer.exe shell:AppsFolder\...` 启动，操作面板对虚拟路径隐藏仅适用于文件的动作。已安装应用追加品牌别名（微信→wechat/weixin、夸克→quark、Visual Studio Code→vscode 等）与可执行文件 stem 作为关键词；重名条目保留文件型快捷方式。
- **浏览器历史**（`plugins/first-party/web-search/src/main.rs`）：`history` scope 空查询返回最近访问历史（按访问时间倒序、按 URL 去重、最多 10 条），使点击「浏览器历史」标签或输入 `history` 可直接浏览；`query_database_checked` 区分查询失败与无匹配，实时库被浏览器锁住/写入时回退到有界快照副本。
- **Agent 会话**（`plugins/first-party/agent-sessions`）：OpenCode 数据库与旧版 JSON 会话目录按平台候选读取：Windows `~/AppData/Roaming/opencode`、macOS `~/Library/Application Support/opencode`，并保留 `~/.local/share/opencode` 兜底；全部候选精确写入 manifest `filesystem_read`（不扩父目录、不含 `auth.json`），逐个经宿主 `ResolveReadPath` 解析，缺失候选跳过。
- **插件权限健康检查**（`KernelHost::plugin_permission_issues`、`plugin_packages::disable_plugins_missing_permissions`、设置页插件列表/详情）：宿主探测已声明 `filesystem_read` 根，路径不存在视为未安装跳过；存在但被 OS 拒绝读取（macOS TCC 以 `PermissionDenied`/EPERM 暴露，如 Full Disk Access 下的 Safari 历史目录）返回带系统设置指引的提醒。启动与插件重载时自动停用存在该问题的已启用插件并持久化停用状态，插件中心显示「缺少系统权限，插件已自动停用」原因；用户点击启用时重新检查并拒绝，授权后可重新启用。可选的辅助功能权限不自动停用插件（继续由窗口管理页提示），避免误停用 IDE/系统工具插件。

**影响：** 不改变 `.pipitpkg` 格式、RPC/wire 协议、权限语义或第三方依赖；`SettingsInstalledPluginItem` 新增 `permission_issue` 展示字段。Windows `scan_installed_apps` 会额外枚举 Shell AppsFolder（单次启动后台线程、有界 2000 条），真实机器应用数由 95 提升到 166；`open_path` 对虚拟路径仅接受 `shell:AppsFolder\` 前缀且校验长度/控制字符/引号。macOS 真机权限拒绝/授权流程未在 Windows 主机验证。

## ADR-0069：剪贴板明文持久保存与内联标签页（去掉加密、二级页面与常驻预览栏）

**状态：** 已接受（2026-12-30；Windows 11 x64 本机门禁与隔离实例真机验证；macOS 存储实现未在 Windows 运行）。

**背景：** 用户提出「剪贴板不能持久化吗？」并要求「加密逻辑删掉，不需要加密」，同时指出常驻预览分栏「没啥用、样式很奇怪」，希望短文本直接展示、长文本或图片点击后再看预览；随后又指出切换到「剪贴板」标签就应该在搜索框下方直接看到历史，不应新开带返回按钮的二级页面。现状：`clipboard_persist` 需要 DPAPI/Keychain 加密写入 `clipboard.dat`（ADR-0011/0063），剪贴板历史是独立页面（带返回/Esc/筛选框），页内固定两列并常驻右侧预览卡；剪贴板 scope 空查询还返回「打开剪贴板历史」页面入口。

**决策：**

- **持久化改为明文本地文件（仍 opt-in）**：`crates/platform-{windows,macos}/src/clipboard_store.rs` 不再调用 DPAPI/Keychain（插件 `secret` 的加密存储不变），格式 `PIPITC03` + 条目数 + 每条 `len u32 | captured_at u64 | flags u8(bit0=固定) | UTF-8 文本`，仍限制 ≤100 条、单条 ≤64 KiB、总量 ≤512 KiB；关闭/清空/停用即删除文件，默认仍仅内存、退出清空，敏感格式与「不进日志」边界不变。旧 `PIPITC01/02` 密文文件不再解码（load 返回空，下一次写入覆盖），不做迁移。图片条目仍只存在于当前会话。
- **顺序与固定状态持久化**：保存时按历史顺序（新→旧）写入并带 `pinned` 标志；恢复时 `restore_stored_entries` 分配降序 sequence，保证列表（按 `Reverse(sequence)` 排序）重启后仍是新→旧，固定项回到顶部，重启后的新采集继续排在恢复条目之上；固定/取消固定/取消全部固定/删除条目都会立即重写文件。
- **剪贴板历史内联到搜索框下方**：`clipboard_prefix_search` 不再前置「打开剪贴板历史」页面入口，裸关键词直接给出历史；`clipboard_scope_rows` 改为直接返回当前过滤条件下的历史（固定优先、新→旧，包含图片），并与 inline tab 模型共享顺序/上限；`Action::OpenClipboardPage` 与托盘快捷项改为选中「剪贴板」scope 并清空查询，不再打开二级页面。`rows_for_search_results` 对 clipboard scope 隐藏分组标题行，保证 `root.rows` 与 `current_results` 索引一一对齐（供 RowStore 选择/Enter 激活复用）。
- **内联标签页 UI（`launcher.slint`）**：当 `active-scope-id == "clipboard"` 时，结果区显示单列历史卡片（圆角 12、60px 行、选中左侧 accent 轨、固定徽标与图片缩略图）：工具栏含摘要（`N 条文本 · M 张图片 · 仅内存 / 已开启持久保存`）、持久保存开关与「取消全部固定/清空历史」；无页面标题、无返回搜索按钮、无独立筛选框（直接复用顶部搜索框与 scope 标签）。主界面范围 chips 仍按原 K2 门槛显示；空查询锁定剪贴板时顶部搜索框左侧显示「剪贴板 ×」scope 徽标，输入任意内容时 scope 标签栏回归并高亮剪贴板。
- **短文本直出、长文本/图片按需弹窗**：文本 ≤100 字符且 ≤2 行视为短文本：行内直接展示完整内容（多行以 ` ⏎ ` 连接）；长文本与图片行显示截断摘要/尺寸并带「预览」标记。点击短文本行按单/双击设置选中或复制，双击亦可复制，`Enter` 复制选中条目并隐藏；点击长文本或图片行选中后弹出居中模态预览（`ClipboardPreviewDialog`：元信息 chips、最多 2000 字符可滚动正文或缩略图、说明、「关闭」/「复制并关闭」；背景点击、Esc 关闭，Enter 复制并隐藏）；右键行直接切换固定状态（立即写回持久化文件）。预览内容由 `clipboard_preview_for_entry` 在请求时生成，不占列表空间。
- **协议与测试**：`LauncherPage` 新增 `preview_image` / `persist_enabled`，`PageRowItem` 新增 `previewable`；新增 UiEvent `ClipboardTabAction` / `ClipboardTabPreviewRequested` / `ClipboardTabRowSecondary` 与 `LauncherWindow::set_clipboard_tab` / `set_clipboard_tab_selected_row` / `show_clipboard_tab_preview`；`PREVIEW_MAX_CHARS` 500 → 2000，新增 `clipboard_needs_preview` / `clipboard_inline_title`；平台存储单测覆盖明文 round-trip、pinned 标志与旧密文拒绝，kernel 覆盖 scope 列表/tab 模型/预览生成，UI 覆盖内联标签结构、弹窗组件、渲染像素；真机隔离实例验证了标签切换、预览弹窗、持久保存开关、右键固定与重启恢复。

**后果：** 剪贴板历史可跨重启保留文本（用户主动开启、默认关闭），文件为明文——这是用户明确要求去掉加密的取舍，隐私边界由「默认不落盘 + 显式开关 + 关闭即删除」承担；切换剪贴板标签后历史直接显示在搜索框下方，不再有二级页面开销；短文本一眼可见，长文本/图片才弹窗，列表空间与渲染成本下降；固定与顺序跨重启保留。**未验证边界：** macOS 明文存储与 Keychain 移除后 `platform-macos` 需 mac CI/真机确认；Windows 侧已通过门禁与隔离实例真机验证。

## ADR-0068：UI 去边框/扁平搜索条、整面板拖拽、inline worker 短空闲与内容扫描预算

**状态：** 已接受（2026-12-30；Windows 11 x64 本机门禁与隔离实例真机验证通过；macOS 仅交叉检查/未真机验证）。

**背景：** 用户反馈 v0.13.2：内存占用从 50–60 MB 涨到 100+ MB；设置页背景光晕随机漂移且有一条大横条、打开设置后 CPU 100%；点击窗口无法拖动；窗口有多层嵌套描边且底部有内边距、输入框丑；搜索/滚动不够丝滑；另要求圆角更小、不要多层边框。排查：v0.13.2 引入 N3 首方 inline 后，任意 ≥2 字全局查询会启动最多 4 个原生 worker 进程并保持 30s；设置页 `PipitSettings` 的 9s/13s Timer 驱动 4 个全屏径向/线性渐变光晕，软件渲染器每帧重绘把单核打满；`schedule_content_scan_for_query` 在每次查询变化 300ms 后于主进程线程扫描最多 1500 个文件（单文件 512 KiB）；inline 空结果也会触发 `refresh_current_view_cached`；窗口外壳 1px 描边 + 内侧玻璃描边 + 偏移投影 + 12/10/24 内缩造成多层边框与底部内边距；`WindowMoveArea` 仅覆盖顶部空条且被搜索框/列表拦截。

**决策：**

- **无边框外壳与小圆角（参考 Raycast）**：launcher / settings / about 面板填充窗口（`x:0;y:0;width:root.width;height:root.height`），去掉面板 1px 描边、内侧玻璃描边与偏移投影层；面板圆角 `min(12px, Theme.panel-radius)`，内建主题 `panel_radius` 统一 12（主题包声明值仍受 UI 上限 12 约束）；`appearance.shadow` 仅用于右键操作菜单投影（设置项改名「弹出菜单投影」）。
- **Raycast 风格搜索栏（ui-ux-pro-max：Minimalism & Swiss，低动效）**：`SearchFieldSurface` 改为完全透明（与面板同底色，无填充色带、无边框、无圆角、无下划线/动画），顶栏 56px：搜索图标 20px（x22/y18）、占位与输入文本 18px（start x54）、清空按钮 24px 圆（右距 20、y16），顶栏下只保留一条 `Theme.divider` 细线；一级/二级 scope 条去掉容器底色/描边/动画，改为无边框扁平文本标签行（激活项 `accent-text` + 600，键盘 nav-zone 选中项仅浅 accent 底 6px 圆角，chip 无描边）；`DarkTextField` 同步为无 idle 边框、聚焦单描边。
- **整面板拖拽**：面板内容统一包在 `WindowMoveArea { ... }` 内（Slint 1.19.1 会向子元素转发普通点击，超过拖动阈值才拦截移动窗口），移除分散的空 `WindowMoveArea {}`；设置页同构。点击输入框、清空按钮、结果行、设置按钮保持可用，拖动输入框/底栏/空白区均可移动窗口。
- **静态背景光晕**：删除 `aura-drift*` 属性与两个 Timer、三条漂移径向渐变与 210px 宽扫光条；改为两条固定位置、accent 派生的低透明度径向光晕（仅 `liquid-glass && frosted`），不再有持续动画与定时重绘。
- **inline worker 生命周期**：`PluginServiceConfig` 增加 `inline_idle_timeout = 5s`；lane 跟踪 `starts_inline` 与最近工作类型，inline batch 后按 5s 空闲退出并卸载 worker，普通 scoped 查询/动作仍保持 30s；调度队列有等待项且 lane 满时向各 lane 发 `yield_if_idle`，空闲 lane 立即退出释放槽位；`release_idle_workers()` 在窗口隐藏与「释放空闲缓存」时立即释放空闲 lane（不取消正在执行的工作）；`cancel_inline_batches` 清理空队列项。ADR-0049 的 max_lanes=4 与 scoped idle=30s 不变。
- **减少主进程无效刷新与扫描**：`on_plugin_query_finished` 仅在 inline 结果非空（确实新增行）时调用 `refresh_current_view_cached`，空结果只入缓存不重算/重排；查询级隐式内容扫描 debounce 从 300ms 提到 650ms（`QUERY_CONTENT_SCAN_DEBOUNCE`），预算从 1500 文件 / 512 KiB 降到 300 文件 / 160 KiB（`QUERY_CONTENT_SEARCH_LIMITS`），显式 `in:` / `find:` 仍用完整预算 `FULL_CONTENT_SEARCH_LIMITS`。
- **内存指标与 macOS 权限说明**：`PerfMonitor` 的 `tree_ws_mb` 改为经 `KernelHost::process_tree_working_set_bytes` 汇总当前进程与所有子 worker 的工作集（Windows Toolhelp32 枚举；其他平台回退单进程），设置页「可见总驻留内存」不再只显示主进程；`tools/build-macos.sh` 支持 `PIPIT_SIGN_IDENTITY`（默认仍 `-` ad-hoc），README 说明 ad-hoc 每次构建 CDHash 变化导致 TCC 重新授权及使用稳定证书/Developer ID + 公证的解决方式。

**后果：** 设置页空闲 CPU 从 100% 降为 0%；窗口无描边、无底部空隙、圆角 12px；点击输入框/底栏/设置内容区均可拖动窗口且点击/输入/清空仍工作；inline worker 在最后一次输入后约 5s 退出，隐藏时立即释放；查询级内容扫描不再在正常打字时阻塞主进程。已验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` 全绿；独立 LOCALAPPDATA 隔离实例真机验证见 `docs/benchmarks/2026-12-30-ui-perf-memory-windows.md`。**未验证边界：** macOS Swift `PIPIT_SIGN_IDENTITY` 签名路径与真机 TCC 行为未在 Windows 验证；macOS 面板圆角/字体渲染仅通过 Slint 单测与 Windows 预览确认。

## ADR-0067：macOS 仅检查更新的版本提示与原生 HTTPS 适配（不做应用内替换）

**状态：** 已接受（2026-12-30；Windows 本机门禁通过，macOS Swift 侧未在 Windows 编译，需 mac CI 或真机验收）。

**背景：** 用户反馈 Windows 与 macOS 因未签名/未公证出现安全提示，并要求 macOS 先实现「检测到新版本并提示用户去下载」，不涉及下载或替换 `Pipit.app`。现有更新器（ADR-0056 / ADR-0057 / ADR-0062）绑定发布页 `update-manifest.txt` v2 与 Windows `pipit.exe`/便携 zip，当前发布页不提供更新清单，因此不能直接用于 macOS；同时 `UpdateUiSnapshot` 只有单一的 `supported`，无法区分「可检查」与「可应用内安装」。

**决策：**

- **能力拆分**：`kernel::update` 新增 `update_check_enabled()`（macOS 恒为 true；Windows 需 `updates_enabled()`）与 `update_install_enabled()`；`updates_enabled()` 仍表示可应用内下载/安装。`UpdatePhase::initial()` 在可检查平台为 `Idle`，否则 `Unsupported`。`UpdateUiSnapshot` 新增 `in_app_install` 字段；`available` 时若不可应用内安装，状态文案改为提示前往 GitHub Releases 下载安装包，不显示文件数/安装包体积。
- **检测数据源**：macOS 使用公开的 GitHub Releases Atom feed（`https://github.com/Floating-Dreaming/pipit/releases.atom`，上限 1 MiB），不要求发布页新增或包含 `update-manifest.txt`（旧版本无需补资产即可检测到已发布版本）。解析 `<entry>` 中 `rel="alternate"` 的 `<link href=".../releases/tag/<tag>">`，校验 tag 与纯数字版本后取最高版本；只解析受控标签，不接受其他主机的链接或 prerelease 标签；下载页固定为 `https://github.com/Floating-Dreaming/pipit/releases/tag/<tag>`。`check_latest_release*` 返回的 `UpdateCheckSummary` 中 `file_count`/`total_bytes` 为 0，不计算安装计划；版本比较复用既有 `compare_versions`。
- **原生 macOS HTTPS**：`crates/platform-macos/swift/Http.swift` 以 `@_cdecl("pipit_http_request_once")` 实现单次有界 `URLSession` 请求（ephemeral、禁用缓存/Cookie/凭据、超时 ≤15s、字节上限由 sink 截断并取消任务、记录 `Location` 头、不自动跟随重定向）；`src/http.rs` 负责纯 Rust 的 URL/方法/Content-Type 校验、最多 5 次显式重定向解析与字节收集，每次初始地址与重定向目标都必须是 `github.com` 或 `*.githubusercontent.com` 的 HTTPS 地址。`http` 模块不再仅限 `cfg(target_os = "macos")` 编译（非 macOS 的 native 路径返回明确错误），由 `build.rs` 将 `swift/Http.swift` 加入 `libPipitMac.a`。
- **UI / Launcher**：关于页在 `update_available && !busy && !staged && !in_app_install` 时显示「前往下载」（`update-download-requested` / `UiEvent::SettingsOpenUpdateDownload`），打开内核生成的发布页 URL；`下载并安装` 与 `重启以更新` 仍只在对应能力下显示。设置页按 `update-supported` 区分：可检查平台显示「启动时自动检查更新」开关并写入 `update_auto_check`，Windows 保留非交互的「已停用」信息行。启动自动检查与手动检查都受 `update_auto_check` 设置控制；macOS 后台检查调用 `check_latest_release`，不触碰暂存目录；`apply_startup_update` 与应用内安装仍受 `updates_enabled()` 门控。Windows 本版仍为 `Unsupported`，不自动请求网络。
- **CLI 与文档**：`pipit update check` 在 macOS 走 feed 检测并打印当前版本、最新版本、下载页与手动安装提示；`pipit update install` 在 macOS 返回明确的「暂不支持应用内自动安装，请到 GitHub Releases 下载 DMG 安装包」。README 补充 macOS `xattr -dr com.apple.quarantine /Applications/Pipit.app`（每次浏览器下载 DMG 覆盖后需重新执行）、更新与隐私说明，并区分 Windows 停用自动更新与 macOS 仅检查更新。

**验证：** rebase 到 `origin/main` `f0525ee` 后，Windows 本机 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` 通过（1116 passed / 0 failed / 2 ignored，含新增 feed 解析/检查与 UI/平台纯逻辑测试）；`cargo clippy --target aarch64-apple-darwin -p pipit-platform-macos -p pipit-platform -p pipit-kernel --all-targets --locked -- -D warnings` 通过。**未验证边界：** 当前 Windows 主机无法编译/运行 Swift `URLSession` 实现，macOS 真机上的 Atom 请求、重定向、超时/大小上限、`open_url` 打开下载页与 UI 交互需由 mac CI（`swiftc`）及真机验收确认；Windows 自动更新依旧停用，未执行任何发布/tag 操作。

## ADR-0066：launcher 导航 / tab 体系——ScopeView 单一事实源、可见性与 Tab 环、分区导航状态机

**状态：** 已接受（2026-12-29；N1 `93d7cf0`、N2 `17608b3`、N3 `49925ec` 已合 main；真机验收 `f203b37` 按 `artifacts/accept-nav/CHECKLIST.md` A–G 通过（operator 报告 `artifacts/accept-nav/REPORT.md`，92 张截图；G4 单实例 / G5 图片贴回沿用前轮 accept-w1 结果，本轮未复测）；2026-12-29 追加 N4 tab 栏显示门槛 / 计数不变式 `c533025` 已合 main，真机复验 `c533025` PASS（operator 报告 `artifacts/accept-nav/n4/REPORT.md`））。

**背景：** 用户报 4 条导航缺陷（Tab 切到第三个失效、空分类 tab 仍显示、全局搜不到 Agent 会话、上下键无默认选中），勘察发现根因是「可见 tab 集」「active 选中」在两处各算一遍：`primary_chips_with_overrides` 对 pinned 一律 always_keep（默认 7 个内置 scope 全 pinned，阈值规则从未生效），且 `active_index` 要求 `count>0` 否则回落 `all`，与 `state.active_scope_id` 分叉；`cycle_visible_scope` 还有第三套环；`agent-sessions`/`ide-projects` 未声明 `inline`，全局永不查询；剪贴板默认 opt-in 关闭但 tab 因 pinned 常驻、锁 scope 后关键词被当过滤词。

**决策：**

- **ScopeView 单一事实源（kernel）**：`ScopeView::compute(registry, settings, results, count_overrides, active_scope_id, query_blank)` 一次算出 primary/sub chip；`SearchScopeChipItem` 增 `empty` 字段；chip 的 `active` 只由传入的 `active_scope_id` 决定，函数内不改写；`visible_primary_scope_ids` / `visible_sub_scope_ids` 在此一次写回。候选集按可用性：`clipboard` 仅当 `clipboard_enabled`、`files` 仅当 `plugins.files`、`web` 仅当 web/quicklink 启用、插件 scope 仅当启用且非 declarative。
- **可见性**：非空查询 = `count > 0 ∪ {active}`（active 0 命中保留并标 `empty`）；空查询 = pinned ∪ `{active}`（`all` 恒第一）；`hide_empty_tabs = false` 时全候选灰显、仍可点、仍进环。阈值规则只约束非 active 内置 scope，pinned 不再短路；插件导航 scope 只在空查询或命中时出现。
- **active 迁移唯一落点**：kernel `compute_scoped_view` 写回 `state.active_scope_id` 并给出 `fell_back_from`（状态栏提示「已切回 全部」）；launcher 删除 `fallback_active_scope` / `compute_view_with_scope_fallback` / `dynamic_query_pending_for_scope`，适配层只读结果。
- **Tab 环**：环 = `ScopeView.primary` 的 key 序列（回绕）；`Tab` / `Shift+Tab` / `Alt+←→` 一律只走一级环且不改 `nav-zone`；二级只由 zone 2 内 `←/→`、点击、输入框光标两端 `←/→` 触发（`cycle_scope_target` 主/子环分开，空或单元素环 no-op）；去掉空查询 gating。
- **分区导航状态机（ui）**：`nav-primary-chip-index` / `nav-sub-chip-index` 默认 = 该区 active chip，否则第 0 个；选中 chip 用 accent 描边、`empty` 用 `Theme.text-muted` 灰显；`↓` 输入框 → zone1 → zone2 → 结果（跳过不存在的区），`↑` 反向；`set_scope_state` 重置并 clamp 两级下标并调用 `normalize-nav-zone()`（二级清空时 zone2 降到 1/0、zone3 无行降 1/2）；zone 1/2 内 `←/→` 即时生效；zone 1/2 内 `Enter` 与 `Esc` 只回输入框（Esc 不发 `escape-pressed`，zone 0 才清 scope / 关窗）。
- **首方 inline（K6′）**：`agent-sessions`、`ide-projects` 升 `PIPIT-PLUGIN-V5`（0.5.0）、仅顶层 scope `inline = true`；进 inline 候选四条件：`is_trusted_inline_plugin` ∧ manifest `inline=true` ∧ `dynamic_scope_preflight == Query` ∧ scope 所需权限已授予（缺失静默跳过）；沿用既有防抖/ generation/每插件 1 in-flight/≤20 条/缓存；冷启动扫描在 worker 线程，超时后按 scope 的 `warming_up` 门控（有界 64，完成一次成功查询后解除）；inline 命中数写 `count_overrides`；第三方插件仍不进全局 inline。
- **剪贴板直出兼容（K7）**：未启用时 `clipboard` 不进候选集、关键词族 0 结果、**无引导条**；启用时 all 下裸关键词直出 20 条不被 `section_limit` 截断、chip 计数=条目总数；选择/循环切到 clipboard 且整串为剪贴板关键词族时清空查询（`plan_scope_selection` / `cycle_visible_scope`）；锁定 clipboard 后剥离自身关键词只对 clipboard 生效（files/apps/tools/web/插件 scope 恢复 `effective_query = trimmed`）。

- **tab 栏显示门槛（K2‴，2026-12-29 追加）**：一级 / 二级 tab 栏仅在候选中有命中的非 `all` 分类 ≥2 且（空查询或命中总数 ≥ `search.scope_tabs_min_results`，默认 10，范围 1..=100，超范围 clamp，非数字保留默认）时渲染；命中总数 = `all` 计数（含 inline + content），空查询只看入口分类、不适用结果数阈值；`hide_empty_tabs=false` 不豁免（只决定 0 命中候选是否灰显）；门槛不满足时 kernel 返回空 primary/sub chips，`active_scope_id` / label / placeholder 不变（K3 回落仅由 scope 不可用触发）；删除旧常量 `SCOPE_TABS_MIN_RESULTS = 6`。设置链路：`kernel/settings.rs` → `SettingsSnapshot` → `UiEvent::SettingsSetScopeTabsMinResults` → `launcher.slint` → `settings.slint` PillButton 5/10/15/20（默认 10），改动即时重算当前视图。
- **只发 count>0 的 chip（K2⁴）**：非空查询下 chips 只含 `count > 0` 的分类，0 命中一律不发（无 active / 插件 / `hide_empty_tabs` 豁免）；ui `show-scope-bars` 要求 chips > 2、`show-sub-scopes` 要求 sub > 1（`[all, app]` 隐藏）。
- **计数只由查询决定（K2⁗）**：`chip.count = f(raw_query, 数据快照)`，与 `active_scope_id` 无关；select / cycle / Tab 环 / Esc 复用 full_results + inline 快照，不重算、不归零、不重跑搜索；缓存键 `trim(raw_query)`；显示与计数同源（`ScopeBase` 快照 + `scope_rows_for` / `scope_row_count`，`count == rows.len()`，`all` 含 inline + content 并按 `results.limit` 截断，inline 并入 `all` 且 web history 不重复）；`prepare_explicit_content_search` / `apply_content_hits` 也走同一 `ScopeBase`；锁定非剪贴板 scope 时关键词仍为过滤词（`base_query = resolved.effective_query`），锁定 clipboard 保持 K7″ 剥离语义。**K2⁗-A 内容扫描的触发挂在查询上，不挂在 tab 上**：内容扫描由查询文本变化触发（trim 后非空、长度 ≥2、files 插件启用，debounce 后启动，沿用现有后台线程 / generation 取消），与 `active_scope_id` 无关；`select_scope` / `cycle_visible_scope` 一律不启动、不取消、不重启扫描（仅当 K7 改写查询文本 `replaced_query` 时重新调度）；`content_hits` 到达时按同一份 `ScopeBase` 重算并同时更新所有 tab 计数；`content_hits` 仅在 `query_key` 变化或 files 插件关闭时清空（Esc、回 all、切 tab 都不清）；测试覆盖 all 下内容到达后「文件」chip 已含 content、点「文件」chip 前后 chips 逐项相等、files tab 内改查询才触发新扫描、all/files 的 `rows.len()==count`。

**后果：** 可见 tab 集与 active 只有一份实现（kernel），launcher 适配与 ui 只消费；Tab / 箭头 / Enter / Esc 的语义有行为级测试与真机验收清单；全局搜索多首方两条 inline 异步查询（有缓存与门控，benchmark keystroke→next-frame P95 5.07–5.31 ms ≤ 16 ms）。

## ADR-0063：剪贴板历史支持图片与搜索直出（有界磁盘暂存、内存只留缩略图、会话内不持久化、敏感格式优先拦截）

**状态：** 已接受（2026-12-29，随 v0.13.1；bro 提出「搜索剪贴板时下面直接展示历史」「复制图片不进历史」，当日追加「Windows 和 mac 的图片都要进入历史」）。Windows 与 macOS 均生效；macOS 侧仅有单测与交叉检查，无 Mac 真机验证。

**背景：** v1 采集只读 `CF_UNICODETEXT`（64 KiB 上限），`ClipboardEntry` 只有 `sequence` + `text`，复制图片（`CF_DIB`/`CF_BITMAP`/PNG）时整条被跳过；搜索侧只有 `clip|clipboard|jqb|jtb|剪贴板|剪切板|剪切` 前缀把历史列进结果（最多 100 条），普通搜索只在结果不足时补 5 条。图片若常驻内存（截图每张 1–5 MB）会挤占隐藏主进程 ≤35 MB 预算；若随 `clipboard_persist` 落盘则突破「加密保存只文本、敏感格式不进历史」的既有边界。

**实现：**

- **模型**：`crates/protocol/src/view.rs` 新增 `ClipboardPayload::{Text { text }, Image(ClipboardImageInfo)}` 与 `ClipboardImageInfo { file: PathBuf, width: u32, height: u32, bytes: u64, fingerprint: u64, thumbnail: Option<IconImage> }`（放 protocol 供 kernel / ui / platform-windows 共用，不新增跨 crate 依赖）；`kernel::commands::ClipboardEntry { sequence, payload }`，加 `ClipboardEntry::text() -> Option<&str>`。内核只读元数据、不读文件。公共管线（常量、尺寸校验、像素指纹、96px 缩略图降采样、临时文件 rename 落盘）放 `pipit-platform-api::clipboard_image`（纯 Rust、不引 `image`，两个平台 crate 共用、不改 `Cargo.lock`）；平台 crate 各自只负责「取原始数据 → RGBA」和 PNG 编解码（`image` 已是两平台 crate 依赖）。
- **采集**（`platform-windows/src/clipboard.rs` + 新增 `clipboard_image.rs`）：顺序固定为 敏感格式判定 → 有 `CF_UNICODETEXT` 则只走文本（原逻辑不变）→ 否则按 注册格式 `PNG` → `CF_DIBV5(17)` → `CF_DIB(8)` 取第一个可用。敏感格式命中时整条丢弃（无文本、有图片也不落盘）。先在剪贴板打开期间有界拷贝 HGLOBAL（PNG ≤16 MiB，DIB 按像素预算），`CloseClipboard` 之后再解码/编码/写盘。DIB 支持 24/32bpp BI_RGB（含负高度自上而下）与 32bpp BI_BITFIELDS 标准 BGRA 掩码，其余位深/压缩静默跳过；PNG 源用 `image::ImageReader` + `Limits` 先判尺寸再解码（照 `icons.rs` 写法）。PNG 先写 `.tmp` 再 rename。
- **macOS 采集**（`platform-macos/swift/Desktop.swift` + `src/macos.rs` + 新增 `src/clipboard_image.rs`）：沿用现有 changeCount 0.4s 轮询与 `excludedTypes`（`public.file-url`/`NSFilenamesPboardType` 已排除，Finder 复制图片文件不采集）守卫；顺序同 Windows：敏感类型判定 → 有 `.string` 只走文本（原逻辑不变）→ 否则读图片。**0.4s timer 回调只做 changeCount 检测 + 类型判定并把任务派发**（`DispatchQueue.global()` 的串行 queue，in-flight 标志保证一次只有一个转换任务），**不读字节**：后台任务先复核 `board.changeCount == version`（变了就丢弃，防读到更新的内容），再读 `data(forType: .png)` 优先、`.tiff` 其次（原始字节 ≤48 MiB = `MAX_IMAGE_DECODE_BYTES`）；TIFF 用 **ImageIO**（`CGImageSourceCreateWithData` → `CGImageDestinationCreateWithData(public.png)`）转 PNG——选它是因为不动 `Cargo.toml`（`image` 只启了 `png` feature，Rust 解 TIFF 要给 workspace `image` 加 `tiff` feature；`tiff 0.11.3` 已在 `Cargo.lock`、**不新增第三方包**，但会改 `Cargo.toml`）；PNG 经 C ABI `ImageSink(context, version, kind, ptr, len)`（kind：0=PNG / 1=TooLarge / 2=Unsupported，不含文本）回调。Rust `changed_image` 只做有界 memcpy（≤48 MiB）+ `catch_unwind` + `sync_channel(1).try_send`（任意线程可调），随后 `start()` 内的 `pipit-clipboard-image` worker 线程做解码、尺寸校验、指纹、缩略图、PNG 编码（≤8 MiB）、tmp+rename 落盘，再回调 `ClipboardCapture::Image` / `Skipped`。文本仍走原同步路径（`safeText` ≤64 KiB）。**主线程上不做大块拷贝/解码/磁盘**（`data(forType:)` 的 ~31 MiB 拷贝已在后台队列）。
- **常量**（集中在 `pipit-platform-api::clipboard_image`）：`MAX_IMAGE_ENTRIES = 8`、`MAX_IMAGE_FILE_BYTES = 8 MiB`、`MAX_IMAGE_TOTAL_BYTES = 32 MiB`、`MAX_IMAGE_SIDE = 8192`、`MAX_IMAGE_PIXELS = 12_000_000`、`MAX_IMAGE_DECODE_BYTES = 48 MiB`、`THUMBNAIL_MAX_EDGE = 96`。单张编码后 PNG 超 8 MiB 或解码字节超 48 MiB 即丢弃。解码瞬时峰值 ≤48 MiB（覆盖 4K 3840×2160 = 8.29 MP ≈31.6 MiB RGBA），发生在 watcher 线程、用完即释放，不改变空闲内存基线；5K/8K 被拒并提示。缩略图 96×96 RGBA 每张 36,864 B、8 张 ≈288 KiB。
- **事件**：watcher 回调签名改为 `Fn(ClipboardCapture)`，`ClipboardCapture::{Text(ClipboardText), Image(ClipboardImage), Skipped(ClipboardSkipReason)}`，`ClipboardSkipReason::{TooLarge, Unsupported}` 为闭集、不含像素或路径；ui 新增 `UiEvent::ClipboardImageCaptured(ClipboardImageInfo)` 与 `ClipboardImageSkipped(ClipboardSkipReason)`，`LauncherClipboardHandle` 持有 `Weak<LauncherState>` 经 `slint::invoke_from_event_loop` 直接 emit（文本仍走原 Slint 回调，不新增 Slint 类型）；`Skipped` 走状态栏提示「图片过大，未记录」/「图片格式不支持，未记录」。
- **暂存与生命周期**：`AppPaths::clipboard_images_dir()` = `<data_dir>/clipboard-images/<sequence>.png`。残留清理只在后台线程或首次使用该目录时做，不在启动/查询热路径同步 IO；`RemoveClipboardEntry`、`ClearClipboard`、`DisableClipboard`、进程退出尽力删除，失败静默不 panic、留待下次清理；卸载器不改；目录不进 `pipit logs export` 的 5 文件白名单，图片事件不进 `events.log` 闭集。
- **持久化**：`StoredClipboardEntry { text, captured_at }` 不变，`clipboard_persist` 只写 `Text` 条目；图片仅会话内，重启清空。
- **写回与去重**：写回放 launcher（已依赖 `arboard`，且文本写回已在此）：`pipit_platform::load_clipboard_png_rgba(path) -> Result<(u32, u32, Vec<u8>), String>`（facade 转发到平台 crate 的 `clipboard_image::load_png_rgba`，两平台各一份 8 行 PNG 解码；非 UI 线程）→ `arboard::Clipboard::set_image`（arboard 两端通用）；不新增第三方依赖。自回写抑制只在 launcher 维护一份、**按「下一次图片采集 + 尺寸 + 时间窗」**（Windows/mac 同一段代码；**W1 不要实现 sequence 抑制**）：`copy_image` 写剪贴板前记 `suppress_next_image = Some((width, height, deadline = Instant::now() + 1.5s))`，下一条 `on_clipboard_image_captured` 若尺寸相同且未过窗则丢弃并删掉刚写入的新文件，否则正常入库。**不用像素指纹做抑制**：macOS 写回经 NSPasteboard/NSImage 会重编码（premultiplied alpha、色域转换），读回像素不保证逐字节一致，指纹抑制会失效。kernel `push_clipboard_entry` 的 `fingerprint`（`(width, height, RGBA)` 64 位哈希）只用于用户重复复制同一张图时的去重兜底：同指纹视为同一条，移除旧条、删旧文件、新条插到最前。贴回后原文件保留，直到被容量淘汰或被删除/清空/关闭。
- **淘汰**：`push_clipboard_entry` 返回本次应删除的文件路径 `Vec<PathBuf>`（被替换的同指纹旧文件 + 淘汰/超总量挤出的图片），由 shell 删除。文本 100 条 / 512 KiB 只统计文本条目，图片按 8 张 / 32 MiB 单独统计、互不挤占；固定只是排序标记，不豁免淘汰。
- **搜索与展示**：精确关键词 `clip|clipboard|jqb|jtb|剪贴板|剪切板|剪切` 给 `[打开剪贴板历史(如启用)] + 前 20 条`（固定优先、新→旧，含文本+图片；图片仅在无 filter 或 filter 命中 `图片|img|图` 时出现）；`clip <关键词>` 带参前缀行为不变（只匹配文本，上限 100）；普通搜索补 5 条保持现状、不并进 frecency 主排序；`clipboard_page_enabled = false` 仍给历史。文本行 title = 首行折叠 ≤72 字符、多行尾加 `⏎`，subtitle 放固定/字符数/行数（不做相对时间，不引入时钟源）；图片行 title = `图片 W×H`、`item.icon` = 缩略图，动作与文本相同（复制/固定/删除）。剪贴板页 `clipboard_page_model` 复用既有 `paragraph` + `key_value` 两种 block kind 显示选中项预览（文本前 500 字符、保留换行、`copyable: true`）与元信息；页副标题含文本条数与图片张数。

**验证：**（architect 2026-12-29 回填，PM 2026-12-29 15:30 补齐 W2 mac CI 与缺陷 A 数字）
- W1（合入 main `c6596f9`，审查 PASS `ca05b3a`）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` → 1013 passed / 0 failed；Windows 真机验收 + 6k 内存复测见 `artifacts/accept-w1/REPORT.md`（4K 单张峰值按 B 口径：watcher 原始 DIB 拷贝 ~31.6 MiB + 解码 RGBA ~31.6 MiB ≈ 63 MiB，可接受；~31.5 MiB 为剪贴板 HGLOBAL 映射，换剪贴板即回落、非 pipit 分配，不计预算）；5K/8K 拒收并提示「图片过大，未记录」；退出后 `clipboard-images/` 为空。
- W2（分支 HEAD `9073dcc` = `e8f92d1` + 补充测试，合入 main `92f07fc`，7 文件 +799/−53，无 `Cargo.toml`/`Cargo.lock` 改动）：`fmt` / `clippy -D warnings` / `cargo test --workspace --locked` → 1046 passed / 0 failed / 2 ignored（`pipit-platform-macos` 33 passed）；`aarch64-apple-darwin` 交叉 check + clippy 在 `pipit-platform-macos`/`pipit-platform`/`pipit-kernel` 上 exit 0；mac CI `macos-package.yml`（run 52465960307，`92f07fc`）：`Check formatting and lints`、`Run tests` 均通过，Swift 经 `swiftc` 编译成功、`Pipit.app` 打包并签名、生成 dmg；仅最后 `hdiutil verify` 因 runner 资源错误（`Resource temporarily unavailable`）失败，属 runner 偶发。合并后 main `964c68f` 的 mac CI 尚未绿（排队中），macOS 真机验收仍为已知边界。
- 已知边界：macOS 真机（复制图片进历史、Enter 贴回、退出清理）未实机验证，Swift 侧仅由 mac CI 编译；`-p pipit` 的 aarch64 交叉 check 受 slint skia 限制未跑。
- 缺陷 A（剪贴板页选中项预览区不渲染，`gtask_8eba540c1e`）：修复分支 `fix/clipboard-preview` @ `9592200`（只改 `crates/ui/ui/launcher.slint` 与 `crates/ui/src/lib.rs` 测试，2 文件 +618/−211），审查 PASS（`gtask_d0b22c34fe`），合入 main `964c68f`；`9592200` 上 `cargo test --workspace --locked` 1043 passed / 0 failed / 2 ignored（`pipit-ui` 70 passed）、`cargo clippy --target aarch64-apple-darwin -p pipit-ui -p pipit-platform -p pipit-kernel --all-targets --locked -- -D warnings` exit 0；合并后 `964c68f` 上 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings` exit 0、`cargo test --workspace --locked` **1048 passed / 0 failed / 2 ignored**。

## ADR-0062：发布资产精简为仅安装文件并暂时停用应用内自动更新

**状态：** 已接受（2026-12-28，v0.12.0 发布前；用户要求发布页只保留 Windows 与 macOS 安装程序 + GitHub 源码压缩包）。

**背景：** 用户偏好发布页尽量精简：仅提供 Windows 安装程序（`Pipit-<tag>-windows-x64-Setup.exe`）、macOS 磁盘映像（`Pipit-<tag>-macOS-arm64.dmg`）与 GitHub 自动生成的源码 zip/tar.gz。v0.12.0 原计划的 Windows 便携 zip、`update-manifest.txt`、`SHA256SUMS.txt`、macOS zip、`Pipit.app` 归档、单独二进制与 `*.pipitpkg` 都不再上传。应用内自动更新（ADR-0056/0057）依赖发布页的 `update-manifest.txt` 与便携 zip 整包；移到 `releases/latest/download/update-manifest.txt` 会在 404 时失败，不能静默保留一个必然失败的更新入口。

**实现：** `.github/workflows/release.yml` 的 Windows 任务只构建并上传 `Setup.exe`（仍用暂存目录构建安装程序并执行静默安装/卸载与首启插件验证）；`macos-package.yml` 仍构建/校验 DMG 但只上传 `.dmg`；`publish-release` 只要求并上传两个安装文件，发布说明仅保留 `{{TAG}}`、`{{SETUP_SHA256}}`、`{{MACOS_DMG_SHA256}}` 三个占位符，并校验无残留 `{{`，不再生成/校验 `update-manifest.txt` 与 `SHA256SUMS.txt`。自动更新核心代码与测试保留，但新增 `crates/kernel/src/update.rs::UPDATE_ASSETS_PUBLISHED = false` 与 `updates_enabled()`：`UpdatePhase::initial()` 返回 `Unsupported`，关于页显示「自动更新暂不可用，请到 GitHub Releases 下载安装程序」并禁用按钮，启动自动检查、启动应用暂存更新、GUI 安装/重启与 `pipit update check|install`（应用层）均走该门控；需要更新时手动下载安装程序/磁盘映像。`UPDATE_ASSETS_PUBLISHED` 改回 `true` 并恢复发布 `update-manifest.txt` 与便携 zip 即可重新启用更新器。

**验证：** 工作流 YAML 用 `python -c yaml.safe_load` 校验、内嵌 bash 用 `bash -n` 校验；`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` 通过，更新单一 UI 状态测试同步为新文案。未重新启用自动更新，也未在本机运行完整发布工作流。

## ADR-0061：启动应用/文件索引的有界短 TTL 本地缓存

**状态：** 已接受（2026-12-28；Windows 本机编译与单元测试通过，真实 GUI 首屏观感待人工验证）。

**背景：** 每次启动都会在后台线程执行 `scan_installed_apps(2_000)` 与 `scan_common_files(3_000)`（`apps/launcher/src/main.rs`），扫描完成前应用/文件结果为空；但把扫描结果无限期或无上限地落盘会引入过期数据、体积膨胀和隐私风险。

**实现：** 新增 `pipit-platform-api::index_cache`（无新依赖、无 serde，手动版本化 TSV；仅保存启动器已展示的应用/文件的 key/name/path/group/is_directory，不保存文件内容或设置）。缓存目录为 `<cache_dir>/index/`（`apps.tsv`、`files.tsv`）。格式：`PIPIT-INDEX-CACHE\t1` 魔数+格式版本、kind、created_at、key、count 头行，字段以 `\` 转义 `\t`/`\n`/`\r`/`\\`；解析严格校验头行、条目数（上限 apps 4,096 / files 8,192）、字段与记录结构。TTL：应用 12 小时（`APPS_TTL`），文件 6 小时（`FILES_TTL`），均满足 ≤24h；硬上限：应用 256 KiB、文件 512 KiB、缓存目录总计 768 KiB，超限时截断尾部条目；每次写入清掉目录内未知/残留临时文件，加载到过期、版本不符、key 不符、损坏或超限文件时静默删除并返回 `None`，调用方回退到全新扫描。失效键 `invalidation_key` 为 FNV-1a 64 位哈希，覆盖 key 模式版本、用户 home 目录、排序去重后的扫描根与扫描上限（而非仅 mtime）。写入用同目录 `.tmp-*` 新建文件 + `sync_all` + rename（失败时删目标重试），读前校验普通文件且 `len <= cap` 并限量读取。启动器在 `pipit-file-index` 后台线程先读取缓存并上报（缓存命中项不带图标，避免阻塞首屏），再执行真实扫描；扫描结果非空时写回缓存（不放空结果覆盖旧缓存），fresh 结果经 `FilesReady` 替换目录；`on_files_ready` 按文件 id 去重，防止缓存与 fresh 同批到达时出现重复文件项。缓存缺失/损坏时行为与原先一致。

**验证：** `pipit-platform-api` 新增 8 项单元测试覆盖往返与尺寸上限、字段转义、TTL 过期与删除、版本不符、key 不符与损坏/截断/超限文件回退、超限截断、残留文件清理、失效键敏感性；`pipit` 新增 1 项缓存条目到 UI 命中映射测试。`cargo clippy -p pipit -p pipit-platform-api -p pipit-platform --all-targets --locked -- -D warnings` 通过；`cargo test -p pipit -p pipit-platform-api -p pipit-platform --locked`：pipit 26 passed / 0 failed / 1 ignored、platform 3 passed、platform-api 11 passed（含新增 8 项）。未实测真实启动首屏耗时收益；预期收益为二次启动时应用/文件结果在扫描完成前立即可搜索，磁盘占用与解析开销均被 ≤768 KiB 上限约束。

## ADR-0060：macOS 单实例交接、应用激活/重开恢复与热键失败兜底（v0.12.0）

**状态：** 已接受（2026-12-28，macOS 实验版修复；仅在 Windows 主机完成编译/单元测试与 `aarch64-apple-darwin` 交叉检查，真机行为待验证）。

**背景：** macOS 版运行一次后窗口被 Esc、关闭按钮、失焦自动隐藏或 `--hidden` 开机自启隐藏，就无法再次唤出：`crates/platform-macos/src/instance.rs` 的单实例守卫是永远返回 Primary 的占位实现；Finder/LaunchServices 二次打开 `.app` 不会启动新进程，只会发送 reopen，但 winit 0.30.13 的 macOS delegate 不实现 `applicationShouldHandleReopen`；全局热键注册失败时 `--hidden` 启动会一直隐藏且无其他入口；关闭窗口走 `CloseRequestResponse::HideWindow`，只能靠托盘退出。**实现：** `pipit_platform_macos::instance` 在 `std::env::temp_dir()` 下建立每用户 Unix 域套接字（路径超过 100 字节时回退到 `/tmp/pipit-launcher-<fnv64(home)>.sock`）；绑定失败时先探测 connect，成功即返回 `AlreadyRunning`（由调用方显式发送 `show\n`），失败且文件确实是 socket 时删除陈旧套接字并重试，最多 3 次。监听线程从每次连接最多读取 64 字节（500ms 读超时），仅接受 `show` / `show\n` / `show\r\n`，回调用 `catch_unwind` 包裹；Drop 时置 stop、自连唤醒 `accept`、join 线程并删除套接字。非 Unix 目标保持原占位实现，Windows 路径未改动。`pipit_platform_macos::activation` + `Desktop.swift` 安装 `NSApplication.didBecomeActiveNotification` 观察者和 `kAEReopenApplication` Apple Event 处理器，把 Dock 点击、`open -a`/reopen 转成回调；回调经 `slint::invoke_from_event_loop` 投递 UI 线程。`LauncherWindow` 新增 `set_tray_tooltip`（`PipitTray` 暴露 `tooltip-text` 属性）与 `LauncherActivationHandle::show_if_hidden()`（新增 `ACTIVATION_SHOW_IF_HIDDEN`，只在窗口隐藏时显示，可见时不做任何切换）。`apps/launcher/src/main.rs` 在 macOS 产品模式持有 `ActivationObserver` 守卫；`--hidden` 启动后延迟 800ms 才启用激活回调，避免忽略首次登录激活却误弹窗口。全局热键注册失败时记录 `hotkey_warning`、设置托盘提示 `Pipit · 热键不可用 · 仅窗口模式`，macOS 的 `--hidden` 启动改为直接 `show_and_focus()`，状态栏不再被“启动中”覆盖。`pipit-platform` 的 `Capability::SingleInstance` 在 macOS 返回 `Available`。Carbon 热键回调、快捷键录制回调、剪贴板 Swift 回调、激活回调、实例监听回调和启动器的 `pipit-file-index` 后台线程均加 `catch_unwind`；注意 release profile 仍为 `panic = "abort"`（未改动以免改变 Windows 发布语义），在 abort 下这些守卫不会生效，若要真正防止后台线程 panic 终止进程，需要在 macOS 发布构建启用 unwind。

**验证：** `cargo test -p pipit-platform-macos -p pipit-platform --locked`：platform-macos 16 passed / 0 failed（新增 3 项纯逻辑/路径测试，Unix 套接字往返测试在 macOS CI 运行），platform 3 passed / 0 failed；`cargo test -p pipit-ui --locked`：61 passed / 0 failed（新增 `show_if_hidden_activation_reveals_hidden_window_without_toggling_visible`）；`cargo check --target aarch64-apple-darwin -p pipit-platform-macos -p pipit-platform -p pipit-ui -p pipit --all-targets --locked` 通过；Windows 上运行的纯逻辑测试不覆盖 Unix 套接字实现和 Swift/AppKit 注解器。真机仍需验证：Dock 点击/重新打开 `.app` 唤出、终端二次启动交接、`--hidden` + 热键失败弹出窗口、托盘提示文本、以及真实 macOS 编译 Swift 桥。

## ADR-0059：macOS 发布新增 DMG 磁盘映像（v0.12.0）

**状态：** 已接受（2026-12-28，v0.12.0 发布前；补充 ADR-0057 的发布资产清单，其余发布约定继续沿用）。

**背景：** 用户反馈 macOS 只发布 `Pipit-<tag>-macOS-arm64.zip`，需要先解压再手动把 `Pipit.app` 拖进「应用程序」，不符合 macOS 常见的 DMG 安装习惯；构建机为 macOS runner，系统自带 `hdiutil`，无需引入第三方打包工具。原有 zip 仍被本地自动化测试、便携解压与排障使用，不能移除。

**决策：**

- **DMG 生成：** `tools/build-macos.sh` 在完成 `Pipit.app` 的 ad hoc 签名（`codesign -f -s -`）之后，创建临时目录 `$stage/dmg`，放入已签名的 `Pipit.app` 与指向 `/Applications` 的符号链接，再执行 `hdiutil create -volname Pipit -srcfolder "$dmg_root" -ov -format UDZO "$stage/Pipit-$label-macOS-$arch.dmg"`，并用 `hdiutil verify` 自检；`$label` 仍由 `PIPIT_PACKAGE_LABEL` 覆盖（默认 `v<version>`，正式发布即 `Pipit-<tag>-macOS-arm64.dmg`）。镜像内只含 `Pipit.app` 与 `Applications` 链接（四个首方插件仍随包位于 `Contents/Resources/plugin-packages/`）；原有 `Pipit-<label>-macOS-arm64.zip` 保持不变，仍含 `Pipit.app`、顶层 `plugin-packages/` 与文档。
- **校验和与工作流：** `dist/` 内的 `SHA256SUMS.txt` 加入 DMG 行；`macos-package.yml` 新增只读挂载验证（`hdiutil verify`、`hdiutil attach -readonly -nobrowse -noautoopen -mountpoint <临时目录>`、检查 `Pipit.app` 可执行文件与 `/Applications` 符号链接、`codesign --verify --deep --strict`、失败时清理挂载），`SHA256SUMS-macOS-arm64.txt` 同时覆盖 DMG 与 zip，上传 artifact 路径加入 `dist/Pipit-*-macOS-arm64.dmg`。该文件仍只在 macOS 作业内部校验，不作为发布资产上传。
- **发布传递：** `release.yml` 的 `publish-release` 把 `Pipit-<tag>-macOS-arm64.dmg` 加入必需资产检查、`SHA256SUMS.txt` 生成与自检（`SHA256SUMS.txt` 变为 5 行：Windows 安装程序、Windows 便携 zip、macOS DMG、macOS zip、`update-manifest.txt`）、期望资产列表与 `gh release upload`；正式发布资产变为 6 个。发布说明新增占位符 `{{MACOS_DMG_SHA256}}`，`docs/release-notes/v0.12.0.md` 同步加入 DMG 安装说明、校验表与 6 个资产的描述。
- **签名与自动更新不变：** DMG 内的 `Pipit.app` 仍为 ad hoc 临时签名、未公证，Gatekeeper 首次打开提示与手动更新方式同 zip；macOS 仍不参与自动更新，`update-manifest.txt` 与更新器只描述 Windows 安装文件。

**原因：** DMG 是 macOS 用户熟悉的「打开镜像 → 拖入应用程序」安装路径，`hdiutil` 随系统提供，不增加依赖、不改变应用包内容与签名方式；同时保留 zip 可避免破坏本地脚本与已有说明。

**后果：** 正式发布资产从 5 个增加到 6 个，`SHA256SUMS.txt` 从 4 行增加到 5 行，发布说明占位符从 5 个增加到 6 个；macOS 构建时间增加一次 `hdiutil create`/`verify`/挂载检查（预计秒级）；DMG 与 zip 的 `Pipit.app` 相同，两份发布体积约为原 zip 的两倍（存储与下载页体积增加），但用户只需下载其一。本机未在 macOS 上实际执行 `hdiutil` 与挂载/签名验证，需由 macOS CI 或真机确认；`README.md` 等用户文档的 macOS 下载说明需在后续发布收口时同步。

## ADR-0058：Agent 会话插件的打开目标检测、按 Agent 配置与回退

**状态：** 已接受（2026-12-28，分支 `legion/echo`，尚未合入 `main`；`agent-sessions` 升至 0.3.0，仍为 `PIPIT-PLUGIN-V3`）。

**背景：** `agent-sessions` 已有按 Agent 独立的 `*_mode`（`terminal`/`ide`/`desktop`）与程序名设置，但缺少“本机到底装了什么”的检测：终端模式在 Windows 上要求 `wt.exe`，未安装时直接失败；在 macOS 上只要找到同名 `.app` 应用包也会被当作终端命令交给 `open -a`；IDE 程序固定在 `code`；用户只有在点击后看到一句启动失败，无法知道是缺少 CLI、缺少 IDE 还是缺少终端。按用户需求，需要让用户按 Agent 配置在终端或 IDE 打开，检测实际已安装的目标，在首选目标缺失时干净回退或给出明确提示，并把检测结果展示给用户，同时不破坏现有 manifest/RPC/SDK 契约。

**决策：**

- **检测放在 native worker 内（可信本机代码）：** `plugins/first-party/agent-sessions/src/detect.rs` 通过 `SystemProbe` 抽象（环境变量 + 路径存在性）实现纯函数检测，Windows 与 macOS 规则可在任意宿主上单测。Windows 先按 `PATH` + `PATHEXT` 解析，再检查已知安装位置（`%LOCALAPPDATA%\Programs`、`Microsoft\WindowsApps`、VS Code/Cursor 安装目录、`%PROGRAMFILES%`、`%SYSTEMROOT%`、`%APPDATA%\npm`、`%USERPROFILE%` 的 `.local/bin`、`.opencode/bin`、`.bun/bin`、`.cargo/bin`、`.claude/local`），上限 64 个候选。macOS 按 `PATH` 绝对路径 + `/opt/homebrew/bin`、`/usr/local/bin`、`/usr/bin` 等固定目录 + `$HOME` 的 `.local/bin`、`.cargo/bin`、`bin`、`.bun/bin`、`.opencode/bin`、`.claude/local`；终端检测要求 `/System/Applications/Utilities/Terminal.app` 等位置的 `Contents/Info.plist`；IDE/桌面端按 `/Applications` 与 `~/Applications` 的已知 `.app` 包解析。检测与宿主解析规则保持一致：`crates/kernel/src/plugin_runtime.rs` 的 `known_windows_program_candidates_with` 镜像同一组 Windows 候选，`crates/platform-macos/src/plugin_launch.rs` 增加同样的 home bin 目录与只解析 CLI 的 `resolve_cli_program_in`。
- **配置保持向后兼容：** 保留每个 Agent 的 `*_mode`（默认仍 `terminal`）、`*_program`、`*_desktop_program` 键与默认值；`ide_program` 由自由文本改为 `select`，选项 `auto, code, cursor`，默认 `auto`（先检测到的 IDE，VS Code 优先于 Cursor）。旧的显式值（含历史自定义程序名）仍按显式程序解析；未知 `*_mode` 值按 `terminal` 处理。不新增 manifest/RPC/SDK 字段，不改变 RPC v3/v4 与 SDK v4 契约。
- **首选目标 + 回退顺序：** 每个 Agent 解析出一个打开目标：`terminal`（要求已检测到终端且已检测到该 Agent CLI）→ 失败时依次尝试 `ide` → `desktop`；`ide`（`auto` 取检测到的第一个 IDE；显式 IDE 未安装时改用另一个已检测到的 IDE 并记录原因）→ 失败时依次尝试 `terminal` → `desktop`；`desktop` → 失败时依次尝试 `terminal` → `ide`。全部不可用时状态为「未检测到打开目标」，消息列出已检测到的终端/IDE/桌面端并提示检查 `<agent>_mode` 与 `ide_program`。回退会在操作状态文本、副标题（`（回退）`）与详情提示中说明原因；桌面端仍不宣称锚定会话，IDE 模式仍不保证定位到具体会话。
- **检测结果展示：** 查询结果的副标题加入当前解析出的目标提示（如 `终端`、`IDE · VS Code`、`桌面端 · Codex`，回退时加 `（回退）`）；前 `MAX_DETAIL_ITEMS_PER_QUERY`（16）条结果附带 `DynamicDetail`，列出「打开方式」「已检测终端」「已检测 IDE」「Agent CLI（已安装/未检测到）」「配置（<agent>_mode 与 ide_program）」以及回退/不可用提示（`Warning`/`Error`），全部按 SDK 字节上限截断，整体通过 `validate_query_items`。配置与检测结果在 worker 内缓存 30 秒（`PROFILE_TTL`），执行动作时强制刷新；保存插件设置会卸载 worker，因此修改立即生效。
- **Windows 终端回退：** 宿主 `launch_plugin_terminal` 不再硬编码 `wt.exe`，按 Windows Terminal（`wt`）→ PowerShell 7（`pwsh`）→ Windows PowerShell（`powershell`）→ `cmd` 顺序选择第一个可用终端。`wt` 继续用 `-d <cwd> -- <program> <args>`；PowerShell 以 `-NoLogo -NoExit -NoProfile` 启动并在工作目录中执行（`.ps1` 走 `-ExecutionPolicy Bypass -File`，其他用 `-Command "& '<exe>' '<args>'..."` 并对单引号转义、拒绝控制字符与弯引号）；`cmd` 以 `/D /S /K` 加外层引号后的命令行启动；都不可用时返回「未找到可用的终端程序（需要 Windows Terminal、PowerShell 或 cmd）」。macOS 终端选择由宿主 `pipit-platform-macos` 的纯逻辑 `terminal` 模块统一完成：`PIPIT_TERMINAL`（终端名 `Terminal`/`iTerm`/`Warp`/`WezTerm`/`Ghostty` 或绝对 `.app` 路径）优先于自动检测；打开目录按 iTerm → Warp → WezTerm → Ghostty → Terminal.app 顺序取第一个已安装（`/Applications`、`~/Applications`，Terminal.app 另查系统 Utilities 目录，要求 `Contents/Info.plist`），都没有时返回错误；命令执行按 iTerm → Ghostty → WezTerm → Terminal.app 顺序选择：Terminal.app/iTerm 走 AppleScript（`do script`/`write text`），Ghostty/WezTerm 通过各自 argv 在新窗口执行恢复命令（`open -na Ghostty.app --args [--working-directory=<cwd>] -e <program> <args…>` 与 `WezTerm.app/Contents/MacOS/wezterm start [--cwd <cwd>] -- <program> <args…>`），Warp 仅目录型、命令模式明确报错，`PIPIT_TERMINAL` 未安装或不支持命令时明确报错而不静默回退。agent-sessions 的 macOS 检测同步使用同一集合、同一顺序与同一判断规则（iTerm.app → Ghostty.app → WezTerm.app → Terminal.app，命中条件为目录存在且 `Contents/Info.plist` 是文件），`PIPIT_TERMINAL` 已安装且可执行命令时作为当前终端标签，否则按同序取首个已安装（Warp 仅目录型不参与命令选择）。宿主的 Mac 终端启动与插件 CLI 检测均拒绝把 `.app` 包当作 CLI（返回「仅找到应用包，终端模式需要 PATH 中的命令行程序」）。`open_in_terminal` 不再硬编码 `Terminal.app`。
- **`.cmd`/`.bat` 引号修复：** `build_process_invocation` 生成 `cmd.exe /D /S /C` 的原始命令行改为外层再包一对引号（`""C:\path\app.cmd" "arg""`）。实测 `cmd /S /C "script" "arg"` 会吞掉脚本输出，外层加引号后恢复；这同时修复 npm 全局安装的 `codex.cmd`/`claude.cmd`/`opencode.cmd` 启动。

**原因：** 插件是 native worker，本机路径检测无需新的宿主能力或 RPC 字段；纯 `SystemProbe` 让 Windows 与 macOS 规则都能在单测覆盖。保留原有设置键与默认值避免破坏已有用户配置；`auto` 默认让未改设置的用户自动使用已安装的 IDE。宿主侧回退让没有 Windows Terminal 的机器也能在终端打开会话，`.cmd` 引号修复解决了 npm CLI 在 Windows 上实际无法启动的问题。

**后果：** 用户按 Agent 在 `codex_mode`/`claude_mode`/`opencode_mode` 选择 `terminal`/`ide`/`desktop`，在 `ide_program` 选择 `auto`/`code`/`cursor`；打开失败时状态栏、结果副标题与详情会说明已检测到的目标和缺失项。旧的自定义 `ide_program` 值仍可用但不再出现在设置下拉选项中。Windows 上未安装 `wt` 时会打开 PowerShell 或 cmd 窗口；macOS 真正的终端与 `.app` 启动路径以及 Windows 实际拉起终端窗口的行为仍需在对应真机验证（本分支只在 Windows 上完成单元测试与编译验证）。

## ADR-0057：Inno Setup 每用户 Windows 安装包、精简发布资产与更新清单 v2（v0.12.0）

**状态：** 已接受（2026-12-27，v0.12.0 开发中；取代 ADR-0056 的发布资产布局与更新清单 v1，ADR-0056 的更新来源、校验、暂存回滚与信任边界继续沿用）。

**背景：** v0.11.0 的 Windows 发布把 `pipit.exe`、`pipit-plugin-host.exe` 与五个 `.pipitpkg` 作为单独资产平铺在 Release 页，普通用户需要先找对压缩包再手动解压，没有开始菜单快捷方式、卸载入口与安装向导；更新清单 v1 按文件逐个列出并作为独立资产下载，发布页资产过多（10–12 个），与常规 Windows 软件的安装/卸载体验不一致。v0.12.0 需要在不改变本地优先原则、不引入服务端与代码签名的前提下，提供普通 Windows 安装程序，并让发布资产与自动更新围绕 zip 包组织。

**决策：**

- **Windows 安装程序（Inno Setup 6.7.4）：** 使用 Inno Setup 6.7.4 生成 `dist\Pipit-<tag>-windows-x64-Setup.exe`（`installer/pipit.iss` + `tools/build-installer.ps1 -Tag <tag>`，只接受严格 `^v[0-9]+\.[0-9]+\.[0-9]+$` 的 tag）；`PrivilegesRequired=lowest` 按当前用户安装（per-user，不需要管理员权限），`ArchitecturesAllowed=x64compatible`、`MinVersion=10.0.22000`；默认安装目录 `%LOCALAPPDATA%\Programs\Pipit`，创建开始菜单快捷方式，可在向导中勾选桌面快捷方式与「启动 Pipit」（安装后运行）；安装前结束运行中的 `pipit.exe` 与 `pipit-plugin-host.exe`。安装源是发布工作流暂存的同一目录 `dist/Pipit-<tag>-windows-x64/`。
- **开机自启：** 向导任务 `autostart` 默认勾选，写入当前用户 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 值 `Pipit` = `"<安装目录>\pipit.exe" --hidden`（登录后在后台隐藏待命）；取消勾选时不写该值（安装脚本先清除旧值），安装后也可在「设置 → 常规」的「开机自动启动」开关（写同一 Run 值）；卸载时移除该值，并删除旧版 `tools/install.ps1` 遗留的启动文件夹快捷方式 `{userstartup}\Pipit.lnk`。
- **安装语言与卸载：** 向导使用随仓库附带、未改动的 Inno Setup 6.7.4 简体中文消息文件 `installer/ChineseSimplified.isl`；卸载通过 Windows「设置 → 应用」或安装目录中的 `unins000.exe` 完成，卸载前结束运行中的 `pipit.exe` 与 `pipit-plugin-host.exe`；卸载只删除程序、快捷方式、自启项与更新器 `.old`/`.new` 残留，不删除 `%LOCALAPPDATA%\Pipit` 下的用户数据（设置、常用度、插件数据、剪贴板等）。发布工作流用静默安装/卸载验证安装布局、开始菜单快捷方式、默认自启值与取消勾选、`--version` 以及 `%LOCALAPPDATA%\Pipit` 数据保留。
- **签名：** 发布者当前未做代码签名（Windows 未 Authenticode 签名），首次运行安装程序会触发 SmartScreen 提示，用户选择「仍要运行」；信任边界与 ADR-0056 相同（仅 GitHub + HTTPS）。
- **便携版保留：** `Pipit-<tag>-windows-x64.zip`（由 `dist/Pipit-<tag>-windows-x64/` 压缩得到，归档内顶层目录为 `Pipit-<tag>-windows-x64/`；解压后运行 `pipit.exe`，内含 `pipit-plugin-host.exe`、`plugin-packages/` 下五个 `.pipitpkg`、README、第三方声明、`LICENSES/` 与插件文档）继续发布，同时是自动更新下载的整包，供便携用户与本仓库本地自动化测试使用。
- **发布资产精简为 5 个：** 每次正式发布只上传（并由 `publish-release` 作业校验存在）5 个资产：`Pipit-<tag>-windows-x64-Setup.exe`、`Pipit-<tag>-windows-x64.zip`、`Pipit-<tag>-macOS-arm64.zip`、`SHA256SUMS.txt` 与 `update-manifest.txt`。不再上传单独的 `pipit.exe`、`pipit-plugin-host.exe`、`*.pipitpkg`，也不再发布 `SHA256SUMS-macOS-arm64.txt`（macOS 作业仍在内部生成它并 `sha256sum --check --strict` 校验，只是不上传）。`SHA256SUMS.txt` 恰好 4 行（`<sha256>  <文件名>`），依次覆盖 `Pipit-<tag>-windows-x64-Setup.exe`、`Pipit-<tag>-windows-x64.zip`、`Pipit-<tag>-macOS-arm64.zip` 与 `update-manifest.txt`，上传前用 `sha256sum --check --strict` 自检。仓库里的 `tools/install.ps1` / `tools/uninstall.ps1` 仅保留为本地开发与自动化测试脚本，不是用户安装途径。`release.yml` 由 `v*` tag 推送或 `workflow_dispatch` 的 `tag` 输入触发；`publish-release` 作业与 `tools/build-installer.ps1` 都要求 tag 匹配严格 SemVer `^v[0-9]+\.[0-9]+\.[0-9]+$`（拒绝预发布后缀、构建元数据或缺少 `v` 前缀），发布说明路径为 `docs/release-notes/<tag>.md`，模板只使用 5 个占位符 `{{TAG}}`、`{{SETUP_SHA256}}`、`{{ZIP_SHA256}}`、`{{MACOS_ZIP_SHA256}}`、`{{MANIFEST_SHA256}}`，由发布作业按实际文件哈希替换，替换后仍含 `{{` 即失败；Windows 作业从固定 URL 安装 Inno Setup 6.7.4 并校验安装器 SHA-256（`a549929319f9120716677c685535ca4671e4b937b5fdc87e2585f32d8eb30e8c`）。
- **更新清单 v2（取代 v1）：** `update-manifest.txt` 使用新头 `pipit-update-manifest v2`（UTF-8、LF、无 BOM），记录 `version`、`tag`、一条整包记录（便携 zip 的发布资产名、SHA-256 与字节数）以及 7 条文件记录（`pipit.exe`、`pipit-plugin-host.exe` 与 `plugin-packages/com.pipit.{agent-sessions,developer-tools,ide-projects,system-tools,translate}.pipitpkg`，各带 SHA-256 与字节数）。精确线格式：

  ```text
  pipit-update-manifest v2
  version=<不带前导 v 的版本，如 0.12.0>
  tag=<带 v 的 tag，如 v0.12.0>
  bundle=<便携 zip 的发布资产名，如 Pipit-v0.12.0-windows-x64.zip> sha256=<64 位小写十六进制> size=<字节数>
  file=<安装内相对路径> sha256=<64 位小写十六进制> size=<字节数>
  ...（共 7 条 file= 记录）
  ```

  上述代码块就是发布工作流写出、也是客户端 `UpdateManifest::format` 输出的精确线格式：每行字段以单个空格分隔，`bundle=` 的值直接是便携 zip 资产名（没有 `asset=` 字段），工作流固定按 `version=`、`tag=`、1 条 `bundle=`、7 条 `file=` 的顺序生成；7 条 `file=` 依次为 `pipit.exe`、`pipit-plugin-host.exe`、`plugin-packages/com.pipit.agent-sessions.pipitpkg`、`plugin-packages/com.pipit.developer-tools.pipitpkg`、`plugin-packages/com.pipit.ide-projects.pipitpkg`、`plugin-packages/com.pipit.system-tools.pipitpkg`、`plugin-packages/com.pipit.translate.pipitpkg`（`publish-release` 作业用 Python 逐行核对头、`version=`、`tag=`、`bundle=` 与 zip 实际 SHA-256/字节数是否一致，并从 zip 的 `Pipit-<tag>-windows-x64/<路径>` 解出这 7 个文件比对哈希与大小）。客户端解析器允许每行内字段任意顺序以及 `version`/`tag`/`bundle` 行任意先后，但拒绝未知字段、重复字段、空行、CR、BOM、非 64 位小写 SHA-256、大小为 0 或超限、路径含 `\`/绝对路径/`..`/Windows 保留名、大小写不敏感重复路径以及保留名 `.pipit-update-staging`；要求恰好一条 `bundle=`、至少 1 条且最多 32 条 `file=`、必须包含 `pipit.exe`，清单总大小 ≤64 KiB；`version` 为点分十进制且 ≤32 字节，`tag` ≤64 字节（仅 `[A-Za-z0-9._-]`，不能以 `.` 开头或结尾，也不能含 `..`），`bundle` 资产名 ≤128 字节（仅 `[A-Za-z0-9._-]`），文件路径 ≤256 字节且 ≤8 层，单文件大小 1..=64 MiB，整包大小 1..=64 MiB。v0.12.0 客户端**只理解 v2**，不再接受 v1；v0.11.0 客户端读到 v2 清单会报 `更新清单格式错误：清单头无效`。
- **整包下载、按文件替换：** 检查更新从 `releases/latest/download/update-manifest.txt` 获取清单，按现有版本比较判断是否有更新，并对本地 7 个文件逐个比较大小与 SHA-256，只把缺失或不同的文件列入待替换计划（哈希一致的文件跳过；没有待替换文件时 `total_bytes` 为 0，`pipit update check` 报告仅版本号变化）。下载与暂存要求至少 1 个待替换文件：以 HTTP GET 跟随重定向（最多 5 次、15 秒超时、传输上限 `size + 1024` 字节且 ≤64 MiB）下载 `<release 资产前缀>/<tag>/<bundle 资产名>` 的便携 zip 整包（约 12 MB），要求 HTTP 200、字节数完全等于 `bundle` 的 `size` 且 SHA-256 等于 `bundle` 的 `sha256`；随后用有界 ZIP 读取器（`crates/protocol/src/archive.rs` 的 `read_zip_entries`，仅 stored/deflate、拒绝加密与 ZIP64、校验 CRC-32、校验路径安全与大小写不敏感重名）流式读取整包，要求所有文件条目共用一个顶层目录（如 `Pipit-<tag>-windows-x64/`）并在回调前剥离，条目数（含目录占位）≤128、单条目 ≤64 MiB、解压总量 ≤128 MiB、原始条目名 ≤256 字节；只接受与计划路径完全一致（区分大小写）的条目，逐条校验字节数与 SHA-256 后才写入暂存区 `<数据目录>/update/<version>/`，缺少任一计划文件或任一校验失败即整体失败并删除暂存目录（哈希一致的文件不写入）。只有全部成功后才写入暂存元数据 `.pipit-update-staging`（同一清单线格式，仅列出实际暂存的待替换文件，不要求包含 `pipit.exe`）。替换在「重启以更新」或下次启动时进行：重新校验暂存目录（无额外或缺失文件、大小与 SHA-256 匹配、版本与目录名一致）后才替换，仅替换清单列出的文件（正式清单固定为 7 个），旧文件改名为 `<文件名>.old` 备份，任一步失败按逆序回滚；启动时从 `<数据目录>/update/<version>/` 选择高于当前版本的最新有效暂存目录，校验失败的目录删除后尝试下一个候选，不高于当前版本的旧暂存目录会被清理。成功替换后以及下次检查/启动时清理已知的 `.old`/`.new` 残留（仅 `pipit.exe`、`pipit-plugin-host.exe` 与 `plugin-packages/*.pipitpkg` 的 `.old`/`.new`）。更新器**不得**触碰安装程序管理的 `unins000.*`、卸载程序、快捷方式、自启注册表值与其他文件。
- **一次性手工升级：** v0.11.0 及更早版本的用户无法自动升级到 v0.12.0（旧客户端读到 v2 清单会报 `更新清单格式错误：清单头无效`），需要手动运行一次 `Pipit-v0.12.0-windows-x64-Setup.exe`（或解压便携 zip）；设置与数据仍在 `%LOCALAPPDATA%\Pipit`，不受影响。安装 v0.12.0 后，后续带 v2 清单的版本可正常自动更新。
- **平台范围：** 自动更新仍仅限 Windows x64；macOS 在实现原生 HTTP 前继续只发布 `Pipit-<tag>-macOS-arm64.zip`（校验值并入 `SHA256SUMS.txt`），手动更新。

**原因：** 普通 Windows 用户期望「下载安装程序 → 下一步 → 开始菜单图标 / 卸载入口」，而不是手工管理绿色目录；把发布资产收敛为 5 个能让下载页更清楚、校验清单更简单，并让插件包只存在于 zip 与安装程序内部；更新清单 v2 用一个整包引用加 7 条文件哈希，既保留了「只替换变化文件」的效果（未变的插件包不重写、不逐个下载），又避免了 v1 把每个文件作为独立 Release 资产平铺的问题；保留便携 zip 与「卸载保留用户数据」的规则，使开发测试与便携用户不受影响。

**后果：** 发布页从 10–12 个资产缩减为 5 个；用户首次安装改为 Inno Setup 向导，卸载走系统「设置 → 应用」或 `unins000.exe`；v0.11.0 及更早用户需手动安装一次 v0.12.0 才能恢复自动更新；更新下载量为整个便携 zip（约 12 MB）而非仅变化文件大小，换取更简单的发布结构与校验路径；安装程序本身未签名，SmartScreen 提示仍在；macOS 校验清单并入 `SHA256SUMS.txt`，`SHA256SUMS-macOS-arm64.txt` 不再发布；`unins000.*` 与安装器管理的快捷方式、自启项不在更新器替换范围内。

## ADR-0056：基于 GitHub Releases 的文件级增量自动更新（预计 v0.11.0 首次随版本提供）【已被 ADR-0057 取代】

> **已被 ADR-0057 取代（2026-12-27，v0.12.0）：** 发布资产布局与更新清单 v1 由 ADR-0057 的 Inno Setup 每用户安装包、5 个发布资产与更新清单 v2（下载整包 zip、只替换变化文件）取代；本 ADR 中更新来源为 GitHub Releases、HTTPS 重定向限制、SHA-256/size 校验、暂存后重启替换并保留 `.old` 回滚、信任链仅 GitHub + HTTPS、仅 Windows x64、启动自动检查为可选设置等原则继续沿用。下文保留 v0.11.0 当时的设计记录。

**状态：** 已接受（2026-12-27；发布流水线 `update-manifest.txt` 与本文档在分支 `ci/update-manifest`，更新器核心在并行分支 `feat/auto-update`，均基于 `main` `c1734dc`，尚未合入 `main`）。

**背景：** Pipit v0.10.0 及更早版本没有更新通道：用户只能手工下载新版本压缩包或 `pipit.exe` 覆盖安装。项目没有自有服务器（本地优先、无账号、无遥测、无市场后端），因此需要一种不引入远程依赖、不新增服务端组件的更新方式，同时尽量减小下载量并避免在 Windows 上替换正在运行的可执行文件时损坏安装。Windows 11 x64 是首要目标；macOS 尚无原生 HTTP 实现（网络能力只在 Windows 侧提供），本阶段不支持自动更新。

**决策：**

- **更新来源：** GitHub Releases 是唯一更新来源。发布流水线 `.github/workflows/release.yml` 的 `windows-x64` 作业在打包阶段于 `dist/` 生成新资产 `update-manifest.txt`（与 `SHA256SUMS.txt` 同处），并通过现有上传 artifact / 发布作业发布；`publish-release` 的必需资产校验、期望资产列表与 `gh release upload` 均包含该文件。macOS 作业不改动，不发布 macOS 清单。
- **清单格式（v1）：** UTF-8、LF、无 BOM，首行头 `pipit-update-manifest v1`，随后 `version=<不带前导 v 的 tag>`、`tag=<v 前缀 tag>`，以及每个文件一行 `file=<安装内相对路径> sha256=<小写十六进制> size=<字节数> asset=<GitHub Release 资产名>`。当前包含 `pipit.exe`、`pipit-plugin-host.exe` 与 `plugin-packages/com.pipit.{agent-sessions,developer-tools,ide-projects,system-tools,translate}.pipitpkg` 共 7 个文件；`asset=` 为扁平的发布资产文件名（插件包不带 `plugin-packages/` 前缀）。清单内容直接取自打包后、实际上传的那份文件（同一 `dist/` 路径）的 SHA-256 与大小，不在发布作业中二次计算。
- **获取地址：** 更新器请求 `https://github.com/<owner>/<repo>/releases/latest/download/update-manifest.txt` 发现最新正式版本（GitHub 的 `latest` 不包含草稿与 prerelease）；各文件从 `https://github.com/<owner>/<repo>/releases/download/<tag>/<asset>` 下载。HTTP 重定向仅允许跟随 `https` 且主机为 `github.com` 或 `*.githubusercontent.com` 的目标，最多 5 次；其他协议、主机或超限重定向视为失败。版本比较基于清单 `version` 与当前程序版本，只有更新版本才会下载文件。
- **完整性校验：** 每个下载文件必须同时匹配清单中的 SHA-256 与 `size`（字节数），不匹配或截断即视为失败并中止本次更新，不安装未通过校验的文件。清单本身依赖 HTTPS 与 GitHub 的证书身份，当前不对清单或文件做独立签名。
- **文件级增量更新（非二进制 diff）：** 比较清单中每个文件与本地同名文件的 SHA-256，仅下载本地缺失或哈希不同的文件；哈希一致的文件复用本地文件。这是文件粒度增量，不实现二进制 delta / bsdiff 补丁；未改变的文件（例如版本号未变的插件包）不会重新下载。
- **暂存与重启应用：** 下载并校验通过的文件先暂存在应用数据目录下的暂存区（staging），不在运行中直接覆盖安装目录；更新在重启时应用：把正在运行的 `pipit.exe` 重命名为 `.old`，替换为新文件，再按清单放置 `pipit-plugin-host.exe` 与插件包；任一步骤失败时回滚已替换项并恢复 `.old`，不留下半更新状态。
- **信任边界：** 信任链仅由「GitHub + HTTPS」构成，当前没有任何代码签名（Windows 未 Authenticode 签名，macOS 为 ad hoc 且不参与自动更新）。因此 GitHub 账号或仓库写权限被攻破时仍可向用户分发任意可执行文件；这是已记录的局限，后续引入代码签名后再把签名验证纳入更新校验。
- **本地优先与开关：** 启动时自动检查更新是用户设置，可关闭；关闭时不发起更新请求。核心功能离线可用，不依赖更新服务（local-first 保持不变）。
- **平台范围：** 仅 Windows x64；macOS 在拥有原生 HTTP 实现前不支持自动更新。
- **版本起点：** v0.10.0 及更早的 Release 没有 `update-manifest.txt` 资产；首个包含更新器的版本（v0.11.0）无法从 v0.10.0 自动更新，需要一次手工安装，之后版本之间通过上述清单更新。

**原因：** 复用现有 GitHub Releases 发布流程即可在不新增服务端组件的前提下分发更新；清单与发布资产同源生成可避免清单与实际上传文件不一致；按文件哈希增量可在仅宿主二进制变化时跳过未变的首方插件包；在重启时替换并保留 `.old` 回滚可避免 Windows 上替换运行中可执行文件的失败与半更新状态。

**后果：** 发布工作流每次 Windows 发布都会多出一个 `update-manifest.txt` 资产（`SHA256SUMS.txt` 仍保留，二者并不互替：前者供更新器，后者供人工校验）；v0.10.0 用户升级到 v0.11.0 需要一次手工安装；在引入代码签名前，信任完全依赖 GitHub 与 HTTPS；macOS 用户在实现原生 HTTP 前维持手工更新；发布工作流的清单生成只有在下一次通过 tag 触发的 `Release package` 运行中才会被真正执行验证（本分支未在本地运行工作流）。

## ADR-0055：修订 ADR-0053/0054 的第二批评审发现（随附升级、迁移时机、inline 门限、设置只读保护）

**状态：** 已实现（2026-12-27，分支 `fix/review-findings-2`，基于 `main` `09ba1d2`，尚未合入 `main`）。

**背景：** 第一轮修复后的独立评审发现：首方清单仍为 0.1.0 且同步按版本相等即保留，旧 V3 0.1.0 字节（无 `inline = true`）永不更新，字节来源校验使 `bundled=false`，全局内联计算/换算/转换全部消失且无法通过重装恢复；F3 迁移只在 GUI 启动执行，`pipit plugin enable` 先于首次 GUI 启动会被随后的一次性迁移覆盖，且 `state.conf` 缺失/损坏时默认 `legacy_opt_outs_migrated=false`；单个字符的全局查询会命中所有 inline scope 并可能启动最多两个 native worker 30 秒，launcher 后台目录刷新以 `Immediate` 模式绕过 300 ms 防抖；插件缺失时旧开关回退不一致（设置/托盘/启动器互不一致）；设置文件超 `MAX_SETTINGS_BYTES` 或 `schema_version` 超出 256 行解析窗口时未识别未来 schema，下一次保存会覆盖更新版本文件，且若干保存路径丢弃只读错误；另有 `reset_inline` 未取消在途批量查询、过时文档注释与搜索热路径测试缺口。

**决策：**

- **随附包版本与升级：** `developer-tools` 与 `system-tools` 清单及 crate 版本升至 0.2.0（V5，`inline = true` 保留）；`sync_bundled_plugins_in_with_data_and_settings` 对固定随附 ID 在已安装版本 `<` 随附版本，或版本相等但字节不同时替换安装（字节相同的相等版本仍保留）；已安装版本更高仍保留。恢复后字节与随附一致，`bundled=true` 与 inline 信任自动恢复。
- **迁移时机与延迟：** 旧开关迁移并入共享同步流程 `sync_bundled_plugins_in_with_data_and_settings`（接收可选 `&AppSettings`），GUI 启动与 `pipit plugin` 触发同步的子命令共用，并在 `load_plugin_state_in` 返回默认状态（文件缺失/损坏）前执行；目标首方插件尚未安装且存在旧停用意图时不写迁移标记、不记录 disabled，待随附包安装后的同一次/下次同步再迁移；标记一旦写入，用户显式重新启用不会被覆盖。
- **inline 门限与刷新模式：** `update_inline_query` 仅对 `chars().count() >= MIN_INLINE_QUERY_CHARS`（2，与 scoped 动态内容搜索一致）的未锁定全局查询建立 inline 槽位；空/单字符查询清空槽位并取消防抖与在途批量请求。launcher 的后台目录批次（文件/窗口/进程就绪）改用 `refresh_current_view_debounced`，只有真实输入走 `Immediate`，后台刷新走 `Debounced` 并重新布防 300 ms 防抖定时器。
- **插件缺失即停用：** `settings.rs`、`kernel/settings.rs`、`tray_menu.rs` 与 `apps/launcher/src/shell/adapters.rs` 的 `developer_tools_enabled`/`system_tools_enabled` 统一为「已安装且启用」，不再在插件缺失时回退旧 `transforms`/`calculator`/`units`/`system_settings` 设置值；旧设置值仅由一次性迁移消费。
- **设置只读保护：** `parse_for` 先扫描全文 `schema_version`，若大于当前 `SETTINGS_SCHEMA_VERSION` 即返回默认设置并设置 `future_schema_version`（不再受 256 行窗口或大小上限影响），保存继续报错拒绝覆盖；文件超 `MAX_SETTINGS_BYTES` 时设置 `oversized_on_disk` 只读标志，`save()` 拒绝覆盖原文件。`enable_clipboard`/`disable_clipboard` 与卸载主题重置路径将保存错误通过错误状态/反馈呈现，不再静默丢弃。
- **在途取消与搜索测试：** `reset_inline`/`clear_session`/进入工具或空查询路径通过 `PluginServiceHandle::cancel_inline_batches` 清除对应插件的 `latest_batch` 与排队 batch，避免已清空槽位后仍在执行批量查询；新增有界 top-k 搜索对朴素全量参考实现的差分测试（多词、边界并列、降级、`rank_adjust`/`quality_bonus`、短拉丁词、大小写与 Unicode），`pinyin_match_detail` 等价性测试，土耳其/希腊/ẞ/组合附加符号折叠与 2 字节 needle 测试，并为 `*_lower` 辅助函数加入已折叠 `debug_assert`；`SearchText` 折叠改为逐字符 `fold_char`（与索引构造一致）。
- **文档/注释：** 更新 `host.rs` 的 `DefaultHost` 说明、`system-tools/src/catalog/mod.rs` 的过时 `#[path]` 注释与架构文档中的首方版本。

**原因：** 随附升级必须能在字节来源校验下真正更新旧包；迁移必须在任何可写入插件状态的入口执行一次且不丢失旧停用意图；普通小查询不应启动 worker 或绕过防抖；只读设置文件不得被旧版本覆盖；搜索裁剪需可证明与完整排序一致。

**后果：** 升级用户的旧 V3 0.1.0 包被 0.2.0 替换并恢复 inline；单字符全局查询不再触发内联结果（显式前缀命令如 `1+2` 仍可用）；插件缺失时设置/托盘/启动器/目录一致显示停用；未来 schema 与超大设置文件保持只读；`SearchText` 的 Unicode 折叠行为在 `İ`、`Σ` 等字符上与 Rust 字符串级小写略不同但索引与查询一致。未在 macOS 构建/运行，未做真实 GUI 人工验收与性能基准。

## ADR-0054：修订 ADR-0053 inline 首方通道的评审发现（F1–F4）

**状态：** 已实现（2026-12-27，分支 `fix/inline-review-findings`，基于 `main` `ddc80ac`，尚未合入 `main`）。

**背景：** 对 ADR-0053 的独立评审提出四项发现：F1 `InstalledPlugin.bundled` 仅按固定 ID 判定，第三方同 ID 包可能获得 inline 路由；F2 每个 accepted inline scope 都触发整库重搜；F3 旧 `plugin.builtin.{calculator,units,transforms,system_settings}=false` 只在插件缺失时作为回退，升级用户会重新得到已停用的首方插件；F4 inline 分组与 scoped 插件分组共用「插件」标题。

**决策：**

- **F1 随附来源绑定：** `trusted_bundled_packages_in` / `trusted_bundled_packages` 返回随附包 ID → 随附包原始字节；`plugin_packages::load_installed_from` 仅在已安装 `.pipitpkg` 原始字节与随附包逐字节一致时设置 `bundled = true` 与 `bundled_policy`，同 ID 但来源不同的包按普通用户插件处理（`bundled=false`、`bundled_policy=None`、无 inline 信任）。`uninstall_plugin_with_bundled_policy` 同样按字节一致判定随附来源（Required 保护与 Optional 墓碑只作用于真实随附包，伪造同 ID 包可按用户插件卸载）；`trusted_bundled_ids_in` 仍保留给显式安装的 ID 策略校验。信任在每次加载时从文件重新计算，任何覆盖安装都会自动失效。
- **F2 复用本地基线：** 仅 inline 结果到达时，launcher 调用 `refresh_current_view_cached(..., true)` 复用当前查询已计算的 `full_results` 基线，不再重跑热目录搜索；`compute_scoped_view` 对非空查询且本地零命中（`full_results` 为空但 `full_results_query` 匹配）也允许复用。scoped 动态插件结果仍走完整刷新；行顺序与 `selected_key` 保持稳定。
- **F3 旧开关一次性迁移：** 在随附同步流程 `sync_bundled_plugins_in_with_data_and_settings` 末尾调用 `bundled_plugins::migrate_legacy_plugin_opt_outs_in`（GUI 启动与 `pipit plugin` 同步路径共用；后续修订见 ADR-0055）：`transforms`/`calculator`/`units` 任一为 `false` 停用 `com.pipit.developer-tools`，`system_settings=false` 停用 `com.pipit.system-tools`，并在 `state.conf` 写入 `# legacy_opt_outs_migrated` 标记；之后用户在插件中心重新启用不会被再次覆盖。旧回退逻辑已由 ADR-0055 移除：插件缺失即视为停用。
- **F4 分组标题去重：** inline 结果分组标题改为「内联结果」（`INLINE_PLUGIN_GROUP` 仍为 `"内联插件"`），scoped/动态插件分组保持「插件」，两个分组同时出现时不再渲染重复标题。

**原因：** 信任必须绑定随附包字节来源而非可伪造的 ID/清单字段；同一按键多个 inline 响应不应重复整库搜索；旧停用意图需在插件化迁移后保留一次；分类标题需唯一可辨识。

**后果：** `pipit plugin install` 从随附目录之外安装同 ID 更高版本仍被显式安装策略接受，但不再获得 `bundled`/`bundled_policy`/inline 路由，`plugin list` 显示 `bundled=none source=user`；`state.conf` 新增可忽略的注释标记行。新增/更新 kernel 与 CLI 测试覆盖上述四点；未在 macOS 构建/运行验证。

## ADR-0053：可信首方插件参与全局 inline 搜索并退役宿主内置求值/系统设置路径

**状态：** 已实现（2026-12-27，分支 `feat/inline-first-party`，基于 `main` `30dc836`，尚未合入 `main`）。

**背景：** ADR-0052 把计算器、单位换算、开发转换工具的纯源码归位到 `developer-tools`，把系统设置目录归位到 `system-tools`，但为避免 UX 回归仍保留宿主内置路径：`pipit-kernel` 通过 `#[path]` 直接编译两个首方插件源码并在全局搜索内联求值计算/换算/转换、注入系统设置页目录；JSON/Diff 页面由启动器直接使用同一份 `devtools` 源码。首方插件默认启用却只回答自身 scope 的查询，未参与全局 `inline` 搜索；用户选择实现选项 B，要求受信首方插件接管全局内联搜索并退役这些宿主路径，让 kernel 不再编译插件源码。

**决策：**

- **Manifest/protocol V5：** `[scope.<id>] inline = true|false` 可选布尔字段，默认 `false`；仅 V5 清单接受，V1–V4 出现该字段时解析拒绝并提示需要 `PIPIT-PLUGIN-V5`。`PluginScopeSpec.inline` 随 `parse`/`build` 保留；仓库没有 manifest 序列化器，原始 manifest 原样保留。`surfaces = inline` 的既有拒绝规则不变，新字段是独立的 scope 级声明。
- **信任门控：** 仅当插件已启用、`InstalledPlugin.bundled == true`（经 ADR-0054 修订：已安装包字节与随附包逐字节一致）、`runtime` 非声明式且属于固定随附首方 ID（`BUNDLED_PLUGIN_IDS` / `bundled_policy_for` 的 `Some` 结果）时消费 `inline = true`。第三方、未随附用户目录、声明式插件的 `inline = true` 仍可解析/安装，但在目标选择与结果接受阶段被忽略，不能路由全局查询；`author = Pipit` 等 manifest 字段不构成信任依据。缺失 `required` 设置的插件跳过查询且不启动 worker。
- **Kernel inline 通道：** 仅对未锁定、未命中关键词/scope 路由的全局 `all` 查询生效。同步本地结果计算后，`update_inline_query` 经既有 `DynamicQueryRequest` 防抖/缓存/请求 generation 管线为启用的受信首方插件每个 `inline = true` scope 建立槽位并调度；同一查询复用槽位与请求 ID，新查询递增 generation 并清空旧槽位。`accept_and_cache_inline_plugin_query` 仅在当前受信首方插件仍启用且仍声明 inline、槽位 generation 等于当前 inline generation、request ID/插件/raw scope/query 全匹配时接受；过期槽位、旧 generation、错误插件/scope/query 一律拒绝；插件错误清除请求且不写缓存，成功结果写入 `DynamicQueryCache`。最低层限额：最多 64 个 inline slot、每 scope 最多接受 20 条；结果以稳定 ID 生成并合并在本地结果之前（推荐分组位于首个「内联结果」分组标题下，见 ADR-0054），scoped/关键词查询保持原路径。
- **插件运行时批量 lane：** 为同一插件的多个 inline scope 增加 `PluginServiceHandle::query_batch`（每次至多 16 个请求，分配连续 request ID）。`PluginTokens` 让单查询 token 与 batch token 互斥（`latest_batch` / `latest_query`），`LaneMailbox`/`PendingQueryBatch` 跟踪待处理 batch；lane 按序执行批量 scope 并在每个请求前与发出结果前校验 batch token，普通查询、新 batch、卸载/卸载全部、退出取消正在进行的 batch 并丢弃过期事件；卸载转移后旧 batch 不泄漏到新 lane。
- **退役宿主内置路径：** `crates/kernel/src/commands.rs` 移除计算器/单位换算/转换的早期求值与 `Catalog` 路径，移除 `add_system_settings_pages` 及系统设置目录注入；`crates/kernel/src/lib.rs` 删除对 `developer-tools/src/engine` 与 `system-tools/src/catalog` 的 `#[path]` 包含及重导出，kernel 不再编译插件源码。`pipit-kernel` 仍只依赖 5 个平台无关 crate。`Action::OpenUri` 的 settings URI 检测统一走 `kernel::effects::is_settings_uri`。
- **首方清单：** `developer-tools` 与 `system-tools` 清单升为 `PIPIT-PLUGIN-V5`；`developer-tools` 的 6 个 scope（`encode`/`generate`/`calculate`/`convert`/`json`/`diff`）与 `system-tools` 的 `settings` scope 声明 `inline = true`。为让显式前缀命令进入 inline lane 而不被关键词路由剥离，移除与命令前缀冲突的 scope `keywords`（`encode` 的前缀词、`generate` 的 `color`/`timestamp`、`json` 的 `pretty`/`compact`/`validate` 等）。`evaluate_encode` 只回答显式前缀编码/解码，不再把任意裸文本自动 Base64；`scripts/validate-first-party-plugins.{ps1,sh}` 的 encode 冒烟改为 `base64 hello`。
- **设置/UI 兼容：** `PluginSettings` 保留旧 `calculator/units/transforms/system_settings` 字段及解析/保存兼容；`kernel` 的 settings 快照与托盘可用性改为由已安装的 `com.pipit.developer-tools` / `com.pipit.system-tools` 启用状态派生（后续见 ADR-0055：仅在旧开关一次性迁移时读取，插件缺失按停用处理，不再回退旧设置值）；`builtin_plugins()` 返回 10 个宿主描述符（含为设置 UI/列表兼容保留的 calculator/units/transforms 描述符），不再注入系统设置描述符，旧 `BuiltinPluginId` 变体仍可解析以兼容。设置页 Slint 将计算/换算/转换卡片切换为 `com.pipit.developer-tools` 开关，将系统工具卡片/设置子页切换为 `com.pipit.system-tools` 开关，移除已无作用的旧内部开关。
- **JSON/Diff：** 交互页面/动作依赖启动器页面栈与效果适配，未迁入插件；保留静态命令、页面与 `Action::OpenJsonTool`/`OpenDiffTool`，由 `developer_tools_enabled`（`com.pipit.developer-tools` 安装且启用状态；ADR-0055 起插件缺失按停用处理）门控。纯引擎仅由新 `apps/launcher/src/devtools.rs` 通过 `#[path = "../../../plugins/first-party/developer-tools/src/engine/devtools.rs"]` 包含，launcher 不再通过 kernel 重导出/编译整个引擎 crate；这是本项的明确例外/遗留项。

**原因：** 让全局搜索的同步热路径保持本地/宿主可控，同时允许随附受信首方插件在不加载进主进程的前提下异步补充内联结果；信任门控避免第三方声明 `inline` 绕过“普通按键不启动第三方 worker”的边界；批量 lane、防抖、缓存与多级 generation/request ID 校验避免每个按键启动多个 worker 或让过期结果污染新查询；退役 kernel 源码包含恢复 kernel 的独立 crate 边界。JSON/Diff 未强行迁入，避免为静态交互页引入额外的页面协议/动作路由改造。

**后果：**

- 全局未锁定查询会经防抖异步访问启用的随附首方 inline scope（先批量查询同插件多 scope）；停用/未配置 required 设置时不产生结果也不启动 worker；第三方插件仍只能走 `suggest`/`scoped` 动态查询，不因普通按键启动。
- `encode` scope 的裸文本自动 Base64 行为移除（显式 `base64`/`b64`/`urlencode`/`hex` 等前缀仍可用）；显式前缀词不再被 scope 关键词路由剥离。公共 `QueryRequest`/RPC/SDK 契约未变。
- JSON/Diff 仍由启动器静态路径承载，`apps/launcher/src/devtools.rs` 成为唯一残留的插件源码路径包含；若未来迁入插件需同步移除该包含与静态页面/动作门控。
- 旧设置文件/UI 状态仍可读写；旧插件 UI 开关不再控制宿主内联路径而控制对应首方插件启停。新增/更新了协议、kernel、runtime、launcher 和首方插件测试；首方插件隔离验证脚本会在临时配置目录中 pack/validate/install/smoke/uninstall 全部 5 个包。

**验收与边界：**

- Windows 本机门禁（Windows GNU 工具链，rustc 1.100.1）：`cargo fmt --all`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` 全部通过；**843 passed / 0 failed / 1 ignored**（`pipit` 24 tests 中既有 `real_catalog_search_cost_probe` 被忽略，其余 23 passed；`pipit-kernel` 276 passed；共 21 个含测试 target + 13 个 doc-test 套件）。`cargo tree -p pipit-kernel --locked --depth 1` 仅 5 个平台无关 crate。
- 首方插件隔离验证：`scripts/validate-first-party-plugins.ps1` 通过，输出 `VALIDATED: 5 first-party packages packed, installed, queried, and uninstalled in isolation.`（5 个包均 pack/validate/install/smoke/uninstall；`encode` 冒烟查询 `base64 hello` 返回 `GVsbG8=`）。未在 macOS 构建/运行验证（`scripts/validate-first-party-plugins.sh` 仅同步更新 encode 冒烟参数，未执行）；未执行正式 release 分发包打包/安装器验收、真实 GUI 人工验收、性能基准（本轮新增异步首方 inline 查询，但未改同步 20k 热目录算法；性能门禁留待后续基准验证）；未 push、未创建 PR、未改版本号。

## ADR-0052：首方工具纯代码归位插件 crate，移除重复的 devtools-core / system-settings crates

**状态：** 已实现（2026-12-26，分支 `refactor/first-party-sdk-only`，基于 `main` `40c7c70`，尚未合入 `main`）。

**背景：** `crates/devtools-core`（计算器、单位换算、转换工具、JSON/Diff 纯函数）与 `crates/system-settings`（Windows/macOS 设置页目录与 `active()`/`is_settings_uri()`）既是 `pipit-kernel` / `apps/launcher` 的 Cargo 依赖，又作为首方插件 `developer-tools` / `system-tools` 的 workspace 内部依赖被链接；第三方插件作者无法获得这些内部 crate，首方插件因此不是 SDK-only。同时宿主仍保留一套可达的全局内置路径（内联计算/换算/转换、JSON/Diff 页面、全局系统设置目录），而两个随附 Required 插件默认启用却只在自身 scope 内回答动态查询，直接删除宿主路径会破坏全局搜索与设置页的既有 UX。

**决策：**

- 采用单份纯源码归属插件：`crates/devtools-core/src/*` 移入 `plugins/first-party/developer-tools/src/engine/`，`crates/system-settings/src/*` 移入 `plugins/first-party/system-tools/src/catalog/`；两个模块保持仅依赖标准库（`catalog/mod.rs` 与 `engine/mod.rs` 文档注明），插件二进制以普通 `mod` 使用。
- 删除 `crates/devtools-core` 与 `crates/system-settings` 两个 workspace 成员及 `Cargo.lock` 条目；`pipit-kernel` 与 `apps/launcher` 移除两条 Cargo 依赖。`pipit-kernel` 通过 `#[path]` 直接包含两个插件 crate 内的源码文件并重导出（`calculator`、`devtools`、`transform_tools`、`units`、`system_settings`），`apps/launcher` 通过 `pipit_kernel::devtools` 使用同一实现；`SettingsHostFacts` 删除 `system_settings_plugin_id`，由 kernel 内部调用 `crate::system_settings::active()`。
- 按任务的选项 (c) 保留宿主内置路径与既有开关/页面/目录（不静默回退 UX）；两个首方插件仍随附、默认启用并在各自 scope 回答相同查询。是否收缩宿主路径、让首方插件参与全局内联搜索或贡献宿主目录，单独留作产品决策。
- 不修改插件清单版本/SDK 版本/RPC 版本/应用版本；`plugins/first-party/developer-tools` 依赖仅 `pipit-plugin-sdk`，`plugins/first-party/system-tools` 依赖 `pipit-plugin-sdk` + 既有外部通用 `serde`/`serde_json`。

**原因：** 满足“首方插件 SDK-only、单份实现、无 UX 回归”三项约束：插件不再依赖 workspace 内部宿主 crate，宿主与插件编译同一份纯源码避免双实现漂移，且无需为本轮引入首方插件全局内联搜索的协议/安全模型变更。

**后果：**

- `pipit-kernel` 对插件源码存在 `#[path]` 源码级耦合（路径改动会影响两侧编译），由两侧测试与 `cargo tree` 约束；插件 crate 仍是独立可打包二进制，不依赖 kernel/SDK 外宿主内部类型。
- 内置路径与插件动态结果仍为两套输出形态（宿主同步内联结果 / 插件 worker `QueryItem`），由测试证明查询结果一致；能力扩展留待后续决策。
- 全工作区测试数变化：移除两个独立 crate 后其 46 个单元测试在插件与 kernel 中分别编译运行；新增 3 个回归/边界测试。

**验收与边界：**

- `cargo fmt --all`、`cargo clippy --workspace --all-targets --locked --offline -- -D warnings`、`cargo test --workspace --locked --offline` 通过（861 passed / 0 failed / 0 ignored）；`cargo tree` 证明两个首方插件无 workspace 内部宿主依赖、kernel 直接依赖仅 5 个平台无关 crate。
- 未验证：macOS 上编译/运行、release 构建与首方插件隔离验证脚本、性能基准（未改热路径算法）、真实 GUI 人工验收；未 push、未创建 PR、未改版本号。

## ADR-0051：kernel 独立 crate 与宿主 / 动作 effect 端口

**状态：** 已实现（2026-12-26，分支 `refactor/kernel-crate`，基于 `main` `6698442`，尚未合入 `main`）。完成 `v0.9.0` 后首次将 `kernel` 边界变为编译器强制约束。

**背景：** v0.9.0 已将启动器拆为 `apps/launcher/src/kernel/` 与 `shell/`，但 kernel 仍是二进制内的模块，边界仅靠文档约束：它可以导入 `pipit_ui` 的纯数据类型与 `pipit_platform*` 调用，`execute_action` 因包含 OS/视图效果仍留在 `shell/adapters.rs`，其余 19 个宿主域模块也留在 `apps/launcher/src/`。结果是“哪些属于 kernel、哪些属于 shell”依赖人工审查，动作决策与 OS 调用混在一起。

**决策：**

- 新增 workspace crate `crates/kernel`（包名 `pipit-kernel`，库名 `pipit_kernel`），加入根 `Cargo.toml` members；`apps/launcher` 依赖 `pipit-kernel`，移除 `apps/launcher/src/kernel/`，并将原启动器根下的 19 个宿主域模块（`bundled_plugins`、`cli`、`commands`、`content_search`、`context_actions`、`demo_data`、`dynamic_query`、`file_index`、`perf_monitor`、`plugin_packages`、`plugin_runtime`、`plugins`、`quicklinks`、`scopes`、`search_history`、`settings`、`source_hints`、`theme`、`tray_menu`）迁入 `crates/kernel/src/`，保持 `kernel::*` 与各域模块路径。启动器在 crate 根 `pub use pipit_kernel::{...}` 重导出以保留现有 `crate::...` 调用路径；`main.rs` 仍仅负责启动/接线/事件循环（815 行）。
- 依赖方向：`pipit-kernel` 只依赖平台无关 crate：`pipit-protocol`、`pipit-catalog`、`pipit-capability-broker`、`pipit-plugin-supervisor`、`pipit-processes`、`pipit-system-settings`、`pipit-devtools-core`。不得依赖 `slint`、`pipit-ui`、`pipit-platform*`、`pipit-platform-windows` / `pipit-platform-macos` 或 `apps/launcher`；以 `cargo tree -p pipit-kernel` 验证。
- 纯数据类型上移协议层：`SettingsUiSnapshot`（含 `SettingsHotkeyPreset` / `SettingsHotkeySnapshot`）从 `crates/ui` 移入 `pipit-protocol::view`，`pipit-ui` 以 `pub use ... as SettingsSnapshot` 保持调用点不变；纯展示型 hotkey 逻辑（`HotkeyPlatform`、`HotkeyModifier`、标签/预设/冲突/错误分类）从 `platform-api` / `platform` 移入 `pipit-protocol::hotkey_presentation`，`platform-api` 与 `platform` 重导出。`crates/ui` 仅做类型移除与别名重导出。
- 宿主端口 `pipit_kernel::host::KernelHost`：kernel 访问路径、DPAPI/Keychain 密钥保护、图标提取/解码、进程采样、HTTP、通知、剪贴板、进程启动、窗口/进程枚举与控制、确认框、系统动作与系统设置 URI 的唯一出口。启动器在 `run()` 起始安装 `ShellHost`（基于目标平台 crate、`arboard` 与 `windows_metrics`）；未安装时使用纯 std 且对 OS 能力 fail-closed 的 `DefaultHost`，供单元测试与嵌入调用方使用。进程启动的 argv/脚本规则（PATHEXT、PowerShell、`cmd` 引号与元字符拒绝、`.app` 通过 `open -a`）留在 kernel，实际 `spawn` 与平台查询由 host 执行。
- 动作 effect 端口 `pipit_kernel::kernel::effects::ActionEffects` + `execute_effect_action` / `execute_secondary_effect_action`：kernel 决定动作对应的 effect、参数、确认文案、启动策略（`launch_policy_for_path` / `launch_policy_for_program`）、成功/失败记录与错误前缀（如“无法打开快捷链接文件：”“无法定位文件：”“无法复制链接：”）；shell 实现 `ShellActionEffects` 负责 Slint 视图反馈、平台 OS 调用与异步效果线程。视图/页面/导航/查询填充/剪贴板条目状态变更等 arm 仍留在 `shell/adapters.rs`。

**原因：** 把边界从文档约定变成 Cargo 依赖图与 trait 签名，避免 kernel 日后悄悄重新依赖 UI 或平台；把动作决策与 OS 调用分离后，可在不触达操作系统的情况下对确认、错误文案、启动策略和取消路径做单元测试。

**后果：**

- `pipit-kernel` 可独立编译与测试；`cargo tree` 可直接证明无 UI/Slint/平台依赖。`apps/launcher` 仍依赖 `pipit-kernel`、`pipit-ui`、平台 crate 与 `slint`，并保留 `shell/`。
- 主机端口与 effect 端口增加了 kernel 的 trait 表面；`ShellHost` / `ShellActionEffects` 是唯一平台接线点。`DefaultHost` 下 OS 能力返回错误/空结果，kernel 单元测试不触碰真实系统。
- 为跨 crate 调用，迁移模块中的 `pub(crate)` 项改为 `pub`，`pipit-kernel` 当前公开面较宽，后续可在不破坏启动器调用的情况下逐步收窄。
- DPAPI 密钥文件测试随 `ShellHost` 移至启动器 `shell::tests`（其余 260 个 kernel 测试随代码迁入 `pipit-kernel`）；新增 9 个 effect 端口测试。

**验收与边界：**

- `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked` 通过；全工作区 805 passed / 0 failed（22 个测试二进制 + 14 个 doc-test 套件）。
- `cargo tree -p pipit-kernel` 仅含上述平台无关 crate 及其纯计算传递依赖（`pinyin`、`windows-sys`、`adler2`、`miniz_oxide`），无 Slint、`pipit-ui`、`pipit-platform*`。
- 可观察行为不变；未改热路径搜索算法，因此本轮未重跑性能基准。macOS 依赖迁移按 cfg 保留但未在 macOS 上编译/运行；未 push、未创建 PR、未改版本号。

## ADR-0050：内置可卸载翻译插件与在线翻译边界

**状态：** 已实现、独立审查 PASS，并随 `v0.8.0` 正式发布（2026-12-26，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.8.0；真实有道智云 API 与真实 GUI 人工验收仍待完成）。

**背景：** 用户要求提供“有道翻译式”的内置翻译体验：输入任意文字后出现来源入口，显式回车进入翻译、回车复制译文、单击在应用内查看详情，并可切换源/目标语种。原有本地优先边界禁止默认联网使用后端密钥，且首方插件固定为四个不可卸载包；需要在不改变核心本地优先、无账号、无预置密钥与无遥测的前提下，引入一个由用户显式触发、可停用、可卸载、用户自填密钥的翻译插件。

**决策：**

- 随附可选插件 `com.pipit.translate`，版本 `0.1.0`，`runtime = native`，清单 `PIPIT-PLUGIN-V5`，`host_api = ^3`，`query_timeout_ms = 8000`。Windows 随应用分发并首启同步；**macOS 本轮不随附、不注册该插件**，macOS 构建与发布继续只有四个随附包，待 `platform-macos` 原生 HTTP 实现后再放开。Windows 安装包 `plugin-packages/` 与发布资产包含五个首方包（四个 Required + 一个 Optional）。
- 权限仅声明 `network = openapi.youdao.com` 与 `secrets = true`；不声明 `storage`、`notify`、`open`、`clipboard_write`；不落盘翻译内容或翻译历史。AppKey/AppSecret 由用户在插件设置中填写，使用现有 `secret` 设置与平台密钥保护（Windows DPAPI / macOS Keychain）保存，不写入配置文件、不回显、不进入错误提示或日志；未配置时由宿主显示配置引导并打开该插件设置页，不启动 worker。
- 语种通过静态子 scope 表达，共 13 个 scope（≤16）：根 `translate`（带 `surfaces = suggest` 与 `pinned = false`）+ 6 个自动检测目标子 scope（`to-zh`、`to-en`、`to-ja`、`to-ko`、`to-fr`、`to-es`）+ 6 个固定互译对子 scope（`zh-en`、`en-zh`、`zh-ja`、`ja-zh`、`zh-ko`、`ko-zh`）。`[setting.default_target]` 支持 `smart`（含汉字→`en`，否则→`zh-CHS`）及 `zh-CHS/en/ja/ko/fr/es`；子 scope 不声明短关键词，避免 `en`/`zh` 等劫持全局搜索。
- 后端仅使用有道智云官方文本翻译 API（`https://openapi.youdao.com/api`，POST 表单，`signType=v3`，`q` 单次最多 5000 字符）。仅当用户显式进入翻译 scope 并提交当前文本时联网；请求包含当前查询文本，不包含剪贴板、搜索历史或后台数据。详情页只展示该 API 实际返回的原文、译文、语种与可复制块，并提供复制、切语种、重试动作；**不展示音标、释义、例句或网络释义**（`basic`/`web` 词典字段已于 2024-04-22 下线），不接入独立词典服务，也不以跳转浏览器作为详情替代。
- 翻译结果使用内嵌 `detail` 与动态辅助动作：列表默认动作是 `copy_text`（回车复制完整译文并隐藏面板）；单击（或 `single_click_open=false` 时双击）打开应用内详情页；详情页与动作面板提供 `enter_scope` 切语种、`retry_query` 重试、`open_plugin_settings` 配置引导。网络/业务错误作为普通查询结果返回并支持重试，不以 `WorkerResponse::Error` 触发熔断。
- 该插件受 ADR-0046 的 Optional 随附生命周期约束：可停用、可卸载；卸载写入 `state.conf` 的 `uninstalled` 墓碑并清除设置、密钥与缓存；卸载后下次启动不自动重装；设置页「恢复内置插件」或从随附目录显式安装可恢复，恢复后需重新填写密钥。翻译内容/历史仅允许有界内存缓存，退出、隐藏或插件重载时清理。
- 修订 `docs/product-brief.md` §6 与 ADR-0007 的边界措辞：核心与默认搜索仍本地优先、无账号、无预置密钥、无遥测，普通按键不启动第三方 worker、不联网；翻译是显式进入、可停用/可卸载的内置插件，联网与密钥边界由本 ADR 限定。

**原因：** 用户明确要求内置但可卸载的翻译入口，且“应用内详情”不能被浏览器跳转或列表多行替代；把在线能力限制在显式进入的 Optional 插件中，可以保留本地优先、空载低内存与无后台轮询，不让联网或密钥进入主搜索热路径。

**后果：**

- 首次启动/CLI 同步在 Windows 安装 5 个首方包；macOS 保持 4 个。应用升级时已卸载的翻译因墓碑继续跳过，未卸载的按 Optional 版本规则同步并保留 disabled。
- 用户需要自行在有道智云控制台创建应用并绑定文本翻译服务；免费体验金、按源字符计费、频率限制（`401`/`411`/`412` 等）由服务商与用户账户决定，Pipit 不代管额度或密钥。
- 详情页能力受官方 API 当前字段限制；后续如需音标/释义/例句，必须另行立项并重新评估供应商、费用与隐私边界，不能复用本 ADR 默认为已支持。

**验收与边界：**

- Windows 安装包/发布资产含 5 个首方包且翻译默认启用；macOS 构建与发布保持 4 包且不出现翻译 scope/来源提示。
- 未配置密钥不联网并显示配置引导；配置后可翻译、回车复制、单击详情、切语种、重试；卸载删除设置/密钥/缓存并跨重启、跨升级不重装；恢复入口与显式安装可恢复。
- 自动化测试使用签名向量、录制 JSON 或 mock 传输，不使用真实密钥；真实有道 API 仅做人工验收，需验证非 BMP 签名截断、`strict` 行为、时间戳容错和错误码映射。
- 非目标：其他翻译服务、词典服务、TTS/语音、OCR/文档翻译、剪贴板自动翻译、账号/云同步、翻译历史落盘与后台预翻译。

## ADR-0049：动态查询调度、网络超时与每插件有界执行

**状态：** 已实现、独立审查 PASS，并随 `v0.8.0` 正式发布（2026-12-26，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.8.0）。

**背景：** 当前动态 scope 每次输入变化立即调用插件服务且无防抖；单一 `pipit-plugin-service` 线程串行处理所有插件，HTTP 能力（5 秒）在该线程的 supervisor 调用循环中同步执行，而默认查询超时仅 2 秒。慢网络或逐键请求会占住共享线程，返回后触发超时与连续 3 次熔断，并阻塞其他插件的查询/动作。

**决策：**

- **Launcher 防抖与立即触发：** 动态 scope 内由键盘编辑触发的查询采用 250–300 ms 单次防抖（一次性 Timer，不轮询）；新输入覆盖旧待执行查询；进入 scope（来源提示/作用域 tab/热键/子 scope 切换）、切换语种、显式重试立即提交，不等待防抖。
- **会话缓存：** Launcher 仅内存缓存 `(plugin_id, scope_id, query)` 结果，最多 8 项、总字节 ≤256 KiB、TTL 60 秒；插件重载/卸载、设置变更、不保留会话或隐藏清理时清空；不落盘翻译文本或历史。缓存命中仍受请求 generation/request_id 保护。
- **每插件有界 lane：** 将单一共享服务线程改为“调度器 + 每插件 lane”，每个 lane 独立线程拥有该插件的 worker/supervisor 与有界邮箱，保留“只保留最新待执行查询/动作、优先卸载”的合并语义；全局活跃 lane 上限 4（对应现有活跃 worker 上限），空闲 30 秒回收；所有 lane 忙时进入有界调度队列，不得无界增长；unload/shutdown 广播并取消各 lane 的在途调用。
- **超时预算：** V5 清单新增 `[plugin] query_timeout_ms`（1000..=8000，默认 2000），仅 `[permissions] network` 非空时允许超过 2000；翻译插件设 8000。HTTP 超时保持 5 秒、响应 ≤256 KiB、请求 ≤64 KiB；动作超时保持 5 秒。HTTP 同步实现无法安全中途取消的边界以 lane 隔离 + deadline 兜底，记录为残余限制。
- **取消与熔断：** 取消不计熔断失败；HTTP 传输失败、HTTP 非 2xx 或有道业务 `errorCode != 0` 由插件转为普通查询结果项，不触发熔断；仅 worker 协议错误、崩溃、worker 强杀与真正查询超时按现有 3 次/30 秒规则熔断。`retry_query` 绕过缓存并重新查询当前 scope/query。
- **HTTP 能力扩展：** 新增带 `Content-Type` 的 HTTP capability 与 SDK `http_post_form` / `http_request_with_content_type`；Content-Type 仅允许受控值、禁止 CR/LF；保留现有 `http_post`/`http_get` 调用与大小/域名/SSRF/超时限制不变；HTTP 传输禁用重定向（避免把请求体/签名重放到其他主机）。

**原因：** 翻译等网络插件必须有独立于本地热路径的超时和隔离；逐键联网既浪费额度也会放大取消与熔断问题。每插件 lane 把最坏阻塞限制在单个插件内，符合 ADR-0029 已指出的“后续应引入按插件的有界调度”。

**后果：**

- 插件服务实现与测试量增加，需覆盖 lane 生命周期、邮箱合并、取消、卸载、空闲回收与全局上限；`plugin_runtime` 现有单线程测试需迁移或扩展。
- 动态 scope 查询比原先增加 250–300 ms 防抖延迟，但本地搜索/首帧路径不受影响；来源提示进入、切语种与重试不增加该延迟。
- 不实现同步 WinHTTP 的真正中途取消；最坏情况下单个 lane 仍被一次 HTTP 调用占用至 5 秒超时，但不再阻塞其他插件 lane。

**验收与边界：**

- 慢/挂起网络插件不延迟另一插件的查询或动作；取消不计熔断；HTTP 业务错误不触发熔断；真实超时连续 3 次触发 30 秒熔断；lane 活跃数 ≤4、空闲 30 秒回收、队列有界；缓存条目/字节/TTL 上限与清理路径通过测试。
- 普通搜索的输入到下一帧热结果性能门禁不退化；动态网络延迟不计入 16 ms 本地热路径门禁，但必须验证输入、滚动与隐藏不被网络阻塞；记录基准数据于 `docs/benchmarks/`。
- 边界：不引入后台轮询；不新增异步 runtime 到主热路径；不放开无界 worker/队列/缓存。

## ADR-0048：结果指针激活与 Enter 语义分离

**状态：** 已实现、独立审查 PASS，并随 `v0.8.0` 正式发布（2026-12-26，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.8.0）。

**背景：** 当前单击结果行与 Enter 都触发同一 `row-activated`，而 `single-click-open` 默认开启。用户明确要求翻译结果“Enter 复制、单击在应用内查看详情”；若直接改变全局点击语义，会破坏应用、文件、命令等既有结果的行为。

**决策：**

- UI 区分两种激活：指针激活（`row-clicked` / `RowClicked`）与键盘/默认激活（`row-activated` / `RowActivated`，Enter）。`single-click-open = true` 时单击发 `RowClicked`；`single-click-open = false` 时单击仅选中，双击发 `RowClicked`。`Ctrl+Enter`、右键继续打开动作面板。
- V5 带 `detail` 的动态结果：`RowClicked` 打开应用内 `plugin_dynamic_detail` 页面；`RowActivated`（Enter）执行默认动作（翻译为 `copy_text`，复制译文并隐藏面板）。
- 无 `detail` 的所有既有结果（宿主应用/文件/命令/网页/计算器、V1–V4 动态结果）保持原语义：`RowClicked` 与 `RowActivated` 都执行默认动作。
- V5 结果的动作面板固定追加宿主项“查看详情”（仅带 `detail` 项），随后为动态 `secondary_actions` 与原有辅助动作；详情页工具栏执行 `DynamicDetailAction`，可复制块由宿主复制并保留详情页、更新状态。
- 翻译详情页的“复制/切语种/重试/配置引导”分别映射 `copy_text`、`enter_scope`、`retry_query`、`open_plugin_settings`；`enter_scope` 关闭详情并保留当前 query 进入同插件已声明 scope。

**原因：** 在不改变大多数结果点击习惯的前提下满足“Enter 复制、单击详情”；`single_click_open=false` 用户仍可用双击打开详情、Enter 复制，并提供动作面板兜底。

**后果：**

- UI 行组件、`UiEvent`、launcher 结果查找与动作面板需增加指针激活路径；现有 UI 行与动作面板测试需补充 `RowClicked` 与“查看详情”断言。
- 带 detail 的动态结果单击含义与普通结果不同，状态栏/详情按钮/文档需提示“Enter 复制 · 点击查看详情”。

**验收与边界：**

- 点击、Enter、双击、右键、`Ctrl+K` 在 `single_click_open` 开/关下的行为表全部由单元/UI 测试覆盖；无 detail 结果回归通过；详情页 `Esc` 返回搜索并保留 query/scope；插件卸载或重载时动态详情页关闭。
- 不改变声明式静态 `[page]` 页面与列表页的现有 Enter/单击语义；不引入右键长按新菜单体系。

## ADR-0047：清单 V5：scope 级来源提示与动态详情/动态动作契约

**状态：** 已实现、独立审查 PASS，并随 `v0.8.0` 正式发布（2026-12-26，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.8.0）。

**背景：** 现行 `surfaces` 只在 command 上解析且宿主未消费，无法表达“进入某个 scope 并保留当前文本”；动态结果只有单行固定字段，无法承载应用内详情或辅助动作；RPC v3 的严格版本校验使新增字段会破坏旧 native worker。需要一套带硬门的 V5 清单、RPC/ABI v4 与宿主渲染契约。

**决策：**

- 新增 `PIPIT-PLUGIN-V5` 清单头，继续兼容 V1–V4；V5 才允许：
  - `[scope.<id>] surfaces = suggest`（scope 级仅允许 `suggest`；`scoped` 为 scope 固有语义，`inline` 永远拒绝）、`suggest_label`（≤64 字符，只允许 `{query}` 占位符）、`suggest_priority`（0..=100，默认 50）；
  - `[setting.<key>] required = true`（仅 `string`/`secret`，默认 false）；
  - `[plugin] query_timeout_ms`（见 ADR-0049）。
  - V5 **拒绝 command 级 `surfaces`** 并提示迁移到 scope；V1–V4 继续接受旧 command `surfaces` 以保证旧包可校验/安装，但宿主不生成提示。
- **来源提示：** 宿主只读已加载静态清单与设置缓存生成，不向插件服务提交查询、不启动 worker。提示只在非空查询、未锁定 scope、未命中内联关键词与工具 token 时生成；每个插件最多 1 条，总上限 3 条，按 `suggest_priority` 降序、`plugin_id`、`scope_id` 排序；追加在本地结果之后的「在其他来源」分组末尾，不占结果数量上限、不进入“查看全部”预览、不受 `hide_empty_tabs` 影响。本地无结果时默认选中首条提示（Enter 直接进入翻译 scope）；有本地结果时需 `↓` 选中，或使用 `fy 你好`/翻译 tab 进入。进入后保留当前输入并立即查询。设置项 `search.source_hints` 默认开启。
- **动态结果扩展：** V5 的 `QueryItem` 增加 `secondary_actions: Vec<DynamicActionSpec>`（≤6）与内嵌 `detail: Option<DynamicDetail>`。`DynamicDetail { title, subtitle, blocks, actions }`：最多 24 个块、大小按 `encoded_bytes()`（所有文本字段 UTF-8 字节合计，不含结构/长度前缀开销）≤16 KiB、最多 6 个动作；每条查询最多 16 个结果带 detail，所有 detail 的 `encoded_bytes()` 合计 ≤64 KiB；单条 RPC 帧上限保持 512 KiB。
- **详情块：** 仅 `heading`、`paragraph`、`key_value`、`list`、`copyable`、`notice` 六种纯文本块；禁止 HTML、Markdown 链接、图片或任意视图树。宿主使用既有声明式页面/主题渲染，负责滚动、键盘、节点与文本上限；可复制块由宿主复制。文本字段允许 `\n`/`\t`，拒绝其它控制字符与 NUL；要求展示的文本字段 trim 后非空，标签/键单行。
- **动态动作白名单：** `copy_text`、`open_url`（仅安全 http/https）、`notify`、`enter_scope`（`action_value` 必须是同插件清单已声明的 raw scope id；宿主映射完整 scope id、保留 query、关闭详情/切 scope）、`retry_query`（绕过缓存重查当前 scope/query）、`open_plugin_settings`（只能打开当前插件设置）、`plugin_command`（沿用现有 execute）。`label` 单行；`action_value`/`action_argument` 文本载荷允许 `\n`/`\t`、拒绝其它控制字符与 NUL，逐 kind 语义由宿主执行前校验。未知 kind 在 V5 中拒绝，不再静默降级为复制；V1–V4 旧行为保持不变。
- **版本协商：** `PluginPackage` 记录 `manifest_version`。宿主↔native worker：`manifest_version < 5` 使用 RPC v3，`>= 5` 使用 RPC v4；SDK v4 native 从 Init 帧版本同时支持 v3/v4 并回复同版本布局；旧 SDK v3 worker 继续工作。宿主↔随包 `pipit-plugin-host` 统一使用 RPC v4；WASM guest 通过可选导出 `pipit_abi_version()` 返回 4 探测，无导出按 v3 解码。`host_api = ^3` 为 V5 兼容元数据（不替代 V5 清单头硬门）；`wit/pipit-plugin.wit` 文档同步到 `0.2.0` 反映 V5 类型。V5 包只能由支持 V5 的新宿主加载，升级顺序为先升级宿主再安装/更新 V5 插件。

**原因：** 来源提示必须在按键热路径零 worker、零网络；详情与辅助动作必须跨进程类型化且可由宿主安全渲染；V5 头与版本协商保证旧宿主不会误解析、旧 native/WASM 插件不因新字段失效。

**后果：**

- 旧 V1–V4 包与旧 SDK v3 native worker 保持可用；V5 插件/翻译插件必须使用新宿主与 SDK v4。
- 宿主新增详情页模型、Slint 渲染行、动态动作映射与动作面板集成；协议/SDK/plugin-host 需同步增加编解码、上限与拒绝测试。
- V5 包中的动态 detail 不会向 V4/V3 包暴露；旧包中的 command `surfaces` 不会产生来源提示。

**验收与边界：**

- 解析/拒绝测试覆盖 V5 头、旧头拒绝 V5 字段、scope surfaces 取值、required 设置类型、query_timeout 范围与 network 约束、command surfaces 在 V5 被拒；来源提示纯函数测试覆盖排序/去重/上限/默认选中/不占限额/不启 worker。
- 动态详情与动作 round-trip、超限拒绝、未知 kind 拒绝、旧 RPC v3 帧兼容、WASM ABI 探测、旧 SDK v3 fixture 通过；详情页 UI 软件渲染预览通过。
- 边界：不提供任意 HTML/自定义插件页面；静态 `[page]` 模板语义不变；不改变 RPC 帧上限；WIT 当前不参与构建，仅作为同步后的契约文档。

## ADR-0046：内置可卸载随附插件与卸载墓碑（修订 ADR-0038）

**状态：** 已实现、独立审查 PASS，并随 `v0.8.0` 正式发布（2026-12-26，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.8.0；修订 ADR-0038 的固定四个/禁止卸载部分；真实 GUI 卸载/恢复人工验收仍待完成）。

**背景：** ADR-0038 将随附首方固定为四个 ID，启动/CLI 自动同步且禁止卸载。用户要求新增一个随安装包分发、首启自动安装、默认启用、可停用、可卸载、卸载后不自动重装、可在设置页恢复或从安装目录重装的翻译插件。需要在不信任清单声明、不破坏现有四个 Required 插件规则的前提下区分两类随附插件。

**决策：**

- 宿主维护静态 `BundledPolicy::{Required, Optional}`：现有 `com.pipit.agent-sessions`、`com.pipit.developer-tools`、`com.pipit.ide-projects`、`com.pipit.system-tools` 为 `Required`；`com.pipit.translate` 为 `Optional`（Optional 白名单仅此一个，且当前仅 Windows 随附）。可信身份与发现仍只来自“随附目录中通过 archive/manifest/当前 target 校验的固定 ID”，不依据 `author = Pipit`、manifest 字段或 `state.conf` 单独授予身份。
- `InstalledPlugin` 增加 `bundled_policy: Option<BundledPolicy>`；`bundled=true` 对 Required 与 Optional 均成立，`bundled_policy=None` 表示用户插件。设置页标签区分为“随附首方（必需）/随附可选（可卸载）”；`Required` 不显示卸载按钮，`Optional` 允许停用、卸载与恢复。
- `state.conf` 在现有 `<id>=disabled` 基础上支持 `<id>=uninstalled` 卸载墓碑，仅 Optional 写入/承认；旧宿主忽略未知值。Optional 卸载流程先原子写入墓碑，再删除插件包、worker、`plugin-data/<id>.conf`、`<id>.secrets.dat` 与 KV 存储；删除失败则回滚墓碑并报错；若在两步之间崩溃，下次启动/加载发现“Optional 已墓碑但包仍在”时继续清理并不自动重装。卸载确认必须明示会删除设置、密钥与缓存，恢复后需重新配置。
- 同步算法保持 GUI 启动前与 CLI `list/smoke/enable/disable/install/uninstall` 前触发（`validate/pack/init` 不触发）：
  - `Required` 完全沿用 ADR-0038：缺失/低版本安装升级，同版本保留，高版本保留，disabled 保留，永不因卸载删除；
  - `Optional` 若 `state.uninstalled` 含该 ID 则跳过自动安装/升级（应用升级也不重装）；否则按现有版本规则安装/升级/保留并保留 disabled；报告可增加有界的 `skipped_uninstalled` 字段，单包失败不阻塞其他包。
- 显式管理命令：`plugin install <PATH>` 对 Required 仍只接受严格更高版本；对 Optional 接受任意有效包并清除墓碑、保留现有 disabled（原本已卸载则默认启用）。`plugin enable/disable` 语义不变；未安装时报错误。`plugin uninstall` 对 Required 继续非零拒绝且不删除任何文件；对 Optional 成功写墓碑并完成清理。CLI 通过显式安装随附目录中的翻译包恢复；设置页另提供「恢复内置插件」入口。
- 设置页/快照：`SettingsSnapshot` 增加 `restorable_bundled_plugins`（随附目录中校验通过、属于 Optional、当前未安装的包列表）与 `SettingsRestoreBundledPlugin` 事件；恢复时校验可信包、清除墓碑、安装（同版本也允许，因当前未安装）、默认启用并重建 scope/runtime/theme；随附包缺失或校验失败时不出现在可恢复列表。
- `plugin list` 保留原列顺序，在 `source=` 前增加 `bundled=required|optional|none`，末列仍为 `source=bundled|user`；空列表输出不变。`source=bundled` 同时覆盖 Required 与 Optional。
- 打包与 CI：Windows 安装包 `plugin-packages/`、安装器、`scripts/validate-first-party-plugins.ps1/.sh`、`tools/install.ps1`、`release.yml` 更新为 5 包（4 Required + 1 Optional）并新增卸载不重装/恢复验证；macOS `tools/build-macos.sh`、`macos-package.yml` 保持 4 包且不含翻译；`THIRD_PARTY_NOTICES.md`/`LICENSES/` 记录翻译 worker 新增依赖。裸开发/便携 exe 无随附目录时翻译只能是普通用户插件（`bundled=none source=user`，无自动同步/墓碑）。

**原因：** 保留 ADR-0038 的“可信身份不依赖清单作者”和现有四个首方稳定同步规则，同时给可选内置插件一个可撤回、可恢复且不会被升级反复复活的用户控制权。

**后果：**

- 首次启动/CLI 同步在 Windows 安装 5 包；卸载翻译后重启/升级不重装；恢复入口或显式安装可恢复且默认启用。
- 旧宿主无法理解 V5 翻译包（会在清单头被拒绝），因此翻译随新宿主发布；V5 中文档需说明先升级宿主。
- 旧 V1–V4 插件、Required 四插件的拒绝卸载/严格更高版本安装/停用持久化不变。

**验收与边界：**

- 状态矩阵测试覆盖 Optional 缺失/低/等/高版本本地包、墓碑跳过、disabled 保留、显式安装清墓碑、卸载写墓碑与失败回滚、崩溃后对账清理、孤儿 worker 回收、单包失败隔离；Required 回归全部通过。
- CLI 测试覆盖 `plugin list` 的 `bundled=` 列、Optional 卸载成功且后续 list 不再出现、显式安装恢复、Required 卸载拒绝、Required 显式低/同版本拒绝；UI 快照测试覆盖必需/可选标签、卸载按钮、恢复卡片与恢复事件。
- Windows 隔离安装器/首启同步/卸载不重装/恢复与 macOS 4 包布局由脚本与 CI 验证；真实 GUI 与 Windows 干净机器人工验收另行记录。
- 边界：不恢复已卸载插件的设置/密钥/缓存；不新增在线更新/市场；不改变 Required 规则；macOS 暂不随附翻译。

## ADR-0045：IDE 插件按需加载 Zed 与 Sublime Text 本地项目

**状态：** 已实现、独立审查 PASS，并随 `v0.7.0` 正式发布（2026-12-26，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.7.0；最终 `Release package` run `51896123874` 的 Windows x64、macOS arm64 与 `publish-release` 均成功，macOS clean runner 已实跑 workspace 测试、`tools/build-macos.sh` 打包校验与首方包隔离验证）；真实 Zed/ST4 应用数据、真实 CLI 启动/窗口聚焦与真实 macOS GUI 仍待人工验收。

**背景：** ADR-0044 后 `com.pipit.ide-projects` 已精确覆盖 VS Code 系、JetBrains 和 24 条读取上限。用户要求继续支持常见本地 IDE，并只在选中相关 scope/provider 时读取来源、只返回本地仍存在的项目。Zed 的官方数据库与 Sublime 的私有 session 的风险和格式不同，不能以递归扫描或读整个 session 换取覆盖。

**决策：**

- 本轮新增 `zed`（稳定版）和 `sublime` 两个 provider，保留既有 provider/id/scope/设置。Zed 采用官方 `0-stable/db.sqlite`；Sublime 按官方优先级选择 `Sublime Text` 或旧 `Sublime Text 3` 数据目录的 `Local/Session.sublime_session`。Zed Preview、其他 VS Code fork 和未证实 Dev 目录不在本轮。
- `filesystem_read` 仅增 6 个精确文件，共 23 条，协议上限保持 24：Zed 稳定版 Windows/macOS 各一条；Sublime ST4/ST3 数据目录的 Windows/macOS session 共四条。不得授权父目录、通配、`-wal/-shm` 或应用总目录，不新增权限类别、RPC 或依赖。`process_spawn` 白名单仅追加 `zed`、`subl`（共 25 项）。
- 插件按 scope 建立固定来源选择集并逐来源缓存 5 秒：`vscode` 3 个、`idea` 1 个、`jetbrains` 10 个、`zed` 1 个、`sublime` 1 个、根 scope 全部 15 个 provider。窄 scope 不读取无关 IDE，根 scope 才读全部；查询文本不选源，空闲不轮询，单个来源失败不污染其他来源。
- Zed 只经现有 canonical read-path 校验后打开 bundled SQLite，以只读连接、`query_only`、50ms busy/查询预算查询固定 `workspaces` 表；单值 ≤64 KiB、最多 200 行，不执行任意 SQL、不读其他表、不写/checkpoint。只取未绑定远程连接的本地路径；多根行按已存在目录拆项，不声称恢复多根分组。
- Sublime 只读 session 头 64 KiB 与尾 1 MiB 的固定窗口并用有界扫描提取 `folder_history` 与 `workspaces.recent_workspaces`；不解析中段/未保存正文，不读取 `.sublime-project` 或 `.sublime-workspace` 内容。只把已有 `.sublime-project` 或同名派生且存在的 project 作为项目入口，其他项跳过。session 为上游未承诺的私有格式，布局变化时无结果降级。
- 所有 provider 在入库和动作执行前用 native `metadata` 检查候选是普通本地绝对路径且类型匹配，最多检查 500 个候选、保留 400 个结果；不递归、不盘扫。此检查属于受信 native worker 的既有边界，不是新沙箱能力。
- 启动继续使用受控 `process_spawn` 结构化 argv，新增官方 CLI 名 `zed`、`subl`；先按进程和标题做唯一窗口聚焦，无法唯一识别就启动，不覆盖用户的新窗口偏好。动作仅新增 folder-target 的 `Open in Zed`、`Open in Sublime Text`，低优先级（60）排在既有 IDE 动作（90/70）之后；动作总数 15，低于协议上限 16，由宿主既有分页 UI 呈现。

**验证：** 独立审查（报告 `review-issue7-report.md`）PASS、无阻塞：manifest 23 条唯一精确路径与 25 项 `process_spawn`、6 个 scope、15 条动作；按 scope 选源与每来源 5 秒 TTL；Zed 只读固定 SQL 与 WAL 字节不变；Sublime 头尾窗口不读中段；本地存在性与动作重检；`cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（**613 passed / 0 failed / 0 ignored**）、`cargo test -p pipit-plugin-ide-projects --locked`（**110 passed**）与 `scripts/validate-first-party-plugins.ps1` 均通过。`scripts/validate-first-party-plugins.sh` 的 macOS 隔离 fixture 同步为存在的临时目录路径。真实 Zed/ST4 数据、CLI 启动/窗口聚焦、真实 macOS clean build 与运行未验证。

**后果：** 插件增加两个本地来源但协议、安装包格式、宿主和 UI 契约不变，旧插件照常工作。Sublime session 只能 best-effort；Zed 数据库是受信 native worker 中的精确固定查询。映射网络盘、隐藏标题、同名多窗口、多根分组和扫描后路径消失均不能保证，必须写入发布说明。若以后加入 Zed Preview，共需 25 条，须先取得扩限批准并同步协议/SDK。

## ADR-0044：VS Code 最近项目采用精确 SQLite 只读适配

**状态：** 已实现并随 `v0.7.0` 正式发布（2026-12-26，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.7.0；最终 `Release package` run `51896123874` 的 Windows x64、macOS arm64 与 `publish-release` 均成功）。

**背景：** 较新 VS Code 将 `history.recentlyOpenedPathsList` 从 profile/global storage 迁移到 application-shared storage；只读 `storage.json` 会漏掉真实最近项目。数据库同时包含 secrets 与其他扩展状态，不能授权目录、泛读 key 或复制整库。

**决策：**

- 只支持 VS Code、VS Code Insiders、VSCodium 的 6 个平台 `User/globalStorage/state.vscdb` 与 3 个以 `~` 表示的跨平台 shared `sharedStorage/state.vscdb`。manifest 的 `filesystem_read` 为 17 条唯一精确文件，不含父目录、通配、`auth.json`、`workspaceStorage` 或备份路径；为容纳这些精确文件并保持旧清单兼容，`filesystem_read` 最大条目数由 16 提为 24，协议解析、RPC 解码与 SDK native 初始化上限一致，wire 格式/版本与权限语义不变，25 条拒绝。
- SQLite 只在受信 `pipit-plugin-ide-projects` native worker 内使用 workspace 固定的 `rusqlite 0.44.0` + bundled SQLite 3.55.0；宿主不打开数据库、不执行 SQL，不新增 RPC/权限 API。候选先经既有 `ResolveReadPath` 与 canonical HOME/containment 校验，再以 `SQLITE_OPEN_READ_ONLY`、50ms `busy_timeout`、`PRAGMA query_only = ON` 打开；不使用 `immutable=1`，不写入、不迁移、不改 journal mode、不 checkpoint 或 vacuum。
- 只固定查询 `ItemTable` 的 key `history.recentlyOpenedPathsList`，value 最多 262144 bytes、entries 最多 500 项；只取本地 `file:` 的 `folderUri` 与 `.code-workspace` 的 `workspace.configPath`，非空 `remoteAuthority`、`fileUri`、label、远程/畸形/相对/根路径均拒绝。单库查询 50ms progress 截止、全部 VS DB 共用 150ms 预算；缺失、锁、损坏、截断、超限或 schema 不匹配都静默降级。
- 每个 provider 先读 shared：shared 有效（含空 entries）即唯一权威历史，不读旧 global，也不用 `storage.json.openedPathsList` 补旧项；shared 缺失/无 key 才读 global；shared 损坏或无效不复活旧 global。项目全局仍最多 400 条、每次查询 `limit.clamp(1, 50)`；历史顺序只作确定性的 `recent_order` tie-break，不伪造时间戳。POSIX/Windows 路径身份、Windows 等价去重、查询评分、打开/聚焦与 UI 不变；诊断只写稳定计数，不写路径、标题、DB 值或 SQL。
- 不支持 `--user-data-dir` / `--shared-data-dir` / portable 自定义目录、其他 VS Code fork、profile/workspace 数据库、备份、最近文件或 Remote/WSL/SSH 项目。

**验证：** Windows 本机 `cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` 通过，**584 passed / 0 failed**（`pipit-plugin-ide-projects` 81、`pipit-protocol` 42、`pipit-plugin-sdk` 20）；真实临时 SQLite/WAL 的只读、query_only、WAL 字节不变、锁/50ms/150ms 预算、shared/global/legacy 状态机、source priority 与 17 条 manifest 成功初始化测试通过。四首方插件隔离 pack/validate/install/smoke/uninstall 通过；真实临时 profile WAL fixture E2E 验证项目命中、`fileUri`/remote 排除且主 DB/WAL 字节不变。集成后 `main` 重新打包实测：IDE worker 2,569,728 bytes、包 2,575,245 bytes（≤6/8 MiB），SHA-256 `c4d18c8ee40dabfa35c4e7e05f077ae422f2ccaebf995d3df18ab05aa19f852f` / `d7eeaac7ddadff979cb62e6cf286827ebc75f7e909161786086a61baf9c78cf0`。非 SQLite 部分的 `aarch64-apple-darwin` 检查通过；IDE bundled SQLite 的 Apple target 在 Windows 仅因缺 Apple `cc` 失败，真实 macOS clean build/链接、真实 Insiders/VSCodium 数据库样本、活动写者并发与 GUI 搜索仍待 CI/真机验证。

**影响：** 仅 IDE 首方 native worker 新增 bundled SQLite 依赖边与精确数据库读取；`THIRD_PARTY_NOTICES.md` 注明 `agent-sessions` 与 `ide-projects` 各自链接、仍不进主进程。该提交将插件版本升为 `0.3.0`，应用版本不变；后续 ADR-0045 在 `v0.7.0` 中把插件升至 `0.4.0`，应用版本随 `v0.7.0` 发布。

## ADR-0043：搜索框采用单一表面与克制的状态层级

**状态：** 已实现并随 `v0.7.0` 正式发布（2026-12-26，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.7.0；最终 `Release package` run `51896123874` 的 Windows x64、macOS arm64 与 `publish-release` 均成功）。

**背景：** 用户反馈主搜索框边框与状态表现廉价；旧实现用半透明填充切换、accent 边框和图标染色制造焦点感，状态层级显眼但不够克制，也更容易受主题混色影响。

**决策：**

- `crates/ui/ui/search_field.slint` 的 `SearchFieldSurface` 只使用一层 `Theme.search-field-bg` 填充、一条 `border-width: 1px` 边框和 `12px` 圆角；不绘制渐变、内高光、阴影、发光、外扩描边或第二焦点环。唯一动画为 `110ms` 的边框颜色过渡。
- 同一主题的 idle/hover/focus 填充恒定，只切换边框：idle 为 `input-border`，hover 为 `input-border` 与 `text-muted` 的中性混合，focus 为 `accent` 去饱和混合后的受控细线；focus 优先于 hover，hover 优先于 idle。搜索图标在 idle/hover 用中性 muted/secondary 色，focus 不染成强调蓝；清除按钮保持中性。
- focus 仍由现有 `nav-zone == 0` 驱动，hover 来自真实指针 `has-hover`；透明 hover 包装不改变输入、IME、清除、快捷键、工具 token 与窗口拖动行为。
- 新增 `Theme.search-field-*` 派生 token，直接绑定既有调色板属性；不修改 `UiThemePalette`、协议或持久化格式。`render_preview -- search-field` 用生产组件和真实窗口信号生成深/浅 × idle/hover/focus 六张 `720x490` 预览，`artifacts/` 图片不入库。

**验证：** 静态结构测试锁定单表面/单 `1px` 边框/禁止装饰层；真实软件渲染像素测试验证三态边框、恒定填充、1px 厚度与 focus 胜出；同一测试实际点击输入、键入并清除。Windows `cargo test --workspace --locked` 为 570 passed / 0 failed，`pipit-ui` 46 passed；macOS Rust 目标（排除既有 bundled SQLite C 限制的 `agent-sessions`）检查通过。真实桌面高 DPI、液态玻璃背景、字体回退与完整 IME 交互仍待人工验收。

## ADR-0042：IDE 最近项目搜索采用 POSIX 大小写身份与宿主 HOME 一致性

**状态：** 已实现并随 `v0.7.0` 正式发布（2026-12-26，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.7.0；最终 `Release package` run `51896123874` 的 Windows x64、macOS arm64 与 `publish-release` 均成功）。

**背景：** IDE 最近项目搜索在 macOS 可能漏掉真实记录：POSIX 路径被错误地整体小写去重，插件自行展开的 HOME 可能与宿主 `filesystem_read` 权限根不一致，JetBrains 较新的 `recentProjectDirectories.xml` 与更多 VS Code JSON 结构未被完整识别。

**决策：**

- 项目身份与窗口标题路径匹配只在 Windows 盘符、UNC 或反斜杠路径上忽略大小写；POSIX 路径保留大小写并只规范化重复/尾部分隔符，因此 `/Users/a/App` 与 `/Users/a/app` 不再合并，Windows 既有行为不变。
- 新增 path-only `ResolveHome`（host call tag 17，结果 `ResolvedPath`）：宿主返回与其 `filesystem_read` 根展开相同的 canonical HOME（Windows 去除 `\\?\` 前缀）；不增加文件、网络或进程权限。SDK 先探测既有 `pipit.host.path_service == "1"`，旧宿主不会收到未知 tag；IDE 插件在旧宿主或失败时回退本地 HOME，并用统一 HOME 展开 JetBrains `$USER_HOME$`。
- VS Code 系解析覆盖 `windowsState.lastActiveWindow/openedWindows`、`profileAssociations.workspaces`、`workspaceIdentifier.configPath`、`openedPathsList.entries`、`backupWorkspaces` 及 `file://localhost/...`；支持 UTF-8/百分号解码和 POSIX 路径，修复畸形非 ASCII URI panic，排除 remote、相对和无效 URI；跨状态按 provider+路径去重并保留 active rank。
- JetBrains 解析覆盖 `RecentProjectsManager`、`RecentDirectoryProjectsManager`、`RecentProjectDirectoriesManager`，包括 macOS 多产品目录、`$USER_HOME$`、XML 实体与重复项。manifest 未扩权，测试锁定实际扫描根与 `filesystem_read` 集合一致。
- 诊断只输出有界计数（候选、缺失、权限拒绝、读失败、格式未识别、解析为零、拒绝路径、查询过滤等），不包含项目标题或路径正文。

**边界：** 本阶段未实现 VS Code `state.vscdb` 或 `~/.vscode-shared/sharedStorage/state.vscdb` 读取，也未给 IDE 插件/宿主新增 SQLite 依赖或路径权限；后续精确文件权限、只读 SQLite 与 shared/global 来源规则由 ADR-0044 扩展。真实 macOS 状态样本与 GUI 打开/聚焦仍需真机验证。

**验证：** IDE 插件 69 项测试、协议 round-trip、HOME/旧宿主回退、manifest 根集合及隔离端到端 smoke 通过；Windows 全工作区 570 passed / 0 failed。非 SQLite 部分 `aarch64-apple-darwin` 检查通过，真实 macOS clean build/GUI 未执行。

## ADR-0041：本地 OpenCode 会话经宿主授权路径做 SQLite 只读读取

**状态：** 已实现并随 `v0.7.0` 正式发布（2026-12-26，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.7.0；最终 `Release package` run `51896123874` 的 Windows x64、macOS arm64 与 `publish-release` 均成功）。

**背景：** 当前 OpenCode 把会话放在 `~/.local/share/opencode/opencode.db`（`session` / `session_v2`，WAL）而不再只写旧 `storage/session/**/*.json`；主进程不能直接理解插件数据，插件也不能绕过宿主权限根自行放宽读取范围。

**决策：**

- 用户明确批准仅在受信 `agent-sessions` native worker 中使用固定版本 `rusqlite 0.44.0` + bundled SQLite（SQLite 3.55.0）。`rusqlite/libsqlite3-sys` 不进入主进程、UI、SDK、broker、supervisor 或 `plugin-host`。
- 插件仅固定候选 `~/.local/share/opencode/opencode.db` 与旧 JSON 根，manifest 精确授权数据库文件和旧根，不授权 `auth.json` 或整个 OpenCode 数据目录。未确认的 macOS `~/Library/Application Support/opencode/opencode.db` 不加入候选。
- 新增 path-only `ResolveReadPath`（host call tag 16，结果 `ResolvedPath`）：宿主只复用既有 `filesystem_read` 根、HOME 展开与 canonical containment 返回规范化路径，不打开数据库、不执行 SQL。SDK 通过既有 `pipit.host.path_service` 探测新宿主，旧宿主不会收到 tag 16；探测失败时插件退回旧 JSON。
- worker 以 `SQLITE_OPEN_READ_ONLY`、`busy_timeout(50ms)` 与 `PRAGMA query_only = ON` 打开；不创建/迁移表、不写配置、不设 journal mode、不 checkpoint、不使用 `immutable=1`。分别探测 `session` / `session_v2` 的固定列并按 ID/时间合并（同时间 v2 优先），再与旧 JSON 按“DB 时间严格更新才覆盖”合并；最多 400 条，查询仍限制 1..50 且只按标题匹配，不索引消息正文、ID、目录或 Agent 名。
- 缺表/缺列、异常类型、损坏、截断、锁竞争均优雅降级到有效子集或旧 JSON；无新增后台轮询。

**验证与边界：** 真实临时 SQLite/WAL 测试验证只读、WAL 已提交可见、数据库/WAL 字节不变、无 checkpoint、400/50 上限、合并和降级；宿主 canonical containment、旧宿主回退、依赖隔离与首方包隔离验证通过。`agent-sessions` worker 2,518,528 bytes、包 2,521,652 bytes，均低于 6/8 MiB 门禁。Windows 上 bundled SQLite C 无法交叉编译到 `aarch64-apple-darwin`（缺 Apple C 工具链），真实 macOS clean build 与真实活跃 OpenCode 写者并发仍需实测。

## ADR-0040：Settings/About 内嵌为单顶层窗口并统一路由生命周期

**状态：** 已实现并随 `v0.7.0` 正式发布（2026-12-26，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.7.0；最终 `Release package` run `51896123874` 的 Windows x64、macOS arm64 与 `publish-release` 均成功）。

**背景：** Settings/About 使用独立窗口并常驻 `always-on-top` 导致焦点、层级和托盘/快捷键唤出行为割裂；同时需要保留逐级 `Esc`、自动隐藏、性能页按需计时与现有设置功能。

**决策：**

- 全应用只保留 `LauncherUi` 一个顶层 `Window`；`PipitSettings` 与 `PipitAbout` 改为同窗内嵌页面，删除用户窗口的 `always-on-top`。`RouteState` 管理 `Search`、`SettingsRoot`、`SettingsNested`、`About`、返回栈与上次设置页签，搜索词返回后保留。
- 所有路由迁移统一经 `apply_route_transition`：离开录制/设置路由先发出并清除 `SettingsCancelHotkeyRecording`，统一清旧页焦点、同步 `app-page`/路由桥属性、调整窗口尺寸并聚焦当前页。作用域热键切回 Search 也走同一入口，不再绕过录制取消。
- `Esc` 优先级：Settings 录制中仅取消录制；否则 nested → Settings root → Search；About 返回上一页。Settings/About 时搜索框隐藏、禁用且不参与焦点/快捷键链路。
- 焦点自动隐藏由 `FocusHideState` 计数抑制（原生对话框、前台交接、录制等）；Settings/About 不自动隐藏。性能计时只在窗口可见且当前为 Performance tab 时运行，所有 close/hide/主热键/托盘隐藏路径都先停止计时，重新显示时按可见性与路由恢复。
- Windows 沿用显式前台激活路径；macOS 新增主线程 `NSApp.activate(ignoringOtherApps: true)` 与 `makeKeyAndOrderFront` 桥接，不以持续置顶代替激活。

**验证与边界：** 路由栈、焦点、Esc、录制取消、作用域热键、尺寸、自动隐藏、性能计时与窗口事件测试通过；Windows 全工作区 570 passed / 0 failed。真实 macOS AppKit 激活与 Real Windows/macOS 单窗视觉、焦点、托盘、Alt+F4 仍需真机人工验收；macOS 交叉检查不编译 Swift。

## ADR-0039：Windows 与 macOS 使用独立物理修饰键和瞬时本地录制

**状态：** 已实现并随 `v0.7.0` 正式发布（2026-12-26，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.7.0；最终 `Release package` run `51896123874` 的 Windows x64、macOS arm64 与 `publish-release` 均成功）。

**背景：** 旧模型用中性修饰位和字符串别名表达热键，UI 又依赖 Slint/winit 的 `event.modifiers/text` 合成；在 Apple 平台上 Control/Meta 被错误映射，导致 Command 被当作 Control、Ctrl 无法录制，且别名无法保证用户按下的物理键真实生效。

**决策：**

- `HotkeyModifiers` 明确区分 `Windows(WindowsModifiers)` 与 `MacOs(MacOsModifiers)`，四个修饰位独立且不互为别名：Windows 为 Ctrl/Alt/Shift/Win，macOS 为 Control/Option/Shift/Command。`HotkeySpec::parse(platform, text)` 严格拒绝异平台 token 与旧别名；显示、预设、canonical 值与注册均按当前平台原生物理键映射。旧无标签值只由 `parse_legacy(platform, text)` 在当前平台迁移并按旧语义解释。
- Windows 使用 `MOD_CONTROL/MOD_ALT/MOD_SHIFT/MOD_WIN` 直接注册；macOS Carbon 将 Command/Shift/Option/Control 分别写入 `cmdKey/shiftKey/optionKey/controlKey`。冲突比较使用同一 `HotkeySpec`，`Command+Space` 给出 Spotlight/系统设置说明，不静默回退或改写用户键位。
- 录制不再由 Slint 合成：Windows 仅在录制期间安装线程作用域 `WH_KEYBOARD` hook，读取物理修饰状态并映射受支持键；macOS 使用应用本地 `NSEvent` monitor 与 keyCode/modifierFlags，不监控其他应用、不申请辅助功能/输入监控权限。两端均忽略自动重复，`Esc` 仅取消，停止/完成先移除捕获再回调，`Drop` 幂等。
- 失败/失焦/遮挡/关闭/离开 Settings/点击预设都清除捕获与 UI recording 状态；预设在录制中先取消再应用。主键与作用域热键仅在注册与保存事务成功后替换旧 guard，失败保留旧设置/旧 guard，不静默 fallback。

**验证与边界：** 协议五组物理键/迁移测试、设置事务/保存失败回滚、UI host-driven/取消测试及 Windows 本机 hook 安装释放/决策测试通过；Windows 全工作区 570 passed / 0 failed。macOS `aarch64-apple-darwin` Rust 检查通过但 Swift/NSEvent/Carbon、Spotlight 冲突和真实 GUI 录制仍需 Mac 真机验证；Windows 真实桌面 hook 捕获也仍需人工 E2E。

## ADR-0038：首方插件随应用打包、可信发现与启动同步

**状态：** 已实现并随 `v0.6.2` 正式发布（2026-12-24，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.6.2；最终 `Release package` run `51565517701` 成功，Windows clean runner 的 `install.ps1` 安装器布局验证，Windows/macOS clean runner 的首方包打包/隔离、首次同步与停用持久化验证，以及 macOS clean runner 的 `.app` 资源布局验证均已实际执行通过）。单元测试、Windows 本机脚本与工作流配置通过，clean runner CI 已实跑通过；真实 macOS 上的首启同步、插件中心交互/视觉与 UI 人工验收仍待 Mac 真机完成；macOS 包仍为 ad hoc 临时签名、未公证。

**后续注记（2026-12-26）：** 随附插件已由 ADR-0046 扩展为 `Required`/`Optional` 两类（Optional 白名单仅新增 `com.pipit.translate`）；卸载墓碑、恢复入口、五包 Windows/四包 macOS 布局与 `plugin list` 的 `bundled=required|optional|none` 列以 ADR-0046 及 `plugin-package-spec.md` V5 增补为准。Required 四插件的原规则不变。

**背景：** 四个首方插件（`com.pipit.agent-sessions`、`com.pipit.developer-tools`、`com.pipit.ide-projects`、`com.pipit.system-tools`）已随 ZIP 附带在 `plugin-packages/` 或 `Pipit.app/Contents/Resources/plugin-packages/`，但运行时只扫描用户 `installed-plugins/`，安装后仍需手工 `pipit plugin install`。同时旧 `install_package_file()` 会清掉 `state.conf` 的 disabled 状态，原生 worker 物化会提前删除旧 worker，且没有原子替换、失败回滚或孤儿 worker 回收；插件中心也无法区分随附首方与用户插件，卸载操作可能删除随附模块。

**决定：**

- **固定发现路径与可信目录。** `pipit-platform-api` 的纯函数 `bundled_plugin_packages_dir(HostOs, exe)` 是唯一发现入口：Windows 为 `<pipit.exe 目录>\plugin-packages`；macOS 仅当可执行文件严格位于 `.../<名称>.app/Contents/MacOS/<exe>` 时解析为 `.../<名称>.app/Contents/Resources/plugin-packages`，裸 `target/release/pipit`、`dist/pipit` 或任意其他路径返回 `None`。不扫描 CWD、PATH、环境变量或候选目录；目录不存在视为正常空结果。只读取直接子条目、最多 8 个；仅接受普通文件、非符号链接、`.pipitpkg` 扩展名、文件名 stem 等于包 ID、且包 ID 属于上述四个固定首方 ID 的包；必须通过 archive/manifest/当前 `NativeTarget` 匹配校验。未知 ID、文件名不符、重复 ID、坏包、非当前目标三元组、符号链接/非普通文件均跳过并写入报告，不删除未知文件，不在宿主内执行不可信包。
- **可信 `bundled` 身份。** `InstalledPlugin.bundled` 仅由“当前应用随附目录中通过校验的首方包 ID 集合”计算，非持久化；不依赖清单 `author = Pipit` 或配置。用户目录已有更高版本时仍标记 bundled；无随附目录的便携/开发 exe 下所有插件 `bundled = false`；用户手工安装同 ID 包不会变成 bundled，除非当前随附目录确实提供该可信 ID。`SettingsInstalledPluginItem`、`SettingsInstalledPluginRow` 与 Slint 行同步 `bundled` 字段；插件中心列表显示“随附首方”徽标（用户插件仍为“第三方”）、详情显示“随应用提供，可停用，不随用户卸载”，且 bundled 插件不显示卸载按钮。宿主 handler 与 CLI 卸载入口同样拒绝 bundled（返回可见错误，不删除包、worker、state、设置或数据）；无随附目录的裸 exe 与普通用户插件卸载语义不变。
- **启动/CLI 自动同步与状态规则。** GUI 正常启动在 `load_installed()` / catalog / plugin runtime 初始化前同步一次；CLI 的 `list`、`smoke`、`enable`、`disable`、`install`、`uninstall` 在动作前同步，`validate`、`pack`、`init` 不触发同步。按固定首方 ID 处理：无同 ID 包或已有文件无法解析时安装随附包；已有有效版本低于随附版本时升级；版本相等即使字节/摘要不同也保留现有包；已有更高版本保留用户版本；版本号仅接受数值点分比较（`0.10.0 > 0.9.0`），无法识别时因不能证明更新而保留现有有效包。`state.conf` 的 disabled 集合在安装/升级/显式安装中永久保留（只有用户显式 `enable` 清除 disabled）；新装未列 disabled 默认 enabled。同步不调用会清 disabled 的旧 `install_package_file()` 语义；`install_package_file_in`/CLI 显式安装遵守同一状态保留规则。
- **逐插件事务与 worker 安全。** 每个首方包独立处理，单包失败不阻塞其他包或主程序启动，返回有界报告（`installed`/`upgraded`/`kept`/`failed`，失败项含 ID 与裁剪错误）。原生包先在不删除旧包/旧 worker 的前提下物化新 `plugin-workers/<id>.<digest>[.exe]`；随后将包字节写入安装目录同文件系统临时文件并 `flush/sync_all`，再原子替换目标（Windows `ReplaceFileW` 回退 `MoveFileExW`，macOS 同目录 `rename`；目标不存在时同样安全 rename）；只有包提交成功后才清理该 ID 的旧内容寻址 worker。失败时清理新临时文件与新创建的 worker，旧包与旧 worker 保持可用；崩溃遗留的孤儿 worker 在后续加载/同步阶段按当前包引用摘要回收，清理仅针对该 ID，不影响其他插件。
- **CLI 与 UI 可观测性。** `plugin list` 保留原列顺序，在末列追加 `source=bundled|user`；空列表输出 `No plugins installed.`。`plugin list/smoke/enable/disable/uninstall` 先同步并把同步失败警告写到 stderr 后继续列出/处理其他插件。`plugin uninstall <id>` 对可信随附插件返回非零错误且不删除任何文件；`plugin install <PATH>` 若目标 ID 属于当前可信随附目录，仅接受严格高于当前已安装版本，低于/等于或无法比较时返回非零错误，更新成功仍为 bundled 且保留 disabled。插件中心通过 `SettingsSnapshot.bundled_warning` 非阻塞提示同步失败；宿主 GUI 的插件安装/卸载 handler 也复用同一 bundled 策略。
- **打包、安装与工作流。** `scripts/validate-first-party-plugins.ps1` 增加 `-PackOnly` 作为 Windows 首方包唯一打包入口（共享首方列表/构建/pack 逻辑）；`tools/install.ps1` 调用它并在安装目录创建 `plugin-packages/` 复制四个 `.pipitpkg`，`-SkipBuild` 缺少现成 release exe 或四个包时给出明确错误。`tools/build-macos.sh` 保留并在签名验证后检查 `Pipit.app/Contents/Resources/plugin-packages/` 四包。`release.yml` 增加隔离 `LOCALAPPDATA`/`APPDATA` 下 `dist\pipit.exe` 首次 `plugin list`（不执行 install）、disable 持久化与 `tools/install.ps1 -SkipBuild -NoLaunch -NoStartWithWindows` 安装后四包布局/首次同步验证；`macos-package.yml` 增加隔离 HOME 下 `.app` 首次同步、disable 持久化与裸 `dist/pipit` 不使用随附目录的验证。裸 exe 首方验证脚本（ps1/sh）继续 pack/validate/install/list/smoke/uninstall，检查 `source=user` 且卸载可用。
- **约束不变。** 本变更不修改 `.pipitpkg` 格式、插件协议/SDK/RPC/权限/沙箱/worker 协议；不新增第三方依赖；不联网更新、不修改 macOS 系统设置、不内嵌包进 exe、不承诺 macOS 公证/Developer ID 签名。实现与发布准备阶段未修改版本号、发布说明、tag/Release 或远程；后续由独立发布准备与工作流将本变更纳入并随 `v0.6.2` 正式发布。

**验证：** `pipit-platform-api::paths` 覆盖 Windows exe 同目录、macOS `.app/Contents/MacOS` → `Contents/Resources/plugin-packages`、裸 macOS exe 无结果；`bundled_plugins` 覆盖数值点分版本比较、坏包/未知 ID/文件名不符/错误目标/非普通条目跳过且不删除、空/低/等/高/损坏本地包状态矩阵、disabled 保留、worker 旧文件物化期保活与提交后清理、失败回滚与重试、孤儿 worker 回收、单包失败隔离、`author=Pipit` 不授予 bundled、高本地版本仍 bundled、bundled 卸载拒绝与用户插件卸载；launcher CLI 测试覆盖同步触发边界、`plugin list` 的 `source=` 末列、disable/enable 持久化、bundled uninstall 错误、显式安装 bundled 仅接受更高版本并保留 disabled、普通用户插件重装保留 disabled；协议/UI 快照测试覆盖 `bundled` 字段传递与 `bundled_warning` 展示。Windows 本机通过首方打包/验证脚本与隔离安装/首次同步烟测（具体结果见 `docs/status.md`）。

**影响：** 用户从完整安装包/安装脚本/完整 ZIP 启动后无需手工安装即可直接看到四个首方插件；停用状态跨升级/重启保留，高版本不降级，同版本不反复覆盖。插件中心 UI 能明确区分随附首方，但真实 macOS 上的首启同步、`.app` 资源路径、插件中心徽标/按钮与失败提示的视觉与人工交互仍须在 Mac 主机人工验收；Windows clean runner 的 `install.ps1` 安装器布局验证，Windows/macOS clean runner 的首次同步与停用持久化验证，以及 macOS clean runner 的 `.app` 资源布局验证已由最终 `v0.6.2` 工作流实际执行通过。该变更不涉及插件包格式或协议版本，已纳入并随 `v0.6.2` 正式发布（2026-12-24）。

## ADR-0037：平台中立热键语义与事务式注册

**状态：** 已实现并随 `v0.6.2` 正式发布（2026-12-24，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.6.2；最终 `Release package` run `51565517701` 成功，macOS clean runner `cargo test --workspace --locked` 508 passed / 0 failed（平台门控后的全部适用 workspace 测试），含 `paths::tests::bundled_plugins_are_resolved_only_from_the_host_executable_layout` 实测通过）。协议/平台/宿主/UI 单元测试、Windows 工作区门禁与 `aarch64-apple-darwin` 交叉检查通过；真实 Mac 上的 Carbon 注册、Spotlight 冲突提示与设置页交互仍待 Mac 真机人工验收；macOS 包仍为 ad hoc 临时签名、未公证。

**背景：** 原 `HotkeySpec` 使用 `win` 位且 `label()` 固定输出 `Win`/`Alt`；macOS 设置页仍显示 `Win`，录制器把 `meta` 拼成 `Win+`，仅 `GlobalHotkey::shortcut()` 做字符串替换。启动与 macOS/Windows 注册层还会在默认键失败时自动改试 `Ctrl+Alt+Space`，导致 macOS 上无法准确设置 `Command+Space`、冲突后热键被静默改写为 `Ctrl` 组合，且失败原因未进入设置页状态。

**决定：**

- **协议与持久化。** `HotkeySpec` 的 `win` 改为 `meta`（Command/Win/Super 语义）；`parse` 接受 `Ctrl/Control`、`Alt/Option/Opt`、`Shift` 与 `Win/Windows/Super/Meta/Cmd/Command`，主键规则不变；`canonical()` 固定输出 `Ctrl → Alt → Shift → Meta → Key`（如 `Command+Space` → `Meta+Space`）。`settings.conf` 的 `hotkey` 与 `scope_hotkey.*` 统一以 canonical 形式保存；旧 `Alt+Space`/`Ctrl+Alt+Space`/`Win+Space` 配置继续可读。删除平台文案 `HotkeySpec::label()` 与 `fallback_ctrl_alt_space()`。
- **平台显示与预设。** `pipit-platform-api` 的纯函数按平台生成显示名与预设：Windows `Ctrl/Alt/Shift/Win`，预设 `Alt+Space`、`Ctrl+Space`、`Ctrl+Alt+Space`、`Alt+Q`；macOS `Control/Option/Shift/Command`，预设 `Option+Space`（canonical `Alt+Space`）、`Control+Option+Space`（`Ctrl+Alt+Space`）、`Option+Q`（`Alt+Q`）、`Control+Option+Q`（`Ctrl+Alt+Q`）。不以 `Command+Space` 或 `Control+Space` 作为 macOS 默认预设，但两者仍可录制、解析并尝试注册。`pipit-platform` 暴露当前平台标签/修饰键提示/预设列表；设置页当前热键、作用域热键、状态栏、成功/失败提示与各平台 `GlobalHotkey::shortcut()` 都经同一规则生成，不再各自替换字符串。
- **类型化错误与冲突说明。** 注册 API（`register`、`register_spec`、`register_bindings`）返回 `HotkeyRegistrationError::{Conflict, Invalid, Backend(String)}`；Windows `1409` 与 macOS Carbon `-9878` 映射为 `Conflict`，无效修饰/按键映射为 `Invalid`，其余后端详情裁剪到 240 字符。macOS 的 `Command+Space` 冲突说明会提示它已被系统或其他应用占用（macOS 默认通常使用 Spotlight），说明 Pipit 不修改系统设置，并引导用户到「系统设置 → 键盘 → 键盘快捷键 → 聚焦」手动关闭/更改后重试，或改用 `Option+Space` / `Control+Option+Space`；其他冲突仅用通用占用提示。不做占用预查询，也不修改 macOS 系统快捷键设置。
- **录制器与设置页快照。** UI 录制器输出中立 token（`Ctrl+/Alt+/Shift+/Meta+`，Space 为 `Space`）；单独按修饰键不提交，Esc 继续取消。设置页预设按钮改由宿主快照提供（canonical spec + 平台标签），激活态按 canonical spec 或平台标签比较；快照包含当前 canonical spec、是否已注册、状态文案、非阻塞警告/错误文案与预设列表，启动或重绑失败时设置页持续显示原因，而非只依赖临时反馈条。
- **启动与事务式重绑。** 启动时只尝试用户保存（或默认 `Alt+Space`）的精确热键：失败不写 `settings.conf`、不改内存热键、不切换到 `Ctrl+Alt+Space` 或任何其他键，`hotkey_guard` 保持空并记录可见错误。即时重绑先解析；若新 spec 与当前已注册 guard 相同则直接成功且不释放/不重复注册；否则在旧 guard 存活时注册新键，只有注册成功且 `settings.save()` 成功后才替换 guard、更新设置与状态。注册失败时旧 guard 与旧设置原样保留（原本无 guard 则保持无 guard）；保存失败时丢弃新 guard 并保留旧 guard 与旧设置。作用域热键按 scope 保活独立 `GlobalHotkey` guard（统一经 `register_spec`，数量仍受 16 上限约束）：设置/修改在旧 guard 与旧配置存活时仅注册新增或变更的键，保存成功后才提交新 guard/新配置并释放旧 guard；清除同样先保存、成功后才释放旧 guard。跨作用域冲突、与主热键冲突、注册失败或保存失败都会回滚整个编辑，保留全部旧 guard 与旧设置（新 guard 被释放），设置页反馈含冲突 scope 与热键信息；同一 spec 对已生效 guard 且设置未变时幂等成功、不重注册也不保存。启动与插件/作用域重建路径按磁盘配置同步保活未变更 guard、逐项处理失败并输出可见警告（stderr 与设置页反馈），不静默替换用户键位或回退到其他键。

**验证：** 协议覆盖别名归并、canonical 顺序、`Win/Meta/Command` 等价、旧配置回读与非法组合；`pipit-platform-api`/`pipit-platform` 覆盖 Windows/macOS 显示与预设、冲突错误码到 `Conflict` 的纯映射及后端裁剪；宿主覆盖主热键事务重绑（新键冲突保留旧 guard/设置、保存失败回滚、同键重绑不自我冲突、仅保存成功后替换）、作用域热键 fake registrar 事务（跨作用域冲突保留旧 guard/设置且错误含 scope/热键、保存失败释放新 guard 并保留旧 guard/设置、成功替换释放旧 guard 并保存、清除保存失败保留旧 guard、清除成功释放旧 guard、同 spec 幂等不重注册不保存、重建路径逐项冲突产生警告）、启动失败不尝试 fallback、macOS 快照标签/预设与冲突提示；UI 覆盖 `Meta` 录制 token 及快照状态/预设渲染。`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（506 passed / 0 failed）、`cargo check --workspace --target aarch64-apple-darwin --all-targets --locked`、`cargo clippy -p pipit-ui -p pipit --target aarch64-apple-darwin --all-targets --locked -- -D warnings` 与 `git diff --check` 通过。

**影响：** Windows 既有显示与预设保持不变；macOS 显示/录制/注册统一到 Command/Option 语义，冲突失败不再被静默改成 Ctrl 组合。真实 macOS 上的 Spotlight 冲突提示、Carbon 注册冲突与设置页交互仍须在 Mac 主机人工验收；该变更不涉及插件协议/SDK/权限/模型或 Windows 系统设置；发布版本号由独立发布准备提交更新，该变更随后已纳入并随 `v0.6.2` 正式发布（2026-12-24）。

## ADR-0036：macOS 弹窗使用 Skia 渲染器并保持平台隔离

**状态：** 已接受、合并并随 `v0.6.1` 正式发布（2026-12-24，Release https://github.com/Floating-Dreaming/pipit/releases/tag/v0.6.1）；正式 `Release package` 工作流 `51508548795` 的 Windows x64（12m29s）、macOS arm64（8m48s）与 `publish-release`（16s）均成功。Windows 门禁、macOS 交叉编译、Windows 本机 UI 基准烟测与四首方插件包隔离验证通过；真实 macOS 透明合成与视觉验收仍待人工执行。

**背景：** macOS 弹窗的透明边距与半透明外扩阴影会显示为不透明黑块。根因是当前 macOS 使用 Slint 软件渲染器，而锁定的 `softbuffer 0.4.8` CoreGraphics 呈现固定以 `CGImageAlphaInfo::NoneSkipFirst` 创建图像，丢弃透明通道；winit 的透明/无边框属性与 `with_has_shadow(false)` 只能关闭窗口外观，不能恢复内容像素的 alpha。Windows 的软件渲染路径不受影响，且插件功能不依赖 UI 渲染器。

**决定：**

- macOS 的 `pipit-ui`/launcher 启用 Slint `renderer-skia`，并在 `select_backend()` 明确选择 `"skia"`；Windows 与其他非 macOS 目标继续使用 `renderer-software` 和 `"software"`。共享 workspace 依赖不再统一启用软件渲染器，两个 Slint 直接依赖方按 `cfg(target_os = "macos")` 分平台声明 feature。
- macOS 保留 winit 窗口属性钩子：透明表面、无边框并关闭 NSWindow 原生阴影，让 Skia/WGPU（Metal）对透明与半透明阴影进行合成。
- `render_preview` 等 examples/tests 继续使用软件渲染器：仅在 `pipit-ui` 的 `dev-dependencies` 中启用 `renderer-software`。发布构建不激活 dev-dependency，因此 macOS normal/release 依赖树只含 Skia，Windows normal/release 依赖树只含 software。
- 渲染器切换仅限宿主 UI 呈现层；插件清单、SDK、宿主/RPC、权限代理、WASM/原生 worker、动作与设置契约均不改变。

**验证：** `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked`（482 passed / 0 failed）通过；`cargo check --workspace --target aarch64-apple-darwin --all-targets --locked` 与 `cargo clippy -p pipit-ui --target aarch64-apple-darwin --all-targets --locked -- -D warnings` 通过。依赖树确认 Windows 仅启用 `renderer-software`、macOS normal/release 仅启用 `renderer-skia`；`Cargo.lock` 只新增 Skia 相关传递包 `gbm 0.18.0`、`gbm-sys 0.4.0` 与依赖边，无既有版本升级。

**影响：** macOS 构建将编译并携带 Skia/WGPU 原生库，正式 `Release package` 工作流已在 macOS runner 成功完成 macOS arm64 构建、打包与发布（见 `docs/status.md`）；真实 macOS 弹窗透明合成、圆角/阴影、窗口焦点/拖拽、输入法与声明式页面视觉仍待人工验收，且 macOS 包仍为 ad hoc 临时签名、未公证。macOS 的后端级 `has_shadow(false)` 钩子也会作用于 About 等窗口，与现有 Windows 全局窗口钩子同层级；后续如有需要可在各弹窗窗口创建后改为按窗口设置。该修复已随 `v0.6.1` 正式发布（2026-12-24）；真实 macOS 人工视觉验收仍为后续待办。

## ADR-0035：插件清单 V4 与静态上下文动作契约

**状态：** 已接受并实现（2026-12-23，v0.6.0）。

**背景：** 普通文件/文件夹结果需要由插件提供上下文动作，同时不能在搜索、翻页或仅展示菜单时启动 worker。原 V1–V3 清单没有上下文动作声明；若由宿主硬编码产品动作，会把插件能力塞回主程序，也无法让第三方原生产出受控的文件/文件夹动作。上下文动作还必须只接收宿主信任的目标，不能用插件结果、窗口标题或 selection 元数据伪造路径，并在执行前防止目标或插件已变化。

**决定：**

- **V4 清单与静态声明。** 新增 `PIPIT-PLUGIN-V4` 头；解析器继续接受 `PIPIT-PLUGIN-V1`/`V2`/`V3` 旧包。仅 V4 允许 `[context_action.<id>]`，V1–V3 出现该节直接拒绝并提示需要 V4 头。`[context_action.<id>]` 仅允许 `runtime = native` 或 `runtime = wasm`（`declarative` 被拒绝），每插件最多 16 个且 ID 唯一；`label` 非空且不超过 64 字符且不含控制字符，`command` 为合法 command ID（执行时作为 `ActionRequest.command_id`，无需另声明为 `[command.*]`），`targets` 为 `file`/`folder` 的非空子集，`platforms` 省略时默认 `windows` 与 `macos`、显式值只能为其非空子集，`priority` 省略时默认 `50`、取值 0–100；未知/重复字段或节被拒绝。静态声明不启动 worker、不授予额外权限；只有用户选择动作且宿主重验通过后才调用插件的 `execute`。
- **宿主信任边界与目标上限。** 上下文目标只由宿主自己拥有的文件/文件夹结果创建（`host.files` / `host.path`），插件结果、应用、URL、命令、窗口和进程永不附带上下文目标。宿主目标要求非空 UTF-8、绝对本地路径、无控制字符、无 `..` 分量且 **≤2048 字节**；这比协议/SDK 的 `ContextActionArgument.target.path` 字段上限 **4096 字节** 更严格，宿主也不会把 `file://`、Remote/SSH/WSL/Dev Container URI 或相对路径当作本地目标。路径与 `selection` 分离：允许的路径来源只有宿主 `target.path`，不能从 `selection.item_key` / `selection.source` 或结果/窗口标题反推路径或持久化 selection 作为权限依据。
- **动作层级、展示与分页。** 动作面板打开时才从已安装且已启用的 `native`/`wasm` 插件收集静态动作，按目标类型和当前平台过滤，不因搜索或翻页调用 worker。同一目标按 `priority` 降序、`plugin_id` 升序、`action_id` 升序排序，最多保留 24 项；面板固定顺序为宿主内置动作 → 插件上下文动作 → 结果辅助动作。动作总数 ≤9 时单页显示全部；>9 时每页 8 个实际动作并追加“更多操作（N）…”“返回”导航。弹层高度受限于原窗口、标题固定，动作列表在受限视口内可滚轮/拖拽滚动，溢出时显示滚动指示，键盘选择变化自动把选中行滚入视野。
- **固定参数契约与 SDK。** 宿主执行时把 `ContextActionArgument` 的规范紧凑 JSON 放入 `ActionRequest.argument`：`schema_version` 必须为 1，`action_id` 为 1–48 字节小写 ASCII ID，`target.kind` 为 `file`/`folder`，`target.path` 非空且字段上限 4096 字节，`selection.item_key` 非空且 ≤256 字节，`selection.source` 为 1–64 字节合法小写来源 ID，整段最多 8192 字节；编码字段顺序与转义稳定。`pipit_plugin_sdk::context::ContextActionArgument::decode_json` 与 `encode_json` 在 native/WASM SDK 中共用同一严格契约，解码拒绝缺失、未知、重复、类型错误、尾随内容/逗号及超限值。插件仍须精确映射 `action_id`、拒绝未知 action/目标类型、重新校验 `target.path`（如本地绝对、≤2048 字节、无控制字符/`..`），并通过结构化 argv 传单个路径，不拼 shell。
- **执行前快照重验。** 面板收集动作时为每个候选保存快照：结果键、完整宿主目标、插件 ID/名称/版本/权限、动作声明与 command。执行前重新核对当前选中结果键、当前目标与快照完全一致、目标路径/来源仍有效、当前平台、command 与动作 targets/platforms、插件仍安装且启用、运行时仍为 native/wasm、插件版本/名称/权限未变，以及动作 ID 仍存在且声明完全一致；任一变化都拒绝执行、不调用 worker，并显示固定提示“目标或插件已变化，请重试”。参数在重验通过后才编码发送。
- **旧包与宿主升级顺序。** v0.6.0 宿主继续兼容 V1–V3 包；带 `context_action` 的 V4 包只能在支持 V4 的宿主（v0.6.0 及以上）安装/使用，旧宿主会因未知清单头拒绝 V4 包。用户必须先升级 Pipit 到 v0.6.0，再安装或更新 V4 插件（例如 `com.pipit.ide-projects` 0.2.0）。旧包不能借此使用 V4 上下文动作。
- **信任模型不变量。** `runtime = native` worker 仍是用户明确安装的受信代码，以独立进程运行并可绕过宿主 API，不是安全沙箱；上下文动作契约不改变这一点。WASM worker 继续受 `plugin-host` 强制隔离与 capability 限制。IDE 项目插件 0.2.0 是首个 V4 参照实现：13 个静态文件夹动作精确映射 13 个 provider，仅接受文件夹目标，使用独立 2048 字节路径校验（不沿用旧 `open`/扫描的 1024 字节上限）。

**验证：** `pipit-protocol` 覆盖 V4 头、V1–V3 拒绝 `context_action`、native/wasm/declarative 限制、字段/重复/上限（16）与 ZIP/文本解析；`pipit-plugin-sdk` 覆盖固定 schema 编码/严格解码；launcher 覆盖筛选排序、24 项上限、分页、目标校验与全量快照失效；IDE 插件覆盖 13 动作映射、路径边界（1024/1025/2048/2049）、ignore selection、FakeHost 聚焦/回退/错误与权限/设置兼容。v0.6.0 收口时 `cargo test --workspace --locked` 为 482 passed / 0 failed。

**影响：** 上下文动作完全由插件静态声明，不依赖本机是否安装目标程序（未安装时仍显示并由错误提示暴露尝试候选）；窗口标题匹配与聚焦始终是 best-effort。V4 引入严格升级顺序，发布说明与用户文档必须提示先升级宿主再安装 0.2.0。原生插件仍不是安全沙箱，只有 WASM 具强制隔离。

## ADR-0034：双平台安装包由各自宿主构建并保留校验和

**状态：** 已接受并接入（2026-12-22）。

**背景：** Windows 主机不能链接 AppKit/Swift 或生成可验证的 Mach-O 应用包，而原有 `tools/build-macos.sh` 只构建启动器和 WASM 宿主，没有生成四个原生插件包。新增的 IDE 项目插件也最初只识别 Windows 的 VS Code 与 JetBrains 数据路径，因此仅把可执行文件换成 macOS 目标不足以得到可用安装包。

**决策：**

- `tools/build-macos.sh` 在宿主 Mac 上同时构建启动器、WASM 宿主和四个原生插件，按当前 target triple 打包 `.pipitpkg`，先在隔离 HOME 中完成 validate、install、smoke、uninstall，再生成包含 `Pipit.app`、插件包、文档和 `SHA256SUMS.txt` 的 ZIP。
- `.github/workflows/macos-package.yml` 通过手动 `workflow_dispatch` 在 `macos-latest` arm64 runner 上执行格式、Clippy、全量测试和 macOS 打包脚本，只上传 Actions artifact，不默认发布或覆盖 GitHub Release。
- Windows 安装包仍由 Windows 工具链生成；两个平台的 ZIP 都携带同一代的文档或插件包，并在各自产物目录写入 SHA-256 校验和。macOS 构建继续使用临时签名 `codesign -s -`，公证与 Developer ID 分发不在本决策范围内。
- IDE 项目插件同时声明 Windows 与 macOS 的文件根，解析 Windows drive/UNC 与 POSIX 路径，并识别两平台的 VS Code、VSCodium 和 IntelliJ IDEA 应用名称。

**影响：** macOS 包可以从已推送提交在 Apple Silicon runner 上重复产出，四个原生插件也能在真实 macOS 上完成隔离加载和查询验证。临时签名产物仍会触发 Gatekeeper 提示，不能当作已公证的正式发行版；Windows 与 macOS 的构建和验证也保持独立，避免用交叉编译结果代替真机测试。

## ADR-0033：原生插件按目标三元组分发可执行文件

**状态：** 已接受并实现（2026-12-22）。

**背景：** `runtime = native` 的四个第一方 worker 源码可以交叉编译到 Apple Silicon，但 v3 归档把根目录 `plugin.exe` 和 Windows `MZ` 头写成唯一原生入口，导致 macOS 无法安装这些插件，也无法为后续 Linux 预留实现。原生 worker 需要保留独立进程、超时和强杀能力，不能简单改成只能使用 WASM。

**决策：**

- `.pipitpkg` 继续使用现有清单版本，归档新增目标路径 `native/<target-triple>/plugin`，Windows 使用 `plugin.exe`。一个包最多包含 8 个目标，每个可执行文件上限 6 MiB，整个归档与总解压大小仍各上限 8 MiB。
- 协议显式列出支持的 Rust target triple，不在安装时执行任意目标名。`pipit-plugin` 当前目标只接受精确匹配；旧根目录 `plugin.exe` 映射为 Windows x86-64 legacy 目标。
- 归档读取按 Windows、macOS、Linux 分别校验 PE `MZ`、Mach-O 或 ELF 文件头；缺失当前目标时不执行，并向用户列出包内可选目标。
- 宿主按当前目标和内容摘要释放文件；Windows 保持 `.exe`，macOS/Linux 使用无扩展名并由平台适配器设置仅当前用户可执行权限。

**影响：** 四个第一方原生插件的协议与凭据逻辑无需重写，只需按目标打包；可以为单一目标发布，也可以在同一包中携带多个目标。旧 Windows 包继续兼容。插件自身的系统路径和应用识别仍须按平台适配并验证，原生插件也仍不是安全沙箱；macOS 的发布签名、公证和实际运行验收属于后续发布工作。

## ADR-0032：应用通过统一平台入口选择宿主服务

**状态：** 已接受，平台边界重构完成（2026-12-22）。

**背景：** ADR-0030 与 ADR-0031 已补齐实验性 macOS 能力，但启动器和 UI 仍直接依赖 `pipit-platform-windows`，AppKit、Win32 与非 Windows 占位实现继续放在同一个 crate。各业务模块也直接读取 `LOCALAPPDATA` 等系统环境变量。这样虽然 macOS 可以运行，但新增 Linux 或调整某个系统实现仍会触及启动器代码。

**决策：**

- 增加 `pipit-platform-api`，保存无操作系统依赖的能力状态、数据目录契约及纯路径解析。路径解析区分配置、数据和缓存，Windows 保持 `%LOCALAPPDATA%\Pipit`，macOS 使用 Application Support/Caches，Linux 使用 XDG 目录。
- 增加 `pipit-platform` 作为应用唯一依赖的平台入口。启动器与 UI 不直接依赖具体平台实现；操作系统在编译期选择适配器，权限、桌面会话等易变条件通过运行期能力状态上报。
- 缺失能力必须返回明确错误或 `Unavailable` / `RequiresPermission` 状态，不再用成功返回的空集合或 `false` 冒充实现。
- Linux 先提供独立、显式不支持的适配器，只实现已经可复用的标准路径契约；后续 X11、Wayland 与桌面门户差异在 Linux 适配器内部处理。
- 不再在仓库级工具链文件里固定 Windows 主机三元组。Windows 发布作业固定安装 GNU 工具链，macOS/Linux 使用各自宿主工具链。
- 具体系统实现拆分为 `pipit-platform-windows` 与 `pipit-platform-macos`。前者只包含 Win32、DPAPI、Windows Shell 等 Windows 代码；后者独占 AppKit、Accessibility、Keychain、Carbon 与 LaunchAgent 代码和 Swift 桥接。`pipit-platform` 按目标系统二选一，目标依赖图不包含另一系统的适配器。

**迁移边界：** 启动器、UI、目录搜索与平台相关缓存已经只依赖 `pipit-platform`，现有 Windows 与 macOS 行为由各自 crate 保留；旧 Windows crate 中的 macOS 分支、Swift 源码及构建逻辑已移除。Linux 适配器目前只保证平台契约可编译并给出明确能力缺口，不代表 Linux 桌面功能已实现。

## ADR-0026：分层准确匹配、文件二级作用域与可配置结果预览

**状态：** 已接受（2026-12-20）。

**驱动因素：** 用户明确把名称搜索限制为三类可解释规则：中文名支持全拼与拼音首字母，不使用英文翻译别名；拉丁名称支持连续片段与多单词首字母，例如 `Clash Verge` 支持 `cl`、`ver`、`ge`、`cv`，但不支持把非连续字母拼成 `ch`；文件内容搜索复用同一规则。既有文件结果把名称、文件夹、内容混在一个作用域，且没有逐分类预览与输入框层级导航；搜索结果中还会出现 `PID` 之类说明文字被误命中、以及 `profile_info` 排在 `pipit` 之前的问题。

**决策：**

- `pipit-catalog::SearchText` 增加 `word_initials`：拉丁词组取每词首字母，支持 camelCase 边界与中英混排；普通名称仍只做连续子串，不引入编辑距离或任意子序列模糊匹配。中文内容继续按完整音节边界匹配全拼与首字母。
- 内容搜索按空白拆词并要求同一行全部命中；先做小写连续子串快速判断，未命中时再惰性构建 `SearchText`，避免为每行无条件生成拼音索引。
- 名称匹配规则拆为可排序层级：`exact`、`keyword_exact`、`pinyin_full`、`pinyin_initials`、`prefix`、`word_initials`、`substring`、`keyword`、`context`。默认顺序为“完全匹配 → 精确关键词 → 完整拼音 → 拼音首字母 → 名称前缀 → 分词首字母 → 名称包含 → 关键词 → 分类与说明”；每层使用 100,000 的严格分档，因此重排后规则顺序优先于分类加成。`settings.conf` 以 `search.priority=...` 持久化，设置页支持上下移动；缺失或未知规则会被丢弃并按默认顺序补齐。
- 进程结果的 `PID` 说明文字不再参与匹配；窗口结果（`FocusWindow`）与进程终止结果在综合分中额外降档，保持“可启动匹配优先于窗口与进程结果”的既有约束。
- 在既有“文件”主作用域下增加三个二级作用域：`文件 › 文件夹`、`文件 › 名称`、`文件 › 内容`。输入框徽标显示层级路径；旧 ID `folders` / `content` 分别迁到对应子作用域。二级分类不再生成“全部”胶囊，改为轻量文字 Tab 加 accent 下划线，保留悬停底色，不再使用实心蓝色胶囊与前置箭头占位。
- 结果跨多个分类且可导航时，每类先显示可配置的预览条数；一旦该类超出预览条数就插入“查看全部”行。点击或回车进入目标子作用域，展示该类别在结果上限内的全部匹配，并隐藏与当前叶子分类重复的分组标题。名称区做上下文命名：文件作用域内用“名称 / 内容”，全部分类内用“文件名称 / 文件内容”。
- `settings.conf` 新增独立键 `results.limit`（10–50，默认 50）与 `results.section_limit`（3–10，默认 5）。`suggestions.limit` 只控制空白首页历史、推荐和最近项目，不再被误当作实际搜索上限；`results.limit` 控制实际搜索结果与进入分类后的展示条数。
- 键盘导航使用 `nav-zone` 四区状态：`0` 输入框、`1` 一级分类、`2` 二级分类、`3` 结果列表。输入框内 `↓` 进入当前可见的分类区域（有二级分类时直接到二级栏），`↑/↓` 在四个区域之间往返，结果第一项按 `↑` 返回分类栏、再按 `↑` 回到输入框；`←/→` 在当前所在区域切换一/二级分类，`Tab`/`Shift+Tab` 切换一级分类，`Alt+←/→` 也切换一级分类。输入框仍在文本边界用 `←/→` 切分类，普通字符输入会自动回到输入区。
- 作用域切换只聚焦输入框，不调用 `set_query` 重写相同文本；只有剥离内联作用域关键词时才更新文本，因此鼠标、Tab、“查看全部”与方向键导航不会重置光标。

**验证与边界：**

- 单元测试覆盖多词片段与首字母、拒绝 `ch` 散射拼法、中英文别名隔离、内容拼音匹配、文件二级面包屑、二级分类不含“全部”、分类预览与“查看全部”目标映射、方向键四区往返、设置夹取与往返、匹配优先级重排与补齐、`pipit` 与 `profile_info` 的默认顺序、窗口结果降档、重聚焦保持光标。
- `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 均通过。
- 仍不提供通用拼写纠错、语义搜索或任意跨词散射匹配；这是有意的准确率与延迟取舍。

## ADR-0009：先交付可用的本地 Raycast 式工具

**状态：** 已接受（2026-12-19，用户明确调整交付顺序）。

**背景：** M0-01 的工程验证壳不能满足用户对实际产品的要求。用户明确要求先得到一个可日常使用、能替代 Raycast 大部分本地功能的 Windows 工具，而不是继续展示演示数据页面。

**决策：**

- 优先实现本地启动器闭环：`Alt + Space` 热键、紧凑命令面板、真实应用与常用目录文件、网页搜索、计算器、可选剪贴板历史、常用度、托盘和单实例。
- UI 保持 Raycast 式信息层级与键盘路径，但不复制 Raycast/uTools 的品牌、素材或专有实现。
- 保留安全边界：无 Node/WebView/Chromium；剪贴板必须主动开启，只读文本并跳过敏感格式，仅内存保存；外部网页只在用户执行时打开。
- 在插件生态之前先交付可安装、可卸载、可自包含运行的 release，并保留版本资源与图标。

**后果：**

- 当前版本先形成可用产品，但部分查询、目录与动作逻辑位于 `apps/launcher`；进入第三方插件阶段前必须按 ADR-0001/0002 迁回 `kernel`、`catalog`、`storage` 边界。
- 文件搜索是常用目录的启动快照，不是完整磁盘索引；应用和文件优先显示真实 Shell 图标，提取失败时回退到低饱和字母/汉字图标。
- WASM Component 运行时、插件市场、图形化 Quicklink 编辑、AI、账号与同步仍不在当前交付中。
- Slint Royalty-free 2.0 的发布署名条件不因本次调整而取消。

本文件记录已经确认的决策。若实现发现必须改写，新增一条后续 ADR 说明原因、影响和迁移方式，不直接删除历史。

## ADR-0010：视觉与交互按 Raycast 式单列信息层级实现

**状态：** 已接受（2026-12-19，用户明确要求按 Raycast 交互重做）。

**背景：** 初版的双栏面板、常驻详情预览、彩色字母块和大量操作按钮更像工程演示，不符合用户对 Raycast 式紧凑、键盘优先启动器的预期。

**决策：**

- 使用固定的 720×490 逻辑像素紧凑面板，单列结果列表，顶部搜索框，底部一行键盘提示。
- 空查询只显示前 10 条建议，并优先展示已安装应用与常用条目；查询后展示完整匹配结果，不再用右侧常驻预览挤占结果空间。
- 行内只显示图标、主标题、次要信息和右侧分组；操作性 affordance 统一放在底部键盘提示，避免重复按钮。
- 真实 Shell 图标优先；提取失败时使用低饱和回退图标，不使用高饱和彩色字母块。
- 失焦隐藏只隐藏窗口，不把之前的前台窗口抢回；`Esc`、热键切换和托盘操作才恢复前台。
- 视觉实现不复制 Raycast/uTools 的品牌、素材、图标或专有布局。

**原因：** 这是用户对“可用产品而不是演示壳”的直接要求，同时保持 Slint 软件渲染、无 WebView、无 Node 的安全与性能边界。

**后果：**

- 增加 `crates/ui/examples/render_preview.rs` 离屏渲染工具，用于在没有交互桌面时按实际像素检查界面。
- 高 DPI 下窗口按固定逻辑尺寸重设，避免首次显示沿用旧窗口大小。
- 仍受 Windows 锁屏限制，无法在本轮完成所有窗口管理/进程/Quicklink 的鼠标键盘 GUI 回归；这些路径由单元测试覆盖，不能宣称已全部实测。

## ADR-0011：动作面板、拼音检索与可选加密剪贴板持久化

**状态：** 已接受（2026-12-19，继续朝可日常替代 Raycast 大部分本地功能推进）。

**决策：**

- 引入 `Ctrl + K` 动作面板，动作由选中条目的 `Action` 类型生成，支持键盘循环选择、`Enter` 执行、`Esc` 返回；`Ctrl + Enter` 仍保留为快速辅助动作。
- 引入 `pinyin 0.11.0`（MIT，仅 `plain` 特性）做本地中文全拼/首字母检索，搜索索引在条目构建时预计算，不在每次按键时转换。
- 文件索引覆盖 Desktop、Documents、Downloads、Pictures、Videos、Music、OneDrive，并允许用户通过 `folders.txt` 追加最多 32 个绝对目录；唤出时后台补充新文件，过滤 `wxid_*`、缓存与临时目录，并提供“刷新文件索引”。
- 新增文件动作：在资源管理器中显示、复制路径/名称、在终端打开、管理员运行、移到回收站；新增系统动作：清空回收站、睡眠、重启、关机、注销（均带原生确认）。
- 默认剪贴板历史仍为仅内存；新增用户主动开启的“加密保存”模式，使用当前 Windows 用户 DPAPI 将最多 100 条 / 512 KiB 文本写入 `%LOCALAPPDATA%\\Pipit\\clipboard.dat`。关闭或清空会删除该文件，明文不落盘，仍只监听通过敏感格式过滤的 `CF_UNICODETEXT`。
- 增加 `--query`、`--actions`、`--action-index` 仅用于可重复的本地 UI 验证；它们不改变正常热键驻留路径。
- 增加本地二维码动作（`qrcode 0.14.1`，仅 SVG 渲染）；二维码写入临时 HTML 并用默认浏览器打开，不上传文本。

**原因：** 动作面板是 Raycast 式交互的核心；中文用户需要拼音输入；文件与系统动作决定工具是否能替代日常启动器；剪贴板历史跨重启保存需要安全存储，否则隐私边界更差。

**后果：**

- 二进制因拼音数据与 DPAPI 链接增长到约 12.85 MB；只链接 Windows 系统 DLL（新增 `crypt32.dll`、`powrprof.dll`），无 Node/WebView/Chromium。
- 文件索引内存占用上升，隐藏常驻私有工作集约 8–13 MiB；仍低于 35 MB 私有与 65 MB 可见进程树目标，但需要继续观察 10 分钟空闲与 24 小时泄漏。
- DPAPI 持久化依赖当前 Windows 用户配置；换用户或损坏文件时安全地回到空历史。
- 仍需在独立测试台完成完整键盘/鼠标回归与发布署名、签名流程。
- Slint `AboutSlint` 已放入托盘“关于 Pipit”和命令面板“关于 Pipit”可打开的 About 窗口；完整第三方许可清单与代码签名仍在公开发布前完成。

## ADR-0012：设置窗口、内置插件注册表、运行期热键重绑与 DWM 无边框修复

**状态：** 已接受（2026-12-19）。

**背景：** 用户实测反馈 6 项问题与需求：需要配置首页建议显示内容的设置页面、输入后回车应默认打开第一项、希望了解并管理插件注入、希望单击结果直接打开、四周存在白边、需要可配置全局快捷键/插件/项目目录的统一设置入口。

**决策：**

- 新增独立 Slint 无边框深色设置窗口 `PipitSettings`（`crates/ui/ui/settings.slint`，通过托盘菜单“设置…”、命令面板“Pipit 设置”、底部“设置”按钮或 `Ctrl + ,` 打开），分为「建议与常规」「快捷键」「插件」「项目与链接」4 个页签，配置保存到 `%LOCALAPPDATA%\Pipit\settings.conf`。
- 新增 `apps/launcher/src/plugins.rs` 内置插件注册表（`builtin.apps` / `files` / `calculator` / `units` / `transforms` / `web` / `clipboard` / `windows` / `processes` / `system`），统一控制各内置能力开关；明确第三方 Rust/WASM 沙箱插件运行时仍在架构迁移中，暂不加载外部动态库。
- 在 `crates/platform-windows` 中引入 `HotkeySpec` / `HotkeyKey` / `register_spec`，支持在设置页即时重绑全局热键（失败时自动回滚旧热键，避免失活）；同时保留 `Alt+Space` -> `Ctrl+Alt+Space` 启动回退。
- 修复回车默认打开第一项：输入变化时将选中项重置为结果列表第一项，并在 `TextInput` 与外层 `FocusScope` 显式路由 `Key::Return`；`activated_row_event` 在无显式选中时回退到首项。
- 默认开启 `single_click_open`（单击直接打开，可在设置中切换回单击选中 + 双击/回车打开）与 `hide_on_focus_lost`。
- 修复 Windows 11 无边框窗口四周白边：根因为 winit 的 `with_undecorated_shadow(true)` 触发 DWM 绘制窗口非客户区阴影/1px 亮色边框；现改为关闭 `undecorated_shadow`，并在 Win32 句柄上调用 `DwmSetWindowAttribute` 设置 `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_DONOTROUND` 与 `DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE`，同时收紧 Slint 外层阴影模糊半径避免被透明窗口边界裁剪。

**后果：**

- 首页建议与插件启停即时生效并持久化；自定义搜索目录（`folders.txt`）与快捷链接（`quicklinks.tsv`）可在图形界面增删并触发后台索引刷新。
- 所有 `settings.conf` 变更保持纯标准库读写、原子替换和大小上限（64 KiB），未引入新依赖。
- 仍需在用户本机重新安装 release 并做桌面交互复核（尤其 DWM 白边在不同主题与 DPI 下的实际观感）。

## ADR-0013：Raycast 式体验打磨、高清图标、右键菜单、异步启动与文件内容搜索

**状态：** 已接受（2026-12-19）。

**背景：** 用户实测进一步提出 11 项体验反馈：自定义录制快捷键、建议项展示图标、微信/QQ 已运行时的窗口切换或重开策略、文件夹/文件/命令使用独立图标而非单字、文件名与文件内容双模式及 Raycast 式分类分组、鼠标右键打开操作菜单、点击打开卡顿、单搜索框/搜索框+列表双模式、图标像素化失真、设置页分类重构。

**决策：**

- **高清图标与语义矢量图标**：`crates/platform-windows/src/icons.rs` 改为优先提取 `IconSize::Large` 并用 `image::imageops::resize(..., FilterType::Lanczos3)` 平滑缩放至 `64×64`（缓存键改为 `-64.png`，单文件上限 64 KiB / 320 个）；Slint 端开启 `image-rendering: smooth`，并新增 `crates/ui/ui/icons.slint` `SemanticIcon` 矢量图标集（应用、文件夹、文件、文件内容、设置、电源、剪贴板、窗口、进程、计算、换算、网页、链接、命令、关于、二维码），同时在首页结果与「首页建议」设置项展示。
- **异步无阻塞启动与微信/QQ 策略**：点击或回车执行打开/启动/切换窗口/打开链接时，立即记录 frecency 并隐藏主面板，再在后台线程执行 `ShellExecuteW` / `focus_window` / `Command::spawn`，消除 UI 线程卡顿。新增 `LaunchBehavior`（`FocusExisting` / `OpenNew`），在设置页可分别配置微信（`Weixin`/`WeChat`）、QQ/TIM 与默认应用的已运行窗口策略；动作面板同时提供「新开实例」。
- **Raycast 式搜索分类与文件内容搜索**：搜索结果按「计算与转换 / 应用 / 文件与文件夹 / 文件内容 / 命令与系统 / 窗口与进程 / 剪贴板 / 网页与链接」分组显示不可选中的小节标题；新增 `apps/launcher/src/content_search.rs`，通过前缀 `in:` / `find:` / `内容:` 在后台线程有界扫描文本与代码文件（20 种后缀白名单、单文件 ≤512 KiB、最多 1,500 文件 / 50 结果，带 `generation` 取消），不拖慢主搜索热路径。
- **右键操作菜单与单搜索框紧凑模式**：结果行支持右键直接选中并弹出操作面板；新增 `DisplayMode`（`Expanded` / `Compact`），紧凑模式下空查询仅显示 `78px` 逻辑高度搜索框，输入或打开动作面板时保持顶边锚定并向下展开至 `490px`。
- **设置页重构与快捷键录制**：侧边栏重构为 Raycast 式 5 类（「常规与外观」「首页建议」「应用与启动」「搜索与扩展」「项目与数据」），内置交互式快捷键录制（`FocusScope` 实时捕获修饰键与主键），并在「搜索与扩展」底部固定 DPAPI 开关前增加分隔线与留白。

**后果：**

- 零新增第三方 crate 依赖；`cargo clippy --workspace --all-targets -- -D warnings` 0 警告，`cargo test --workspace` 150 项通过。
- 实机验证已确认无白边、语义矢量图标清晰、分类分组、右键打开操作菜单、`in: pipit` 内容搜索、单击打开即隐藏以及设置页全部 5 个页签布局均正常。
- 实机自测期间桌面焦点被切到其他窗口时，失焦自动隐藏正常工作；`center_settings_window` 仍使用 `560px` 逻辑高度（略低于 `preferred-height: 576px`），不影响滚动使用，后续可微调对齐。

## ADR-0014：设置重构（常规/搜索/内置扩展/插件）、最近使用首页、拼音简写与独立 `.pipitpkg` 插件包

**状态：** 已接受（2026-12-19）。

**背景：** 用户进一步明确产品边界与信息架构：移除无用「项目与数据」页签并独立出「插件」模块；首页应优先展示真实「最近使用」；搜索需支持 `wx`、`jqb` 等中文简写；应用/文件/网页搜索属原生核心能力而非插件；开发转换工具应可被搜索唤起；网页搜索应独立并在普通查询底部按引擎展示；内置扩展需可搜索并带二级配置页；剪贴板 DPAPI 加密应收容在剪贴板扩展内；取消「打开插件目录」，第三方插件采用独立打包格式供外部 Agent 直接制作与安装。

**决策：**

- **设置页重构为 4 大模块（`crates/ui/ui/settings.slint`）**：移除「项目与数据」与「打开插件目录」，固定为「常规」（显示模式、交互、热键、首页「最近使用」兜底配置、重置/关于）、「搜索」（原生应用搜索与微信/QQ 策略、文件名/内容搜索与目录管理、独立网页搜索与引擎开关+快捷链接）、「内置扩展」（可搜索的 5 类内置扩展 + 二级配置页，DPAPI 加密开关与清空按钮收容于剪贴板子页）、「插件」（独立的 `.pipitpkg` 安装/详情/卸载界面）。同时将 `center_settings_window` 逻辑高度对齐为 `576px`。
- **独立 `.pipitpkg` 插件包格式与 CLI（`apps/launcher/src/plugin_packages.rs`、`apps/launcher/src/cli.rs`、`docs/plugin-package-spec.md`）**：定义 `PIPIT-PLUGIN-V1` 声明式包格式（体积 ≤256 KiB、最多 64 插件/64 命令、禁止 `builtin.` 前缀与 `..`、仅允许 `http://`/`https://` 的 `open_url`、`copy_text`、`fill_query`），当前明确拒绝 `runtime = wasm` 直至独立 `plugin-host` Wasmtime 工作进程上线；提供 `pipit plugin <validate|install|list|enable|disable|uninstall>` CLI 子命令，第三方 Agent 可独立制作并安装插件，无需改动 Pipit 源码或接触内部目录。示例包见 `plugins/examples/hello-tools.pipitpkg`。
- **首页「最近使用」优先**：空查询标题改为「最近使用」，`home_suggestions_with_settings` 将真实使用过的条目（`frecency.has(id)`）置于严格高于兜底项的层级。
- **中文简写与可发现开发工具**：补充 `jqb`/`jtb`/`剪切板`/`剪贴板`（支持前缀与搜索）及 `jsb`/`jsq`/`sz`/`zd`/`zyglq`/`rwglq`/`hsz`/`sp`/`gj`/`cq`/`kfgj`/`sjc`/`ys`/`bm`/`jm`；在 `transform_tools.rs` 新增无依赖 `uuid`（v4）与 `ts`/`timestamp`（当前 Unix 秒及时间戳转 UTC）；新增 `Action::FillQuery`，为 8 个开发转换工具提供可搜索的「开发工具」分组入口。
- **独立网页搜索结果区**：在 `settings.conf` 新增 `web.show_in_results`、`web.edge_bing`、`web.google`、`web.baidu`、`web.github`、`web.wiki` 与 `bd ` 百度前缀；开启时在普通查询的本地结果下方「网页与链接」分节展示启用的搜索引擎（使用独立确定性条目 ID）。

**后果：**

- 零新增第三方 crate 依赖；`cargo clippy --workspace --all-targets -- -D warnings` 0 警告，`cargo test --workspace` 162 项通过（launcher 105、platform-windows 42、ui 15）。
- `pipit.exe plugin validate/install/list/disable/enable/uninstall` 已用 `plugins/examples/hello-tools.pipitpkg` 实测通过。
- 未来接入 Wasmtime `plugin-host` Worker 时，`.pipitpkg` 可平滑扩展 `runtime = wasm`，保持 CLI 与用户安装边界不变。

## ADR-0015：搜索二级分类筛选、性能监控、明暗/系统主题与 iOS 26 液态玻璃、自定义滚动条及插件系统 v2（含主题插件）

**状态：** 已接受（2026-12-19）。

**背景：** 用户进一步提出 4 项核心体验与架构诉求：搜索需区分文件/文件夹等类型并支持二级筛选；新增实时性能与插件监控面板；视觉需支持暗色/亮色/跟随系统三种配色、可选 iOS 26 液态玻璃效果、替换默认丑陋滚动条并建立可扩展主题架构；完善插件系统并支持独立主题插件。

**决策：**

- **搜索类型拆分与二级筛选栏**：在 `commands.rs` 中将目录与文件分别归入 `"文件夹"` 与 `"文件"` 分组；启动器查询非空时在搜索框下方渲染胶囊筛选栏（`全部 / 应用 / 文件 / 文件夹 / 内容 / 命令 / 插件 / 网页`），支持点击与 `Tab`/`Shift+Tab` 切换，切到「内容」自动触发带 `generation` 取消的后台正文搜索；`Esc` 优先退回「全部」再隐藏窗口。
- **性能与插件监控（`apps/launcher/src/perf_monitor.rs`）**：设置页新增「性能监控」页签（支持搜 `性能监控` / `xnjk` 直达），显示主进程私有工作集（对照 ≤35 MB）、总进程树内存（对照 ≤65 MB）、搜索 P95 延迟（对照 ≤16 ms）、CPU %、系统句柄数、运行时长、索引计数及各插件调用次数/失败/平均延迟/熔断状态（连续失败 5 次自动熔断，支持重置）。采样定时器严格仅在打开监控页时按 1 秒触发，关闭即停，保持零空闲轮询。
- **主题架构、iOS 26 液态玻璃与自定义滚动条**：新增 `crates/ui/ui/theme.slint`（`export global Theme` 统一语义令牌）、`apps/launcher/src/theme.rs`（`ColorMode::{Dark, Light, System}` + Windows 注册表 `AppsUseLightTheme` 读取 + 4 套内置预设）与 `crates/ui/ui/scrollbar.slint`（无箭头、透明轨道、悬停加宽的超细悬浮胶囊滚动条 `FloatingScrollbar` / `PipitScrollView`，全面替换默认滚动条）。液态玻璃开关控制半透明垂直渐变底色、顶部高光柔光、对角镜面折射描边与大圆角（`20px` vs `13px`）。`SemanticIcon` 按明暗模式动态调整对比度并新增 `"theme"` 与 `"monitor"` 矢量图标。
- **插件系统 v2（`.pipitpkg` `PIPIT-PLUGIN-V2`，兼容 v1）**：支持 `kind = command | theme | hybrid`、`[theme]` 主题定义（严格 `#RRGGBB`/`#RRGGBBAA` 校验）、`[setting.<key>]` 插件专属配置项（在插件详情自动生成表单并隔离持久化至 `%LOCALAPPDATA%\Pipit\plugin-data\<id>.conf`）、安全模板占位符（`{query}`/`{date}`/`{time}`/`{uuid}`/`{setting.*}`）、原生文件选择弹窗（`GetOpenFileNameW`「浏览…」）及调用耗时/熔断归因。新增示例主题包 `plugins/examples/nord-frost.pipitpkg` 与 `plugins/examples/rose-glass.pipitpkg`。

**后果：**

- 零新增第三方 crate 依赖（仅在 `windows-sys` 启用 `Win32_System_Registry` 与 `Win32_UI_Controls_Dialogs`）。
- `cargo clippy --workspace --all-targets -- -D warnings` 0 警告；`cargo test --workspace` 172 项通过（launcher 114、platform-windows 43、ui 15）。
- 仍保持 WASM Component `plugin-host` 作为下一阶段可执行插件运行时目标；当前 v2 `.pipitpkg` 已完整覆盖声明式命令、模板变量、专属配置、主题插件与监控熔断。

## ADR-0016：可注册统一作用域（`ScopeRegistry`）、两级父子筛选、双向关键词路由与作用域热键

**状态：** 已接受（2026-12-19）。

**背景：** 用户希望基于「本地 Agent 会话搜索」场景审查现有架构并补齐扩展性：主体仅保留搜索框与应用/文件核心，进程、Agent 会话等均作为插件/扩展接入；搜索结果下方分类栏需支持两级选中（如输入 `喂养` → 选 `Agent 会话` → 选 `OpenCode`）并可配置固定项；同时支持双向关键词路由（`喂养 opencode` 与 `opencode 喂养`）与按作用域绑定的全局热键（一键直达文件/文件内容/进程等搜索）。用户明确要求暂不实现具体的本地 Agent 会话扫描插件，只升级宿主架构，并补充更多主题包测试。

**决策：**

- **统一 `ScopeRegistry`（`apps/launcher/src/scopes.rs`）与 `.pipitpkg` `[scope.<id>]` 契约**：移除 `apps/launcher/src/main.rs` 中的硬编码 `SearchScope` 枚举。统一注册核心作用域（`all`、`apps`、`files`、`folders`、`content`）、内置扩展作用域（`commands`、`processes`、`clipboard`、`web`）以及已启用插件声明的 `[scope.<id>]`（最多 16 个/包，支持 `parent` 组成两级父子作用域、`keywords`、`placeholder`、`pinned` 与可选 `action`/`value` 声明式动作）。
- **双向关键词路由（`parse_scoped_query`）**：未锁定作用域且输入含 ≥ 2 个词时，先匹配首词（`<kw> <query>`），再匹配末词（`<query> <kw>`），命中后剥离关键词并路由到对应作用域。`clipboard`/`processes` 作用域在调用后端搜索时自动补全前缀（`clip `/`kill `），兼容空查询热键直达与后缀路由。
- **两级筛选栏与锁定作用域徽章（`crates/ui/ui/launcher.slint`）**：锁定或内联命中作用域时在搜索框内显示 `[ <label> × ]` 徽章（支持点击 `×` 或空查询按 `Backspace` 退出）；存在父子作用域时在主筛选栏下方展开二级 `sub-scope-chips` 行（`全部 <父>` + 子作用域列表），列表自动下移避免遮挡。
- **可配置快捷栏与多全局热键（`crates/platform-windows` `GlobalHotkeySet`）**：新增单线程事件驱动（`GetMessageW`，零轮询）的 `register_bindings`（最多 16 个绑定，ID `0x4D31..=0x4D40`，与主热键 `0x4D30` 隔离）；设置页「搜索」新增「快捷搜索栏与作用域热键」配置区块，变更持久化至 `settings.conf`（`scope.pinned.<id>` / `scope_hotkey.<id>`），冲突自动回滚并提示。
- **新增 4 套 `.pipitpkg` v2 主题包**（共 6 套）：`emerald-glass`（深翠琉璃）、`obsidian-amber`（黑曜琥珀）、`matcha-milk`（抹茶牛乳）、`tokyo-neon`（东京霓虹）。

**后果：**

- 零新增第三方 crate 依赖；`cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings` 0 警告；`cargo test --workspace` 180 项通过（launcher 120、platform-windows 45、ui 15）。
- 任意本地目录的动态扫描（如实时检索本地 Agent 会话文件）仍需待独立 Wasmtime `plugin-host` Worker 与能力代理上线后启用；当前已具备完整的作用域注册、两级交互、双向关键词路由与直达热键契约。

## ADR-0001：统一搜索宿主，而不是功能集合

**状态：** 已接受。

**决策：** Pipit 只有一个主搜索入口。应用、计算器、剪贴板、网页搜索和其他能力通过 Provider 贡献结果、动作或声明式 View。Kernel 只负责查询、排序、动作、页面栈和插件监管。

**后果：**

- 新功能通常不修改 Kernel。
- 所有插件必须服从统一结果和动作模型。
- 首版不能为了某个工具在根界面增加独立模块页。

## ADR-0002：逻辑插件与物理形态分离

**状态：** 已接受。

**决策：** 内置应用、计算器等遵守同一插件契约，但可静态链接；剪贴板等使用原生 Worker；第三方使用 WASM Worker。

**原因：** 全动态化会让内置热路径平白承担 IPC、启动和隔离成本；全静态化又会让内核膨胀并允许第三方进入主进程。

**后果：**

- 每个内置插件必须声明形态和预算。
- “插件化”不能成为把业务逻辑写进 Kernel 分支的理由。
- 只有首方受信任、无 I/O 的短任务可以同步进入主进程。

## ADR-0003：全 Rust，UI 首选 Slint

**状态：** 已接受；M0-01 结论为**条件 GO**（附发布署名条件）。

**M0-01 验证记录（2026-12-19）：**

- 锁定 Slint 1.19.1、`backend-winit`、`renderer-software` 和 winit 0.30.13。release 二进制约 12.1 MB，导入表只有 Windows 系统 DLL；没有 Node、WebView、Chromium 或 JavaScript 运行时。
- 许可证选择 Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0。该许可允许闭源桌面应用，但分发前必须二选一：在顶层可访问的 About 中显示 `AboutSlint`，或在公开下载页显著展示 Slint attribution badge；许可文本与发布条件保存在 `LICENSES/` 和 `THIRD_PARTY_NOTICES.md`。若产品最终不能接受署名，改为商业许可或按原后备方案验证 Iced。
- Windows 11 构建 26300.10251 + 150% 真实系统缩放下，用微软拼音实测：`nihao` 组合串与候选窗位于搜索框下方，组合期间结果保持 1000 项不变；空格只提交一次「你好」；组合中按 `Esc` 只取消组合，不关闭窗口、不产生提交。`--ime-log` 只记录长度与时间，不记录查询文本。
- 1000 项筛选复用同一个 Slint `VecModel` 并增量增删/更新行；release 下 200 次更新从 UI 入口到模型提交 P95 为 1.31 ms，到 `request_redraw` P95 为 1.31 ms。该数字只证明内部 UI 状态提交，不代表像素已经上屏。
- 1000 项可见窗口私有工作集 8.79 MB、工作集 32.47 MB；隐藏后 9.60 MB、组件释放后 4.18 MB。相对 0 项，1000 项在稳定可见状态只增加约 0.95 MB 私有工作集。主程序不创建子进程或 Worker。
- 启动到组件创建 12.34 ms、模型就绪 13.31 ms、`show()` 返回 14.08 ms；事件循环探针 97.01 ms。Slint 公共 API 不能证明像素已呈现，因此热键/输入到真实上屏的精确定时仍由 M0-05/M0-09 的外部呈现证据验收，当前不把探针冒充首帧延迟。

原始数据与复现命令见 `docs/benchmarks/2026-12-19-m0-01-windows.md`。尚未覆盖的上游风险是 Windows 失焦时最后一个组合字符可能丢失（Slint #10861）；M0-05 必须在“组合中输入切窗/隐藏/返回”路径再次用微软拼音验证。

**决策：** Core、UI、Worker 和插件主语言使用 Rust。UI 首选 Slint，以一套界面代码覆盖 Windows 和未来 macOS。UI 边界独立于 Kernel。

**原因：** 目标是去掉 Chromium/WebView/Node 底噪，同时避免立即维护两套原生 UI。Slint 具备桌面集成、声明式视图和 Rust 编译路径，是当前最合适的一体化候选。

**后果：**

- UI 逻辑使用 Rust，`.slint` 视图编译进程序。
- M0 必须确认许可证、中文 IME、内存和首帧。
- 不因为“全 Rust”就接受沉重的 GPU 场景或每帧重绘。

**后备：**

- 许可证不满足：验证 Iced。
- 一套 UI 无法满足硬指标：用 `windows-rs` 和 `objc2` 分别实现薄原生 Rust Shell。
- Kernel、协议、存储和插件不会因 UI 更换而改变。

## ADR-0004：第三方插件为 Rust 到 WASM Component

**状态：** 已接受。

**决策：** 插件由官方 Rust SDK 编写，通过 WIT 和 Component Model 编译为 WASM，运行在独立 `plugin-host` 进程中。v0.1 一个被激活插件对应一个 Worker。

**原因：**

- Rust 动态库没有稳定 ABI，不能安全地热卸载或隔离错误。
- WASM 提供跨平台制品、内存边界和能力沙箱。
- 独立进程隔离 Host 运行时、Rust `unsafe` 和 WASM 引擎自身风险。

**后果：**

- 插件发布 `.wasm` 包，用户无需安装 Rust 工具链。
- 每次按键不启动 Worker；静态命令进入宿主目录。
- 不允许把“省 IPC”作为加载动态库的理由。

## ADR-0005：全局搜索不调用第三方，动态来源显式激活

**状态：** 已接受。

**后续注记（2026-12-26）：** 来源提示的 V5 清单声明、宿主静态生成规则、排序与默认选中规则由 ADR-0047 明确；宿主仍不得在按键时启动 worker 或联网。

**决策：** 全局搜索只读宿主热目录和受信任即时求值器。第三方动态 Provider 默认支持 `suggest` 和 `scoped`，用户选择“在 X 中搜索”或输入关键词后才执行。

**原因：** 安装插件数量不能线性放大每次按键的 CPU、进程和不可预测延迟。

**后果：**

- UI 中“在剪贴板中搜索 A”是 Kernel 生成的来源提示，不是剪贴板插件在按键时返回的结果。
- `inline` 仅保留给首方受信任 Provider 或经过明确授权和测量的来源。
- 用户用一次 Enter 或关键词前缀换取可预测的全局速度。

## ADR-0006：Windows 11 先发布

**状态：** 已接受。

**决策：** v0.1 只支持 Windows 11 x64；Core、协议和插件不写死 Windows，macOS 在 v0.3 方向接入。

**原因：** 热键、焦点、IME、应用枚举、剪贴板和打包都需要平台实测。同时做两个完整 Shell 会放大 M0 和插件运行时风险。

**后果：**

- 平台接口保留在边界，但不为尚未实现的平台提前制造通用抽象。
- 每个新平台必须实现输入、焦点、热键、能力代理和打包验收。

## ADR-0007：本地优先，首版无账号和兼容层

**状态：** 已接受。

**后续注记（2026-12-26）：** 本地优先核心、无账号、无预置密钥与无遥测边界不变；可选内置翻译插件的显式联网、用户自填密钥与本地加密保存边界由 ADR-0050 修订说明。

**决策：** 核心功能无账号可用，不上传查询；不做在线市场、同步、AI 后端，也不兼容 uTools/Raycast 插件。

**原因：** 这些能力引入服务端成本、账号合规和重型兼容运行时，会破坏“超轻”和交付范围。

**后果：**

- 插件本地安装和内置包足以验证生态运行机制。
- 后续兼容只能作为可选独立组件，不能进入主搜索热路径。

## ADR-0008：SQLite 元数据与内容寻址对象存储

**状态：** 已接受。

**决策：** 设置、注册、frecency、权限和目录元数据使用 SQLite WAL；大对象和缓存使用内容寻址文件。插件通过宿主命名空间访问，不持有数据库连接。

**后果：**

- 数据库页缓存、日志、WAL 和插件配额必须设上限。
- 查询热路径不进行逐候选数据库访问。
- 敏感信息默认不进日志；剪贴板插件默认关闭并忽略敏感格式。

## ADR-0017：进程搜索抽为跨平台核心，平台差异在单一注入点收敛

**状态：** 已接受（2026-12-19）。

**背景：** 进程搜索原先只由 Windows 平台层（`pipit-platform-windows`）提供，条目标题为「结束进程 · 名称 (PID)」，普通查询很难直接搜到进程，macOS 完全没有实现。用户要求进程搜索内置插件同时兼容 Windows 与 macOS，并指出平台相关能力应按「每个平台一份实现、按系统注入」组织，避免把兼容判断散落到搜索与 UI。

**决策：**

- 新增 `crates/processes`（`pipit-processes`）：平台无关的进程模型 `ProcessInfo`、排序去重截断 `finalize`、名称匹配评分 `match_process` / `search`、终止保护 `termination_refusal`；平台调用只在 `#[cfg(windows)]`（Toolhelp32 快照 + `TerminateProcess`）与 `#[cfg(target_os = "macos")]`（`libproc` 的 `proc_listpids` / `proc_pidpath` + `kill`）两个模块内。
- 启动器改调 `pipit_processes::{list, terminate, image_path, termination_refusal}`；`builtin.processes` 条目标题改为进程名本身，普通查询可按名称或 PID 直接命中，`kill` / `process` 前缀与「进程」作用域共用同一套匹配排序。
- 进程动作面板增加「复制 PID」「在资源管理器中显示」（新增 `Action::RevealPath`），终止前先做自身/系统关键进程保护再弹原生确认。
- macOS 目标以 `cargo check --workspace --tests --target aarch64-apple-darwin` 通过为准（补了 `image` 的非 Windows 可见性与 UI 的锁屏查询回退），本轮不做 macOS 运行时验收。
- 系统设置搜索等后续平台专属能力按同一方向推进：每个平台一份目录/插件模块，在单一注入点按目标系统选择，共享搜索、排序、设置持久化和 UI，不把 `#[cfg]` 散落到这些层。

**后果：**

- 进程核心有 8 项跨平台单测，launcher 新增 3 项进程搜索测试；Windows 上真实枚举到 337 个进程并验证 `sv` → `svchost.exe`。
- 启动器主程序仍为 Windows 优先：`apps/launcher` 与 `crates/ui` 仍有 Windows 专属调用；macOS 目前只保证测试目标可编译。
- 分平台的系统插件注册（Windows/macOS 各自的内置插件目录）尚未实现，后续按本 ADR 的方向实施。

## ADR-0018：系统设置搜索拆为按系统注入的两个内置插件

**状态：** 已接受（2026-12-19）。

**背景：** 用户提出「系统设置搜索」需要同时兼容 Windows 与 macOS，并要求平台差异不散落到搜索、排序和 UI：Windows 与 macOS 各一个系统插件，按目标系统注入当前平台那一个。原先 5 个 `ms-settings:` 命令写死在共享的 `Catalog::new()` 中，其余平台没有对应能力。

**决策：**

- 新增 `crates/system-settings`（`pipit-system-settings`）：平台无关的 `SystemSetting` / `SystemSettingsPluginSpec` 类型，外加两份纯数据目录 `windows`（`ms-settings:` 共 85 条）与 `macos`（`x-apple.systempreferences:` 共 31 条，Ventura+ 面板 ID，按尽力而为维护）。`active()` 是全仓库唯一的按系统选择点；其余代码只读取注入后的插件描述与目录。
- 两个独立内置插件 ID：`builtin.system_settings.windows` 与 `builtin.system_settings.macos`。`plugins.rs::builtin_plugins()` 在共享注册表后追加 `pipit_system_settings::active()` 返回的那一个，因此 Windows 构建只存在 Windows 插件、macOS 构建只存在 macOS 插件。
- `settings.rs` 新增 `system_settings` 开关并写入 `plugin.<active-plugin-id>=<bool>`；旧 `builtin.system` 仍主管锁屏/回收站/电源动作，不再包含设置页条目（那 5 条已迁入 Windows 系统设置目录）。
- `commands.rs` 的「系统设置」分组由 `add_system_settings_pages()` 从注入目录生成，受 `settings.plugins.system_settings` 门控；`scopes.rs` 新增 `settings` 作用域（关键词 `settings` / `sz` / `设置` / `系统设置`），并让「命令」作用域继续包含「系统设置」。
- 打开 URI 统一走 `pipit_system_settings::is_settings_uri()` → `pipit_platform_windows::open_settings_uri()`：Windows 走既有 `shell_open`（`ShellExecuteW`，仅接受 `ms-settings:`），macOS 走系统 `open` 并校验 `x-apple.systempreferences:`，失败时回落打开 System Settings 应用；其它平台返回错误。
- 设置页「内置扩展」新增「系统设置搜索」卡片与详情页；卡片开关调用注入插件的真实 ID（由快照传入，不在 `.slint` 中按平台写死）。
- 两份目录在任意宿主平台都会参与单测（校验唯一性、scheme、关键词与优先级），`active()` 的注入结果由 `cfg(target_os)` 断言；macOS 侧仍以 `cargo check --workspace --tests --target aarch64-apple-darwin` 通过为验收，不做运行时验收。

**后果：**

- 系统设置搜索逻辑（排序、匹配、动作、设置页、作用域）不再包含平台分支；平台差异集中在 `crates/system-settings` 的两份目录与 `is_settings_uri`/`active`，以及平台层的 URI 打开实现。
- macOS 的 `x-apple.systempreferences:` 扩展 ID 非 Apple 官方文档，可能随 macOS 版本变化；未知 ID 目前回落到打开 System Settings 应用，后续需在真实 macOS 上校准。
- 启动器主程序仍是 Windows 优先（`apps/launcher` / `crates/ui` 存在 Windows 专属调用）；macOS 目前只保证测试目标可编译。

## ADR-0019：工具前缀 token、历史记录删除与插件 `fill_query` 共用导航语义

**状态：** 已接受（2026-12-19）。

**背景：** 用户反馈回车 Base64 等工具后前缀与参数挤在同一输入框，光标位置不稳定、退格会逐字破坏前缀；首页「建议 / 最近」搜索历史需要支持右键删除；并确认插件配置能否复用同一套工具输入交互。

**决策：**

- `Action::FillQuery` 的结果若以尾随空白结尾（如 `base64 `、`b64d `、插件的 `opencode search `），进入工具 token 模式：Slint 将 `prefix.trim_end()` 渲染为独立胶囊和分隔线，输入框只编辑参数；后端仍以完整 `prefix + argument` 查询。参数为空时按 `Backspace`、点击胶囊 `×` 或按 `Esc` 会一次退出并恢复上一个查询词与作用域；普通非尾随空白 `fill_query` 仍只回填普通搜索框。
- UI 通过 `compose-query` 把参数与 token 组合成完整查询，通过 `set-query-with-cursor` 在程序化更新时设置 UTF-8 字节光标并聚焦；结果刷新只更新列表与状态，不重写输入文本，避免光标跳动。
- 搜索历史拆为 `Action::FillSearchQuery`（只回填普通搜索，不触发工具 token，也不重复计次）和 `Action::DeleteSearchHistory`（单条持久化删除）。首页「建议」取最常用、「最近」取最近使用且排除已出现在建议中的词；两组使用互不重叠的稳定 ID，右键操作面板提供删除入口。
- 插件 `[command.*]` 与 `[scope.*]` 的 `fill_query` 共用该宿主流程；`[command.*]` 的 `fill_query` 也展开 `{query}` / `{setting.<key>}` 模板。模板上下文以 `[setting.*]` 声明的 `default` 为底、用户已保存配置覆盖，未编辑过默认设置即可生效。插件作者通过设置项和模板生成前缀即可复用胶囊、参数输入和退格退出，无需声明自定义 UI。
- 结果选中语义保持两类：进入下一级/参数输入（导航 token）与直接执行。查询回填/补全以及右键 / `Ctrl+K` 动作面板属于辅助层，不构成第三种结果语义。

**后果：**

- 内置 Base64、URL、Hex、颜色、时间戳等前缀工具与声明式插件的尾随空格 `fill_query` 自动获得一致体验，不在宿主中写死具体工具。
- 工具模式下参数不被作用域关键词或 `in:` 前缀误解析；作用域栏、子作用域和 Tab 分类在工具模式隐藏，退出 token 后恢复。
- 新增 UI、launcher 与插件契约测试覆盖光标字节偏移、组合查询、空参数退格退出、历史 ID 唯一性、删除动作和插件设置模板展开；`docs/plugin-package-spec.md` 与 `docs/status.md` 同步更新。

## ADR-0020：宿主声明式二级页面、历史图标元数据、离线汇率与统一视觉/插件边界

**状态：** 已接受（2026-12-19）。

**背景：** 用户反馈 7 组体验问题：首页「建议 / 最近」历史只有文字、不显示文件类型与真实图标；计算/单位换算缺少常用汇率；开发工具需要 JSON 与 Diff 页面而不是全塞进输入框；搜索「剪切 / 剪贴板」只出现软件内置设置且需要可直接打开剪贴板页面；窗口管理与进程管理的归属和交互不够清晰；打开失效快捷方式时应提示只移除快捷方式本身；插件/主题缺少专属图标，默认主题、圆角、液态玻璃/磨砂/阴影需要统一打磨并支持开关。

**决策：**

- **历史元数据与图标：** `search_history.rs` 将逐行 TSV 从 3 列扩展为 9 列（查询、次数、时间、类型标签、图标类型、图标文字、强调色、分组、绝对目标路径），旧 3 列文件可直接解析；元数据写入前统一清洗长度、控制字符与路径（仅接受本地绝对路径），历史图标缓存上限 24 条。首页「建议」取最常用、「最近」取最近使用且与建议不重复，行副标题显示「建议 / 最近 · 文件 / 应用 / …」，优先读取目标路径的真实 Shell 图标，失败再回落语义图标。剪贴板类查询继续在 `normalize` 中排除，避免把剪贴板内容写入历史。
- **离线汇率换算：** `units.rs` 在既有本地单位换算上增加 30 种货币，数据为 2026-12-18 ECB 参考汇率离线快照，统一以「每 EUR 汇率」为基准交叉换算；支持 `100 USD to CNY`、`$100 to ¥`、中文货币名等写法，结果详情明确标注「ECB 参考汇率 2026-12-18 快照 · 非实时交易价」，不访问网络。
- **宿主声明式页面框架：** `ActivePage` 管理 JSON、Diff、剪贴板、窗口四个宿主直接拥有的下方页面（页面打开时启动器高度 640 逻辑像素），UI 由 `launcher.slint` 声明式渲染；`show_page` / `update_page_dynamic` / `close_page` 分离全量初始化与动态刷新，动态刷新不覆盖用户正在编辑的输入框与筛选词。关闭页面、隐藏窗口或停用对应内置插件（`builtin.transforms` / `builtin.clipboard` / `builtin.windows`）时清理页面状态，避免隐藏后残留注入态。
- **开发工具页面：** `devtools.rs` 在宿主内提供纯 Rust 的 JSON 校验、格式化、压缩、转义、去转义与逐行 LCS Diff，支持系统文件选择器读取 UTF-8 文件；输入上限 64 KiB，JSON 嵌套上限 48 层，Diff 单侧上限 600 行、使用有界 LCS 矩阵。JSON / Diff 入口位于 `builtin.transforms` 插件，停用该插件会关闭已打开的工具页面。
- **剪贴板页面与软件设置：** 内置剪贴板插件新增持久化开关 `plugin.clipboard_page`（默认开启），开启且剪贴板监听已启用时，搜索「剪切 / 剪切板 / 剪贴板 / clip / clipboard / jqb / jtb」把「打开剪贴板历史」页面结果排在首位，回车进入下方页面；页面支持筛选、Enter 复制、右键固定/取消固定、取消全部固定与清空历史。统一搜索增加最后一个核心作用域 `pipit_settings`（「软件设置」），空查询时浏览全部 `Pipit` 分组设置项；普通搜索把软件设置分组固定排在其他分组之后，并降低「Pipit 设置 / 性能监控 / 关于 Pipit」的排序权重，同时保留剪贴板专用关键词对页面入口的优先短路。
- **窗口管理边界：** 明确窗口管理是首方内置原生插件 `builtin.windows`，与 `builtin.processes` 完全独立（各自开关、各自命令）。普通搜索只返回窗口切换项（且整体后置），不再为每个窗口重复生成布局命令；布局集中在窗口页面（最大化、最小化、恢复、左右半屏、左上/右上分屏、居中，Enter 切换、右键最大化）与结果动作面板中，避免结果噪音。
- **失效快捷方式：** `pipit-platform-windows` 对本地 `.lnk`（LinkInfo UTF-16/ANSI 本地路径）与 `.url`（`file:` / 本地绝对路径）做 best-effort 目标探测；`open_path` / `open_path_as_admin` 打开前先检查，目标缺失时由启动器弹出原生确认，仅将快捷方式文件本身移到回收站并从应用/文件快照中移除，绝不删除目标文件、应用或其他快捷方式。无法解析的 UWP、网络快捷方式或含 `%` 环境变量的路径继续交给 Shell 尝试打开。
- **图标、主题与表面效果：** 插件包 `[plugin]` 新增 `icon` 语义 token，内置插件与内置/第三方主题各带专属图标及首字符/分类回退；默认配色对齐 VS Code 风格暗色（`#1E1E1E` / `#252526` / 强调色 `#0078D4`）与浅色基线，面板圆角收紧为 18px（液态）/ 12px（普通）、行圆角 10px / 8px。液态玻璃、磨砂质感、窗口投影拆成独立开关，持久化为 `appearance.frosted` 与 `appearance.shadow`，同时作用于启动器、设置窗口与操作面板；关闭磨砂时提高面板不透明度，关闭阴影时移除投影层。

**后果：**

- 新增 `apps/launcher/src/devtools.rs` 与 `render_preview` 的 `page-json` / `page-diff` / `page-clipboard` / `page-windows` 离屏预览入口，四个新页面与设置页均可无 GUI 复核。
- 汇率是离线参考快照而非实时行情；磨砂是 Slint 软件渲染下的渐变 + 细扫描线近似而非真实背景模糊；失效快捷方式探测是 best-effort；这些边界写入 `docs/status.md`。
- 页面框架当前服务于宿主/首方内置插件，第三方 WASM 插件声明自定义页面仍需等待后续 declarative view 与 `plugin-host` 能力边界；`docs/plugin-package-spec.md` 同步补充 `icon` 字段与语义 token 列表。
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 与 `cargo build --release -p pipit` 为完成门禁；预览图确认新增页面、设置剪贴板页与浅/深色主题无截断或重叠。

## ADR-0021：会话记忆、作用域计数修复、按需生命周期降内存与全局视觉/主题重做

**状态：** 已接受（2026-12-20）。

**背景：** 用户实机体验后反馈 7 组核心问题及界面截图：切换作用域 tab 时计数数字会消失且缺少左右键切换；隐藏再唤起会清空输入框与正在使用的 JSON 等二级页面；常驻私有内存与句柄数偏高（实测约 50 MB / 737 句柄）；多套主题偏透底发灰、分割线与边框过重、滚动条突兀、启动器底栏拥挤且最末一行被裁半、JSON/Diff 按钮栏右对齐孤悬且状态提示重复；配置与按需插件生命周期需要梳理。

**决策：**

- **作用域计数稳定与左右键切换：** `scopes.rs` 新增 `primary_chips_with_overrides`；`main.rs` 抽离 `compute_scoped_view`，始终基于未过滤的全局查询维护 `state.full_results`（切换 tab 时直接复用缓存），切换到 `clipboard`、`processes` 或 `content` 时只覆盖自身计数，不再覆盖全局基准结果，`ContentHitsReady` 同步刷新 `文件内容` 计数。`launcher.slint` 为主筛选栏加上水平 `Flickable`，并新增 `try-horizontal-scope-switch`：光标在首/尾或空输入时 `←`/`→`（以及任意位置的 `Alt+←`/`Alt+→` 与 `Tab`/`Shift+Tab`）无缝切换分类，文本中间编辑时保留光标移动。
- **输入框与二级页面会话记忆：** `settings.rs` 新增 `behavior.preserve_session`（默认开启）。隐藏主窗口（热键、失焦、`Esc`）不再清空 `query-text`、`active_scope`、`active_tool` 与 `active_page`；再次唤起时若有打开的 JSON/Diff/剪贴板/窗口页面则直接恢复并聚焦页面编辑器，否则保留原输入词并全选便于直接回车复用或一键覆盖。页面内按 `Esc` / 点击 `‹ 返回` / 任务完成后仍显式关闭并销毁页面。
- **按需生命周期与内存/渲染优化：**
  - `IconImage.rgba` 由 `Vec<u8>` 改为零拷贝 `Arc<[u8]>`，`icons.rs` 规范化尺寸收紧至 `48×48`（`-48.png`，匹配 150% DPI 下 32px 物理像素 1:1），启动预解码上限收紧至 64 应用 / 24 文件且不再在每次唤起时重扫文件与提取 24 个图标（文件刷新经 `session.rs` 节流至 120s 冷却）。
  - `PipitSettings` 与 `PipitAbout` 改为打开时按需创建、关闭后通过零延迟 UI 定时器销毁释放组件树与软件帧缓冲，不再在启动期常驻内存。
  - `UiEvent::LauncherHidden` 在窗口隐藏时取消正文检索、清理 `action_options` 并调用 `Catalog::clear_volatile()` 释放瞬态窗口/进程快照；停用内置插件时立即清空对应内存缓存；性能监控页提供「释放空闲缓存」入口。
  - 缓存 `state.installed_plugins`，移除每次唤起、应用主题和每秒监控刷新时的重复磁盘扫描。
  - 移除 `launcher.slint` 中的 46 条软件渲染磨砂扫描线，将全窗/弹窗软件 `drop-shadow-blur` 替换为零模糊轻量双层外晕。
- **全局视觉、无滚动条与主题重做：**
  - `scrollbar.slint` 隐藏滚动条本体视觉（保留滚轮与键盘滚动）；全站按钮、胶囊、`KeyCap`、开关去除生硬外框，卡片与分割线统一采用 5%–10% 低透明度极细发丝线。
  - 主题层提高软件渲染不透明度下限（`MIN_READABLE_PANEL_ALPHA = 0xF6`）防止底层桌面文字透出；重做全部 4 套内置主题（默认、冰川蓝、午夜紫晶、暖纸米白）与 6 套 `.pipitpkg` 主题包（v1.1.0）。
  - 启动器行高统一为 `42px`（容器精确容纳 `8 × 42 = 336px` 整数行，消除底行被裁半），底栏精简为 `38px`（状态 + 软胶囊 `设置` + 3 项核心提示）。
  - 设置窗口改为全高无缝侧边栏（移除顶栏横切分割线与左侧蓝色竖条），动态绑定 `内置扩展` 数量角标，将冲突的液态玻璃/磨砂开关合并为「面板材质风格（实色 / 磨砂 / 液态玻璃）」三选一。
  - JSON / Diff / 剪贴板 / 窗口二级页面打开时隐藏顶部禁用的搜索栏，改为顶栏 `‹ 返回` + 标题 + `Esc 关闭`，操作栏改为左主操作 + 右侧 I/O 操作分组（JSON 新增「清空」），剪贴板筛选框与右侧动作同行，移除页面内部重复状态栏并修正底部快捷键提示。

**后果：**

- 零新增第三方 crate 依赖；`cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings` 0 警告，`cargo test --workspace` 259 项通过，`cargo build --release -p pipit` 通过。
- 全部 9 组离屏预览图（深/浅首页、查询作用域栏、深/浅 JSON、Diff、浅色剪贴板、深/浅设置页）经目视复核，确认无裁切、无重叠、无突兀边框与滚动条。
- 6 套示例 `.pipitpkg` 主题已升级至 v1.1.0；若本机此前安装过旧版主题或仍在运行旧版 `pipit.exe`，需退出旧进程后重新安装 release 并更新主题包生效。

## ADR-0022：架构分层解耦（`protocol` / `catalog`）与插件系统 v3 升级

**状态：** 已接受（2026-12-20）。

**背景：** 代码评审发现两类结构瓶颈：一是核心模块（`commands.rs`、`scopes.rs`、`theme.rs`、`search_history.rs`、`settings.rs`）反向依赖 `pipit_ui` 和 `pipit_platform_windows` 的数据类型，违背「Kernel 与核心逻辑对 UI 框架无感知」原则；二是声明式 `.pipitpkg` v2 仅支持单文件纯文本、3 种静态动作与字符串配置项，且 `secret = true` 仍明文写入 `.conf`、热路径重复读盘、缺乏作用域循环/层级校验、关键词冲突治理、多动作 `Ctrl+K` 和声明式页面能力，制约高度可定制化与后续 WASM 插件接入。

**决策：**

- **抽出 `crates/protocol` 与 `crates/catalog`（均 `#![forbid(unsafe_code)]`）：**
  - `crates/protocol` 承接 UI 无关视图模型（`view.rs`）、平台无关热键规范（`hotkey.rs`）、基于既有锁文件依赖 `miniz_oxide` 的有界 ZIP 归档读取器（`archive.rs`，CRC-32 + Deflate + 防目录穿越/上限保护）及 `.pipitpkg` v1/v2/v3 清单解析、校验、模板展开与关键词冲突检测（`plugin.rs`）。
  - `crates/catalog` 承接拼音索引 `SearchText` 与本地 `Frecency`（新增 `load_from`）。
  - `crates/platform-windows` 与 `crates/ui` 转为依赖并 re-export `pipit-protocol`；`commands`、`scopes`、`theme`、`search_history`、`settings` 切断对 `pipit_ui` / 平台类型定义的直接依赖。
- **插件秘密配置 DPAPI 加密与内存缓存：**
  - 将 `CryptProtectData` / `CryptUnprotectData` 抽为 `crates/platform-windows/src/dpapi.rs`，剪贴板持久化与插件密钥共用。
  - `secret = true` 的插件配置存入 DPAPI 加密的 `plugin-data/<id>.secrets.dat`（魔数 `PIPITS01`），保存时自动清除旧明文 `.conf` 中同名键，设置 UI 仅展示「已加密保存」状态且不回显明文；卸载插件同步删除 `.conf` 与 `.secrets.dat`。
  - 新增 `PluginSettingsCache`，启动及插件重载/保存配置时统一刷新，移除 `commands.rs` 和 `scopes.rs` 热路径上的逐次读盘。
- **`.pipitpkg` v3 可定制化与安全护栏：**
  - 兼容 `PIPIT-PLUGIN-V1/V2/V3` 及单文本/ZIP 双容器；解析层预留 `host_api`、`surfaces`（禁止第三方 `inline`）、`[permissions]`（严格域名白名单校验）与 `runtime = wasm`（`validate` 可校验清单，安装与执行仍门控至 `plugin-host` 就绪）。
  - 类型化配置 `[setting.*]`（`string` / `secret` / `bool` / `select` / `number` / `path` + 描述、占位符与范围校验），设置页动态渲染对应控件。
  - 多动作 `Ctrl+K`：`[command.<id>.action.<aid>]` 自动进入动作面板并随前缀参数实时展开。
  - 声明式宿主页面：`[page.<id>]`（`list` / `detail`）由 `apps/launcher/src/plugin_pages.rs` 与 `launcher.slint` 统一渲染，复用键盘导航与主题适配，插件停用/卸载时自动关闭关联页面。
  - 作用域与主题治理：严格拒绝作用域循环 `parent` 与超过 2 层嵌套；支持 `scope.keywords.<id>` 用户覆写并在「设置 → 搜索」横幅提示关键词冲突；`[theme]` 支持两层语义槽位（`surface` / `text` / `danger` / `success` / `warning` / `row_radius`）与 WCAG 对比度保护。
  - 模板安全：`open_url` 展开 `{setting.<key>}` 时剥离控制/空白字符，对查询/片段位做百分号编码并复核安全 HTTP(S) URL。

**后果：**

- 无新增外部下载依赖（仅将已在 `Cargo.lock` 中的 `miniz_oxide = "=0.8.9"` 显式纳入 `crates/protocol`）。
- 完整向后兼容全部既有 v1/v2 `.pipitpkg` 包（包括 6 套示例主题与 `hello-tools`），新增综合示例包 `plugins/examples/dev-workbench.pipitpkg`。
- 后续 `crates/kernel`、`crates/storage` 与独立 Wasmtime `plugin-host` Worker 可直接在 `pipit-protocol` 与 `pipit-catalog` 干净边界上推进。

## ADR-0023：搜索分类统一、设置信息架构精简与统一插件中心

**状态：** 已接受（2026-12-20）。

**背景：** 用户实机反馈多处信息架构混乱与重复：搜索顶栏分类与插件能力未对齐（例如研发工作台等插件命令与内置开发者工具不在同一类别）；设置窗把本质同属插件的「内置扩展」「插件」「主题插件」拆散在多个 Tab；「性能监控」的分插件统计表全是 0、干扰阅读；「搜索」页铺满大量作用域热键绑定框，与「常规」的快捷键设置重复；「常规」中「最近使用」文案令人困惑，且缺少独立的搜索历史开关与清空按钮。

**决策：**

- **统一搜索分类层级（`scopes.rs` / `commands.rs`）：**
  - 主分类固定为 6 个互斥顶层 tab：`全部`、`应用`、`文件`、`工具`、`系统`、`网页`。
  - 原先平铺的细分类归并为二级子分类（仍保留关键词直达）：`文件` → `文件夹` / `文件内容`；`工具` → `剪贴板`；`系统` → `窗口` / `进程` / `系统设置` / `软件设置`。
  - 第三方插件命令结果 `group` 统一归入 `工具`（副标题保留 `插件 · <名称>`），与内置开发工具/计算器/换算一致。
  - 新增 `sub_scope_chips_with_overrides`，确保二级分类在切换 tab 时仍保留动态计数。
- **设置窗重组为 5 个清晰 Tab（`settings.slint`）：**
  - `0 常规`：启动与交互、全局唤起快捷键（全软件唯一热键设置入口）、空白面板与搜索历史（显式说明「优先展示搜索历史，不足时按常用度从下方补位」，新增独立 `behavior.search_history` 开关、`清空搜索历史` 与 `重置排序学习` 分离）。
  - `1 外观`：配色模式、面板材质风格、投影与主题与主题插件管理（内置主题与 `.pipitpkg` 主题插件的安装、即时切换与卸载均在此完成；选择曾被停用的主题插件时会自动重新启用）。
  - `2 搜索`：移除重复的模块启用开关与十几行作用域热键输入框；专注搜索分类栏显示控制（含冲突提示横幅）、文件索引目录、应用启动策略、网页搜索与快捷链接。
  - `3 插件`（统一插件中心）：合并原「内置扩展」与「插件」，提供 `.pipitpkg` 安装栏、统一搜索框及 `全部 / 内置 / 第三方` 三档筛选。内置能力在 UI 层收口为 **6 张卡片**，与搜索分类一一对齐：**应用搜索 / 文件搜索 / 网页搜索 / 开发者工具（计算器 + 单位与汇率 + 开发转换与页面工具）/ 剪贴板历史 / 系统工具（窗口管理 + 进程管理 + 系统设置搜索 + 系统与电源动作）**，底层仍保留独立 `builtin.*` 子开关与跨平台 crate 解耦；纯主题插件（`kind == "theme"`）移至「外观」页且不计入侧边栏「插件」徽标数。所有插件行统一为紧凑两行 `PluginCard`（`52px`），去掉名称后的 `· 内置` 后缀，改用轻量 `TagBadge` 标签胶囊（`内置` / `第三方` / `插件`）。
  - `4 性能监控`：移除全 0 的分插件调用与熔断表（`PerfPluginRow`），仅监控整体软件健康（私有工作集、总进程树内存、搜索 P95 延迟、CPU、句柄、运行时长及查询/索引概览）。

**后果：**

- 减少约 100 行重复 Slint 模板代码，消除设置项跨 Tab 重复；功能插件（内置与第三方 `command`/`hybrid`）收口至「插件」，纯主题 `.pipitpkg` 归位「外观」。
- `commands::builtin_telemetry_meta` 等仅用于旧分插件监控的残留已清理；如需在未来引入 Wasmtime 进程外 Worker，再由 `plugin-supervisor` 采集真实的跨进程每插件资源指标。

## ADR-0024：WASM 插件生态闭环、开机自启、可配置托盘/菜单栏快捷入口与生命周期性能优化

**状态：** 已接受（2026-12-20）。

**背景：** 完成声明式 v3 与设置页精简后，为使外部开发者及 AI Agent 能在不修改主仓代码的情况下独立开发完整动态插件，并满足开机自启、Windows 任务栏托盘 / macOS 菜单栏可配置快捷入口（支持插件注入）与更轻量的运行时生命周期需求，需要一次性补齐 WASM 进程外运行时、能力代理、SDK/脚手架与宿主性能细节。

**决策：**

- **纯 Rust 进程外 WASM 闭环（零主进程第三方机器码、零 C 工具链依赖）：**
  - 选择 **`wasmi = "=2.0.6"`**（`default-features = false, features = ["std", "validate"]`）仅依赖在独立工作进程 `workers/plugin-host`（`pipit-plugin-host`）中，主进程 `apps/launcher` 不链接 WASM 引擎；支持燃料上限（`50_000_000`）、线性内存上限（`16 MiB`）、单次调用最多 32 次宿主能力调用。
  - 新增 `crates/protocol/src/rpc.rs`（`#![forbid(unsafe_code)]`）：版本化二进制帧协议（4 字节 LE 长度前缀与严格上限）。
  - 新增 `crates/capability-broker`（`#![forbid(unsafe_code)]`）：强制执行 `[permissions]`（`network` 域名白名单 + 私网/环回/链路本地 SSRF 阻断、`storage` 独立 KV 配额与卸载清理、`notify` 10s/5 条限流、`clipboard_write` 64 KiB 上限）。
  - 新增 `crates/plugin-supervisor`（`#![forbid(unsafe_code)]`）：按需懒启动（启动期绝不拉起 worker）、LRU 活跃上限（默认 4）、超时强杀、3 次连续失败熔断（30s 冷却）、30s 空闲回收与退出清理。
  - 新增 `sdk/rust`（`pipit-plugin-sdk`）、`wit/pipit-plugin.wit`、`docs/plugin-sdk-guide.md` 与独立模板 `plugins/examples/wasm-hello/`。
  - `crates/protocol/src/archive.rs` 校验并提取 `plugin.wasm`（`\0asm` 魔数、≤ `1 MiB`）；`crates/platform-windows/src/icons.rs` 新增 `decode_and_normalize_png` 解码 ZIP 内 `assets/icon.png` 并规范化为 `48×48` RGBA。
  - 新增 CLI `pipit plugin pack <DIR> [--out <PATH>]` 与 `pipit plugin init <DIR> [--wasm]`。
  - 动态 WASM `query` 仅在用户显式激活该插件作用域时触发，全局 `all` 按键绝不调用第三方 worker。
- **跨平台开机自启与可配置托盘 / 菜单栏快捷入口：**
  - 新增 `crates/platform-windows/src/autostart.rs`：Windows 使用 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`（`"\"<exe>\" --hidden"`），关闭时同步清理遗留启动文件夹 `Pipit.lnk`；macOS 使用 `~/Library/LaunchAgents/com.pipit.launcher.plist`。
  - `.pipitpkg` 新增 `[tray.<id>]` 节与 `notify` / `wasm_command` 动作（受权限与运行时约束）；`apps/launcher/src/tray_menu.rs` 聚合内置快捷项（剪贴板历史、JSON、Diff、窗口管理、系统设置搜索）与已启用插件的 `[tray.<id>]`，并在「设置 → 常规」提供开关持久化（`tray.item.<id>`），实时更新 Slint `PipitTray`。
- **性能与插件注册/卸载时机优化：**
  - 新增 `apps/launcher/src/plugin_runtime.rs` 集中管理插件生命周期：停用/卸载立刻终止 worker、释放图标与设置/密钥缓存并清理 KV 存储。
  - 设置页 `build_settings_snapshot` 改为读取内存缓存（消除开关切换时的重复读盘与 DPAPI 解密）。
  - `apply_current_theme` 缓存 `last_theme_key`，跳过 `LauncherShown` 时的冗余主题写入；`reload_installed_plugins` 自动失效缓存保证主题变更立即生效。
  - 空闲回收定时器改为仅当 `active_worker_count() > 0` 时按需启动，归零立即销毁，保持空闲 0 轮询。

**后果：**

- 外部开发者/Agent 可通过 `pipit plugin init / pack / validate / install` 完全脱离主仓独立构建声明式、主题与 WASM 动态插件。
- `workers/plugin-host/tests/supervisor_e2e.rs` 使用真实编译的 `pipit-plugin-host` 进程端到端验证正常调用、空闲回收、死循环燃料截断熔断与内存炸弹拦截。
- Release 构建与覆盖安装已完成（`pipit.exe` 16,611,328 bytes、`pipit-plugin-host.exe` 1,428,480 bytes，`--hidden` 3s 私有内存 `25.78 MB`、0 个常驻 worker）。

## ADR-0025：搜索分类 Tab 与内置插件 1:1 对齐、隐藏空结果与排序配置

**状态：** 已接受并完成发布安装（2026-12-20）。

**背景：** 用户实机反馈主搜索栏分类与插件分类未对齐（`文件 / 文件夹 / 文件内容` 重复拆开，`系统 / 窗口 / 进程 / 系统设置 / 软件设置` 同属系统工具却拆出多个 Tab），且遗留 `scope.pinned.*` 把子作用域泄漏到主栏、无结果 Tab 仍占位显示；「设置 → 搜索」页缺少图标、来源标签位置异常且不支持排序。

**决策：**

- 内置主分类严格与 6 个内置插件 1:1 对齐（`all` 固定首位）：`apps`（应用）、`files`（文件，统一合并文件名、文件夹与文件内容搜索）、`tools`（开发者工具）、`clipboard`（剪贴板）、`system`（系统工具，统一合并窗口、进程、系统设置、电源动作与软件设置）、`web`（网页）。
- 移除独立的内置子作用域（`folders`、`content`、`windows`、`processes`、`settings`、`pipit_settings`），在 `normalize_scope_id` 中保留旧 ID 别名映射以兼容既有设置与热键。
- 主分类栏仅展示顶层作用域，忽略遗留子作用域 `scope.pinned.*`；`Tab` / `←` / `→` 仅在当前可见主分类（`visible_primary_scope_ids`）间循环。
- 新增 `search.hide_empty_tabs`（默认 `true`）自动隐藏当前查询 0 结果的非激活 Tab，以及 `scope.order` 持久化主分类顺序。
- 在「文件」分类下输入 ≥2 字符（或显式 `in:`/`find:`/`nr:` 前缀）时，后台文件内容检索结果自动合并到「文件」Tab 下并更新计数。
- 重构「设置 → 搜索」页：仅列出可配置的顶层分类，每行统一使用 `52px` 卡片（`SemanticIcon` + `TagBadge`「内置/插件」+ 关键词 + `↑`/`↓` 排序 + 显隐开关），并新增「隐藏无结果的分类 Tab」开关。
- 顺手修复 `apps/launcher/src/main.rs` 中 `refresh_current_view_cached` 的误拦截早退（`if !state.settings.search_history_enabled { return; }`）。

**验证与安装：**

- `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（290 通过、0 失败）全部通过。
- Release 构建与覆盖安装已完成：`pipit.exe` `16,643,584` bytes（SHA-256 `0e3235736340dc78cf729ef6ae38b2a65af5eb2b4ebbfcce471174351c46ab5d`），`pipit-plugin-host.exe` `1,428,480` bytes（SHA-256 `2088ad2bcf7c8c7e9e79ca377547a66939c3c9a47bb0b9c6a97bb44c6190a655`）；`--hidden` 启动 3 秒采样私有内存 `25.9 MB`、工作集 `50.88 MB`、句柄 `361`、活跃 worker `0`。

## ADR-0026：搜索排序、文件二级分类、结果预览与方向键四区导航

**状态：** 已接受并完成发布安装（2026-12-20）。

**背景：** 用户反馈短查询排序不稳定、`Clash Verge` 的多词首字母与连续片段规则不一致、文件搜索缺少独立的文件夹/名称/内容层级，且结果截断和方向键无法在输入框、分类与结果之间自然往返。

**决策：**

- 将名称匹配拆成可配置的 9 级优先序（`search.priority`），并保持标题、关键词与上下文规则独立计分。
- 拉丁名称使用自然词边界与连续片段，多词名称支持首字母；中文名称保持全拼和拼音首字母搜索。
- 文件作用域新增 `文件夹 / 名称 / 内容` 二级路径，并增加每类预览上限、结果总数上限和“查看更多”导航。
- 方向键采用输入框、一级分类、二级分类、结果的四区导航；左右键在当前层级切分类，Tab 在顶层分类间切换，切换分类不重写查询文本或光标位置。

**结果：**

- 301 项测试、格式检查、clippy 和 release 构建通过；`v0.3.0` 已发布。该条目补记既有发布记录，规则边界与设置页信息架构继续由 ADR-0027 收敛。

## ADR-0027：短词匹配边界、关键词冲突聚合、设置页内 Tab 与液态玻璃

**状态：** 已接受，已完成本机构建与覆盖安装（2026-12-20）。

**背景：** 用户指出 `pi` 会错误命中 `package.json` 和一批系统进程，需明确英文短词、文件名与后缀、文件内容之间的边界；“关键词冲突”在父子分类间出现误报；“隐藏无结果分类 Tab”被放在“搜索”页；常规设置项难查找；设置窗口视觉需要更接近 iOS 26 的液态玻璃和流动玻璃。

**决策：**

- **统一短词边界：** `crates/catalog/src/search_text.rs` 对 1–2 个 ASCII 字母数字查询只匹配自然词首、词尾或词首字母序列；3 个字符以上仍允许连续片段匹配。点号后的扩展名继续作为独立词参与 `json` / `js` 搜索，但不与主文件名拼成 `pj` 等组合首字母。超长哈希、编码片段不参与短词匹配。
- **中文与文件规则：** 中文名称继续支持全拼与拼音首字母，不引入英文翻译；文件名用路径主文件名建立搜索索引，扩展名作为独立关键词；进程 `.exe` 后缀不参与短词边界与组合首字母匹配，显示标题和完整文件名输入保持不变。
- **内容搜索与排序：** `apps/launcher/src/content_search.rs` 复用同一 `SearchText` 匹配与评分，长行按重叠窗口扫描，短词不再用任意子串预筛短路；每个文件取最佳命中行，按匹配质量、文件名相关度和上下文排序后再截断，避免遍历顺序占满结果。系统进程的 `PID` 元数据在 1–2 字符上下文规则下只接受完整词，因此 `pi` 不再命中所有进程。
- **分类快捷前缀冲突：** `apps/launcher/src/scopes.rs` 先按顶层分类聚合父子作用域关键词后再检测跨分支重叠；`nr` 与“内容”移到 `files:content`。同属“文件”分支的父子分类不再误报冲突，设置页只在真实跨分支重叠时显示暖色提示并解释影响。
- **设置信息架构：** `crates/ui/ui/settings.slint` 在“常规”新增“界面与启动 / 托盘与热键 / 空白页与建议 / 结果与排序”页内 Tab，在“搜索”新增“分类管理 / 文件目录 / 启动策略 / 网页与直达”页内 Tab，切换时把内容滚动复位到顶部。“隐藏无结果的分类 Tab”迁至“常规 → 界面与启动”；分类管理底部展示当前匹配规则摘要。
- **液态玻璃视觉：** 设置窗口增加仅在可见时运行的蓝青/紫粉/青绿径向光团与斜向流动高光，侧栏、卡片、输入框、按钮、开关行和页内 Tab 使用半透明玻璃层、柔化边线与高光；浅色与深色主题都保持可读对比度，关闭液态玻璃或磨砂时自动退回静态层次。

**验证与安装：**

- `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings` 通过；`cargo test --workspace` 为 311 项通过、0 失败。
- 离屏预览已逐页目视复核：`artifacts/settings-general-s0-final.png`、`artifacts/settings-general-s1-final.png`、`artifacts/settings-general-s2-final.png`、`artifacts/settings-general-s3-final.png`、`artifacts/settings-search-s0-final.png`、`artifacts/settings-search-s1-final.png`、`artifacts/settings-search-s2-final.png`、`artifacts/settings-search-s3-final.png` 及浅色版本。
- Release 构建与覆盖安装完成：`pipit.exe` 17,063,424 bytes（SHA-256 `E96540BF9F9EF5B2E47DFE39E5EECE542521702D419D2690FE9713E4C83E45F7`），`pipit-plugin-host.exe` 1,428,480 bytes（SHA-256 `59FB1059E2B452AF0056D25DE21DA4C31A0BC917F1375E1F8A728D2F659AA5CD`）；安装目录与构建产物哈希一致。`--hidden` 启动 3 秒采样私有内存 26.59 MB、工作集 51.95 MB、句柄 356、活跃 worker 0。

## ADR-0028：图标缓存版本隔离、旧缓存迁移与容量淘汰

**状态：** 已接受，已随 `v0.4.0` 发布（2026-12-20）。

**背景：** 用户反馈 Pipit 驻留内存偏高。实测显示隐藏进程私有工作集约 `23.3–23.6 MB`、总工作集约 `51.6–51.9 MB`、句柄约 `353–356`。机器上 `%LOCALAPPDATA%\Pipit\icons` 已有 320 个文件，其中 256 个无尺寸后缀、64 个为 `-64.png`，但当前代码只读取 `-48.png`；旧文件仍被容量计数，写满 320 后新缓存全部写入失败。于是每次启动都会重新进入 Windows Shell 提取前 64 个应用与 24 个文件图标，反复加载图标扩展并产生内存与句柄峰值。

**决策：**

- 将当前 48×48 图标缓存放入独立版本目录 `%LOCALAPPDATA%\Pipit\icons\v2`；旧目录不再参与当前配额。
- 只统计当前格式的有效缓存文件，容量保持 320；满额时按修改时间淘汰最旧条目，再原子写入新项。临时文件、无关文件和旧格式文件不会阻塞写入。
- 首次读取时依次探测旧目录中的无后缀、`-64.png`、`-48.png` 缓存，解码后规范化到 48×48 并写入 `v2`；迁移成功时不进入 Shell。
- 目录创建支持全新用户配置的多级父目录；目录与缓存文件继续使用不跟随重解析点的安全打开方式，目录扫描保持固定上限。
- 不通过提高容量、清空全部缓存或强制清理工作集来掩盖问题；这些做法会增加磁盘占用、冷启动成本或后续页面换入延迟。

**验证：**

- 保留同一组 320 个旧文件时，v0.4 首次启动迁移私有工作集 `9.73 MB`、私有提交 `13.45 MB`、总工作集 `36.80 MB`、句柄 `331`；再次启动为 `7.32 MB`、`8.47 MB`、`25.80 MB`、`222`。原实现同口径为 `23.30 MB`、`26.66 MB`、`51.57 MB`、`353`。
- 回归测试覆盖旧目录不占配额、旧缓存规范化迁移、满容量淘汰、无关文件不阻塞、全新配置多级目录创建，以及缓存文件名校验。
- 格式检查、clippy、316 项全工作区测试与 GitHub Actions 发布构建通过；详细方法见 `docs/benchmarks/2026-12-20-pipit-v0.4.0-memory.md`，正式资产见 `v0.4.0` Release。
- Release 页面：https://github.com/Floating-Dreaming/pipit/releases/tag/v0.4.0

## ADR-0029：受信原生 worker、动态导航与首方插件独立包

**状态：** 已接受，2026-12-20；属于 v0.4.0 之后、尚未发布的协议演进。

**后续注记（2026-12-26）：** 动态查询的单服务线程串行模型将由 ADR-0049 的每插件有界 lane 替代；协议 v3 由 ADR-0047 的 RPC v4 版本协商扩展，旧 v3 native/WASM 插件继续兼容。

**背景：** Agent 会话搜索需要在用户显式进入插件 scope 后读取本地会话文件，并把终端的精确恢复、IDE 的项目打开与桌面端仅启动应用分开处理。原协议只有进程内宿主功能和 WASM worker，不能在 WASM 沙箱外提供受信文件/进程能力；scope 父子关系也只能指向同插件 ID；动态查询又在视图路径中同步等待。与此同时，系统工具和开发者工具仍与宿主实现耦合，难以证明第三方包安装链路真的可用。

**决定：**

- **统一 SDK，两种 worker 边界。** `runtime = native` 的 Rust 包与 WASM 包使用同一个 `PipitPlugin` 接口，但原生包编译为独立 `plugin.exe`，通过同一父进程监督器和带版本号的 RPC 通信，不把原生库加载进主进程。原生包是用户选择安装的受信代码，可绕过宿主 API；它不是安全沙箱。WASM 包继续由 `plugin-host` 强制限制内存、CPU 与 capability。
- **原生 worker 单独落盘。** 安装器把 `plugin.exe` 写到 `%LOCALAPPDATA%\Pipit\plugin-workers\<id>.<content-digest>.exe`。内容摘要路径允许运行中的旧 worker 与新版本并存，更新不再因 Windows 文件锁失败；卸载和后续加载清理不再引用的版本。
- **显式、细粒度能力。** v3 manifest/RPC 增加 `filesystem_read`、`process_spawn`、`window_control`、`process_control`、`system_actions`。文件路径先解析 `~`、规范化并限制在声明根目录内，读取/枚举有字节、条目和深度上限。进程启动只接受白名单中的程序名和结构化 argv，不拼接通用 shell；名称依次从 `PATH`、已知安装位置和 Windows `App Paths` 解析。窗口、进程和电源/设置动作还要经过宿主目标保护与二次确认；设置 URI 只允许受支持的 scheme。
- **协议 v3 与统一命名。** `RPC_PROTOCOL_VERSION = 3`，权限字段在宿主、broker、WASM host 和原生 SDK 间使用同一二进制布局；动态命令统一为 `plugin_command`。旧 `wasm_command` 不保留兼容别名。
- **可组合的导航。** 插件子 scope 的 `parent` 可以是本插件 scope，也可以是受控的 `host:apps|files|tools|clipboard|system|web`。插件导航 tab 是静态元数据，不依赖先查询出非空结果才能显示，解决 `hide_empty_tabs` 与按需查询的矛盾。
- **异步动态查询。** 动态 scope 查询进入独立的 `pipit-plugin-service` 线程；UI 只取缓存并提交请求。请求 ID 与 generation 丢弃过期结果，新查询或退出时取消旧调用，取消不算熔断失败；每次调用都有硬超时和 worker 强杀。服务邮箱有界并合并同类任务，只保留最新待执行查询和动作；卸载优先并清除待执行工作，避免连续输入堆积整份插件快照或 WASM 字节。当前动态插件快照以 `Arc` 复用，仅切换归属时复制一次。动作与查询分开发 token，原生/WASM worker 仍共享有界 supervisor。UI 的动态结果缓存键始终使用宿主完整 scope ID；worker 原始 ID 只用于请求路由，结果回写不得覆盖缓存键。
- **首方包用于验收真实安装链。** `plugins/first-party/agent-sessions` 0.2.1 覆盖 Codex、Claude Code、OpenCode，先按 Agent 缓存，再扫描有界会话前缀；每个 Agent 独立配置 `terminal` / `ide` / `desktop` 模式和桌面启动程序，终端模式恢复精确 ID，IDE 模式只打开项目，桌面模式只启动已配置应用且不声称能锚定会话。Codex 从 `~/.codex/session_index.jsonl` 的 `thread_name` 取名，Claude 优先 `customTitle`/`summary`，OpenCode 读取 `title`；查询只匹配会话名，不匹配 ID、项目目录或 Agent 名称，未命名会话也不会用 ID 充当标题。协议字段按 UTF-8 字节截断；超长中文标题和大于 32 MiB 的会话都不再导致漏扫或 RPC 错误。`developer-tools` 复用独立 `crates/devtools-core`；`system-tools` 通过 capability 调宿主窗口、进程、设置和电源动作。
- **验收分层。** 协议 round-trip、broker 拒绝/限额、临时目录文件边界、动态结果缓存和 mock 宿主动作映射做单元测试；`scripts/validate-first-party-plugins.ps1` 在隔离的 `LOCALAPPDATA`/`USERPROFILE` 下完成三包构建、打包、校验、安装、假会话查询和卸载，并包含会话名索引、按会话 ID 查询必须为 0 条、超长中文标题与 34 MiB 填充会话。系统动作只做查询与 mock 断言，不在自动化里锁屏、关机或结束真实进程。安装版额外用本机真实 Codex 数据完成只读扫描和两级 scope 的 GUI 查询验收，确认 GUI 展示 `thread_name` 而不是 ID。

**后果：**

- 原生插件交付能力显著扩大，但安全陈述必须准确：它受宿主 API 的权限和审计约束，不等于恶意代码隔离；只有 WASM 才提供强制 capability 沙箱。安装界面必须继续明确信任提示。
- 动态 scope 不再阻塞 UI，但插件服务当前按单队列串行调用；耗时动作会排在已有调用之后。后续若需要并行，应引入按插件的有界调度，而不是恢复 UI 线程同步调用。
- 会话格式是上游私有实现，扫描有文件数、前缀字节、索引字节和 TTL 上限；上游结构变化仍需适配。没有保存名称的会话只能用首条有效用户消息作显示名，连用户消息也未进入前缀时显示“未命名会话”，不会回退到 ID。Windows Terminal 和已解析的应用路径是运行前提，桌面端不能保证定位到指定会话。当前真实 GUI 验收只覆盖本机存在会话数据的 Codex；Claude/OpenCode 仍依赖隔离 fixture，真实恢复动作需要各自安装与数据后再验收。
- 本轮完成了系统工具、开发者工具从宿主实现到独立包和共享核心的迁移，可独立安装、查询、卸载；为降低一次性删除旧 GUI 入口的回归风险，宿主旧入口暂时双轨保留。因此当前不是“卸载包后旧系统/开发工具完全消失”的最终状态；移除旧入口需连同设置卡片、页面和命令回归一次完成。

## ADR-0030　macOS 本地构建

本地 Apple Silicon 构建沿用 Slint 和独立插件宿主，保留仓库默认的 Windows 工具链设置。通过 `tools/build-macos.sh` 打包，运行期在 `~/Library/Application Support/Pipit` 保存设置、常用度与插件数据。应用目录扫描沿用现有数量和深度限制，遇到应用包停止递归。文件、应用和网页交给系统 open 命令，快捷键使用 Carbon 的注册事件，由主线程交回 Slint。未接入的 Windows 功能不作为 Mac 版的验收项。

## ADR-0031　Mac 桌面服务与权限

Rust 保留生命周期、命令、搜索和历史容量限制，AppKit、Accessibility、CryptoKit 和系统指标通过静态链接的 Swift 适配层提供。非 Mac 构建不调用 Swift 编译器。

- 仅在用户开启监听后建立主运行循环定时器，每 400 毫秒检查 NSPasteboard 的变更计数，关闭时立即注销。计数变化才读取单项纯文本，排除隐藏、临时、自动生成及文件标记。快于采样间隔的连续复制可能只记录最后一条。应用未标注敏感格式时无法自动识别密码。
- 加密持久化沿用原有有界容器。通过 Keychain 存储本机用户密钥，使用 CryptoKit 的 AES.GCM。密钥不可用时不回退为明文存储。旧历史文件不会激活监听。
- 窗口列表按需刷新，使用有界的 AX 元素快照定位目标。未授权时显示运行中的应用，不索取录屏权限。布局按目标显示器的实际可用区域计算，并记忆首次调整前的矩形。
