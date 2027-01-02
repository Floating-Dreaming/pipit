## Linux 发布包与三平台发布说明（2027-01-02）

- `Release package` 增加 `linux-x64` 作业，产出 `Pipit-<tag>-linux-x86_64.tar.gz`（`pipit`、`pipit-plugin-host`、五个 Required 随附插件）。`publish-release` 同时上传 Windows / macOS / Linux 三个资产。
- 打包脚本在工作流提交上检出，构建源码仍按 tag 检出。已有 tag `v0.13.7` 不必移动；合并后在 main 上对 `v0.13.7` 做 `workflow_dispatch` 即可重跑发布。不要重跑 tag 当时那次失败的旧工作流。
- README 与 `docs/release-notes/v0.13.7.md` 写明三平台下载与 Linux 当前限制。版本号仍为 0.13.7。

## v0.13.7 发布准备（2027-01-02）

- 版本：0.13.6 → 0.13.7；来源：相对 v0.13.6 的插件中心整理、Linux 实机验收修复与关于页/文案打磨（`d3206ac`、`703fe42`、`50218f0`）。
- 发布说明：`docs/release-notes/v0.13.7.md`；发布资产仍为 Windows 安装程序（`Pipit-v0.13.7-windows-x64-Setup.exe`）与 macOS DMG（`Pipit-v0.13.7-macOS-arm64.dmg`）。
- 门禁：`cargo fmt --all -- --check`、`cargo test --workspace --locked` 通过；打包、静默安装验证与最终 SHA-256 由 tag `v0.13.7` 触发的 `Release package` 工作流完成。本次只准备版本号，不推送 tag。

## 合并 main 并补齐关于页与 Linux 文案（2027-01-02）

- 将 `origin/main` 的 v0.13.6 发布收口记录合并进本分支。
- 关于页 Slint 版本与链接改用主题次要文字色，深色模式下可读。
- 「锁定屏幕」说明改为中性文案；Linux 文件夹/数据目录帮助不再出现 `%LOCALAPPDATA%`。

## Linux 实机验收缺陷修复（2027-01-02）

- 设置「文件目录」行在 780×576 下完整显示「刷新索引」；目录占位按平台显示 Windows 或 Unix 路径示例。
- 启用未安装插件时不再展示 `com.pipit.*` 内部 ID；Linux 开发布局会从可执行文件旁的 `plugin-packages` 发现随附插件。
- 外观页补上标题；插件卡片主体不再误触开关；设置页内切换不再重置窗口尺寸，并在换页时清除瞬时提示。
- 浅色关闭态开关提高对比，深色次要文字与徽章略提亮；若干说明改为换行或缩短；关于页在自动更新不可用时收紧更新卡片。
- Linux 不再展示 Windows 专用内置快捷方式（记事本、PowerShell、控制面板等）。

## 插件中心、文案与界面 token 整理（2027-01-02）

- 插件中心改为「全部 / 基础功能 / 可选功能 / 第三方插件」。每个功能只保留一张卡片：开发者工具与系统工具不再在「全部」中重复出现，随应用提供的功能不再进入「第三方插件」。
- 「网页搜索与快捷链接」与「浏览器历史」分开命名和开关；系统工具详情页说明窗口、进程、电源由 Pipit 管理，系统设置搜索单独开关。
- 用户可见文案去掉内部 ID 与打包术语，统一「首页」「回车」「剪贴板」「锁定屏幕」；设置下拉显示可读标签。
- Slint 主题补齐间距、圆角、字号与语义色 token，并替换启动器/设置/图标中的硬编码颜色。
- 发布工作流增加非阻塞 `cargo-llvm-cov` 覆盖率步骤；本地可用 `scripts/coverage.sh` / `scripts/coverage.ps1`。
- macOS `set_window_topmost` 已由 `windows_shell` 再导出（v0.13.6 构建阻断修复，已在 main）。

## v0.13.6 正式发布收口（2027-01-02）

- Tag `v0.13.6` → commit `26e5c5ded00fe7019653fc1e50b4be6dd5dca9ec`（包含 `set_window_topmost` 的 macOS 导出修复；首次 `fa6a118` 触发的流水线因 macOS 构建缺少该导出失败且未发布 Release，确认无 Release 后移动 tag 重试）。
- 工作流：[Release package run 53271374523](https://github.com/Floating-Dreaming/pipit/actions/runs/53271374523)，成功（windows-x64 18m17s，macos-arm64 12m26s，publish-release success）。
- Release：[Pipit v0.13.6](https://github.com/Floating-Dreaming/pipit/releases/tag/v0.13.6)，正式版（非 draft、非 prerelease），2027-01-02T08:38:01Z 发布，正文无未替换占位符。
- 资产核验（下载后 SHA-256 与 Release 正文及 API digest 一致）：
  - `Pipit-v0.13.6-windows-x64-Setup.exe`：9,973,642 字节，`7ad8de0b2814d796d4f9dde02f462ea3e083fe0a32ad87a742cd600bd232f815`
  - `Pipit-v0.13.6-macOS-arm64.dmg`：16,341,392 字节，`15c7eb2bb26439c65557c531b3feb9a608ea677af2ae4d280e74f9f4a4f060d3`
- 未验证边界：macOS 真机窗口行为与安装体验未验收；Windows 安装程序未代码签名。

## v0.13.6 发布准备（2027-01-02）

- 版本：0.13.5 → 0.13.6；来源：origin/main 自 v0.13.5 起共 2 个提交（`7a600e1`、`26e5c5d`）。
- 发布说明：`docs/release-notes/v0.13.6.md`；发布资产仍为 Windows 安装程序（`Pipit-v0.13.6-windows-x64-Setup.exe`）与 macOS DMG（`Pipit-v0.13.6-macOS-arm64.dmg`）。
- 门禁：`cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`、`git diff --check` 通过；打包、静默安装验证与最终 SHA-256 由 tag `v0.13.6` 触发的 `Release package` 工作流完成。

## 2027-01-01 快捷搜索窗口置顶

- 全局搜索新增内置命令「窗口置顶」「取消窗口置顶」（`Action::Layout(0, WindowLayout::Topmost/UnpinTopmost)`，`hwnd = 0` 解析为打开 Pipit 前最后使用的窗口）；窗口结果的操作菜单（Ctrl+K / 右键）与窗口管理页工具栏新增对选中窗口的「窗口置顶」「取消置顶」。
- Windows 平台新增 `set_window_topmost`（`SetWindowPos` + `HWND_TOPMOST` / `HWND_NOTOPMOST`，不改几何与激活状态），并在 `WindowLayout` / 启动器壳层 / 窗口页面动作接入；macOS 明确返回「暂不支持窗口置顶」。
- 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **1145 passed / 0 failed / 2 ignored**；新增命令搜索、窗口操作菜单、窗口页面动作与无效句柄单测。

## v0.13.5 自动发布准备（2027-01-02）

- 版本：0.13.4 → 0.13.5；来源：origin/main 自 v0.13.4 起共 1 个提交。
- 变更摘要：
- ab9255a feat(search): layered default search, lazy deep sources, Windows app discovery
- 门禁与打包：由每 3 小时定时任务在独立 worktree 执行，结果见发布工作流与自动化日志。

## 2027-01-01 默认搜索分层 / Tab 按需搜索 / 深度来源懒加载（分支 `fix/ui-perf-v0.13.4`，ADR-0071）

- 默认「全部」只保留热来源：应用、开发者工具、系统设置、网页与快捷链接、内置命令/搜索历史；文件/文件夹、文件内容、窗口、进程、Agent 会话、IDE 项目、浏览器历史默认不参与全局搜索，可在「设置 → 搜索 → 分类管理 → 默认搜索范围（全部）」逐项配置（`search.default_source.<key>`）。
- 深度来源按 Tab 懒加载：启动默认不扫文件、不枚举窗口/进程；进入文件/文件夹/内容 Tab 强制后台替换刷新文件索引（10s 冷却 + 在途去重），隐式内容扫描仅在文件/内容 Tab（或显式开启来源）debounce 650ms 启动；窗口/进程只在系统工具的窗口/进程子 Tab 枚举；Agent/IDE/浏览器历史只在对应 Tab 走 scoped dynamic 查询并唤醒插件，不再随全局输入启动 inline worker（开发者工具、系统设置仍在全局 inline）。隐藏时清空 volatile，并在文件/内容非默认来源时释放文件快照与内容命中。
- 一级/二级 Tab 始终作为入口展示（0 命中显示空 chip 不显示数量，激活项保留），空白首页也显示一级 Tab；旧 `hide_empty_tabs`/`scope_tabs_min_results` 保留解析兼容但不再隐藏入口，设置页对应旧控件移除。`full_results` 缓存按「查询文本 + scope」复用，避免跨 Tab 串用结果。
- 应用索引改为热来源：唤出/进入应用 Tab 时 10s 冷却后台重扫（开始菜单 + 桌面 + `AppsFolder`）；启动/切回/隐藏清理逻辑与默认来源开关联动。协议与 UI 新增 `SettingsDefaultSourceItem` / `SettingsDefaultSourceRow` / `SettingsToggleDefaultSearchSource`。
- 验证（Windows 11 x64，本 worktree）：`cargo fmt --all`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **1142 passed / 0 failed / 2 ignored**；real-catalog 20k release 基准 `docs/benchmarks/2027-01-01-default-search-windows.md`（360 查询 P95 0.456 ms，真实应用扫描 166）。未在 Windows 主机验证 macOS 真机行为。

## 2026-12-30 应用搜索 / 浏览器历史 / Agent 会话 / 插件权限修复（分支 `fix/ui-perf-v0.13.4`，ADR-0070）

- Windows 应用搜索：开始菜单 + 桌面快捷方式 + Shell `AppsFolder`（UWP/MSIX/打包 Win32）枚举；虚拟条目 `shell:AppsFolder\<AUMID>` 经 `explorer.exe` 启动，文件型动作隐藏；应用品牌别名（微信→wechat、夸克→quark、Visual Studio Code→vscode 等）与可执行文件 stem 进入关键词。本机 `scan_installed_apps` 由 95 增至 166 个应用（新增 设置/计算器/记事本/终端/截图工具/画图/相机/Outlook/ChatGPT/Microsoft Store 等），`微信` 可由 `微信/wx/weixin/wechat` 命中。
- 浏览器历史：`web-search` 的 `history` scope 空查询返回最近历史（新→旧、去重、≤10 条）；实时库被锁/查询出错时回退到有界快照副本（`query_database_checked`）。
- Agent 会话：`agent-sessions` 的 OpenCode DB/旧 JSON 支持平台候选路径（Windows `~/AppData/Roaming/opencode`、macOS `~/Library/Application Support/opencode`、Linux `~/.local/share/opencode` 兜底），manifest `filesystem_read` 精确声明 9 条（6 条 OpenCode + Codex/Claude 3 条）；本机真实 `~/.local/share/opencode/opencode.db` 实测读出 137 条会话。
- 插件权限：新增 `KernelHost::plugin_permission_issues`，探测已声明 `filesystem_read` 根的真实读取权限；缺失权限的已启用插件在启动/重载时自动停用，插件中心列表与详情显示原因与系统设置指引，重新启用前再次校验拒绝；macOS 上 Full Disk Access 不足（如 Safari 历史目录被拒）会触发。
- 验证（Windows 11 x64，本 worktree）：`cargo fmt --all`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` 通过（含新增 apps shell path / 应用别名 / 历史空查询 / OpenCode 候选回退 / 权限探测单测）。macOS 真机权限拒绝与 AppsFolder 真机启动未在 Windows 验证。

## v0.13.4 发布准备（2026-12-30）

- 版本：0.13.3 → 0.13.4；来源：origin/main 自 v0.13.3 起共 4 个提交（`8ab8ca4`、`19ad5de`、`f5018d2`、`a371c43`）。
- 发布说明：`docs/release-notes/v0.13.4.md`；发布资产仍为 Windows 安装程序（`Pipit-v0.13.4-windows-x64-Setup.exe`）与 macOS DMG（`Pipit-v0.13.4-macOS-arm64.dmg`）。
- 门禁：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` 通过；打包、静默安装验证与最终 SHA-256 由 tag `v0.13.4` 触发的 `Release package` 工作流完成。

## 2026-12-30 剪贴板持久保存与内联标签页（分支 `fix/ui-perf-v0.13.4`，追加于 `19ad5de` 之后；ADR-0069）

- 去加密：`clipboard.dat` 改为明文格式 `PIPITC03`（长度前缀 + `captured_at` + `pinned` 标志 + UTF-8 文本；≤100 条 / 单条 ≤64 KiB / 总量 ≤512 KiB），不再对剪贴板历史调用 DPAPI/Keychain（插件 `secret` 加密不变）；默认仍仅内存，可一键开启「持久保存」；保存/恢复保留新→旧顺序与固定状态（修复恢复顺序翻转）。
- 内联剪贴板标签页：移除独立二级页面入口与流程（`OpenClipboardPage`/托盘快捷项改为选中「剪贴板」scope 并清空查询），搜索 `clip`/`剪贴板` 直接显示历史；`active-scope-id == clipboard` 时在搜索框与 scope 标签下方显示单列历史卡片（摘要 + 持久保存开关 + 取消全部固定/清空历史）；关闭分组标题保证 RowStore/current_results 索引对齐；上下键跳过 tab 区直接选历史、Enter 复制、右键切换固定。
- 按需预览：短文本（≤100 字符且 ≤2 行）行内完整展示（多行用 ` ⏎ ` 连接）；长文本/图片行带「预览」标记，点击弹出居中 `ClipboardPreviewDialog`（元信息 chips、最多 2000 字符可滚动正文或缩略图、「关闭」/「复制并关闭」；背景/Esc 关闭，Enter 复制并隐藏）；移除常驻分栏预览。
- 设置页移除「启用剪贴板二级页面」开关；「持久保存剪贴板历史」说明为明文保存；`docs/decisions.md` ADR-0069 同步更新。门禁与真机验证记录见提交与隔离实例截图。

## v0.13.3 后内存 / 性能与界面修复（2026-12-30，分支 `fix/ui-perf-v0.13.4`，基于 `origin/main` `0fffdd5`）

- 内存与性能（ADR-0068）：inline lane 5s 短空闲 + 队列让位/隐藏立即释放（`release_idle_workers`）；空 inline 结果跳过界面刷新；查询级内容扫描 debounce 650ms、预算 300 文件 / 160 KiB（显式 `in:` / `find:` 仍 1500 文件 / 512 KiB）；设置页移除 9s/13s 定时器、漂移光晕与扫光条，改为静止 accent 光晕；`PerfMonitor.tree_ws_mb` 汇总子进程工作集（Windows Toolhelp32）。
- 界面（ADR-0068，参考 Raycast）：launcher/settings/about 面板填充窗口，去掉 1px 外描边、玻璃内描边与偏移投影；面板圆角上限 **12px**（内建主题统一 12）；搜索栏改为完全透明 Raycast 风格顶栏（无输入框盒/色带/焦点线：图标 20px、文本 18px + 单条 hairline 分隔线）；scope 条改为无边框扁平文本标签行（去掉容器底色/描边/动画）；整面板 `WindowMoveArea` 包裹实现任意位置拖动（点击/输入/清空/设置按钮仍可用）；`appearance.shadow` 仅控制弹出菜单投影。
- macOS：`tools/build-macos.sh` 支持 `PIPIT_SIGN_IDENTITY`；README 说明 ad-hoc 构建 CDHash 变化导致 TCC 每次更新重新授权，需稳定证书 / Developer ID + 公证。
- 排查结论：用户 v0.13.2 浏览器历史恒 0 是 `f0525ee` 已修的深扫 bug（随 v0.13.3 修复；当前分支隔离实测可读出 Chrome/Edge 历史记录，但 Pipit 无浏览器「当前打开的标签页」数据源）；Agent 会话搜不到是用户 `state.conf` 中 `com.pipit.agent-sessions=disabled`（12/27 遗留），启用后实测可搜到 Codex/Claude/OpenCode 会话。
- 门禁（Windows 11 x64，本 worktree）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` 通过；真机隔离实例验证与基准记录见 `docs/benchmarks/2026-12-30-ui-perf-memory-windows.md`。

## v0.13.3 自动发布准备（2026-12-30）

- 版本：0.13.2 → 0.13.3；来源：origin/main 自 v0.13.2 起共 2 个提交。
- 变更摘要：
- e0a5788 feat(update): add macOS check-only release notifications
- f0525ee fix: address v0.13.2 acceptance findings (theme modes, spacing, confirm dialog, inline duplicates, history discovery)
- 门禁与打包：由每 3 小时定时任务在独立 worktree 执行，结果见发布工作流与自动化日志。

# 项目状态

## macOS 仅检查更新与原生 HTTPS（2026-12-30，分支 `feat/macos-update-check`）

- 范围：ADR-0067；macOS 从 GitHub Releases Atom feed 检测新版本并提示「前往下载」，不做应用内下载/替换；Windows 本版维持 `Unsupported`（自动更新停用）；新增 `crates/platform-macos/swift/Http.swift` 与 `src/http.rs` 有界原生 HTTPS，`build.rs` 登记 Swift 文件；拆分 `update_check_enabled` / `update_install_enabled`、`UpdateUiSnapshot.in_app_install`、`前往下载` 事件与 CLI 提示；设置页按 `update-supported` 在 macOS 显示「启动时自动检查更新」开关、Windows 保留停用信息行；README 补充 `xattr -dr com.apple.quarantine /Applications/Pipit.app`、更新与隐私说明。
- 验证（rebase 到 `origin/main` `f0525ee` 后）：Windows 11 x64 `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **1116 passed / 0 failed / 2 ignored**（`pipit-kernel` 403、`pipit-ui` 81、`pipit-platform-macos` 36 等）；`cargo clippy --target aarch64-apple-darwin -p pipit-platform-macos -p pipit-platform -p pipit-kernel --all-targets --locked -- -D warnings` 通过。
- 已知边界：Windows 主机无法编译/运行 Swift `URLSession`，macOS 真机网络/打开下载页/UI 待 mac CI 与真机验收；未执行 release/tag。

## v0.13.2 真机验收缺陷修复（2026-12-30，基准 `b11b03a`，分支 `fix/acceptance-v0.13.2`）

- 主题明暗（`crates/kernel/src/theme.rs`）：「明暗外观」现在对所有主题生效——已安装主题插件在 `base` 与当前模式一致时完整覆盖，不一致时仅保留 accent / glass_tint / 圆角并改用所选亮/暗底；内置 `builtin.warm-paper` 新增暗色变体（炭褐底 + 琥珀强调）。更新 `installed_theme_plugin_overrides_palette_and_enforces_opacity_floor` 语义并新增 `warm_paper_and_builtin_themes_follow_dark_and_light_modes`。
- 设置页间距（`crates/ui/ui/settings.slint`）：删除「常规」「搜索」子 tab 之间残留的外层 spacer（非激活 section 仍占位，导致「空白页与建议」顶部多 28px、「结果与排序」多 42px）；各子页统一从 20px padding 开始。
- 搜索框 / 标签条与列表复位（`crates/ui/ui/launcher.slint`、`crates/ui/src/lib.rs`）：一级 / 二级标签条统一 32px 高、圆角 12 / 8、4px 内边距、6px 间距（results-top 94→100、130→138）；新增 `reset-rows-scroll()`，scope 切换时重置列表滚动并把选中项回落为首行（修复 Esc 清 scope 后跳到旧索引、顶部被裁）；更新 `results_area_top` 测试。
- 关于页主题化（`crates/ui/ui/launcher.slint`）：`PipitAbout` / `AboutButton` 硬编码亮色改为 `Theme.*` token（暗色主题下不再白底）。
- 自动更新过期文案（`crates/ui/ui/settings.slint`）：设置「启动时自动检查更新」开关改为非交互信息行「自动更新 … 已停用」，与「自动更新暂不可用」一致；更新 ui 契约测试。
- 确认框不可见（`crates/platform-windows/src/lib.rs`、`apps/launcher/src/shell/host.rs`、`crates/ui/src/lib.rs`）：`confirm_message` 以 Pipit 主窗口为 owner 并去掉 `MB_TOPMOST | MB_SETFOREGROUND`；`ShellHost::confirm` / `ShellActionEffects::confirm` 接入 native-dialog 抑制（新增外部 native-dialog 计数，`can_auto_hide` 在其激活期间不隐藏窗口）。
- 内联结果重复（`plugins/first-party/developer-tools/src/main.rs`）：`generate` scope 不再响应 encode/decode 前缀（`base64` / `b64` / `url…` / `hex ` 等），只由 `encode` scope 回答；新增 `generate_scope_does_not_duplicate_encode_prefix_answers`。
- 浏览器历史恒 0 条（`plugins/first-party/web-search/src/main.rs`）：`discover_history_sources` 改为两级浅层枚举（根目录 depth 0 → `Default` / `Profile N` 等候选档案目录 depth 0 → 历史库文件），不再对整棵 User Data 深度 3 遍历被 Cache / ZxcvbnData 等占满 400 条上限；新增 `profile_dir_candidate` / `is_history_file` 单测。
- 示例包（`plugins/examples/wasm-hello/manifest.pipit`、根 `Cargo.toml`）：`parent = tools` → `host:tools`；`[workspace] exclude` 加入 `plugins/examples/wasm-hello`，原目录可直接 `cargo build --release --target wasm32-unknown-unknown`。
- 验证（Windows 11 x64，worktree `D:/code/pipit-wt/fix-acceptance`，C 盘临时 target）：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **1111 passed / 0 failed / 2 ignored**。
- 未验证边界：仅单测与静态门禁；确认框可见性、主题亮/暗切换、设置间距、列表复位、重复结果消失、浏览器历史真实数据读取需重新 release 构建后真机复验；未重跑 20k 基准（未改搜索热路径）。已知未处理：`ts` 等短查询仍可能被 Agent 会话内联结果占满首屏；汇率引导副标题在非空查询列表行不显示（列表行仅显示标题 + 右侧分组）；D5 剪贴板图片捕获未复核。

## 导航 / tab 体系：N4 tab 栏显示门槛 + 计数不变式合入 main（2026-12-29，基准 `86cf55d`）

- 合并：`feat/nav-gate`（`96eec36` + 修复 `e726ab6` / `322739d` / `c2d0e0f` / `034c94a`，base `86cf55d`）以 `--no-ff` 合入 origin/main `86cf55d`，merge commit `aa6f939` + `87ab10c`；在独立 worktree `D:/code/pipit-wt/merge-nav-inline` 完成（未碰本地 main 上未推送的 visual-redesign 提交）。
- 内容（契约 K2‴ / K2⁴ / K2⁗ / K2⁗-A，ADR-0066 追加条文）：
  - **K2‴ 显示门槛**：一级 / 二级 tab 栏仅在「候选中有命中的非 `all` 分类 ≥ 2」且「空查询 或 命中总数 ≥ `search.scope_tabs_min_results`」时渲染；阈值默认 **10**、范围 1..=100（0→1 / 999→100 / 非数字保留默认）；命中总数 = `all` 计数（含 inline + content，按 `results.limit` 截断）；`hide_empty_tabs=false` 不豁免；门槛不满足时 kernel 返回空 primary/sub，`active_scope_id` / label / placeholder 不变；删除旧常量 `SCOPE_TABS_MIN_RESULTS = 6`。设置链路：`kernel/settings.rs` → `SettingsSnapshot` → `UiEvent::SettingsSetScopeTabsMinResults` → `launcher.slint` → `settings.slint` PillButton 5/10/15/20（默认 10），改动即时重算当前视图。
  - **K2⁴ 只发 count>0 的 chip**：0 命中分类一律不发（无 active / 插件 / hide_empty 豁免）；ui `show-scope-bars` 要求 chips > 2、`show-sub-scopes` 要求 sub > 1。
  - **K2⁗ 计数只由查询决定**：`chip.count = f(raw_query, 数据快照)`，与 `active_scope_id` 无关；缓存键 `trim(raw_query)`；select / cycle / Tab 环 / Esc 复用 full_results + inline 快照，不重算、不归零；显示与计数同源（`ScopeBase` 快照 + `scope_rows_for` / `scope_row_count`，`count == rows.len()`；`all` 含 inline + content 且按 `results.limit` 截断，inline 并入 `all` 且 web history 不重复）；`prepare_explicit_content_search` / `apply_content_hits` 统一走 `ScopeBase`，旧 `scope_count_overrides` 删除。
  - **K2⁗-A 内容扫描归查询层**：查询文本变化（trim 后非空、长度 ≥2、files 启用）时 debounce 300ms 启动内容扫描，与 active scope 无关；`select_scope` / `cycle_visible_scope` 不启动、不取消、不重启扫描；`content_hits` 到达时所有 tab 计数同步更新；仅在 `query_key` 变化或 files 插件关闭时清空。
- 审查：`gtask_39d68154f7` FAIL（「全部」count/rows 不同源、count 未按 `results.limit` 截断）→ `e726ab6`；`gtask_cd3a63dd35` FAIL（`e726ab6` 引入的锁定 files 关键词回归、content 路径旧计数）→ `322739d` / `c2d0e0f` PASS → `034c94a`（K2⁗-A，真机预验发现点「文件」tab 使计数 19→50）复审 PASS（1108 passed）。
- 合并后门禁（Windows 11 x64，`87ab10c`）：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **1108 passed / 0 failed / 2 ignored**。
- 真机复验（operator，`c533025` release 构建 `app-n4final/pipit.exe`，报告 `artifacts/accept-nav/n4/REPORT.md`、截图 `n4/shots/`）：**PASS** —— `code` 下切 6 次 tab chips 逐项相等（全部 50 · 应用 2 · 文件 50 · 系统工具 5 · Agent 会话 20 · IDE 项目 5）；内容命中在 all 阶段已并入「文件」（无 19→50）；`全部` 不超 `results.limit`（50）；rows == count（应用 2→2 行、系统工具 5→5 行、文件 50→共 50 项）；阈值边界 `codex` 命中 25：min=25 显示 / min=26 隐藏 / min=1 显示；单类 21 条（临时禁用 agent-sessions+system-tools 查 `剪贴板`）无 tab 栏；0 命中分类不出 chip。未在真机点：设置页 pill 点击即时重算（`cargo test -p pipit-ui` 覆盖、配置键生效已由阈值组验到）、锁定 clipboard 单类时无栏但 label/placeholder 保留（kernel 单测覆盖）。
- 发版：由 pipit-builder 自动发版 routine 扫 origin/main 后打 tag。

## 导航 / tab 体系：N3 首方 inline + 剪贴板直出合入 main（2026-12-29，基准 `2ec1588`）

- 合并：`feat/nav-inline`（`1ec59cb` + 修复 `0981c88` / `ed80217`，base `efc13b8`）以 `--no-ff` 合入 origin/main `2ec1588`，merge commit `1a7349b`（修复并入 `49925ec`）；在独立 worktree `D:/code/pipit-wt/merge-nav-inline` 完成。
- 内容（契约 K6′ / K7）：`com.pipit.agent-sessions`（V3→V5）与 `com.pipit.ide-projects`（V4→V5）升 `0.5.0`、仅顶层 scope `inline = true`；进 inline 候选四条件（`is_trusted_inline_plugin` ∧ manifest `inline=true` ∧ `dynamic_scope_preflight == Query` ∧ 权限已授予，缺失静默跳过）；冷启动扫描留 worker/lane 线程 + 超时 `warming_up` 门控（有界 64）；`count_overrides` 写 inline 命中数；剪贴板关键词族（clip/clipboard/jqb/jtb/剪贴板/剪切板/剪切）未启用时直接 0 结果、无引导；启用时 all 下裸关键词直出 20 条不被 `section_limit` 截断、锁定 clipboard scope 剥自身关键词（空查询直出含图片、过滤词只文本）；选择/循环切到 clipboard 且整串为关键词族时清空查询（`plan_scope_selection` / `cycle_visible_scope`）；锁定后剥离只对 clipboard 生效，files/apps/web 恢复按词过滤。
- 审查：`gtask_92690b85c4` FAIL（K7″ 两处：选择阶段未剥关键词改写空；锁定剥离扩散到所有 scope）→ 修复 `0981c88` / `ed80217`（`gtask_334d49ab84`）→ 复核 `gtask_28410ff836` PASS（1083 passed）。
- 验证：worker 报 fmt/clippy 通过、`cargo test --workspace --locked` **1083 passed / 0 failed / 2 ignored**、`scripts/validate-first-party-plugins.ps1` EXIT=0、benchmark 前后各 3 次 P95 4.86–4.97 → 5.07–5.31 ms（`docs/benchmarks/2026-12-29-nav-inline-windows.md`）。
- 版本：main 上 `Cargo.toml` 仍为 `0.13.2`（v0.13.2 tag / Release 尚未创建，v0.13.2 将包含导航 / tab 三项重构）；`docs/release-notes/v0.13.2.md` 已补导航 / tab 章节。
- 合并后门禁（Windows 11 x64，`e055368`）：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **1091 passed / 0 failed / 2 ignored**。
- 真机验收（operator，`f203b37` + 隔离 `LOCALAPPDATA` 的 release 构建，bundled 6 包 0.5.0）：A Tab 环、B 可见性、C active 迁移、D 分区导航、E 剪贴板（含关闭时无引导条）、F inline 全局可见均 PASS；G 回归除 G4 单实例 / G5 图片贴回沿用前轮 accept-w1 结果外复测通过。报告 `artifacts/accept-nav/REPORT.md`、截图 92 张。
- 发版：由 pipit-builder 自动发版 routine 扫 origin/main 后打 tag。

## 导航 / tab 体系：N2 ui 分区导航状态机合入 main（2026-12-29，基准 `efc13b8`）

- 合并：`feat/nav-ui`（`bb4911e` + 修复 `3b22ecf` / `9360ecc`，base `dd0da41`）以 `--no-ff` 合入 origin/main `efc13b8`，merge commit `17608b3`；在独立 worktree `D:/code/pipit-wt/merge-nav-ui` 完成。
- 内容（契约 K5 + K4′，仅 `crates/ui/ui/launcher.slint`、`crates/ui/src/lib.rs`、`crates/ui/examples/render_preview.rs`）：`SearchScopeChip.empty` 接到 UI（灰显但仍可点、仍进 Tab 环）；`set_scope_state` 按 active chip 定默认选中（无 active 回退第 0 个）、重置并 clamp `nav-primary-chip-index`/`nav-sub-chip-index` 并调用 `normalize-nav-zone()`（清空二级 chips 时 zone 2 降到 1/0，zone 3 无行降 1/2）；`↓` 输入框→zone1→zone2→结果、`↑` 反向跳过不存在区；zone 1/2 内选中 chip 加 accent 描边；`Tab`/`Shift+Tab`/`Alt+←→` 只发 `cycle-primary-scope` 且不改 `nav-zone`（Tab→Enter 仍 `row-activated`）；zone 2 内 `←/→` 只发 `cycle-scope`；zone 1/2 内 `Enter` 与 `Esc` 只回输入框（Esc 不再发 `escape-pressed`，zone 0 才清 scope/关窗）。
- 审查：初审 `bb4911e` FAIL（Tab 改 `nav-zone` 致 Tab→Enter 不执行结果行；zone 1/2 Esc 直接 `escape-pressed` 会关窗）→ 修复 `3b22ecf` + `9360ecc` → 复核 `9360ecc` PASS（1077 passed）。
- 合并后门禁（Windows 11 x64，`17608b3`）：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **1077 passed / 0 failed / 2 ignored**。
- 后续：N3（首方 inline agent-sessions/ide-projects + 剪贴板历史直出兼容）审查中；真机验收 `artifacts/accept-nav/CHECKLIST.md` A–G。

## 导航 / tab 体系：N1 ScopeView 单一事实源合入 main（2026-12-29，基准 `94daacd`）

- 合并：`feat/nav-scope-view`（`41848d8` + 修复 `dd0da41`，base `798f416`）以 `--no-ff` 合入 origin/main `94daacd`，merge commit `93d7cf0`；在独立 worktree `D:/code/pipit-wt/merge-nav-scope`（分支 `merge/nav-scope-view`）完成，未碰本地 main 上未推送的 visual-redesign 提交。
- 内容（契约 K1 / K2′ / K3′ / K4′）：kernel `ScopeView::compute` 成为可见 tab 集与 active 的唯一事实源（`crates/kernel/src/scopes.rs`、`crates/kernel/src/kernel/query.rs`、`crates/protocol/src/view.rs` 的 `empty` 字段）：候选集按可用性（clipboard 仅当 `clipboard_enabled`、files/web 按插件启用、插件非 declarative）；非空查询 `count>0 ∪ {active}`、空查询入口项；`hide_empty_tabs=false` 全灰显仍可点；阈值只约束非 active 内置 scope；active 迁移唯一落点在 kernel（`active_changed` / `fell_back_from`，0 命中不回落只标 `empty=true`）；Tab 环 = `visible_primary_scope_ids`，子环 `!primary_only` 只取 `visible_sub_scope_ids`（空/单元素 no-op，不回落一级环）。
- launcher 适配（`apps/launcher/src/shell/adapters.rs` + `shell/tests/adapters.rs`）：删除 `fallback_active_scope` / `dynamic_query_pending_for_scope` / `compute_view_with_scope_fallback` 及调用，`refresh_current_view_with_mode` 直接 `resolved_query_for_state` + `compute_scoped_view`；新增回归测试 `clipboard_keyword_zero_hits_does_not_lock_query`、`sub_scope_cycle_without_sub_ring_never_switches_primary_tab`。
- 审查：N1 首次审查（`gtask_fe179e0884`）FAIL（旧 fallback 未删、子环回退一级环）→ 修复 `dd0da41`（`gtask_edfed9759a`）→ 复核（`gtask_c1cee9fdc9`）PASS。
- 合并后门禁（Windows 11 x64，`93d7cf0`）：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **1069 passed / 0 failed / 2 ignored**。
- 后续：N2（`crates/ui` nav 状态机，K5 + K4′）审查中；N3（首方 inline agent-sessions/ide-projects + 剪贴板历史直出兼容）待开工；真机验收用例 `artifacts/accept-nav/CHECKLIST.md` A–G。

## v0.13.2 收口（2026-12-29，基线 main `798f416`）

- 内容：`14bf4ca` 剪贴板结果不再写入搜索历史（隐私修复）+ `d41ed7e` web-search 插件短别名不再劫持宿主网页前缀；均为 v0.13.1 发布后合入 main 的修复。
- 版本号：根 `Cargo.toml` `[workspace.package] version` `0.13.1 → 0.13.2`，`Cargo.lock` 14 个 workspace 成员同步；`README.md` 下载文件名/版本说明链接更新到 v0.13.2；`THIRD_PARTY_NOTICES.md` 版本行更新为 v0.13.2；新增 `docs/release-notes/v0.13.2.md`（保留 `{{TAG}}`、`{{SETUP_SHA256}}`、`{{MACOS_DMG_SHA256}}` 三个占位符，由 `Release package` 在 tag 上替换）。
- 流程：由 pipit-builder 提醒（origin/main `798f416` 有提交但版本号仍是已发布的 0.13.1），PM 在独立 worktree `D:/code/pipit-wt/release-0.13.2`（分支 `chore/release-0.13.2`）完成收口并推 origin/main；**未碰本地 main 上未推送的 visual-redesign 提交**。

## v0.13.1 收口（2026-12-29，仅提交，暂不打 tag / 不打包）

- 版本号：根 `Cargo.toml` `[workspace.package] version` `0.13.0 → 0.13.1`，`Cargo.lock` 中 14 个 workspace 成员同步；`README.md` 下载文件名/版本说明链接更新到 v0.13.1；`THIRD_PARTY_NOTICES.md` 版本行更新为 v0.13.1；新增 `docs/release-notes/v0.13.1.md`（保留 `{{TAG}}`、`{{SETUP_SHA256}}`、`{{MACOS_DMG_SHA256}}` 三个占位符，由 `Release package` 在 tag 上替换）。
- 相对 v0.13.0（`6bb2f95`）的内容：W2 macOS 剪贴板图片采集与写回（`92f07fc`，含 `9073dcc` 补充测试）+ 缺陷 A 剪贴板页选中项预览区渲染（`964c68f`，`9592200`）+ ADR-0063 验证段回填与文档更正。
- 合并后门禁（main `964c68f`，Windows 11 x64）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **1048 passed / 0 failed / 2 ignored**。
- mac CI（`macos-package.yml`）：run 52465960307（`92f07fc`）`Check formatting and lints`、`Run tests` 通过，Swift 经 `swiftc` 编译、`Pipit.app` 打包签名并生成 dmg，仅在最后 `hdiutil verify` 因 runner 资源错误失败；合并后 `964c68f` 的 mac CI 仍待绿。
- 未做：**未打 `v0.13.1` tag、未触发 `Release package`、未打包**（bro 2026-12-29 15:29 指示「先 commit，先不要打包」）；macOS 真机验收仍为已知边界。

## 剪贴板图片历史 macOS 侧实现（W2，2026-12-29，分支 `feat/clipboard-images-macos`）

- 范围（ADR-0063 macOS 采集/写回部分，gtask_f5aa1a2323，base main `58d0d91`，含 W1 `c6596f9`）：
  - Swift 薄层 `crates/platform-macos/swift/Desktop.swift`：`ClipboardMonitor` 保留 0.4s `changeCount` 轮询与 `safeText`（文本 ≤64 KiB 不变）；`pipit_watch(context, sink, image_sink)` 新增 `ImageSink(context, version, kind, ptr, len)`（kind：0=PNG、1=TooLarge、2=Unsupported）。timer 回调只做 changeCount/类型判定并派发到串行后台队列（in-flight 标志保证一次只有一个转换任务，忙时下个 tick 重试，不读字节）；后台任务复核 `changeCount == version` 后读取原始字节：`.png` 优先、`.tiff` 其次，原始字节 >48 MiB 报 TooLarge；TIFF 用 ImageIO（`CGImageSourceCreateWithData` → `CGImageDestinationCreateWithData("public.png")`）转 PNG；png/tiff 均无可读数据时不回调（与 Windows 一致）；敏感类型（`excludedTypes`，含 `public.file-url`/`NSFilenamesPboardType`）整条丢弃，`.string` 存在时只走文本；`stop()` 排空图片队列后再返回，避免 `pipit_unwatch` 后仍有 sink 调用。
  - Rust 侧 `crates/platform-macos/src/clipboard_image.rs`：复用 `pipit-platform-api::clipboard_image` 的常量（8 张 / 8 MiB 单文件 / 32 MiB 总量 / 8192 边长 / 12M px / 48 MiB 解码字节 / 96px 缩略图）、`check_dimensions`、`image_fingerprint`、`make_thumbnail`、`stage_image`（`.tmp`+rename 落 `<data_dir>/clipboard-images/<seq>.png`）；PNG 先读 IHDR 再经 `image::Limits` 有界解码，编码后 PNG >8 MiB 直接 TooLarge；`load_png_rgba(path)` 供 launcher 在非 UI 线程贴回；`png_dimensions`、`check_dimensions`/`check_png_capture`（编码字节与尺寸上限）与 FFI kind 映射 `decode_image_kind`/`image_kind_action` 为纯函数（Windows 与 mac 均可编译单测，mac 上另断言纯函数常量与校验结果和共享 pipeline 一致）。
  - `crates/platform-macos/src/macos.rs`：`changed_image` 仅做有界 memcpy（≤48 MiB，先判上限再拷贝）+ `catch_unwind` + `sync_channel(1).try_send`；`start()` 内 `pipit-clipboard-image` 线程解码/校验/指纹/缩略图/落盘并经 `ClipboardCapture::{Text, Image, Skipped}` 回调（与 Windows 同形）；Drop 时先 `pipit_unwatch` 再关通道并 join worker；文本仍走原同步路径。
  - `crates/platform/src/lib.rs`（facade）：macOS 直接 `pub use adapter::start_clipboard_watcher`（移除仅文本包装），`load_clipboard_png_rgba` 在 macOS 转发 `adapter::clipboard_image::load_png_rgba`；launcher 的自回写抑制（1.5s 同尺寸窗口）、淘汰/清理、UI 事件与贴回代码复用 W1，未改 launcher。
  - 未改 `Cargo.toml`/`Cargo.lock`、未改 Windows 侧实现/测试、未新增第三方依赖或权限；图片内容不进日志。
- 验证：
  - Windows 11 x64 本机（worktree `D:/code/pipit-wt/clipboard-images-macos`，base `58d0d91`）：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **1046 passed / 0 failed / 2 ignored**。
  - `cargo test -p pipit-platform-macos --locked` 33 passed：新增 `png_dimensions`（真实最小 1×1 PNG、截断/非 PNG/0 宽高）、`check_png_capture`（>8 MiB 拒绝、10000×10000 与超像素上限 → TooLarge、边界 8 MiB 接受）、`bounds_constants_match_the_shared_pipeline_values`（常量与 FFI kind 对齐）、`decode_image_kind`、`image_kind_action`（kind 0/1/2 → StagePng/SkipTooLarge/SkipUnsupported）共 5 项纯函数单测在 Windows 上运行；`decode_png_rgba` / `stage_captured_image` / `load_png_rgba` / 纯校验与共享 pipeline 一致性 / `build_image_job`（48 MiB 边界与 kind 映射）/ `image_worker`（Skipped 事件）为 `cfg(target_os = "macos")` 单测，由 mac CI 编译运行，不碰真实 `NSPasteboard.general`。
  - macOS 目标交叉检查：`cargo check --target aarch64-apple-darwin -p pipit-platform-macos -p pipit-platform -p pipit-kernel --all-targets --locked` 通过；`cargo clippy --target aarch64-apple-darwin -p pipit-platform-macos -p pipit-platform -p pipit-kernel --all-targets --locked -- -D warnings` 无问题。
- 未验证边界：**macOS 图片采集/贴回/退出清理/隐藏内存未真机验证**，仅单测 + `aarch64-apple-darwin` 交叉 check + macos-arm64 CI（Swift 只在 mac CI 编译，`build.rs` 在 host≠target 时跳过；本机无法检查 Swift 语法/C ABI）；不碰真实 `NSPasteboard.general`，无窗口 CI runner 上的读写与定时器行为未实测；release notes 由 operator 编写。

## v0.13.0 发布准备（2026-12-29）

- 合并：`legion/charlie`（`975f351`，含 `1a286e3` 并入的 echo-r4/delta：网页搜索重做 + 首方插件 `com.pipit.web-search`、作用域过滤与阈值 6、`g:` 等冒号前缀锁定、唤出位置/前台焦点与 macOS 台前调度、汇率裸查询、空白查询布局、搜索历史记选中项）以 `--no-ff` 合入 main 为 `432eed1`；此前 main 已含剪贴板 W1（`c6596f9`，剪贴板直出列表 + Windows 图片采集，origin/main 尚未推送，随本版一并发布）。唯一冲突 `crates/kernel/src/commands.rs`：main 的剪贴板重做移除了 `truncate_chars`，解决为保留 charlie 新增的网页搜索/冒号前缀代码并删除已不再使用的旧 `truncate_chars`。
- 版本收口：根 `Cargo.toml` `[workspace.package] version` `0.12.3 → 0.13.0`，`Cargo.lock` 中 14 个 workspace 成员版本同步（`cargo metadata` 刷新，diff 仅版本行）；`THIRD_PARTY_NOTICES.md` 版本行更新为 v0.13.0；`README.md` 下载文件名与版本说明链接更新到 v0.13.0，并补充内置「网页搜索」插件条目。
- 新增 `docs/release-notes/v0.13.0.md`：按 v0.12.3 结构记录网页搜索重做与 `com.pipit.web-search` 0.1.0、`developer-tools` 0.3.0（汇率）、作用域过滤/阈值 6、`g:` 前缀锁定、唤出位置/焦点与 macOS 台前调度、搜索历史选中项、空白查询、剪贴板 W1（注明图片采集仅 Windows）；保留 `{{TAG}}`、`{{SETUP_SHA256}}`、`{{MACOS_DMG_SHA256}}` 三个占位符，由 `Release package` 工作流替换。
- 合并后门禁（`432eed1`，Windows 11 x64）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **1041 passed / 0 failed / 2 ignored**（1014 为 charlie 复核数，另含剪贴板 W1 的 27 项测试）。
- 发布预验证：`cargo build --release --locked -p pipit -p pipit-plugin-host` 通过；`scripts/validate-first-party-plugins.ps1` 在 Windows PowerShell 5.1 与 PowerShell 7 下全套通过（`VALIDATED: 6 first-party packages packed, installed, queried, and uninstalled in isolation.`，含 `com.pipit.web-search` 0.1.0 的 pack/validate/install/query/uninstall）。为兼容 Windows PowerShell 5.1 读取无 BOM UTF-8 脚本，`google` scope 的中文断言改为正则 `\u` 转义（`\u7528 Google \u641c\u7d22\uff1arust`）。
- 发布前门禁（v0.13.0 工作区，Windows 11 x64）：`cargo fmt --all -- --check` 通过、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过、`cargo test --workspace --locked` **1041 passed / 0 failed / 2 ignored**。
- 发布动作：commit `Prepare v0.13.0 release` → 推 `main` → 打 annotated tag `v0.13.0` 并推送，触发 `Release package`；后续 `v0.13.0` tag 指向 `6bb2f95`（`W1` + 1 行 mac clippy 修复 + 5→6 打包修复），Release run 52461297059 成功并发布两个资产（`Pipit-v0.13.0-windows-x64-Setup.exe` 9,872,307 B、`Pipit-v0.13.0-macOS-arm64.dmg` 15,985,475 B）。已知边界（仅指 v0.13.0）：该版本 macOS 剪贴板仍仅文本、图片采集仅 Windows；v0.13.1 由 W2 `92f07fc` 补齐 macOS 剪贴板图片采集与写回，ADR-0063 状态行同步更正为「随 v0.13.1」。

## 汇率意图与 web-search 首方插件（2026-12-29）

- `com.pipit.developer-tools` 0.2.0 → 0.3.0：`[scope.convert]` 关键词新增 `exchange, 汇率, 汇率换算, 汇率转换, 外汇`；无数字前缀的裸意图（`汇率`、`汇率 美元`、`汇率 usd`、`汇率 人民币`、`exchange rate eur`）返回 `fill_query` 引导条目，副标题给出对人民币参考汇率（ECB 2026-12-18 快照）与示例 `100 美元 转 人民币`，回车填入示例后走原有数字换算；原有数字换算不变。
- 新增 `plugins/first-party/web-search`（`pipit-plugin-web-search` 0.1.0，native，V5）：`id = com.pipit.web-search`，名称「网页搜索」，`parent = host:web`。scope：`history`（`inline = true`，关键词 `history, his, ls, 历史, 浏览器历史, 浏览器记录, 网页历史`，只读查询本机 Chrome/Edge/Brave/Chromium/Firefox/Safari 历史 SQLite，结果 `action_kind = open_url`、group 由宿主分配、按最近访问排序去重最多 10 条）；`google`/`bing`/`baidu`/`github`/`wiki` 引擎 scope（不 inline，结果「用 <引擎> 搜索：<q>」+ `open_url`）。`filesystem_read` 声明 11 个浏览器目录根。SDK `QueryItem` 无 group 字段，宿主当前把动态插件结果归入「插件」分组（Charlie Round 2 若需按 scope 分组需在 kernel 映射）。
- 随附接线：workspace 新增 member；`bundled_plugins::BUNDLED_PLUGIN_IDS` 加入 `com.pipit.web-search`（Required）；`release.yml`、`macos-package.yml`、`tools/build-installer.ps1`、`tools/build-macos.sh`、`scripts/validate-first-party-plugins.ps1/.sh` 从 5/4 包同步为 6/5 包；`docs/plugin-package-spec.md`、`AGENTS.md`、`README.md` 同步。
- 验证：`cargo test -p pipit-plugin-developer-tools --locked` 48 passed；`cargo clippy -p pipit-plugin-developer-tools --all-targets --locked -- -D warnings` 通过；`cargo test -p pipit-plugin-web-search --locked` 6 passed；`cargo clippy -p pipit-plugin-web-search --all-targets --locked -- -D warnings` 通过；`cargo test -p pipit-kernel --locked` 331 passed / 1 ignored（更新 3 处随附列表与 developer-tools 版本断言）。未运行 `validate-first-party-plugins.ps1/.sh`（需要 release 构建）。`history` 未加入裸关键词 `记录`（与 agent-sessions 关键词冲突）。

## v0.12.3 正式发布收口（2026-12-29）

- 版本收口：main `afab5f5`（"Prepare v0.12.3 release"，base `a3d1e8f`）；annotated tag `v0.12.3`（tag 对象 `b7e288f` → 提交 `afab5f5`）。`main` 与 tag 均已推送到 `origin`。
- 发布前门禁（`afab5f5`，Windows 11 x64）：`cargo fmt --all -- --check` 通过、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过、`cargo test --workspace --locked` **986 passed / 0 failed / 2 ignored**。
- `Release package` 工作流 run `52431731388`（push tag 触发）**success**：`windows-x64`、`macos-arm64 / macos-arm64`、`publish-release` 3 个 job 全部通过（macOS `cargo test --workspace` 全绿，含 `4e11b5b` 的 `join` 链断言修复）。Release 页面 `v0.12.3`（非草稿、非预发布，发布于 2026-12-29 10:30 +08）。
- 发布资产（两个）：
  - `Pipit-v0.12.3-windows-x64-Setup.exe`，9,759,080 bytes，SHA-256 `7656a1551cae113e49fdad9af5aa0cebf8d4dba416a45082396647efe37c9ab9`
  - `Pipit-v0.12.3-macOS-arm64.dmg`，14,787,763 bytes，SHA-256 `80b3adae1c3e2798c8c48f00bcde4a1bd2e10437671677c300e09bb773e1328d`
- 发布说明：`docs/release-notes/v0.12.3.md` 的 3 个占位符已由工作流替换为实际值，Release body 无残留占位符，文件校验表与上列 SHA-256 一致。远端 `v0.12.2` tag 保留不动（该 tag 未产出 Release）。
- 发布边界（ADR-0062，installer-only）：Windows 只有 `Setup.exe`；应用内与 CLI 自动更新停用；macOS ad hoc 签名未公证；macOS 终端真机验收未执行（开发环境无 Mac，仅单测 + 交叉 check + CI 构建/测试）。

## v0.12.3 发布准备（2026-12-29）

- 版本收口：main `a3d1e8f`（含修复 `4e11b5b`，只改 agent-sessions 测试断言为 `join` 链）；根 `Cargo.toml` `[workspace.package] version` `0.12.2 → 0.12.3`，`Cargo.lock` 中 14 个 workspace 成员版本同步（`cargo metadata` 刷新，diff 仅版本行）；`THIRD_PARTY_NOTICES.md` 版本行更新为 v0.12.3；`README.md` 下载文件名与版本说明链接更新到 v0.12.3。
- 新增 `docs/release-notes/v0.12.3.md`：内容为 v0.12.2 拟定说明 + macOS CI 测试断言修复说明（v0.12.2 工作流 run 52426001172 `windows-x64` 通过、`macos-arm64` Run tests 失败、`publish-release` 跳过，未产出 Release）；保留 `{{TAG}}`、`{{SETUP_SHA256}}`、`{{MACOS_DMG_SHA256}}` 三个占位符，由 `Release package` 工作流替换。
- 本机门禁（v0.12.3 工作区，Windows 11 x64）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` **986 passed / 0 failed / 2 ignored** 通过。
- 发布动作：commit → 推 `main` → 打 annotated tag `v0.12.3` 并推送，触发 `Release package`；远端 `v0.12.2` tag 保留不动（无 Release）；产物核对见后续收口记录。

## v0.12.2 发布准备（2026-12-29）

- 版本收口：根 `Cargo.toml` `[workspace.package] version` `0.12.1 → 0.12.2`，`Cargo.lock` 中 14 个 workspace 成员版本同步（`cargo metadata` 刷新，diff 仅版本行）；`THIRD_PARTY_NOTICES.md` 版本行更新为 v0.12.2；`README.md` 下载文件名与版本说明链接更新到 v0.12.2。
- 新增 `docs/release-notes/v0.12.2.md`：运行事件日志 v2 + `pipit logs export`、agent-sessions 0.4.0（按 agent 选打开方式 + 每条结果临时切换 + 桌面端识别修正）、macOS Ghostty/WezTerm 命令启动与 `PIPIT_TERMINAL`、验证与未验证边界（macOS 无真机）；保留 `{{TAG}}`、`{{SETUP_SHA256}}`、`{{MACOS_DMG_SHA256}}` 三个占位符，由 `Release package` 工作流替换。
- 本机门禁（v0.12.2 工作区，Windows 11 x64）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` **986 passed / 0 failed / 2 ignored** 通过。
- 发布动作：commit → 推 `main` → 打 annotated tag `v0.12.2` 并推送，触发 `Release package`；产物核对见后续收口记录。

## agent-sessions 0.4.0 与 macOS 终端命令启动合入 main（2026-12-29）

- T1 `feat/agent-sessions-host` @ `56df476`（审查 PASS gtask_3ec476218b）merge `d11ac24`：`crates/platform-macos` 新增 `command_launch`（Ghostty `open -na <bundle> --args --working-directory=<cwd> -e <program> <args…>`、WezTerm `<bundle>/Contents/MacOS/wezterm start --cwd <cwd> -- <program> <args…>`；Terminal/iTerm 沿用 AppleScript；Warp 命令模式明确报错），`COMMAND_ORDER = [Iterm, Ghostty, WezTerm, Terminal]`，`PIPIT_TERMINAL` 校验与报错文案同步，无新依赖、无新增 unsafe。
- T2 `feat/agent-sessions-plugin` @ `4f7c19b`（审查 PASS gtask_50404009f4）merge `96903d5`：agent-sessions 0.4.0（`resolve_desktop` 拒绝 `.cmd/.bat/.ps1` 垫片、`SessionReference.mode` 临时切换、`secondary_actions`/`detail.actions` 另两种方式、detail「当前终端」行、mac 终端检测与宿主同序同规则），`docs/decisions.md` ADR-0058 决策句更新。
- 合并后门禁（Windows 11 x64，main `96903d5`）：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **986 passed / 0 failed / 2 ignored**。
- 未验证边界：房间内无 Mac，macOS 真机验收清单（A1-A6 / B7-B10：Ghostty/WezTerm 实际开窗执行恢复命令、`PIPIT_TERMINAL` 真机、插件 mac 检测）未执行，仅有单测 + 受影响 crate `aarch64-apple-darwin` 交叉 check + CI 构建，发布说明须如实标注。

## agent-sessions 0.4.0：桌面端识别修正、每条结果临时切换与 macOS 终端检测（2026-12-29）

- 分支 `feat/agent-sessions-plugin`（base main `919f9c8`，T2 `gtask_ff0bc18c8f`）：
  - 版本 `0.3.0 → 0.4.0`（`manifest.pipit`、`Cargo.toml`、`Cargo.lock` 版本行）；设置键与值域全保留，老配置缺字段走默认，`opencode_desktop_program` 默认值改为 `opencode-desktop`，manifest `process_spawn` 增加 `opencode-desktop`。
  - 桌面端识别：新增 `ProgramDetector::resolve_desktop`——Windows 只接受 `.exe`（PATH、`%LOCALAPPDATA%\Programs\<name>.exe`、`%LOCALAPPDATA%\Programs\<name>\<name>.exe` 与用户配置名），拒绝 `.cmd`/`.bat`/`.ps1` 与无扩展名 CLI 垫片；macOS 仍优先 `.app` bundle，`known_macos_app_bundles` 增加 `opencode-desktop → OpenCode.app`。
  - 每条结果临时切换：`SessionReference` 增加 `#[serde(default, skip_serializing_if = "Option::is_none")] mode: Option<String>`（`terminal|ide|desktop`，大小写不敏感；缺省或无法识别时走该 agent 的 `*_mode` 默认值）；旧 action_argument（无 mode）原样可用，primary action_argument 序列化形状不变；`execute` 统一按 `mode.unwrap_or(agent 默认)` 解析并复用现有回退链，不新增配置键、不持久化单条选择。
  - 每条结果多动作：`secondary_actions` 与 `detail.actions`（`primary=false`）各列「另两种方式」（排除该 agent 默认 mode；label ≤64 字符，argument 为带 `mode` 的 SessionReference）；detail 区块新增「当前终端」行（`<终端>（PIPIT_TERMINAL）` 或 `<终端>（自动检测）`，无则 `未检测到`）。
  - macOS 终端检测：`macos_terminals` 与宿主同集合、同顺序、同判断规则（iTerm → Ghostty → WezTerm → Terminal.app；扫描 `/Applications`、`~/Applications`，Terminal.app 另查 `/System/Applications/Utilities`、`/Applications/Utilities`、`/System/Applications`；命中条件为目录存在且 `Contents/Info.plist` 是文件）；`terminal_label()` 在 `PIPIT_TERMINAL`（名称或绝对/`~/` `.app` 路径）已安装且可跑命令时取它（来源 `PIPIT_TERMINAL`），否则取同序首个已安装（来源 `自动检测`）；Warp 仅目录型不参与命令选择；「未检测到终端」文案更新为 `iTerm.app / Ghostty.app / WezTerm.app / Terminal.app`。
  - 文档：`docs/decisions.md` ADR-0058 的 macOS 终端决策句更新为新命令顺序与 Ghostty/WezTerm 命令启动能力（不新增 ADR）。
  - 验证（Windows，本工作区）：`cargo fmt --all -- --check` 通过；`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test -p pipit-plugin-agent-sessions --locked` **48 passed / 0 failed**（新增 11 项：Windows 桌面端拒绝 `.cmd/.bat/.ps1`/无扩展名垫片、桌面端默认与 manifest 权限、桌面端回退与 .exe 命中、macOS 终端顺序与 `PIPIT_TERMINAL` 覆盖/未安装/仅 Warp 回退、detail 当前终端来源、`mode` 覆盖/无效值走默认、旧 action_argument 兼容与序列化形状、secondary/detail actions 数量/标签/参数可执行、老配置向后兼容）；`cargo test --workspace --locked` **982 passed / 0 failed / 2 ignored**（33 个测试目标）；`scripts/validate-first-party-plugins.ps1` 全套通过（`VALIDATED: 5 first-party packages packed, installed, queried, and uninstalled in isolation.`，`com.pipit.agent-sessions` v0.4.0 的 `process.spawn` 含 `opencode-desktop`）；`git diff --check` 通过。未在 macOS 真机验证 Ghostty/WezTerm 命令启动与插件检测，仅单测覆盖。

## 日志 v2 合入 main：最小运行事件日志 + `pipit logs export`（2026-12-28）

- `feat/runtime-events` @ `250270d`（审查 PASS gtask_b63f91321c，merge `01aa3ac`）：
  - `events.log` / `events.1.log` 各 ≤200 KiB（超限先 rename 再新建），行格式 `time_unix=<n> <kind> <detail>`，控制字符→空格、单字段截 200 字节，IO 失败静默；总预算 crash 2×256 + events 2×200 + last-run ≈ 912 KiB / 5 文件 ≤ 1 MiB。
  - 闭集事件：`start`(version/os/arch/pid)、`exit`(reason=tray_quit|confirm_quit|error)、`hotkey.register_failed`(code)、`plugin.timeout`(plugin/op)、`plugin.breaker_open`(plugin/failures)；不记查询词/标题/路径/剪贴板/history/凭据。
  - 契约修订（architect 裁定，无 ADR）：`KernelHost::log_event(&self, kind: &str, detail: &str)` 默认空实现（`host()` 返回 `&'static dyn KernelHost`），`ShellHost` 落地到 events.log；plugin 超时/熔断按 `plugin-supervisor` 导出的 pub const 错误文本等值分类；CLI-only 子命令（`logs|plugin|update`）只装 panic hook，不写 `last-run.txt`、不记 `start`/`exit`。
  - `pipit logs export [--out <path>]`：GUI 初始化前处理（不建窗口/不抢单实例/不注册热键），头行 `pipit logs export <version> <本地时间带偏移>`，白名单 `crash.log→crash.1.log→events.log→events.1.log→last-run.txt`，缺文件跳过、无文件 `=== (no logs) ===` 退出 0；`--out` 三种判定（已存在目录 / 分隔符结尾当目录不建 / 否则当文件，父目录不存在退出 1）；不读 `dumps/`、不改写日志目录内文件。
  - 本地时区偏移：新增 `crates/platform-windows/src/local_time.rs`（`GetLocalTime`/`GetSystemTime`，`unsafe extern "system"`，无新依赖/feature），macOS 用 `localtime_r` 的 `tm_gmtoff`，Linux 回退 0。
- 合并后门禁（main `01aa3ac`）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **971 passed / 0 failed / 2 ignored**；受影响 6 个 crate 的 `aarch64-apple-darwin` 交叉 check 通过（全量 mac check 本机受 `libsqlite3-sys`/`skia-bindings` 环境限制）。
- 审查非阻塞建议（未阻塞合并，留作后续小修）：export 白名单测试未直接断言 `dumps/x.dmp`；`log_plugin_outcome → log_event` 一跳缺 recording host 测试；`exit` reason 在 `runtime_error` 早退时记 `tray_quit`；熔断打开期间每次被拒都会写 `plugin.breaker_open`；`--out` 指向 logs 目录内白名单文件会覆盖自身。

## v0.12.1 正式发布收口（2026-12-28）

- 版本收口：main `1261129`（"Prepare v0.12.1 release"，含 `Cargo.toml` / `Cargo.lock` workspace 版本 0.12.1、`README.md`、`THIRD_PARTY_NOTICES.md`、`docs/release-notes/v0.12.1.md`）；annotated tag `v0.12.1`（tag 对象 `72fca08` → 提交 `1261129`）。`main` 与 tag 均已推送到 `origin`。
- 发布前门禁（`1261129` 上复跑，Windows 11 x64）：`cargo fmt --all -- --check` 通过、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过、`cargo test --workspace --locked` **958 passed / 0 failed / 2 ignored**。
- `Release package` 工作流 run `52312141867`（push tag 触发）**success**：`windows-x64`、`macos-arm64 / macos-arm64`、`publish-release` 3 个 job 全部通过。Release 页面：`v0.12.1`（非草稿、非预发布，发布于 2026-12-28 22:27 +08）。
- 发布资产（两个）：
  - `Pipit-v0.12.1-windows-x64-Setup.exe`，9,746,982 bytes，SHA-256 `369096135dfd7d4ea9b5bb3aafd4f97f711de6db939ffe4d701048045197a42e`
  - `Pipit-v0.12.1-macOS-arm64.dmg`，14,774,043 bytes，SHA-256 `3d43dc959b0adc96fe42504b27d4eb876b32bbf450bc2d1514cf8cf7242921f3`
- 发布说明：`docs/release-notes/v0.12.1.md` 的 3 个占位符（`{{TAG}}`、`{{SETUP_SHA256}}`、`{{MACOS_DMG_SHA256}}`）已由工作流替换为实际值，Release body 中无残留占位符，文件校验表与上列 SHA-256 一致。
- 发布边界（ADR-0062，installer-only）：Windows 只发布 `Setup.exe`（无便携 zip、无 `update-manifest.txt`）；应用内与 CLI 自动更新停用；macOS 为 ad hoc 临时签名、未公证，仅发行 DMG。

## v0.12.1 发布准备（2026-12-28）

- 版本收口：根 `Cargo.toml` `[workspace.package] version` `0.12.0 → 0.12.1`，`Cargo.lock` 中 14 个 workspace 成员版本同步（`cargo metadata` 刷新，diff 仅版本行）；`THIRD_PARTY_NOTICES.md` 版本行更新为 v0.12.1；`README.md` 下载文件名与版本说明链接更新到 v0.12.1。
- 新增 `docs/release-notes/v0.12.1.md`：回车激活崩溃修复（`0xC0000409`）、崩溃日志 v1（`crash.log`/`crash.1.log`/`last-run.txt`）、20k 目录热路径与内存优化、已知边界；保留 `{{TAG}}`、`{{SETUP_SHA256}}`、`{{MACOS_DMG_SHA256}}` 三个占位符，由 `Release package` 工作流替换。
- 本机门禁（Windows，v0.12.1 工作区）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（全部 ok，exit 0）通过。
- 发布动作：commit → 推 `main` → 打 annotated tag `v0.12.1` 并推送，触发 `Release package`；产物核对见后续收口记录。

## 崩溃日志 v1 合入 main（2026-12-28）

- `feat/crash-log` @ `7d4f680`（审查 PASS gtask_f9afbcf4c2，merge `75e1f67`）：`crates/platform-api/src/logs.rs` 新增有界崩溃日志写入与 `AppPaths::logs_dir()`（Windows `%LOCALAPPDATA%\Pipit\logs`，与 operator 的 `dumps/` 分开）；`crash.log` / `crash.1.log` 各 ≤256 KiB（超限先轮转再建、单条超限截断）；`last-run.txt` 每次启动覆盖一行；`apps/launcher/src/crash_log.rs` 在 `main()` 最早安装 panic hook（保留 stderr → 写文件 → 运行时 abort），不记录查询词/路径/剪贴板/history/凭据；IO 失败静默。
- 真机实测（rebase 前构建 `0f422e9`，仍带回车 bug）：回车触发 `RefCell already borrowed` → `0xc0000409`，`crash.log` 落盘 `panicked at apps\launcher\src\shelldapters.rs:3004:57: RefCell already borrowed`（47 帧 backtrace 地址）。
- 合并后门禁（main `75e1f67`）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过；`cargo test --workspace --locked` **958 passed / 0 failed / 2 ignored**。

## 激活回车 panic 修复、keyword intern 与基准归档合入 main（2026-12-28）

- 激活回车崩溃修复（`fix/activation-reentrant-borrow` @ `d2504cc`，merge `86550b2`；审查 PASS gtask_c79d948640）：`ShellActionEffects::hide()` 只置标志、`defer_hide_after_borrow` 在 `AppState` 借用释放后再 `view.hide()`，消除 `cancel_hotkey_recording` 重入 `borrow_mut()` 导致的 `RefCell already borrowed` panic（`panic = "abort"` → `0xc0000409`）；新增 2 条回归测试。E2E：旧二进制（`a35446f`）回车 → panic + `0xc0000409`，修复后不 panic、进程存活。
- keyword intern 内存优化（`perf/keyword-intern` @ `bec384c` + `e7fbec0`，merge `c5f1e3f`；审查 PASS gtask_ccc23abed8）：`Command` 关键词 `SearchText` 共享 `Arc<KeywordEntry>`（`KeywordTable` 挂 `Catalog`、重建后按 `Arc::strong_count > 1` 剪枝），新增 `--catalog-items <n>` / `--hidden-idle-ms <n>` 基准开关。6,000 档隐藏 10 s 20.6 MiB（≤25，距 35 门限余量 ≥14 MiB）；20k 档 `after_model_loaded` 70 → 38.2 MiB、`hidden_immediately` 76 → 44.6 MiB（20k 仍超 35 门限约 9.6 MiB，未达标）；20k 延迟 P95 5.34 / 5.36 ms。
- 基准归档（`bench/mem-2026-12-28` @ `91bafa2` + `801ce11`，merge `160bc8f`）：`docs/benchmarks/2026-12-28-*` 与原始 CSV 记录。
- 合并后门禁（main `c5f1e3f`）：`cargo fmt --all -- --check` 通过、`cargo clippy --workspace --all-targets --locked -- -D warnings` 通过、`cargo test --workspace --locked` **953 passed / 0 failed / 2 ignored**（33 个测试目标）。

## v0.12.0 发布资产精简与自动更新停用（2026-12-28）

- 发布资产（ADR-0062）：`.github/workflows/release.yml` 只上传 `Pipit-<tag>-windows-x64-Setup.exe` 与 `Pipit-<tag>-macOS-arm64.dmg`；Windows 任务移除便携 zip 打包与 `update-manifest.txt` 生成，macOS 任务（`macos-package.yml`）只上传 DMG；`publish-release` 只要求/exact 检查/上传两个安装文件，不再生成/校验 `update-manifest.txt` 与 `SHA256SUMS.txt`，发布说明仅保留 `{{TAG}}`、`{{SETUP_SHA256}}`、`{{MACOS_DMG_SHA256}}` 三个占位符。
- 自动更新（ADR-0062）：应用内更新依赖发布页 `update-manifest.txt` 与便携 zip，本版不再发布，因此新增 `crates/kernel/src/update.rs::UPDATE_ASSETS_PUBLISHED = false` 与 `updates_enabled()`；`UpdatePhase::initial()` 返回 `Unsupported`（关于页文案「自动更新暂不可用，请到 GitHub Releases 下载安装程序」并禁用按钮），启动自动检查/启动应用暂存更新/GUI 下载安装与 `pipit update check|install` 均被门控；更新器核心代码与测试保留，改回 `true` 并恢复发布更新清单/便携 zip 即可重新启用。
- 文档：`README.md` 安装/更新/隐私说明改为仅两个安装文件与自动更新停用；`docs/release-notes/v0.12.0.md` 更新占位符与资产清单；`docs/decisions.md` 新增 ADR-0062；`docs/status.md` 本条目。已确认 v0.12.0 尚未打 tag/发布（GitHub 最新 Release 为 v0.11.0）。
- 校验：`python -c yaml.safe_load` 校验两个 workflow YAML；Git Bash `bash -n` 校验全部 9 个 `shell: bash` 步骤通过；`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（**948 passed / 0 failed / 1 ignored**，33 个测试目标）通过。未在本地运行完整发布工作流（由 push tag 触发）。

## Delta R3：动态详情页键盘滚动（2026-12-28，分支 `legion/delta-r3`）

- `crates/ui`：`launcher.slint` 动态详情页（`plugin_dynamic_detail`）键处理在 `search-scope` 中接管 Up/Down（行步长 48px）与 PageUp/PageDown（约 0.9 视口高度），通过 `page-detail-scroll(direction, page)` 回调上抛；新增 `set-page-detail-scroll-offset` 及视口/内容/偏移只读属性（`blocks-flick` 滚动由 `set-page-detail-scroll-offset` 做越界钳制）；`LauncherWindow::scroll_page_detail(direction, page)` 读取视口/内容高度经纯函数 `detail_scroll_delta`/`detail_scroll_offset` 计算并写回偏移，`show_page`/`close_page` 归零；新增 `UiEvent::PageDetailScroll`。`apps/launcher`：`events/mod.rs`/`events/pages.rs`/`shell/adapters.rs::handle_page_detail_scroll` 仅在 `ActivePage::DynamicDetail` 时转发到 `view.scroll_page_detail`。新增 2 个 `pipit-ui` 单元测试（纯滚动计算与按键回调）。`cargo fmt --all`、`cargo clippy -p pipit-ui -p pipit --all-targets --locked -- -D warnings`、`cargo test -p pipit-ui -p pipit --locked`（pipit-ui 63 passed、pipit 29 passed/1 ignored）通过；未做真实 GUI 人工验收与 release 构建。

## 启动索引缓存（2026-12-28，分支 `legion/charlie-r2`）

- 2026-12-28 启动索引缓存（ADR-0061）：新增 `pipit-platform-api::index_cache`，应用/文件扫描快照以版本化 TSV 原子写入 `<cache_dir>/index/`（应用 TTL 12h ≤256 KiB、文件 TTL 6h ≤512 KiB，总上限 768 KiB，home/扫描根/上限参与失效键，损坏/过期静默删除回退）；启动器后台线程先上报缓存结果再扫描并写回，`on_files_ready` 按文件 id 去重。`cargo test -p pipit -p pipit-platform-api -p pipit-platform --locked`：pipit 26 passed/1 ignored、platform 3 passed、platform-api 11 passed（新增 8 项缓存测试）。

## Delta R2：launcher 已知缺陷修复（2026-12-28，分支 `legion/delta-r2`）

- `apps/launcher`：`ClipboardCaptured` 同时清理 `more_scopes`（`events/clipboard.rs::apply_clipboard_capture`）；动态详情刷新时标题回退继续使用作用域标签（`adapters.rs::dynamic_detail_scope_label`）；动态详情 `OpenUri` 动作按原结果 key 记录常用度而非 0（`adapters.rs::dynamic_detail_result_key`）；`README.md` 同步 macOS DMG 与 6 个发布资产。新增 3 个 launcher 回归测试。
- 核查：T8“QueryEdited 内容搜索提前返回未取消 pending”在当前代码已由 `prepare_explicit_content_search`（`reset_snapshot`/`reset_inline`）与 `stop_dynamic_query_timer` 取消；T6 的共用 profile 陈旧墓碑与数据清理吞错位于 `crates/kernel`（`bundled_plugins.rs`/`plugin_packages.rs`），T9 详情键盘滚动需要 `crates/ui`（`launcher.slint` 与 `LauncherWindow` 滚动接口），均不在本轮 `apps/launcher` 范围。

## v0.12.0 发布准备（2026-12-27，tag 前阶段）

- 版本收口：`Cargo.toml` `[workspace.package] version` `0.11.0 → 0.12.0`；`Cargo.lock` 同步 14 个继承版本的 workspace 包（`pipit`、`pipit-capability-broker`、`pipit-catalog`、`pipit-kernel`、`pipit-platform`、`pipit-platform-api`、`pipit-platform-macos`、`pipit-platform-windows`、`pipit-plugin-host`、`pipit-plugin-sdk`、`pipit-plugin-supervisor`、`pipit-processes`、`pipit-protocol`、`pipit-ui`）的版本行 `0.11.0 → 0.12.0`，无第三方依赖版本或校验和变化（`pinyin` 依赖与锁文件条目仍为 0.11.0，`THIRD_PARTY_NOTICES.md` 中的 `pinyin 0.11.0` 为 crate 版本）；五个首方插件版本保持不变（`com.pipit.agent-sessions` 0.2.1、`com.pipit.developer-tools` 0.2.0、`com.pipit.ide-projects` 0.4.0、`com.pipit.system-tools` 0.2.0、`com.pipit.translate` 0.1.0）；`THIRD_PARTY_NOTICES.md` 顶部当前版本文字 `Pipit v0.11.0 → Pipit v0.12.0`。`CARGO_NET_OFFLINE=true cargo metadata --locked --no-deps` 通过（19 个 workspace 包）。
- 发布范围：自 `v0.11.0` 发布收口后合入 `main` 的分支与本轮发布准备：`docs/v0.12.0`（`51e16bd` → merge `ab09cf5`；README 面向用户的安装/升级说明、ADR-0057、`docs/release-notes/v0.12.0.md`、首方插件包发布方式与状态）、`feat/update-bundle-v2`（`39b1c56` + 审查修复 `9b7b07c` → merge `0c5fa8c`；协议层有界 zip 读取器、kernel 更新清单 v2 整包下载与按文件暂存/替换/回滚、CLI/UI 文案与测试）、`feat/windows-installer`（`fd20e29` + 收紧 tag 校验与安装检查的 `3ce6339` → merge `0807d0a`；`installer/pipit.iss`、`installer/ChineseSimplified.isl`、`tools/build-installer.ps1`、`release.yml` Inno Setup 6.7.4 安装、5 个发布资产、清单 v2 生成、`SHA256SUMS.txt` 与静默安装验证、`THIRD_PARTY_NOTICES.md`），以及 `dd39d31`（对齐 ADR-0057 与已实现清单 v2 / 发布工作流）。以上合并一并纳入 `v0.12.0`。
- 文档：`docs/release-notes/v0.12.0.md` 收口为正式 v0.12.0 说明（日期 2026-12-27；覆盖 Inno Setup 6.7.4 每用户 Windows 安装程序、5 个发布资产、更新清单 v2 整包更新、v0.11.0 及更早版本一次性手工升级、校验表），仅保留 `Release package` 所需的 5 个占位符（`{{TAG}}`、`{{SETUP_SHA256}}`、`{{ZIP_SHA256}}`、`{{MACOS_ZIP_SHA256}}`、`{{MANIFEST_SHA256}}`），删除草稿/待补验证文字并写入实际本机验证结果；`THIRD_PARTY_NOTICES.md` 更新到 v0.12.0；`README.md` 中 `0.11.0` 仅为历史/升级对照，未改。
- 本机门禁（工作区，Windows，`CARGO_TARGET_DIR=C:/pipit-target-k2`）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked`（**904 passed / 0 failed / 1 ignored**，33 个测试目标）与 `cargo build --release --locked -p pipit -p pipit-plugin-host` 通过，release `pipit.exe --version` 输出 `pipit 0.12.0 (Slint 1.19.1)`；`scripts/validate-first-party-plugins.ps1` 通过并输出 `PACKED` 5 包与 `VALIDATED: 5 first-party packages packed, installed, queried, and uninstalled in isolation.`（通过临时目录联接把 `target` 指向 `C:/pipit-target-k2`，结束后恢复 D: 原 `target` 目录）；`git diff --check` 通过。
- 本机安装程序检查：按 `release.yml` 用 0.12.0 release 二进制与验证生成的 `artifacts\plugin-packages` 暂存 `dist/Pipit-v0.12.0-windows-x64/`（27 个文件，含 `pipit.exe`、`pipit-plugin-host.exe`、5 个 `*.pipitpkg`、README、第三方声明、LICENSES 与插件文档）并 `Compress-Archive` 生成便携 zip（12,650,466 bytes，外层目录 `Pipit-v0.12.0-windows-x64/`）；`tools/build-installer.ps1 -Tag v0.12.0` 以 `pwsh` 运行、使用 Inno Setup 6.7.4 生成 `dist/Pipit-v0.12.0-windows-x64-Setup.exe`（9,726,376 bytes，SHA-256 `c8e2b008aa96e61fc1e471ff70e9685552fa2bc4a2e3a1220bdfa43db3622751`，ProductVersion `0.12.0`，FileVersion `0.12.0.0`；直接以 Windows PowerShell 5.1 调用时脚本末尾的 `Get-FileHash` 因本机 `PSModulePath` 混入 PowerShell 7 模块路径不可用，改用 `pwsh` 后通过，属本机环境问题）。本机已有 `%LOCALAPPDATA%\Programs\Pipit` 旧文件、开始菜单 `Pipit.lnk`、遗留卸载注册表项（指向不存在的 `Temp\pipit-installer-verify-*`）与 13 个既有 `pipit-plugin-host.exe` 进程，因此未直接运行正式 `Setup.exe` 的静默安装/卸载（其 `PrepareToInstall`/`UninstallRun` 会结束本机既有进程，且会改写既有快捷方式/卸载项）；改用相同暂存包和 `pipit.iss` 的隔离验证副本（独立 AppId、`PipitVerify` 快捷方式与 `PipitVerify` Run 值、移除 taskkill 步骤、隔离 `LOCALAPPDATA`/`APPDATA`）在临时目录完成静默安装/卸载：布局与 5 包齐全、自启值与快捷方式创建、安装后 `pipit.exe --version` 输出 `pipit 0.12.0 (Slint 1.19.1)`、卸载清理快捷方式/Run 值/卸载项并保留数据哨兵，原 `Pipit.lnk` 指向不变。验证后已清理 `dist` 中本次生成的 v0.12.0 目录/zip/Setup（保留 `dist` 既有旧文件）与临时验证目录。
- 未验证边界/当前阶段：未在 macOS 构建/运行；真实 Windows GUI 人工验收与真实有道智云 API 沿用先前边界；正式 `Setup.exe` 的静默安装/卸载、快捷方式、默认自启、数据保留、5 个发布资产上传、`SHA256SUMS.txt` 与更新清单 v2 正式生成由 `v0.12.0` tag 触发的 `Release package` 工作流验证；本机未运行该工作流。等待提交发布准备、推送 `main`、创建并推送 `v0.12.0` tag，结果见后续收口记录。

## v0.11.0 正式发布收口（2026-12-27）

### 发布与工作流

- 最终 tag `v0.11.0`（annotated tag object `d658b6ec3b2fe6fe78fb342fb2dff1f4da7609a5`）指向 commit `803dda0cf22cf493678b69cf15fe4be687c59e6e`；发布准备提交为 `9253603aaeed524bc27df383b68706ab5e1ab91c`（`Prepare v0.11.0 release`），此前有非 Windows clippy 修复提交 `a145cc8372341a5fcc4a505a13178c89e67d386c`；`803dda0` 在 `9253603` 之上修复 macOS test 构建的 dead_code 并同步更新发布说明与本文档。`main` 与 `origin/main` 已推送至 `803dda0`（发布收口文档 commit 随后位于 `v0.11.0` tag 之后，不改变已发布 tag、Release 或资产）。
- `Release package` run `52114323148`（https://github.com/Floating-Dreaming/pipit/actions/runs/52114323148）：`status=completed`、`conclusion=success`、`event=push`、`head_sha=803dda0`，`windows-x64` 成功（13:19:07–13:38:46Z，约 19m39s）、`macos-arm64` 成功（13:24:09–13:36:49Z，约 12m40s，排队约 5 分钟）、`publish-release` 成功（13:38:52–13:39:14Z，约 22s）。
- 此前同一目的 tag 的首次运行 `52112509607`（tag `v0.11.0` → `9253603`）：`windows-x64` 成功（13:02:25–13:19:04Z）、`macos-arm64` 失败（13:05:27Z：`crates/platform-windows/src/http.rs` 的 `MAX_REDIRECT_LOCATION_BYTES` 与 `MAX_FOLLOW_REDIRECTS` 仅在 `#[cfg(windows)]` 传输模块使用，却以 `#[cfg(any(windows, test))]` 编译，导致 macOS lib test 构建 dead_code 在 `-D warnings` 下报错）、`publish-release` 跳过；改为 `#[cfg(windows)]`（提交 `803dda0`），本机补入 `pipit-platform-windows` 的 `aarch64-apple-darwin` 交叉 clippy 与 Windows 全套门禁复核通过后，重新指向并重推 `v0.11.0` tag（`main` 未强推，仅快进推送修复提交后删除并重建 tag）。
- GitHub Release：https://github.com/Floating-Dreaming/pipit/releases/tag/v0.11.0（id `RE_kwDOWZxltc4dxyxR`），`name` 为 `Pipit v0.11.0`，`publishedAt` 为 `2026-12-27T13:39:11Z`；正式版本、非草稿、非 prerelease，12 个资产齐全（首次包含 `update-manifest.txt`），发布正文无 `{{...}}` 占位符（`{{TAG}}` 已替换为 `v0.11.0`，9 个 SHA-256 占位符已替换为实际哈希）。

### 正式发布资产（GitHub API 清单与下载复核 SHA-256）

- Windows x64（10 个）：
  - `Pipit-v0.11.0-windows-x64.zip`：12,955,073 bytes，SHA-256 `83990a8f1b6b0a7bf16722ae3d0238f8401083f782eecebf620c61fb5b1dced6`
  - `pipit.exe`：18,067,456 bytes，SHA-256 `011d42fe4cf3a8eb3ab318ea505da8e06a134b2a7c29f4506932a1bf67737cdc`
  - `pipit-plugin-host.exe`：1,489,408 bytes，SHA-256 `1c9bf9ff882bd591cc24f3bd0e5c308e183ad18928071b45d617a6b9de0032ba`
  - `com.pipit.agent-sessions.pipitpkg`：2,517,044 bytes，SHA-256 `48d6e83b150c3d7ada85dd92440a073b39d1927f33f6e138eacaa3194a297605`
  - `com.pipit.developer-tools.pipitpkg`：446,502 bytes，SHA-256 `4124fd6567520d40210e8b098c2df7fa1318e3c890b0c5a7177e57132ec69fed`
  - `com.pipit.ide-projects.pipitpkg`：2,702,714 bytes，SHA-256 `ccfda428a11ab97549bb0fe589da1a4733c8ec2e5f6c59e007041de103cf35a3`
  - `com.pipit.system-tools.pipitpkg`：477,907 bytes，SHA-256 `dfe1bb91faf95ef1d3f51bb08d22dbc0920d4cb894855b6257fde5792f3176b0`
  - `com.pipit.translate.pipitpkg`：419,124 bytes，SHA-256 `e0e08e85816100a8bf58657f0bf18817731e69e708c7a44860940cc6cdd660e7`
  - `SHA256SUMS.txt`：760 bytes，SHA-256 `8ea6393aa38f6f740669342d6e7f36d0a19afc73f8d547ea71b3fa0b6947e564`
  - `update-manifest.txt`：1,190 bytes，SHA-256 `1268ea6306c754544bd73e7345b3f284b5cb01c1e80b266ac82176c50c1eddcd`
- macOS Apple Silicon（实验性，ad hoc 临时签名、未公证；2 个）：
  - `Pipit-v0.11.0-macOS-arm64.zip`：16,672,925 bytes，SHA-256 `f3cb812519632a6b6a1dd4bc4cbfe7b9f703226a877075895d18a599a6a864ac`
  - `SHA256SUMS-macOS-arm64.txt`：96 bytes，SHA-256 `8100dea82856926b82b6d27536cb03df89adc78a82196bf1c85f7c701d96bc97`

### update-manifest.txt 与下载复核、验收边界

- 12 个资产已下载到独立临时目录并逐个计算 SHA-256：与 GitHub API `digest`、`SHA256SUMS.txt`（8 行）、`SHA256SUMS-macOS-arm64.txt`（1 行）及发布正文哈希表全部一致；下载过程中 `curl` 出现一次瞬时 TLS 握手失败（`schannel: failed to receive handshake`），重试后全部 12 个文件完整下载且哈希一致。
- `update-manifest.txt` 为 UTF-8 无 BOM、无 CR、以 LF 结尾，内容为头 `pipit-update-manifest v1`、`version=0.11.0`、`tag=v0.11.0` 与 7 行 `file=... sha256=... size=... asset=...`；7 行哈希、字节数、资产名逐一与实际上传资产、`SHA256SUMS.txt` 与 API `digest` 一致；`https://github.com/Floating-Dreaming/pipit/releases/latest/download/update-manifest.txt` 返回内容与发布资产 SHA-256 相同（`1268ea63...`）。
- 正式 `pipit.exe --version` 输出 `pipit 0.11.0 (Slint 1.19.1)`；Windows ZIP 含 27 个文件：`pipit.exe`、`pipit-plugin-host.exe`、5 个 `plugin-packages/*.pipitpkg`（清单 V5；agent-sessions 0.2.1、developer-tools 0.2.0、ide-projects 0.4.0、system-tools 0.2.0、translate 0.1.0）、README、第三方声明、LICENSES 与插件文档；macOS ZIP 外层目录 `Pipit-v0.11.0-macOS-arm64/` 下 `Pipit.app/Contents/Info.plist` 的 `CFBundleShortVersionString` 与 `CFBundleVersion` 均为 `0.11.0`，`Contents/MacOS/pipit`、`pipit-plugin-host` 与 `Contents/Resources/plugin-packages/`、顶层 `plugin-packages/` 均为 4 个首方包且不含翻译。
- 真实更新检查验收：将正式发布的 `pipit.exe`、`pipit-plugin-host.exe` 与 5 个 `.pipitpkg` 复制到独立临时安装目录（隔离 `LOCALAPPDATA`/`APPDATA`/`USERPROFILE`/`HOME`），执行 `pipit.exe update check`，退出码 0，输出 `当前版本：0.11.0`、`最新版本：0.11.0`、`已是最新版本。`（实际经 HTTPS 请求 `releases/latest/download/update-manifest.txt`、跟随重定向并解析 v0.11.0 清单）。未在 Windows 真机人工执行跨版本「下载并安装 → 重启以更新 → 替换/回滚」全流程（下载、校验、暂存、应用、启动验证与损坏暂存清理由自动化测试覆盖，清单生成与真实更新检查已由本次发布验证）。
- 本机发布门禁（tag 最终代码状态，Windows，`CARGO_TARGET_DIR=C:/pipit-target-k2`）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked`（**893 passed / 0 failed / 1 ignored**）与 `cargo build --release --locked -p pipit -p pipit-plugin-host` 通过；`scripts/validate-first-party-plugins.ps1` 在最终代码上复跑通过并输出 `VALIDATED: 5 first-party packages packed, installed, queried, and uninstalled in isolation.`（通过临时目录联接把 `target` 指向 `C:/pipit-target-k2`，结束后恢复 D: 原 `target` 目录）；macOS 交叉 `cargo check --all-targets` / `cargo clippy --all-targets -- -D warnings`（`aarch64-apple-darwin`，除 bundled sqlite 插件外的全部 17 个 workspace 包，含 `pipit-platform-windows`）通过；`git diff --check` 通过。
- clean runner 的完整门禁/打包验证均在该 run 各 job 内成功执行（Windows job 含格式/Clippy、测试、release 构建、五包隔离验证、首启与卸载恢复验证与 `update-manifest.txt` 生成；macOS job 含 `cargo fmt`/`cargo clippy --workspace --all-targets`、`cargo test --workspace --locked`、`tools/build-macos.sh` 四包布局验证）；未下载 Actions 日志提取 clean runner 的具体测试计数，本机发布门禁计数为 893 passed / 0 failed / 1 ignored。
- 未验证边界：真实 Windows GUI 人工验收（关于页「检查更新 / 下载并安装 / 重启以更新」、设置开关与重启替换的真机交互）未执行；真实 macOS 运行时 GUI/IDE、真实有道智云 API 沿用先前边界未执行；本机发布准备未重跑 20k 性能基准（本版未改搜索热路径，引用 v0.10.0 记录）；自动更新信任链仍仅依赖 GitHub 与 HTTPS，无代码签名；macOS 暂不支持自动更新。
- 本次收口 commit 仅更新 `docs/status.md`，位于 `v0.11.0` tag 之后，不改变已发布 tag、Release 或资产。

## v0.11.0 发布准备（2026-12-27，tag 前阶段）

- 版本收口：`Cargo.toml` `[workspace.package] version` `0.10.0 → 0.11.0`；`Cargo.lock` 同步 14 个继承版本的 workspace 包（`pipit`、`pipit-capability-broker`、`pipit-catalog`、`pipit-kernel`、`pipit-platform`、`pipit-platform-api`、`pipit-platform-macos`、`pipit-platform-windows`、`pipit-plugin-host`、`pipit-plugin-sdk`、`pipit-plugin-supervisor`、`pipit-processes`、`pipit-protocol`、`pipit-ui`）的版本行 `0.10.0 → 0.11.0`，无第三方依赖版本或校验和变化；五个首方插件版本保持不变（`com.pipit.agent-sessions` 0.2.1、`com.pipit.developer-tools` 0.2.0、`com.pipit.ide-projects` 0.4.0、`com.pipit.system-tools` 0.2.0、`com.pipit.translate` 0.1.0）；`THIRD_PARTY_NOTICES.md` 顶部当前版本文字 `Pipit v0.10.0 → Pipit v0.11.0`。
- 发布范围：自 `v0.10.0` 收口后合入 `main` 的分支与本轮发布准备：`ci/update-manifest`（`a07cba1` → merge `3c9f715`，`.github/workflows/release.yml` 生成/上传 `update-manifest.txt` 并在 `publish-release` 校验必需/期望资产与上传，新增 ADR-0056）、`feat/auto-update`（`5444c9e` 平台重定向 HTTPS GET、`ab8158d` kernel 更新核心与 update CLI、`d5537ee` UI/设置接线 → merge `203bb0b`；后续 `652b36c` 启动验证暂存更新并收紧应用/清理守卫、平台门控与 CLI 单实例守卫 → merge `26b8722`；`fbc9f40` 损坏暂存候选删除、空/仅清单元数据残留清理、启动应用门控 `platform_supported()` → merge `af8d3bc`），一并纳入 `v0.11.0`；新增 ADR-0056（自动更新设计）。
- 文档：新增 `docs/release-notes/v0.11.0.md`（`**Pipit {{TAG}}**` 开头、2026-12-27，聚焦文件级增量自动更新，包含 `Release package` 所需且仅有的 10 个校验占位符，文件校验表 9 个资产行，明确 v0.10.0 及更早 Release 无 `update-manifest.txt` 需手工安装一次 v0.11.0、从 v0.11.0 起后续版本可自动更新；`SHA256SUMS.txt` 与 `update-manifest.txt` 不含占位符）；已发布的 `v0.10.0.md` 及更早说明未改动。`README.md` 当前版本、下载资产、自动更新 UI/CLI/设置、升级顺序（v0.10.0 手工安装一次）、隐私边界与当前边界更新到 v0.11.0；`THIRD_PARTY_NOTICES.md` 更新到 v0.11.0；ADR 索引更新到 ADR-0056。
- 本机门禁（工作区，Windows，`CARGO_TARGET_DIR=C:/pipit-target-k2`）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked`（**893 passed / 0 failed / 1 ignored**）与 `cargo build --release --locked -p pipit -p pipit-plugin-host` 通过，release `pipit.exe --version` 输出 `pipit 0.11.0 (Slint 1.19.1)`；`scripts/validate-first-party-plugins.ps1` 通过并输出 `VALIDATED: 5 first-party packages packed, installed, queried, and uninstalled in isolation.`（通过临时目录联接把 `target` 指向 `C:/pipit-target-k2`，结束后恢复 D: 原 `target` 目录）；`git diff --check` 通过。
- macOS 交叉检查（本机，`aarch64-apple-darwin` 目标，覆盖除 bundled sqlite 插件 `agent-sessions`/`ide-projects` 外的全部 17 个 workspace 包与测试目标）：发现并修复两类仅非 Windows 目标警告：(1) `apps/launcher/src/main.rs` 与 `apps/launcher/src/shell/events/update.rs` 对 `Option<PrimaryInstance>` 调用 `drop(...)` 触发 `clippy::drop_non_drop`，改为直接赋值 `instance_guard = None` / `state.borrow_mut().instance_guard = None` 立即释放单实例守卫（提交 `a145cc8`）；(2) tag 首次 `Release package` 运行（run `52112509607`）macOS job 在 `pipit-platform-windows` test 构建因 `MAX_REDIRECT_LOCATION_BYTES` 与 `MAX_FOLLOW_REDIRECTS` 在非 Windows 分支未使用触发 dead_code（`-D warnings`），补入 `pipit-platform-windows` 交叉检查后复现，两个常量改为 `#[cfg(windows)]`。修复后 `cargo check --all-targets` 与 `cargo clippy --all-targets -- -D warnings` 通过（含 `pipit-platform-windows`），Windows 门禁复跑通过（fmt/clippy/test 893 passed / 0 failed / 1 ignored、release 构建）；`agent-sessions`/`ide-projects` 源码无平台 `cfg` 属性，真实 macOS 编译/测试/打包与 Windows 首次 `update-manifest.txt` 生成以重推 tag 后的 `Release package` 工作流为准。
- 未验证边界：本机未下载真实更新或在 Windows 真机人工走「下载并安装 → 重启以更新 → 跨版本替换」；发布前真实 GitHub 更新检查仅覆盖旧 Release 无清单的 404 错误路径（QA 已确认优雅失败），v0.11.0 发布后以正式资产复核「已是最新版本」；未在 macOS 构建/运行；真实 Windows GUI 与真实有道智云 API 人工验收沿用先前边界。
- 当前阶段：等待提交发布准备、推送 `main`、创建并推送 `v0.11.0` tag，观察 `Release package` 工作流与正式资产复核，结果见下方收口记录。

## 自动更新发布流水线：`update-manifest.txt` 与 ADR-0056（2026-12-27，分支 `ci/update-manifest`）

- 范围：仅发布流水线与文档，不改 Rust 代码、不改版本号、不 push；更新器核心在并行分支 `feat/auto-update`（另由他人实现，本文档不记录其实现状态）。
- `.github/workflows/release.yml`（`windows-x64` 作业 `Package release assets` 步骤）：在写入 `SHA256SUMS.txt` 之后，用已计算的 SHA-256 与 `dist/` 中实际上传文件的字节数生成 `dist/update-manifest.txt`（首行 `pipit-update-manifest v1`、`version=<tag 去掉前导 v>`、`tag=<tag>`、7 行 `file=... sha256=... size=... asset=...`，UTF-8 无 BOM、LF 换行，经 `[System.IO.File]::WriteAllText` + `UTF8Encoding($false)` 写出）。插件包 `file=` 为 `plugin-packages/com.pipit.*.pipitpkg`，`asset=` 为扁平发布资产名。上传 artifact 路径加入 `dist/update-manifest.txt`；`publish-release` 作业的必需资产循环、`expected_asset_names` 与 `upload_assets` 均加入 `update-manifest.txt` / `release-windows/update-manifest.txt`。`macos-package.yml` 未改动。
- 文档：`docs/decisions.md` 顶部新增 ADR-0056（GitHub Releases 作为唯一更新来源、清单格式与地址、重定向仅 https + `github.com`/`*.githubusercontent.com` 最多 5 次、SHA-256 + size 校验、文件级增量而非二进制 delta/bsdiff、应用数据目录暂存后重启应用并在失败时回滚 `.old`、信任边界仅 GitHub + HTTPS 且暂无代码签名、启动自动检查为用户设置且离线可用、macOS 在原生 HTTP 实现前不支持、v0.11.0 为首个带更新器的版本且无法从 v0.10.0 自动更新）。
- 验证边界：工作流未在本地执行（GitHub Actions 需 tag 推送触发，按范围不 push）；用 PowerShell 7.7.1 解析器对 `Package release assets` 步骤整段做语法解析 0 错误；将该步骤新增的清单生成片段在临时目录以 7 个占位文件（2000/500/3000/400/2500/600/700 字节）实际执行，输出为无 BOM UTF-8、无 `\r`、以 `\n` 结尾，10 行内容与规定格式逐行一致（`version=0.12.3`、`tag=v0.12.3`，哈希为占位文件真实 SHA-256）；`publish-release` 的 bash 步骤用 `bash -n` 语法检查通过；本机无 YAML 解析器（Python 无 PyYAML、Node 无 `yaml` 模块），未做独立 YAML 解析校验。`cargo fmt --all -- --check`（无 Rust 改动，确认干净）与 `git diff --check` 通过。

## v0.10.0 发布准备（2026-12-27，tag 前阶段）

- 版本收口：`Cargo.toml` `[workspace.package] version` `0.9.0 → 0.10.0`；`Cargo.lock` 同步 14 个继承版本的 workspace 包（`pipit`、`pipit-capability-broker`、`pipit-catalog`、`pipit-kernel`、`pipit-platform`、`pipit-platform-api`、`pipit-platform-macos`、`pipit-platform-windows`、`pipit-plugin-host`、`pipit-plugin-sdk`、`pipit-plugin-supervisor`、`pipit-processes`、`pipit-protocol`、`pipit-ui`）的版本行 `0.9.0 → 0.10.0`，无第三方依赖版本或校验和变化；五个首方插件版本为 `com.pipit.agent-sessions` 0.2.1、`com.pipit.developer-tools` 0.2.0、`com.pipit.ide-projects` 0.4.0、`com.pipit.system-tools` 0.2.0、`com.pipit.translate` 0.1.0（第二批评审修复把 `developer-tools`/`system-tools` 升至 0.2.0，`Cargo.lock` 对应两行同步为 0.2.0），其中 `developer-tools` 与 `system-tools` 清单为 `PIPIT-PLUGIN-V5` 并声明 `inline = true`；`THIRD_PARTY_NOTICES.md` 顶部当前版本文字 `Pipit v0.9.0 → Pipit v0.10.0`。
- 发布范围：自 `v0.9.0` 收口提交 `6698442` 以来合入 `main` 的 12 个分支与本次发布准备：`refactor/protocol-hardening`（`447376a` → merge `1b6ac1a`，`parse_package` 拆分 + 7 个 parser fuzz 测试）、`refactor/ide-scan-split`（`ce00754` → merge `af3be5a`，`ide-projects` `scan.rs` 拆为 `scan/` 模块）、`refactor/platform-ui-boundary`（`60829f4` → merge `328e666`，`pipit-platform` 显式门面、`pipit-ui` 移除 `ACTIVE_LAUNCHER_STATE` 线程局部状态 + 激活回调）、`refactor/kernel-crate`（`43a5acc` → merge `b978d09` + fix `40c7c70` 补 `IconRaster` 显式重导出，新增 `crates/kernel` `pipit-kernel` + `KernelHost`/`ActionEffects` 端口，`main.rs` 815 行）、`refactor/first-party-sdk-only`（`cb970f3` → merge `1500b9a`，移除 `pipit-devtools-core`/`pipit-system-settings` crate，共享引擎/目录源码移入 `developer-tools`/`system-tools`，首方插件 SDK-only，workspace 19 个成员）、`docs/architecture-alignment`（`a0b796e` → merge `ee759cc`，架构文档对齐实际布局）、`bench/real-catalog`（`9fcfb91` → merge `b4962a6`，`--real-catalog-benchmark` 模式 + 20k 真实目录基准报告）、`fix/hygiene-2`（`5ea7410` → merge `30dc836`，`Frecency` 退出显式刷盘、未来版本设置只读、V5+ 未知 `action_kind` 拒绝为 `Action::Unsupported`）、`perf/search-hot-path`（`f235d09` → merge `cb6431a`，20k 搜索热路径优化：`callback -> model commit` P95 42–48 → 5.7–5.9 ms、内存 -24.5 MiB）、`feat/inline-first-party`（`b8d6626` → merge `ddc80ac`，清单 V5 scope `inline`、受信首方全局 inline 通道、退役宿主内置计算/换算/转换与系统设置目录；`crates/kernel/src/commands.rs` 冲突保留 P9 `GroupKind` 匹配与插件启用态门控、去掉宿主系统设置门）、`fix/inline-review-findings`（`d67d1e4` → merge `09ba1d2`，F1–F4：随附包字节来源绑定、缓存基线复用、旧开关一次性迁移、「内联结果」分组标题）与 `fix/review-findings-2`（`a36f396`，提交 `fe82bd0`/`ecad3da`/`4021e21`/`a36f396` → merge `c11da13`，第二批评审修复：`developer-tools`/`system-tools` 升至 0.2.0 且随附同步在版本相等但字节不同时替换旧安装以恢复升级后的信任与 inline 路由、F3 迁移并入共享同步路径与 CLI、`MIN_INLINE_QUERY_CHARS = 2` 与后台刷新防抖、插件缺失统一按停用处理、未来 schema 与超大设置只读保护、在途 inline 批量取消、搜索等价性与 Unicode 折叠测试、zed 墙钟超时测试 2s→10s），一并纳入 `v0.10.0`；新增 ADR-0051～0055。
- 文档：新增 `docs/release-notes/v0.10.0.md`（`**Pipit {{TAG}}**` 开头、2026-12-27，包含 `Release package` 所需且仅有的 10 个校验占位符，文件校验表 9 个资产行：Windows ZIP、`pipit.exe`、`pipit-plugin-host.exe`、5 个 `.pipitpkg` 与 macOS ZIP，`SHA256SUMS.txt` 不含占位符）；已发布的 `v0.9.0.md` 及更早说明未改动。`README.md` 当前版本、下载资产、升级顺序（随附同步对版本相等但字节不同的随附首方包替换旧安装，旧 V3 清单 0.1.0 包自动升级为 V5 0.2.0，不再需要手工卸载）、V5 `inline`、inline/宿主内置退役说明与当前边界（19 成员 workspace、ADR-0055）更新到 v0.10.0。
- 本机门禁（合并 `fix/review-findings-2` 后工作区，Windows，`CARGO_TARGET_DIR=C:/pipit-target-k2`）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked` 连续两次（每次 **862 passed / 0 failed / 1 ignored**，21 个测试二进制与 12 个 doc-test 套件；`pipit` 23 passed + 1 ignored `real_catalog_search_cost_probe`、capability-broker 12、catalog 21、`pipit-kernel` 291、platform 3、platform-api 3、platform-macos 13、platform-windows 63、agent-sessions 25、developer-tools 46、plugin-host 11 + supervisor_e2e 9、ide-projects 110、plugin-sdk 42、plugin-supervisor 8、system-tools 12、translate 24、processes 8、protocol 73 + fuzz_robustness 7、ui 58）均通过；`cargo build --release --locked -p pipit -p pipit-plugin-host` 通过，`C:/pipit-target-k2/release/pipit.exe --version` 输出 `pipit 0.10.0 (Slint 1.19.1)`；`scripts/validate-first-party-plugins.ps1` 通过并输出 `VALIDATED: 5 first-party packages packed, installed, queried, and uninstalled in isolation.`（五个包版本 agent-sessions 0.2.1、developer-tools 0.2.0、ide-projects 0.4.0、system-tools 0.2.0、translate 0.1.0；因 D: 盘仅余约 2.3 GB，运行时以临时目录联接把 `target` 指向 `C:/pipit-target-k2` 并设置 `CARGO_TARGET_DIR`/`CARGO_NET_OFFLINE`，结束后已删除联接并恢复 D: 原 `target` 目录）；`git diff --check` 通过。
- 未验证边界：未在 macOS 构建/运行（无 macOS 环境）；发布准备阶段未重跑 20k 基准（引用 `perf/search-hot-path` 分支在 `docs/benchmarks/2026-12-26-real-catalog-windows.md` 记录的 after-run1/after-run2）；真实 Windows GUI 人工验收与真实有道智云 API 人工验收沿用先前边界未执行；双平台 clean runner 的完整门禁、打包与最终资产哈希以 tag 上 `Release package` 工作流结果为准。
- tag 首次 CI（`Release package` run `52083270362`，tag `v0.10.0` → `e61a4ae`）：`windows-x64` 成功、`macos-arm64` 编译失败于 `crates/kernel/src/plugin_runtime.rs:213`（`#[cfg(target_os = "macos")]` 终端启动路径）：`KernelHost::build_terminal_invocation` 期望 `Option<&Path>`，传入的 `request.working_directory.as_deref()` 为 `Option<&str>`（Windows 本地门禁不编译该 cfg 路径；kernel 抽取时端口签名由 `Option<&str>` 改为 `Option<&Path>`，该 macOS 调用点漏改）。修复为 `request.working_directory.as_deref().map(Path::new)`（与同文件 `spawn_process_invocation` 调用一致）；本机用 `cargo check --target aarch64-apple-darwin` 覆盖 `pipit`、`pipit-kernel`、`pipit-platform-macos`、`pipit-ui`、`pipit-plugin-sdk`、`pipit-protocol`、`translate`、`developer-tools`、`system-tools`、`pipit-plugin-host` 及测试目标通过（`agent-sessions`/`ide-projects` 因 bundled sqlite 需要 C 编译器未交叉编译，二者源码无平台 `cfg` 属性、仅运行时 `cfg!(windows)`）；修复后 Windows 门禁重跑（fmt、clippy、`cargo test --workspace --locked` 连续两次 862 passed / 0 failed / 1 ignored、release 构建 `pipit 0.10.0`）通过。修复提交后重新指向并重推 `v0.10.0` tag，双平台 CI 成功结果见下方收口记录。
- 偶发测试记录：修复后一次本地 `cargo test` 运行中 `pipit` 的 `shell::adapters::tests::secrets_file_encrypts_with_dpapi_and_never_stores_plaintext` 在提交密钥文件 `fs::rename` 时偶发 Windows os error 32（临时文件被占用，疑似 Defender/索引器扫描）；未修改测试与实现，随后连续两次全量 `cargo test --workspace --locked`（各 862 passed / 0 failed / 1 ignored）及该测试单独 5 次均通过，遗留临时文件已清理。
- tag 第二次 CI（`Release package` run `52085612808`，tag `v0.10.0` → `e96afac`）：`windows-x64` 成功；`macos-arm64` 编译通过但 3 个 kernel 测试因 Windows 假设失败：`kernel::effects::tests::open_path_launch_policy_is_decided_in_the_kernel`（`\` 在 macOS 不是路径分隔符，`Path::file_stem` 得到 `C:\Apps\Code` 而非 `Code`）、`kernel::plugins::tests::spoofed_same_id_install_is_not_bundled_and_gets_no_inline_routing` 与 `upgrade_from_stale_v3_bundled_bytes_restores_trust_and_inline_routing`（测试夹具用硬编码 `MZ` PE 头构造原生包，macOS `validate_executable` 要求 Mach-O magic）。修复：effects 测试按 `cfg!(windows)` 使用 `C:\Apps\Code.exe` 或 `/Applications/Code.app` 并动态生成期望；plugins 测试新增 `host_executable_bytes(marker)` 按当前 `NativeTarget` 生成 MZ / Mach-O (`0xcf 0xfa 0xed 0xfe`) / ELF 标记字节。修复后本机 Windows fmt、clippy、`cargo test --workspace --locked` 连续两次（862 passed / 0 failed / 1 ignored）通过，`cargo clippy --target aarch64-apple-darwin --all-targets` 覆盖除 bundled sqlite 插件外的全部包与测试通过。再次重推 `v0.10.0` tag，结果见下方收口记录。
- 当前阶段：macOS 平台的编译与测试夹具问题已修复并重推 `v0.10.0` tag，发布结果与正式资产清单见下方收口记录。

## v0.10.0 正式发布收口（2026-12-27）

### 发布与工作流

- 最终 tag `v0.10.0`（annotated tag object `5c769e1cb6b392867dc0abc870229e2907204019`）指向 commit `71d162882c24a8c29f3038eafce40a743b013f02`；`main` 与 `origin/main` 已推送至 `71d1628`（发布收口文档 commit 随后位于 `v0.10.0` tag 之后，不改变已发布 tag、Release 或资产）。
- `Release package` run `52088493523`（https://github.com/Floating-Dreaming/pipit/actions/runs/52088493523）：`status=completed`、`conclusion=success`、`event=push`、`head_sha=71d1628`，`windows-x64` 成功（09:31:19–09:52:40Z，约 21m21s）、`macos-arm64` 成功（09:31:19–09:43:39Z，约 12m20s）、`publish-release` 成功（09:52:51–09:53:21Z）。
- 此前同一目的 tag 的两次运行失败并已修复重推（`main` 未强推，仅新建修复提交后把 `v0.10.0` tag 重新指向该提交）：run `52083270362`（`e61a4ae`）`windows-x64` 通过、`macos-arm64` 编译失败（`plugin_runtime.rs` macOS 终端启动 `Option<&str>` → `Option<&Path>`，修复提交 `e96afac`）；run `52085612808`（`e96afac`）`windows-x64` 通过、`macos-arm64` 3 个 kernel 测试夹具含 Windows 假设（启动策略路径分隔符与硬编码 PE 头，修复提交 `71d1628`）；`publish-release` 在前两次均跳过，未产生草稿 Release。
- GitHub Release：https://github.com/Floating-Dreaming/pipit/releases/tag/v0.10.0（id `RE_kwDOWZxltc4dxDSi`），`name` 为 `Pipit v0.10.0`，`publishedAt` 为 `2026-12-27T09:53:18Z`；正式版本、非草稿、非 prerelease，11 个资产齐全，发布正文无 `{{...}}` 占位符（`{{TAG}}` 已替换为 `v0.10.0`，9 个 SHA-256 占位符已替换为实际哈希）。

### 正式发布资产（GitHub API 清单与下载复核 SHA-256）

- Windows x64：
  - `Pipit-v0.10.0-windows-x64.zip`：12,877,198 bytes，SHA-256 `9e32e540ca9125b77f981e2c1759f6632311dd8a1c51f17be1ad2fdcc188303c`
  - `pipit.exe`：17,881,088 bytes，SHA-256 `e35abeaf9d5dacfc3de476544c79ce41359c765ae7bf37dce3fdf7c9ce332130`
  - `pipit-plugin-host.exe`：1,489,408 bytes，SHA-256 `c4255714196ed5cc84135ed2462329374bb9a037455007c3f3144366668a9159`
  - `com.pipit.agent-sessions.pipitpkg`：2,517,044 bytes，SHA-256 `3bbecd4421e03e89d64d019cba2e8efa5e6cb32ce605cb587a08b211d2024a73`
  - `com.pipit.developer-tools.pipitpkg`：446,502 bytes，SHA-256 `93cd95e15e1759c86fb3a1757b8da92b2b34864bd9f066b1c8846357ee64f12b`
  - `com.pipit.ide-projects.pipitpkg`：2,702,714 bytes，SHA-256 `f66295f9ce2bc86dc04d3e9e7ad90dd3733893a3dbdd1e4876b3f73b419cb8b4`
  - `com.pipit.system-tools.pipitpkg`：477,907 bytes，SHA-256 `1c617819003aff93571c4f5144f3e8f79ff4f5dd6d4a3402b9c18c45ac12b8d1`
  - `com.pipit.translate.pipitpkg`：419,124 bytes，SHA-256 `79aaf158cfab794764176d9708bfd66876df1ce275e8358314ac8301f9dd2b18`
  - `SHA256SUMS.txt`：760 bytes，SHA-256 `54afcd811d640842ed5021b21f9892362de16ede616b6a9313e9400fe105d009`
- macOS Apple Silicon（实验性，ad hoc 临时签名、未公证）：
  - `Pipit-v0.10.0-macOS-arm64.zip`：16,622,675 bytes，SHA-256 `bec7dbbf491d612b434d1905e23c63dd1edf25aae9f2d398d3ba8d90d6310375`
  - `SHA256SUMS-macOS-arm64.txt`：96 bytes，SHA-256 `a29f43af08e24d7160f28c238716def343616333f92a09b885cf4c91d8993cba`

### 下载复核与验收边界

- 11 个资产已下载到独立临时目录并逐个计算 SHA-256：与 GitHub API `digest`、`SHA256SUMS.txt`（8 行）与 `SHA256SUMS-macOS-arm64.txt`（1 行）及发布正文哈希表全部一致；发布正文无 `{{` 残留。首次用 `gh release download` 时 3 个大文件（`pipit.exe`、两个 ZIP）因传输中断被截断（工具报 `unexpected EOF`），用 `curl -fL --retry 5` 重新下载后大小与哈希均与 API 一致（仅下载端网络问题，不是发布资产问题）。
- 正式 `pipit.exe --version` 输出 `pipit 0.10.0 (Slint 1.19.1)`；Windows ZIP 含 27 个文件：`pipit.exe`、`pipit-plugin-host.exe`、5 个 `plugin-packages/*.pipitpkg`（清单 V5；developer-tools 0.2.0、system-tools 0.2.0、agent-sessions 0.2.1、ide-projects 0.4.0、translate 0.1.0）、README、第三方声明、LICENSES 与插件文档；macOS ZIP 外层目录 `Pipit-v0.10.0-macOS-arm64/` 下 `Pipit.app/Contents/Info.plist` 的 `CFBundleShortVersionString` 与 `CFBundleVersion` 均为 `0.10.0`，`Contents/MacOS/pipit`、`pipit-plugin-host` 与 `Contents/Resources/plugin-packages/`、顶层 `plugin-packages/` 均为 4 个首方包且不含翻译。
- clean runner 的完整门禁/打包验证均在该 run 各 job 内成功执行（Windows job 含格式/Clippy、测试、release 构建、五包隔离验证、首启与卸载恢复验证；macOS job 含 `cargo fmt`/`cargo clippy --workspace --all-targets`、`cargo test --workspace --locked`、`tools/build-macos.sh` 四包布局验证）；未下载 Actions 日志提取 clean runner 的具体测试计数，本机发布门禁计数为连续两次 862 passed / 0 failed / 1 ignored。
- 未验证边界：真实有道智云 API（真实 AppKey/AppSecret、错误码/限流）、真实 Windows GUI 人工验收（本版新增 inline 异步首方结果、设置开关派生、退出刷盘与未来设置只读需真机确认）、真实 Mac 运行时 GUI/IDE；macOS 不随附翻译插件、macOS 原生 HTTP 未实现；Windows 未代码签名、macOS ad hoc/未公证；本机发布准备未重跑 20k 基准（引用 `perf/search-hot-path` 记录），20k 压力内存仍高于 35/65 MB 门、`wj` 约 4.3 ms 略高于 4 ms 目标。已知非阻塞备注：一次本地 `cargo test` 运行中 `secrets_file_encrypts_with_dpapi_and_never_stores_plaintext` 偶发 Windows `os error 32`（`fs::rename` 临时文件被占用），随后全量两次与该测试单独 5 次均通过；`agent-sessions`/`ide-projects` 因 bundled sqlite 需 C 编译器未做本机 macOS 交叉编译，已在 macOS clean runner 通过测试与打包。
- 本次收口 commit 仅更新 `docs/status.md`，位于 `v0.10.0` tag 之后，不改变已发布 tag、Release 或资产。

## 第二批评审修复：随附升级、迁移时机、inline 门限、缺失插件一致性与设置只读保护（2026-12-27，分支 `fix/review-findings-2`）

- 随附升级恢复信任（MUST 1）：`developer-tools` / `system-tools` 清单与 crate 版本升至 0.2.0（`Cargo.lock` 同步）；`bundled_plugins::sync` 对固定随附 ID 在已安装版本更低、或版本相等但字节不同时替换安装，字节相同的相等版本仍保留、更高版本仍保留。新增测试 `upgrade_from_stale_v3_bundled_bytes_restores_trust_and_inline_routing`（旧 V3 0.1.0 字节 + 新 V5 0.2.0 随附 → 同步后 `bundled=true`、inline 信任恢复且 `1+2` 返回 6 槽位）与 `sync_keeps_identical_equal_version_and_replaces_different_equal_version_bytes`，更新 `sync_matrix_preserves_higher_and_replaces_stale_equal_or_lower_bytes`。
- 旧开关迁移时机（MUST 2）：迁移并入共享同步 `sync_bundled_plugins_in_with_data_and_settings`（由 `sync_bundled_plugins_with_settings` 与 `run_plugin_cli_with_paths_and_settings` 传入设置），GUI 启动与触发同步的 `pipit plugin` 子命令共用，并在 `load_plugin_state_in` 返回默认状态前执行；目标插件未安装且存在旧停用意图时暂缓且不写标记，安装后同一次/下次同步再应用；标记写入后显式重新启用不被覆盖。新增 `plugin_cli_runs_legacy_migration_so_enable_before_first_gui_is_not_clobbered`、`legacy_opt_out_migration_defers_until_target_plugin_is_installed`。
- inline 门限与后台刷新防抖（SHOULD 1）：`MIN_INLINE_QUERY_CHARS = 2`，`update_inline_query` 对空或单字符查询清空槽位并取消防抖与在途批量；launcher 的文件/窗口/进程后台批次改用 `refresh_current_view_debounced`（`Debounced` + 重新布防 300 ms 定时器），真实输入仍走 `Immediate`。新增 kernel `single_character_global_query_does_not_target_inline_plugins`。
- 插件缺失即停用（SHOULD 2）：`kernel/settings.rs`、`tray_menu.rs`、`apps/launcher/src/shell/adapters.rs` 的 `developer_tools_enabled` / `system_tools_enabled` 统一为「已安装且启用」，不再回退旧设置值；更新 `merges_builtin_plugin_items_and_overrides` 覆盖缺失/启用/停用三态。
- 未来 schema 与超大设置只读（SHOULD 3）：`settings.rs` 在 256 行窗口与 `MAX_SETTINGS_BYTES` 检查前扫描全文 `schema_version`，未来版本返回默认设置且 `save()` 保持拒绝覆盖；超限文件标记 `oversized_on_disk` 只读、`save()` 报错不覆盖；剪贴板开启/关闭与卸载主题重置路径将保存错误展示给用户。新增 `future_schema_version_beyond_parse_window_stays_read_only`、`oversized_settings_and_future_files_are_not_overwritten`。
- 在途取消、文档与搜索测试（NICE + TESTS）：`reset_inline` / `clear_session` / 工具或空查询路径经 `PluginServiceHandle::cancel_inline_batches` 清除在途/排队批量；更新 `host.rs` 与 `system-tools/src/catalog/mod.rs` 过时注释、架构文档首方版本；新增 `bounded_top_k_search_matches_naive_full_scan_reference` 差分测试、`pinyin_match_detail_agrees_with_full_starts_with_and_contains`、Unicode 折叠（İ/ẞ/Σ/组合附加符号）与 2 字节 needle 测试，并为 `*_lower` 辅助函数加已折叠 `debug_assert`；`SearchText` 折叠统一为逐字符 `fold_char`。ADR 见 `docs/decisions.md` ADR-0055。
- 本机门禁（Windows，`CARGO_TARGET_DIR=C:/pipit-review2-target`）：`cargo fmt --all`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` 全部通过，**862 passed / 0 failed / 1 ignored**（`pipit` 23 passed/1 既有 ignored；`pipit-kernel` lib 291 passed；`pipit-catalog` 21 passed；33 个 `test result` 行 = 21 个测试 target + 12 个 doc-test 套件）。
- 未验证：未在 macOS 构建/运行；未运行 `scripts/validate-first-party-plugins.ps1`（脚本硬编码 `target\`，D: 盘仅剩 2.3 GB，且本次仅改首方清单版本未改源码）；未做真实 GUI 人工验收与性能基准；未 push、未创建 PR、未改产品版本号。

## 修复 ADR-0053 inline 评审发现 F1–F4（2026-12-27，分支 `fix/inline-review-findings`）

- F1 随附来源绑定：`trusted_bundled_packages_in`/`trusted_bundled_packages` 提供随附包 ID → 原始字节；`plugin_packages::load_installed_from` 仅在已安装包字节与随附包逐字节一致时标记 `bundled`/`bundled_policy`，同 ID 伪造安装（含 `pipit plugin install` 从随附目录之外安装的更高版本）按用户插件处理且不进入 inline 路由；`uninstall_plugin_with_bundled_policy` 同步按字节一致判定随附来源。新增测试 `spoofed_same_id_install_is_not_bundled_and_gets_no_inline_routing`（kernel `tests/plugins.rs`）并更新受影响的 bundled/CLI 测试。
- F2 inline 刷新复用基线：`apps/launcher/src/shell/events/pages.rs` 对仅 inline 接受的结果调用 `refresh_current_view_cached(..., true)`，`compute_scoped_view` 允许非空查询零本地命中时复用 `full_results`；新增 `cached_base_refresh_keeps_inline_rows_and_skips_catalog_research` 验证不重搜、顺序与本地哨兵保留。
- F3 旧开关一次性迁移：`bundled_plugins::migrate_legacy_plugin_opt_outs_in` 在启动同步后、加载插件前把旧 `transforms`/`calculator`/`units`/`system_settings=false` 写入对应首方插件的 disabled 状态，并在 `state.conf` 记录 `# legacy_opt_outs_migrated`；新增 `legacy_builtin_opt_outs_migrate_once_into_bundled_plugin_state` 验证一次迁移与手动重新启用不被覆盖。
- F4 分组标题去重：inline 分组标题改为「内联结果」，scoped/动态插件保持「插件」；新增 `inline_and_scoped_plugin_sections_use_distinct_headers`，更新既有断言与文档（ADR-0054、architecture、plugin-package-spec）。
- 本机门禁（Windows，`CARGO_TARGET_DIR=C:/pipit-inline-fixes-target`，因 D: 盘写满）：`cargo fmt --all`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` 全部通过，**851 passed / 0 failed / 1 ignored**（`pipit` 23 passed/1 既有 ignored；`pipit-kernel` 283 passed；21 个测试 target + 13 个 doc-test 套件）。
- 未验证：未在 macOS 构建/运行；未运行 `scripts/validate-first-party-plugins.ps1`（未改首方插件源码与包，且 D: 盘无空间构建 release 产物）；未做真实 GUI 人工验收与性能基准；未 push、未创建 PR、未改版本号。

## 可信首方插件全局 inline 与宿主内置路径退役（2026-12-27，分支 `feat/inline-first-party`）

- 目标（ADR-0053，基于 `main` `30dc836`）：实现 `[scope.<id>] inline = true|false`（仅 V5 清单，默认 false；V1–V4 拒绝）与只对随附受信首方插件生效的全局 inline 通道，让 `developer-tools` / `system-tools` 接管原本由宿主内联求值/系统设置目录提供的全局能力，并移除 kernel 对插件源码的 `#[path]` 包含。
- 实现：协议 `PluginScopeSpec.inline` 解析/校验/保留；kernel 新增受信门控（启用 + bundled + 固定首方 ID + 非声明式）与 inline 会话（64 slot、每 scope 20 条、generation/request-id/plugin/scope/query 校验、防抖/缓存复用、停用/缺失 required 设置跳过、错误不缓存、结果稳定 ID 合并在本地结果前）；plugin runtime 新增同插件多 scope 有界批量 `query_batch`、batch/query token 互斥与取消/卸载清理；`commands.rs` 移除计算器/单位换算/转换内联求值与系统设置页目录，kernel 不再编译插件源码；首方清单升 V5 并标记 inline scope，移除冲突关键词与 `encode` 裸文本自动 Base64；设置快照/托盘/UI 开关改由 `com.pipit.developer-tools` / `com.pipit.system-tools` 启用状态派生并保留旧设置兼容；JSON/Diff 交互页面保留为启动器静态路径，由新 `apps/launcher/src/devtools.rs` 仅包含 `engine/devtools.rs` 并受插件启用门控。
- 测试：新增/更新协议 V5 inline、kernel 信任门控/全局入队/槽位复用/过期拒绝/停用或缺失设置跳过、runtime 批量取消与互斥、命令退役、launcher 设置兼容及首方清单测试；更新 `scripts/validate-first-party-plugins.{ps1,sh}` 的 encode 冒烟为 `base64 hello`。
- 本机门禁（Windows，当前工作区）：`cargo fmt --all`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` 全部通过，**843 passed / 0 failed / 1 ignored**（`pipit` 23 passed/1 既有 ignored；`pipit-kernel` 276 passed；21 个测试 target + 13 个 doc-test 套件）。
- 首方插件隔离验证：`powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/validate-first-party-plugins.ps1` 通过，输出 `VALIDATED: 5 first-party packages packed, installed, queried, and uninstalled in isolation.`（`developer-tools` encode 冒烟使用 `base64 hello` 验证 `GVsbG8=`）。依赖检查：`cargo tree -p pipit-kernel --locked --depth 1` 仅 `pipit-capability-broker`、`pipit-catalog`、`pipit-plugin-supervisor`、`pipit-processes`、`pipit-protocol`。
- 边界/未验证：JSON/Diff 未迁入插件（保留静态页面/动作与 launcher `#[path]` 包含）；未在 macOS 构建/运行（`.sh` 仅同步 encode 冒烟参数）；未跑 release 打包、真实 GUI 人工验收与性能基准（本轮新增异步首方 inline 查询，未改同步 20k 热目录算法）；未 push、未创建 PR、未改版本号。

## v0.9.0 后：首方纯代码归位插件、移除重复 crates（2026-12-26，分支 `refactor/first-party-sdk-only`）

- 调查结论：`pipit-devtools-core` 与 `pipit-system-settings` 此前同时被 `pipit-kernel`、`apps/launcher` 与首方插件 `developer-tools` / `system-tools` 使用；两个首方插件均为随附 Required 包，启动时 `bundled_plugins::sync_bundled_plugins()` 自动安装/升级且默认启用（无 `state.conf` disabled 记录），但插件只在自身 scope 内回答动态查询（单 token 的 `1+2*3`、`10 km to mi`、`uuid`、`ts 0`、`显示设置` 留在宿主 `all` scope；`settings` 关键词在 `parse_scoped_query` 中先被宿主 `system` scope 命中），而宿主热路径的内联计算/换算/转换、JSON/Diff 页面与系统设置目录在全局搜索与设置页可直接触达；删除这些内置路径会造成 UX 回归或需要产品决策。
- 实现选项 (c) + (b)：保留宿主内置路径（不静默回退 UX），把纯净代码移入拥有它的首方插件 crate——`crates/devtools-core/src/*` → `plugins/first-party/developer-tools/src/engine/{mod,calculator,devtools,transform_tools,units}.rs`，`crates/system-settings/src/*` → `plugins/first-party/system-tools/src/catalog/{mod,windows,macos}.rs`；删除两个独立 crate 及其 `Cargo.toml`，从根 `Cargo.toml` members 与 `Cargo.lock` 移除（`Cargo.lock` 仅删除两个包与相关依赖边）。插件通过普通 `mod` 使用同一份源码；`pipit-kernel` 通过 `#[path = "../../../plugins/first-party/developer-tools/src/engine/mod.rs"]` / `#[path = ".../system-tools/src/catalog/mod.rs"]` 包含同一份源码并重导出 `calculator` / `transform_tools` / `units` / `devtools` 与 `system_settings`，无 Cargo 依赖，单份实现；`apps/launcher` 改为 `use pipit_kernel::devtools`，`SettingsHostFacts` 删除 `system_settings_plugin_id`（改由 kernel 内 `crate::system_settings::active()` 计算）。
- 变更文件：`Cargo.toml`、`Cargo.lock`、`crates/kernel/Cargo.toml`、`apps/launcher/Cargo.toml`、`plugins/first-party/developer-tools/{Cargo.toml,src/main.rs}`、`plugins/first-party/system-tools/{Cargo.toml,src/main.rs}`、移动的 `engine/*` 与 `catalog/*`（`windows.rs`/`macos.rs` 的 `use crate::` 改为 `use super::`）、`crates/kernel/src/{lib.rs,commands.rs,plugins.rs,plugin_runtime.rs,settings.rs}`、`crates/kernel/src/kernel/{effects.rs,settings.rs}`、`apps/launcher/src/shell/adapters.rs`、`AGENTS.md`、`docs/status.md`、`docs/decisions.md`（ADR-0052）。
- 新增/更新测试：`developer-tools` 新增 `manifest_scopes_answer_the_same_queries_as_the_shared_engine`（覆盖 6 个 manifest scope 的计算/编解码/换算/JSON/Diff 同引擎输出与动作）；`system-tools` 新增 `manifest_settings_scope_answers_every_catalog_page`（每个目录设置页按标题返回相同 id/subtitle/URI）；`pipit-kernel` 新增 `first_party_plugin_manifests_parse_and_only_answer_scoped_queries`（解析两个真实 `manifest.pipit`、注册 11 个插件 scope、证明多 token 关键词可路由到插件 scope 而全局单 token 查询不路由，记录 blocker）；移动模块自带的 46 个引擎/目录测试在插件与 kernel 两处测试二进制各运行一次。
- 依赖证明（`cargo tree --offline`）：`pipit-plugin-developer-tools` 仅 `pipit-plugin-sdk`；`pipit-plugin-system-tools` 仅 `pipit-plugin-sdk` + 外部通用 `serde` / `serde_json`（动作 JSON 参数既有依赖，无任何 workspace 内部宿主 crate）；`pipit-kernel` 直接依赖仅 `pipit-capability-broker`、`pipit-catalog`、`pipit-plugin-supervisor`、`pipit-processes`、`pipit-protocol`。源码与 Cargo 清单中无 `pipit_devtools_core` / `pipit_system_settings` / `pipit-devtools-core` / `pipit-system-settings` 依赖引用（仅历史 status/ADR 与本轮说明文字提及）；workspace members 19 个。
- 本机门禁（Windows，`CARGO_TARGET_DIR=C:/pipit-k2-target`，`--offline`）：`cargo fmt --all`、`cargo clippy --workspace --all-targets --locked --offline -- -D warnings` 通过；`cargo test --workspace --locked --offline` **861 passed / 0 failed / 0 ignored**（33 个 `test result`：21 个含测试 target + 12 个 0 测试 doc-test；`pipit-kernel` 307、`pipit-plugin-developer-tools` 46、`pipit-plugin-system-tools` 12、`pipit` 11）。
- 未验证：未在 macOS 构建/运行（`#[path]` 目录与 `active()` 的 macOS 分支按 cfg 保留，仅编译了非 macOS 目标上的 `macos` 目录数据）；未跑 release 构建与 `scripts/validate-first-party-plugins.ps1`（脚本默认 `target\`，本轮未生成 `.pipitpkg`）；未重跑性能基准（未改热路径搜索算法，仅移动同源文件并去掉两个 Cargo 边）；未做真实 GUI 人工验收。
- 遗留产品决策（ADR-0052）：是否让全局搜索的单 token 计算/换算/转换、JSON/Diff 页面与宿主系统设置目录只由插件提供（需要允许首方可信插件参与全局内联搜索/贡献宿主目录，或接受能力收缩到插件 scope/动态查询）；在决定前按任务选项 (c) 保留宿主内置路径。

## v0.9.0 后：kernel 独立 crate 与 effect 端口（2026-12-26，分支 `refactor/kernel-crate`）

- 变更：新增 workspace crate `crates/kernel`（`pipit-kernel`），将 `apps/launcher/src/kernel/` 与原启动器根下 19 个宿主域模块迁入；`apps/launcher/src/kernel/` 已删除，`apps/launcher/src/main.rs` 通过 `pub use pipit_kernel::{...}` 保留现有路径并保持启动/接线职责（832 → 815 行）。启动器删除不再直接使用的 `pipit-catalog` / `pipit-capability-broker` / `pipit-plugin-supervisor` 直接依赖。
- 边界：`pipit-kernel` 新增 `host::KernelHost`（路径/密钥/图标/进程指标/能力与插件运行时的唯一宿主出口，启动器 `ShellHost` 实现，测试用纯 std `DefaultHost`）与 `kernel::effects::ActionEffects`（kernel 规划 OS 效果及参数/文案/启动策略，shell `ShellActionEffects` 执行 Slint 与平台调用）；视图/页面/导航/状态变更 arm 仍在 shell。纯数据类型 `SettingsUiSnapshot` 与 hotkey 展示函数移到 `pipit-protocol`，`pipit-ui` / `platform-api` / `platform` 仅重导出。
- 本机门禁（Windows，`CARGO_TARGET_DIR=C:/pipit-k2-target`，因 D: 盘已满）：`cargo fmt --all`、`cargo clippy --workspace --all-targets --locked --offline -- -D warnings` 通过；`cargo test --workspace --locked --offline` **805 passed / 0 failed / 0 ignored**（22 个测试二进制 + 14 个 doc-test 套件；其中 `pipit-kernel` 260、`pipit` 11，原启动器 262 个测试 = kernel 260 + launcher 11 + 新增 9 个 effect 端口测试 = 271，DPAPI 测试移至 `shell::tests`）。
- 依赖证明：`cargo tree -p pipit-kernel --locked` 直接依赖仅 `pipit-capability-broker`、`pipit-catalog`、`pipit-devtools-core`、`pipit-plugin-supervisor`、`pipit-processes`、`pipit-protocol`、`pipit-system-settings`；传递依赖仅 `pinyin`、`windows-sys`、`windows-link`、`adler2`、`miniz_oxide`，无 Slint / `pipit-ui` / `pipit-platform*`。
- 未验证：未重跑性能基准（未改热路径搜索算法）；未在 macOS 构建/运行；未执行 release 构建与首方插件隔离验证（未改插件/发布资产）；未 push / 未创建 PR / 未改版本号。ADR 见 `docs/decisions.md` ADR-0051。

## v0.9.0 正式发布收口（2026-12-26）

### 发布与工作流

- 最终 tag `v0.9.0`（annotated tag object `f923ec37c162fccf900f114ab350e59a43e02107`）指向 commit `2573853a182258632f4aa8b00664e63caf95649a`；`main` 与 `origin/main` 已推送至 `2573853`（发布收口文档 commit 随后位于 `v0.9.0` tag 之后，不改变已发布 tag、Release 或资产）。
- `Release package` run `51954629764`（https://github.com/Floating-Dreaming/pipit/actions/runs/51954629764）：attempt 1 一次成功，`windows-x64` 成功（13:30:18–13:47:52Z，约 17m34s）、`macos-arm64` 成功（13:30:19–13:42:46Z，约 12m27s）、`publish-release` 成功（13:47:58–13:48:20Z）；最终 `status=completed`、`conclusion=success`、`event=push`、`head_sha=2573853`，无需重跑。
- GitHub Release：https://github.com/Floating-Dreaming/pipit/releases/tag/v0.9.0（id `RE_kwDOWZxltc4dte00`），`name` 为 `Pipit v0.9.0`，`publishedAt` 为 `2026-12-26T13:48:18Z`；正式版本、非草稿、非 prerelease，11 个资产齐全，发布正文无 `{{...}}` 占位符（`{{TAG}}` 已替换为 `v0.9.0`，9 个 SHA-256 占位符已替换为实际哈希）。

### 正式发布资产（GitHub API 清单与下载复核 SHA-256）

- Windows x64：
  - `Pipit-v0.9.0-windows-x64.zip`：12,841,170 bytes，SHA-256 `e217a37f1ca3d66760c0af6e440609ff8443b9afc054a99fe440e5af56fa7be2`
  - `pipit.exe`：17,826,816 bytes，SHA-256 `94027929992ccb6a237e1cacd4ce00390f62f0311adb02946ea2eefc17169197`
  - `pipit-plugin-host.exe`：1,489,408 bytes，SHA-256 `90500b277ea6252f74feffa202403b547d331400384fadb6b0bc77179553f85e`
  - `com.pipit.agent-sessions.pipitpkg`：2,517,044 bytes，SHA-256 `b82229d75fb73096100f5dabcbd560c992094af6045898699c99582f3474d949`
  - `com.pipit.developer-tools.pipitpkg`：449,628 bytes，SHA-256 `da485a7703be3503f1a878bc66cc8530c88bbec0fb8e942d9ecc0a8eec870507`
  - `com.pipit.ide-projects.pipitpkg`：2,702,714 bytes，SHA-256 `a4db04ec43737207a336484fb0bd5add2274eae8e964e21bb6e29f62eb8ce93a`
  - `com.pipit.system-tools.pipitpkg`：484,548 bytes，SHA-256 `79073f2cb33cad23841a3c6f4c98914ef98c5a6aa4aa93dbf08a8f068ea92e9e`
  - `com.pipit.translate.pipitpkg`：419,124 bytes，SHA-256 `c4bffed900fd94eb096b7c511e46ff50eb49af4f4df489946c83aada004ae25c`
  - `SHA256SUMS.txt`：759 bytes，SHA-256 `79e36516f037ce2ea08b21f4d5ed48780b240fc143132cc7be0ab9f6f1423c25`
- macOS Apple Silicon（实验性，ad hoc 临时签名、未公证）：
  - `Pipit-v0.9.0-macOS-arm64.zip`：16,586,682 bytes，SHA-256 `1028ff6131de2054acae88ceef8319fe65dfd4c510a2cc89c5ecc3ddd0b86d54`
  - `SHA256SUMS-macOS-arm64.txt`：95 bytes，SHA-256 `c937a5e2565176a9bdb9096e7c6f789cdb229fef57509a77e740788f61359497`

### 下载复核与验收边界

- 11 个资产已下载并逐个计算 SHA-256：与 GitHub API `digest`、`SHA256SUMS.txt`（8 行，含 `CRLF` 行尾，Git Bash 下 `sha256sum -c` 需先 `tr -d '\r'`；PowerShell `Get-FileHash` 按文档直接可用）/`SHA256SUMS-macOS-arm64.txt`（1 行）及发布正文哈希表全部一致；发布正文已替换为实际哈希且无 `{{` 残留。
- 正式 `pipit.exe --version` 输出 `pipit 0.9.0 (Slint 1.19.1)`；Windows ZIP 含 27 个文件：`pipit.exe`、`pipit-plugin-host.exe`、5 个 `plugin-packages/*.pipitpkg`、README、第三方声明、LICENSES 与插件文档；macOS ZIP 外层目录 `Pipit-v0.9.0-macOS-arm64/` 下 `Pipit.app` 的 `Info.plist` 版本 `0.9.0`，`Contents/Resources/plugin-packages/` 与顶层 `plugin-packages/` 均为 4 个包且不含翻译。
- clean runner 的完整门禁/打包验证均在该 run 各 job 内成功执行（Windows job 含格式/Clippy、测试、release 构建、五包隔离验证、首启与卸载恢复验证；macOS job 含测试与 `tools/build-macos.sh` 四包布局验证）；未下载 Actions 日志提取 clean runner 的具体测试计数，本机发布准备计数为 796 passed / 0 failed。
- 未验证边界：真实有道智云 API（真实 AppKey/AppSecret、错误码/限流）、真实 Windows GUI 人工验收（本版未改布局；设置 schema、插件运行时行为与 `Frecency` 写盘防抖需真机验收）、真实 Mac 运行时 GUI/IDE；macOS 不随附翻译插件、macOS 原生 HTTP 未实现；Windows 未代码签名、macOS ad hoc/未公证；未运行性能基准（未改动热路径搜索算法）。已知非阻塞备注：`Frecency` 5 秒防抖在进程被强杀/崩溃时最多丢失 5 秒记录（正常退出由 `Drop` 刷新）；设置文件 `schema_version` 高于当前版本时回退默认值而不猜测语义。
- 本次收口 commit 仅更新 `docs/status.md`，位于 `v0.9.0` tag 之后，不改变已发布 tag、Release 或资产。

## v0.9.0 发布准备（2026-12-26，tag 前阶段）

- 版本收口：`Cargo.toml` `[workspace.package] version` `0.8.0 → 0.9.0`；`Cargo.lock` 仅同步 15 个继承版本的 workspace 包（`pipit`、`pipit-capability-broker`、`pipit-catalog`、`pipit-devtools-core`、`pipit-platform`、`pipit-platform-api`、`pipit-platform-macos`、`pipit-platform-windows`、`pipit-plugin-host`、`pipit-plugin-sdk`、`pipit-plugin-supervisor`、`pipit-processes`、`pipit-protocol`、`pipit-system-settings`、`pipit-ui`）的版本行 `0.8.0 → 0.9.0`，无第三方依赖版本或校验和变化；五个首方插件版本保持不变（`com.pipit.agent-sessions` 0.2.1、`com.pipit.developer-tools` 0.1.0、`com.pipit.ide-projects` 0.4.0、`com.pipit.system-tools` 0.1.0、`com.pipit.translate` 0.1.0）；`THIRD_PARTY_NOTICES.md` 顶部当前版本文字 `Pipit v0.8.0 → Pipit v0.9.0`。
- 发布范围：自 `v0.8.0` 收口提交 `28268ec` 以来合入 `main` 的四个分支与本次发布准备：`fix/runtime-deadline`（`1010a33` → merge `9609335`，supervisor generation 校验、宿主调用 deadline 预算、单 `FrameReader` 长驻读取线程；Capability Broker 以剩余预算约束 HTTP 超时）、`fix/sdk-wire`（`9b650ce` → merge `4dcdcb4`，WASM SDK 持久插件实例与缓冲区复用修复泄漏、协议 `encode_for` 显式版本、统一 512 KiB 帧 / 256 条结果上限、协议/SDK/plugin-host 共享 golden 夹具）、`fix/hygiene`（`08abae99` → merge `f79ab0b`，根 `Cargo.toml` 移除 `default-members` 使 `cargo test`/`build` 覆盖全部 20 个成员、`Frecency` 写盘防抖、设置 `schema_version=1`、SDK 指南示例与链接修正、`AGENTS.md` 刷新、`pipit-plugin-ide-projects` Cargo 版本对齐 0.4.0）与 `refactor/kernel-extract`（`5ed934e`，14 个提交 → merge `cabe339`，`main.rs` 13,075 → 832 行，新增 `apps/launcher/src/kernel/` 与 `shell/` 模块，启动器 262 个测试保持不变），一并纳入 `v0.9.0`；本版未新增 ADR（最新仍为 ADR-0046～0050，`docs/decisions.md` 未改动）。
- 文档：新增 `docs/release-notes/v0.9.0.md`（`**Pipit {{TAG}}**` 开头、2026-12-26，包含 `Release package` 所需且仅有的 10 个校验占位符，文件校验表 9 个资产行：Windows ZIP、`pipit.exe`、`pipit-plugin-host.exe`、5 个 `.pipitpkg` 与 macOS ZIP，`SHA256SUMS.txt` 不含占位符）；已发布的 `v0.8.0.md` 及更早说明未改动。`README.md` 当前版本、下载资产、升级顺序与 WASM 插件行为说明、常用度写盘与 kernel 边界说明更新到 v0.9.0。
- 本机门禁（发布准备工作区，Windows）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked`（**796 passed / 0 failed**，21 个测试二进制与 13 个 doc-test 套件）、`cargo build --release --locked -p pipit -p pipit-plugin-host`、`target/release/pipit.exe --version`（`pipit 0.9.0 (Slint 1.19.1)`）、`scripts/validate-first-party-plugins.ps1`（`VALIDATED: 5 first-party packages packed, installed, queried, and uninstalled in isolation.`）与 `git diff --check` 均通过；`git diff Cargo.lock` 核对仅 15 个 workspace 包版本行变化。
- 未验证边界：未运行 macOS 构建/测试（无 macOS 环境）；未运行性能基准（本轮未改动热路径搜索算法）；真实 Windows GUI 人工验收与真实有道智云 API 人工验收沿用 v0.8.0 边界未执行；双平台 clean runner 的完整门禁、打包与最终资产哈希以 tag 上 `Release package` 工作流结果为准。
- 当前阶段：改动提交在本地 `main`，随后 push `main`、创建并推送 `v0.9.0` tag 以触发 `Release package`；发布结果与正式资产清单见后续收口记录。（已由上方「v0.9.0 正式发布收口」取代：已合入 `main`、push、创建并推送 `v0.9.0` tag，`Release package` 成功并发布 Release。）

## v0.8.0 正式发布收口（2026-12-26）

### 发布与工作流

- 最终 tag `v0.8.0`（annotated tag object `67cd32f6f44fd27e6dbf5a8704a14c1194ad1442`）指向 commit `2b4916cb8f243f8c8d965d382e5086f682c6ae11`；`main` 与 `origin/main` 已推送至 `2b4916c`（发布收口文档 commit 随后位于 `v0.8.0` tag 之后，不改变已发布 tag、Release 或资产）。
- `Release package` run `51940842519`（https://github.com/Floating-Dreaming/pipit/actions/runs/51940842519）：attempt 1 中 `windows-x64` 成功（16m33s），`macos-arm64` 因 GitHub hosted runner 容量排队 15 分钟后未取得 runner 被取消（`publish-release` 跳过）；通过 API 重跑失败任务后 attempt 2 成功：`macos-arm64` 成功（11:45:42–11:59:26Z，约 13m44s）、`windows-x64` 沿用成功结果、`publish-release` 成功（11:59:48–12:00:20Z）；最终 `status=completed`、`conclusion=success`、`event=push`、`head_sha=2b4916c`。
- GitHub Release：https://github.com/Floating-Dreaming/pipit/releases/tag/v0.8.0（id `498364699`），`name` 为 `Pipit v0.8.0`，`publishedAt` 为 `2026-12-26T12:00:17Z`；正式版本、非草稿、非 prerelease，11 个资产齐全，发布正文无 `{{...}}` 占位符（已替换 `{{TRANSLATE_SHA256}}` 等全部占位符）。

### 正式发布资产（GitHub API 清单与下载复核 SHA-256）

- Windows x64：
  - `Pipit-v0.8.0-windows-x64.zip`：12,831,323 bytes，SHA-256 `775e4706d08895457aa5039f6793f43172f16b8b2f19503b61a0f4856ff4b3c4`
  - `pipit.exe`：17,804,800 bytes，SHA-256 `780c0528763d2174c4a96a7da95c3c11a80414f1b7e003bd5c55c0ea7fa9b7c0`
  - `pipit-plugin-host.exe`：1,489,408 bytes，SHA-256 `2334b02794fa6eb424117d98ea43a78e1606fbc85fec6e89efc9214eb41f09d2`
  - `com.pipit.agent-sessions.pipitpkg`：2,517,556 bytes，SHA-256 `d1ed6465efd90edc52587934f3b327fcbf46ff0524fe36c5cd61041ce93c88d2`
  - `com.pipit.developer-tools.pipitpkg`：450,140 bytes，SHA-256 `ba96de8880ee4d099e0eaa47bf34fc36d3d2f37b99931848ee47a926eb562605`
  - `com.pipit.ide-projects.pipitpkg`：2,702,714 bytes，SHA-256 `52f0a8406e55f4e6fa505daa527514b1b07ebddb928dd418133f34aadf3884d9`
  - `com.pipit.system-tools.pipitpkg`：484,548 bytes，SHA-256 `abdfa55df7d79e45e7ac8620bb8da516986ee52910e8ddc8c72908187031bf3e`
  - `com.pipit.translate.pipitpkg`：419,636 bytes，SHA-256 `97655347c63e10da607fd9a076a50cc23774a4a90ad376256d3585ad6f7d3bc9`
  - `SHA256SUMS.txt`：759 bytes，SHA-256 `7820e013ffd396eb5b1fc268ebae05100bcc6949e4fb57f58ce5530194c6ef21`
- macOS Apple Silicon（实验性，ad hoc 临时签名、未公证）：
  - `Pipit-v0.8.0-macOS-arm64.zip`：16,578,845 bytes，SHA-256 `5015d5d66124cc08dc82581556cc0d44da0c51588f2bb3cce8a743231d83bea8`
  - `SHA256SUMS-macOS-arm64.txt`：95 bytes，SHA-256 `03d24473d54755ec1e4d42d3ca914913ee878ccd179b737e26b94bb086e06519`

### 下载复核与验收边界

- 11 个资产已下载并逐个计算 SHA-256：与 GitHub API `digest` 及 `SHA256SUMS.txt`（8 行）/`SHA256SUMS-macOS-arm64.txt`（1 行）全部一致；发布正文已替换为实际哈希且无 `{{` 残留。
- 正式 `pipit.exe --version` 输出 `pipit 0.8.0 (Slint 1.19.1)`；Windows ZIP 含 `pipit.exe`、`pipit-plugin-host.exe`、5 个 `plugin-packages/*.pipitpkg`、README/文档/声明/许可证；解压目录在隔离 `LOCALAPPDATA`/`APPDATA`/`USERPROFILE` 下首次 `plugin list` 自动同步 5 项：4 个 `bundled=required source=bundled`（agent-sessions 0.2.1、developer-tools 0.1.0、ide-projects 0.4.0、system-tools 0.1.0）+ `com.pipit.translate 0.1.0 bundled=optional source=bundled`；macOS ZIP 外层目录 `Pipit-v0.8.0-macOS-arm64/` 下 `Pipit.app` 的 `Info.plist` 版本 `0.8.0`，`Contents/Resources/plugin-packages/` 为 4 个包且不含翻译。
- clean runner 的完整门禁/打包验证均在该 run 各 job 内成功执行（Windows job 含格式/Clippy、测试、release 构建、五包隔离验证、首启与卸载恢复验证；macOS job 含测试与 `tools/build-macos.sh` 四包布局验证）；未下载 Actions 日志提取 clean runner 的具体测试计数，本机 main 计数为 775 passed / 0 failed。
- 未验证边界：真实有道智云 API（真实 AppKey/AppSecret、非 BMP 签名字符计数、错误码/限流/额度）、真实 Windows GUI 人工验收（suggest/Enter/详情/滚动/复制/切语种/设置开关/卸载确认与恢复视觉/IME 中文）、真实 Mac 运行时 GUI/IDE；macOS 不随附翻译插件、macOS 原生 HTTP 未实现；Windows 未代码签名、macOS ad hoc/未公证；已知非阻塞 backlog 见下节特性章节。
- 本次收口 commit 仅更新 `docs/status.md` 与 `docs/decisions.md`，位于 `v0.8.0` tag 之后，不改变已发布 tag、Release 或资产。

## v0.8.0 发布准备（2026-12-26，tag 前阶段）

- 版本收口：`Cargo.toml` `[workspace.package] version` `0.7.0 → 0.8.0`；`Cargo.lock` 仅同步 15 个继承版本的 workspace 包（`pipit`、`pipit-capability-broker`、`pipit-catalog`、`pipit-devtools-core`、`pipit-platform`、`pipit-platform-api`、`pipit-platform-macos`、`pipit-platform-windows`、`pipit-plugin-host`、`pipit-plugin-sdk`、`pipit-plugin-supervisor`、`pipit-processes`、`pipit-protocol`、`pipit-system-settings`、`pipit-ui`）的版本行 `0.7.0 → 0.8.0`，无第三方依赖版本或校验和变化；五个首方插件版本保持不变（`com.pipit.agent-sessions` 0.2.1、`com.pipit.developer-tools` 0.1.0、`com.pipit.ide-projects` 0.4.0、`com.pipit.system-tools` 0.1.0、`com.pipit.translate` 0.1.0）；`THIRD_PARTY_NOTICES.md` 顶部当前版本文字 `Pipit v0.7.0 → Pipit v0.8.0`。
- 发布范围：自 `v0.7.0` 以来合入 `main` 的 19 个提交（`b3b8fb0..d5d4b02`：清单 V5 / RPC v4、SDK v4 / plugin-host v4 / WIT 0.2.0、HTTP `Content-Type` 能力、每插件有界 lane 与超时、Optional 生命周期与恢复、suggest 来源提示、动态查询防抖与会话缓存、动态详情 / `RowClicked` / 动态动作、内置翻译插件、五包打包 / CI / 许可、文档收口）与本次发布准备，一并纳入 `v0.8.0`；决策记录为 ADR-0046～0050。
- 文档：新增 `docs/release-notes/v0.8.0.md`（`**Pipit {{TAG}}**` 开头、2026-12-26，包含 `Release package` 所需且仅有的 10 个校验占位符，含 `{{TRANSLATE_SHA256}}`；文件校验表 9 个资产行：Windows ZIP、`pipit.exe`、`pipit-plugin-host.exe`、5 个 `.pipitpkg` 与 macOS ZIP，`SHA256SUMS.txt` 不含占位符）；已发布的 `v0.7.0.md` 及更早说明未改动。`README.md` 当前版本、下载资产、插件清单 V5 / SDK v4、Windows 五包（4 Required + 1 Optional 翻译）与 macOS 四包（不含翻译）、来源提示、翻译边界、升级顺序、ADR 指针（最新到 ADR-0050）与许可说明更新到 v0.8.0；`docs/decisions.md` 的 ADR-0046～0050 状态更新为「已实现、独立审查 PASS，纳入 v0.8.0 发布准备」。
- 本机门禁（发布准备工作区，Windows）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（**775 passed / 0 failed**）、`cargo check --workspace --locked`、`git diff --check` 均通过；`git diff Cargo.lock` 核对仅 15 个 workspace 包版本行变化。特性阶段验证（main 合并后，与上方特性章节一致）：9 个核心包 `aarch64-apple-darwin` 交叉 check 通过；翻译清单 `VALID com.pipit.translate v0.1.0 (native, 0 commands, 13 scopes, 0 pages, permissions: network: openapi.youdao.com · secrets)`；五包隔离 `VALIDATED: 5 first-party packages packed, installed, queried, and uninstalled in isolation.`；`release.yml` Windows 两步本地提取实跑通过；UI 基准烟测（`visible_warm` 7,036,928 / 29,171,712 bytes、10 次查询 31–209 µs）；各实现任务 evaluator 独立审查 PASS。
- 未验证边界：真实有道智云 API 未人工实测、真实 Windows GUI 人工验收未执行、macOS 运行时未验证（仅交叉 check；不随附翻译、保持 4 包）、真实 GitHub Actions 未运行（`release.yml`/`macos-package.yml` 仅本地提取核验）；双平台 clean runner 的完整门禁、打包与最终资产哈希以 tag 上 `Release package` 工作流结果为准。
- 当前阶段：改动仅提交在本地 `release/v0.8.0` 分支，**未 push、未创建 `v0.8.0` tag、未创建 GitHub Release、未修改远程**；tag、push 与发布后收口由 coordinator 执行。（已由上方「v0.8.0 正式发布收口」取代：已合入 `main`、push、创建并推送 `v0.8.0` tag，`Release package` 成功并发布 Release。）

## 内置可卸载翻译插件 + suggest 来源提示 + 动态详情（2026-12-26，实现完成，待发布）

### 范围与已确认决策

- 用户需求：输入任意文字后结果下方出现翻译插件入口 → Enter 翻译 → 再 Enter 复制 → 点击应用内动态详情 → 可切换语种。
- 用户拍板：翻译为**内置可卸载**插件（随包分发、首启自动安装、默认启用；可停用/卸载；卸载后跨重启/升级不自动重装；设置页可恢复；卸载清除设置/密钥/缓存）；后端为**有道智云官方文本翻译 API + 用户自填 AppKey/AppSecret**（secret 设置，DPAPI/Keychain 加密）；详情页只展示文本翻译 API 实际返回内容（原文、译文、语种、可复制块、复制/切语种/重试；不展示音标/释义/例句）；来源提示本地结果优先、位于「在其他来源」末尾、本地无结果时默认选中；**Windows 先行，macOS 不随附/不注册翻译插件**（macOS 保持 4 个随附包）。
- 契约与文档：`docs/decisions.md` ADR-0046～0050（含 ADR-0005/0007/0029/0038 修订注记）、`docs/product-brief.md` §5.6/§6、`docs/architecture-and-mvp.md` 2026-12-26 增补、`docs/plugin-package-spec.md` V5 增补、`docs/plugin-sdk-guide.md` SDK v4 增补、`THIRD_PARTY_NOTICES.md` 翻译 worker 依赖节与 `LICENSES/*-MIT.txt`。

### 主要实现（main 提交）

- `6a17787`、`0fac9f4`：协议层清单 V5（scope 级 `surfaces=suggest`/`suggest_label`/`suggest_priority`、`[setting] required`、`[plugin] query_timeout_ms`、拒绝 V5 command surfaces、V1–V4 兼容与 V5 字段提示）、动态详情块/动态动作类型与上限校验、RPC v4 编解码（`encode_for(3|4)`、v4 QueryResult 扩展、512 KiB 帧限自检、v3 旧布局保持）。
- `29b4137`：SDK v4（`pipit_plugin_sdk::detail` 类型/校验/`encoded_bytes` 镜像、`QueryItem.secondary_actions/detail`、WASM ABI v4 `pipit_abi_version` 与 v4 guest 布局、native v3/v4 协商与 512 KiB/校验错误处理）、plugin-host 可选 ABI 探测与 v4 解码（v3 回退）、WIT 0.2.0、首方插件/示例 QueryItem 字段补全。
- `84a62d6`（含审查返工）：`HostCapabilityCall` tag 18 带 `Content-Type` HTTP 能力；Content-Type 精确白名单 `application/x-www-form-urlencoded`/`application/json`（≤64 字节、无控制字符，先于传输校验）；WinHTTP 设置 `Content-Type` 头并禁用重定向；SDK `http_request_with_content_type`/`http_post_form`；plugin-host tag 18 与 v3/v4 guest 帧超限预检（避免进程退出）。
- `df2ca0a`：每插件有界 lane（调度器 + 每插件独立线程/supervisor/有界邮箱；活跃上限 4、空闲 30s 回收、全局队列上限 64 队首淘汰、purge 队列 256；取消/被取代/unload 不发事件）；supervisor RPC 版本选择（native 按 `manifest_version`、WASM 恒 v4）与 `query_timeout_ms`（翻译 8000ms，execute 仍 5s）；取消不计熔断、3 次真实超时熔断 30s。
- `6dee186`：`BundledPolicy::{Required, Optional}`（Optional 仅 `com.pipit.translate`）；`state.conf` 支持仅 Optional 的 `uninstalled` 墓碑（与 `disabled` 互斥、原子写、卸载先写墓碑再清理包/worker/设置/密钥/KV、删包失败回滚、启动/加载对账清理）；同步遇墓碑跳过不重装；显式安装 Optional 任意版本清墓碑并保留 disabled；设置页「已卸载的内置插件」恢复区与 `SettingsRestoreBundledPlugin`；CLI `plugin list` 增加 `bundled=required|optional|none` 列；Optional 卸载原生确认框。
- `af462dd`、`8729264`（含审查返工：设置开关移至搜索页）：suggest 来源提示（`source_hints.rs` 纯函数：仅 all scope/非 inline/非空 query/开关开启；每插件 ≤1、总 ≤3、priority 降序 + plugin_id/scope_id 决胜、同目标去重；`{query}` 替换与 48/96 字符截断；`在其他来源` 组追加在本地结果之后，不占限额、不进 `current_results`；本地无结果默认选中提示；Enter/点击进入目标 scope 保留 query；右键不弹面板）；`search.source_hints` 设置（默认开）+ 搜索页开关。
- `bd8c90d`：动态查询 300ms 单次防抖（仅 `QueryEdited`；进入 scope/切换/刷新/retry 立即提交并 flush pending）；会话内存缓存 8 项/256 KiB/60s LRU（key = plugin+raw scope+query，成功才写，命中不启 worker，清空于 reload/隐藏不保留会话/离开 scope 等）；generation/request_id 复用无碰撞论证与测试。
- `0b073f9`：`RowClicked`/`RowActivated` 分离（单击或 `single-click-open=false` 双击；带 detail 的动态结果开应用内详情，其余等价 Enter；Enter 仍默认动作复制并隐藏）；7 种动态动作映射/校验（copy_text/open_url/notify/enter_scope/retry_query/open_plugin_settings/plugin_command）；动作面板顺序 host → 查看详情 → 动态 secondary；`plugin_dynamic_detail` 页面块模型与 Slint 渲染（6 种块、滚动、可复制块、工具栏动作、Enter 主操作、Esc 返回保留 query/scope/选中）；`retry_query` 绕缓存立即重查；required 设置配置引导（缺失不查缓存/不排防抖/不启 worker，宿主导引行打开插件设置）；`show_settings_plugin` 路由返回栈。
- `d345c36`：翻译插件 `plugins/first-party/translate`（`com.pipit.translate` 0.1.0，native worker，清单 V5，`query_timeout_ms=8000`，权限仅 `network=openapi.youdao.com` + `secrets=true`，13 scopes：根 `translate` + 6 自动目标 + 6 固定互译对；smart 默认目标；有道 v3 签名/表单编码/5000 字符上限/错误分类为 `retry_query` 结果项；成功项含完整译文 copy_text、5 个辅助动作、16 KiB 预算内 `DynamicDetail`；进程级 16 条/TTL 5min/≤256 KiB 内存缓存；未配置密钥 0 HTTP 引导）；依赖 `sha2 = "=0.10.9"`（仅翻译 worker 链接，传递依赖 6 个）。
- `4ee54b4`：Windows 五包打包/安装器/发布 CI/许可（`validate-first-party-plugins.ps1` 5 包含无密钥 smoke；`tools/install.ps1` 5 包；`release.yml` 资产/`SHA256SUMS`/`{{TRANSLATE_SHA256}}`/首启 required+optional 断言/卸载不重装/显式安装恢复/Required 卸载拒绝；macOS 保持 4 包并修复 `plugin list` 第 8 列 awk 偏移；`THIRD_PARTY_NOTICES.md` + 7 个 `LICENSES/*-MIT.txt`）。

### 验证（main 合并后）

- 本机 Windows 门禁：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（**775 passed / 0 failed**，34 组）、`cargo check --workspace --locked`、`git diff --check` 通过。
- 交叉检查：`cargo check -p pipit-plugin-translate -p pipit -p pipit-ui -p pipit-protocol -p pipit-plugin-supervisor -p pipit-capability-broker -p pipit-platform-macos -p pipit-platform -p pipit-plugin-host --target aarch64-apple-darwin --all-targets --locked` 通过。
- 翻译插件：清单 `pipit plugin validate` 输出 `VALID com.pipit.translate v0.1.0 (native, 0 commands, 13 scopes, 0 pages, permissions: network: openapi.youdao.com · secrets)`；插件 24 单测通过；未调用真实有道 API。
- 五包隔离验证（T11 worktree，树与 main 合并结果一致）：`VALIDATED: 5 first-party packages packed, installed, queried, and uninstalled in isolation.`；`release.yml` 的 Package release assets 与 Verify bundled first-run 两个 Windows 步骤已被提取本地实跑通过（5 包资产/8 行 SHA256SUMS/首启 4 required + 1 optional、disable 持久化、Required 卸载拒绝、Optional 卸载后不重装、显式安装恢复）。
- UI 基准烟测（main release `pipit 0.7.0`，隔离 profile，`--items 10 --samples 10 --idle-ms 500`，退出码 0）：`visible_warm` 私有工作集 7,036,928 bytes（约 6.71 MiB）、工作集 29,171,712 bytes（约 27.82 MiB）；10 次查询 injection→model commit 31–209 µs；event-loop probe 104,664 µs；记录见 `docs/benchmarks/2026-12-26-translate-windows.md`。
- 独立审查：T2/T2.1、T3、T4（1 轮返工后）、T5、T6、T7（1 轮返工后）、T8、T9、T10、T11 均获 evaluator PASS；最终收口审查见任务板 T14。

### 未验证边界与残余项

- **真实有道智云 API 未实测**：需真实 AppKey/AppSecret 人工验收成功翻译、错误码 108/411 与重试/检查密钥、非 BMP（emoji/扩展 B）签名字符计数口径、频率与额度提示；`chars().count()` 按任务单采用 Unicode 标量，若服务端按 UTF-16 码元（Java 示例）需以真实 key 确认并调整。
- **真实 Windows GUI 人工验收未执行**：suggest 入口呈现与点击/Enter、翻译 scope 加载与结果、Enter 复制隐藏、单击详情（6 种块/滚动/复制按钮/Enter 主操作/Esc 返回）、Alt/子 tab 切语种、动作面板顺序、设置页开关即时刷新、API 密钥配置引导、卸载原生确认框/「已卸载的内置插件」恢复视觉、Rust 中 IME 输入中文等。
- **macOS 运行时未验证**：本轮仅交叉 `check`；macOS 不随附/不注册翻译插件，保持 4 包；真实 macOS CI 工作流未在本机执行（脚本已做语法/列格式核对）。
- **真实 GitHub Actions 未运行**：`release.yml`/`macos-package.yml` 仅本地提取执行 Windows 两步与静态核对，未推 tag/Release。
- 已知非阻塞遗留（backlog）：`ClipboardCaptured` 路径未清 `more_scopes`；详情页标题回退刷新不一致（`refresh_page_dynamic` 传空 scope_label）；详情页键盘滚动与 Ctrl+Enter 修饰键收紧；`open_url` 详情动作复用 `record_success(key=0)`；裸 exe 与安装版共用 profile 的陈旧墓碑 `disable` 边界；`remove_installed_package_artifacts_in` 对 data 清理错误静默；`validate-first-party-plugins.ps1` bare 列表断言重复。
- **发布**：已随 v0.8.0 正式发布（2026-12-26）；版本号 `0.8.0`、`docs/release-notes/v0.8.0.md`、README/`THIRD_PARTY_NOTICES.md` 与发布资产见顶部「v0.8.0 发布准备」与「v0.8.0 正式发布收口」。

## v0.7.0 正式发布收口（2026-12-26）

### 发布与工作流

- 最终 tag `v0.7.0`（annotated tag object `9529e66826b669037e7315dae4981bdedb68aa17`）指向 commit `029ad0b6838b5edd60c82b0bd4a2106209b70c29`；`main` 与 `origin/main` 也指向 `029ad0b`。
- 首次 tag 指向 `25e6053a5c6d84d9e5d08d038917116d837c5abe` 时，`Release package` run `51894479379` 的 `windows-x64` 仍在构建、`macos-arm64 / macos-arm64` 在 `Run tests` 失败：`pipit-plugin-ide-projects` 的 `tests::context_action_handler_maps_all_providers_and_passes_only_path_argv` 仍按「只传路径」断言所有 provider 的 argv，而 macOS 上 Zed 走 `--stable` 参数（实现正确，是测试期望未按平台生成）；`publish-release` 被跳过，未创建 Release，该 run 已取消。
- 修复 commit `029ad0b` 仅改 `plugins/first-party/ide-projects/src/main.rs` 测试模块：期望 argv 改由 `launch::launch_arguments(provider, Directory, path, cfg!(windows))` 生成；合并 `main` 后将 `v0.7.0` 标签重打到该提交，触发最终工作流。
- 最终正式工作流 `Release package` run `51896123874`（https://github.com/Floating-Dreaming/pipit/actions/runs/51896123874），`attempt=1`，结论 success，`event=push`，`head_sha=029ad0b`：`windows-x64` 成功（18m48s，job `160448685655`）；`macos-arm64 / macos-arm64` 成功（11m10s，job `160448685938`）；`publish-release` 成功（15s，job `160455010704`）。
- Windows clean runner `cargo test --workspace --locked` 613 passed / 0 failed；macOS clean runner 600 passed / 0 failed（平台门控测试数差异）；两平台均 0 failed。两平台 clean runner 均实跑格式/Clippy、release 构建、`VALIDATED: 4 first-party packages packed, installed, queried, and uninstalled in isolation.`（含 IDE v0.4.0 包）与「Verify bundled first-party plugins on first run」并成功；macOS clean runner 另实跑 `tools/build-macos.sh`、包校验和与 `.app/Contents/Resources/plugin-packages` 资源布局验证。
- GitHub Release：https://github.com/Floating-Dreaming/pipit/releases/tag/v0.7.0，`name` 为 `Pipit v0.7.0`，`publishedAt` 为 `2026-12-26T04:41:44Z`；正式版本、非草稿、非 prerelease，10 个资产齐全，发布正文无 `{{...}}` 占位符。
- 关联 issue Floating-Dreaming/pipit#2（Support GPUI and Zed IDE）已于 2026-12-26T04:42:16Z 以 completed 关闭，留言指向本 Release 并写明 Zed Preview、其他 fork、GPUI 独立支持与 Remote/自定义目录不在本版范围。

### 正式发布资产（GitHub API 资产清单与 digest）

- Windows x64：
  - `Pipit-v0.7.0-windows-x64.zip`：12,389,102 bytes，SHA-256 `daf07fec0f7be81b5516c451e725e799d12d0d3c8678a677b48e1c4daef71074`
  - `pipit.exe`：17,401,344 bytes，SHA-256 `0f18ae44548091a11fdfbd1bf05d7b0398749c11ff344b909ca09d6f82c4d818`
  - `pipit-plugin-host.exe`：1,448,960 bytes，SHA-256 `417d3ba8e50a4aea13454cdb6d58141e4fd72e5ed1066b6e0446729145a23060`
  - `com.pipit.agent-sessions.pipitpkg`：2,501,172 bytes，SHA-256 `34a96777f4a6bf9e1db6575c85184f8e68a9f2ccd3892da163a2423e980e1c02`
  - `com.pipit.developer-tools.pipitpkg`：432,220 bytes，SHA-256 `6be8c9f309d9f2a495d7337bcf1ca6fb06cc3845936aa32fc2c131137564e067`
  - `com.pipit.ide-projects.pipitpkg`：2,685,818 bytes，SHA-256 `87bb6376f8d8d43375fc76f37857c631e4655580231d30e0b13e7ee52efa0abf`
  - `com.pipit.system-tools.pipitpkg`：467,140 bytes，SHA-256 `361c10741abf1471c7db51bf2fd97d1991647dce6d006ef071c70401f2cc6b7e`
  - `SHA256SUMS.txt`：663 bytes，SHA-256 `73233ed67921ebf47a281facc68bdf46aa1151c6e375ffc9da4e25f0fcd61d33`
- macOS Apple Silicon（实验性，ad hoc 临时签名、未公证）：
  - `Pipit-v0.7.0-macOS-arm64.zip`：16,336,022 bytes，SHA-256 `9ae07503547294e994bf84fc62ca7949f0b6b0f1c688731c945bd3be6dabc197`
  - `SHA256SUMS-macOS-arm64.txt`：95 bytes，SHA-256 `94a5b554f6b2295d5184ee74b27c3965f5e8cba75112a9ed995b1bf21b40c66a`

### 验收边界

- 真实 Mac 上的 Zed/Sublime Text 数据读取、`zed` CLI 启动与窗口聚焦、GUI 人工交互仍未人工验收；macOS 构建/测试仅在 GitHub `macos-latest` arm64 clean runner 上实测通过（含 bundled SQLite 链接与 `tools/build-macos.sh`）；macOS 包仍为 ad hoc 临时签名、未公证，Windows 未代码签名。
- 未支持范围：Zed Preview、Cursor/Windsurf 等其他 fork、GPUI 独立支持、Remote/SSH/WSL/Dev Container 与自定义数据目录；Sublime session 私有布局为 best-effort。
- 本次收口 commit 仅更新 `docs/status.md` 与 `docs/decisions.md`，位于 `v0.7.0` tag 之后，不改变已发布 tag、Release 或资产。

## v0.7.0 发布准备（2026-12-26，tag 前阶段）

- 版本收口：`Cargo.toml` `[workspace.package] version` `0.6.2 → 0.7.0`，`Cargo.lock` 仅同步继承 workspace 版本的 15 个项目包条目（第三方依赖版本与校验和零变化）；`plugins/first-party/ide-projects/manifest.pipit` 版本 `0.3.0 → 0.4.0`（`host_api = ^2` 不变），`src/main.rs` 的 manifest 版本断言同步为 `0.4.0`。本机 `target/debug/pipit.exe --version` 输出 `pipit 0.7.0 (Slint 1.19.1)`。
- 发布范围：自 `v0.6.2` 以来合入 `main` 的 8 个实现提交（`5e70c97`、`645f47c`、`ac31b10`、`65d6641`、`0890040`、`a132807`、`1f34d75`、`de1e2c9`）与 `1b9ac37`（Zed/Sublime 按需 provider），以及文档/许可提交 `847f99a`、`68ff31c`，一并纳入 `v0.7.0`；决策记录为 ADR-0039 至 ADR-0045。
- 文档：新增 `docs/release-notes/v0.7.0.md`（`**Pipit {{TAG}}**` 开头、2026-12-26，包含 `Release package` 所需的全部 9 个且仅这 9 个校验占位符）；README 当前版本、下载资产名、IDE 插件 0.4.0 / 15 IDE / 6 scope / 15 动作与 ADR 指针更新到 v0.7.0；插件 README 更新到 0.4.0（Zed/Sublime 行为与限制、23 条权限、15 条动作、升级要求）；`docs/decisions.md` 新增 ADR-0045，ADR-0039–0044 状态更新为纳入 `v0.7.0` 发布准备；`THIRD_PARTY_NOTICES.md` 当前版本文字更新为 v0.7.0。
- 发布阻塞修复：`scripts/validate-first-party-plugins.sh`（macOS `tools/build-macos.sh` 调用的隔离验证）原先引用不存在的 `/Users/fixture/vscode-project` 等路径，在存在性过滤下会 smoke 得 0 结果；已在隔离 `$HOME` 下创建 `projects/vscode-project` 与 `IdeaProjects/fixture-idea`，用实际 `$HOME` 路径生成 VS Code `storage.json` 的 `file://` URI（与 `.ps1` 的修复一致）。
- `1b9ac37` 独立审查 PASS（无阻塞；报告 `review-issue7-report.md`）：23 条唯一精确 `filesystem_read`（≤24）、25 项 `process_spawn`、6 个 scope、15 条动作（≤16）、按 scope 选源与每来源 5 秒 TTL、500 探测/400 保留、Zed 固定只读 SQL 与 WAL 字节不变、Sublime 头 64 KiB + 尾 1 MiB 不读中段。
- 本机（Windows）`main` 发布准备工作区实测：`cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（**613 passed / 0 failed / 0 ignored**，33 组 test result；`pipit-plugin-ide-projects` 110）、`powershell -NoProfile -ExecutionPolicy Bypass -File scripts\validate-first-party-plugins.ps1`（`VALIDATED: 4 first-party packages packed, installed, queried, and uninstalled in isolation.`；IDE v0.4.0，6 scopes / 23 权限）与 `git diff --check` 均通过。本机重打包 IDE worker 2,700,288 bytes、包 2,706,810 bytes（≤6/8 MiB）；最终资产以 tag 工作流为准。
- 未验证边界：真实 Zed/ST4 数据与 CLI 启动/窗口聚焦、真实 macOS clean build/测试（含 bundled SQLite 链接）与 GUI 人工验收仍待 tag 上的 `Release package` 或真机确认；本阶段未 push、未创建 `v0.7.0` tag、未创建 GitHub Release。以上为 tag 前阶段状态；后续已由上方「v0.7.0 正式发布收口」取代（tag 与 Release 已发布，macOS clean runner 已实跑测试与打包验证，真实 Mac GUI 仍待人工验收）。

## 平台原生输入、单窗路由与本地记录修复（2026-12-25，已纳入 `v0.7.0`）

- 本轮从 `8451392` 起共 8 个实现提交（`5e70c97`、`645f47c`、`ac31b10`、`65d6641`、`0890040`、`a132807`、`1f34d75`、`de1e2c9`）；前 7 个与文档/许可提交 `847f99a` 已 push 至 `origin/main`，后续 `de1e2c9` 与本次文档收口仍仅本地；未 tag 或发布，版本号仍为 `0.6.2`。
- **平台原生物理热键：** Windows `Ctrl/Alt/Shift/Win` 与 macOS `Control/Option/Shift/Command` 独立建模，不互为别名或派生；显示、预设、canonical 值、Carbon/Win32 注册逐位一致。旧无标签值仅在当前平台迁移；冲突/注册/保存失败保留旧设置与旧 guard，不静默回退。录制改为平台原生瞬时捕获：Windows 线程作用域 `WH_KEYBOARD` hook，macOS 应用本地 `NSEvent` monitor；`Esc` 只取消，失焦/遮挡/关闭/离开 Settings/点击预设先释放捕获再继续（ADR-0039）。
- **单顶层窗口：** Settings 与 About 改为 `LauncherUi` 内嵌页，移除用户窗口所有 `always-on-top`。统一 `RouteState`/返回栈、`Esc` 逐级返回、搜索词保留与焦点清理；Settings/About 不自动隐藏，搜索框在其中隐藏禁用。路由退出（含作用域热键切回 Search）统一取消录制；性能计时仅在窗口可见且打开 Performance tab 时运行，全部隐藏/关闭路径停止；macOS 增加显式 AppKit 激活桥（ADR-0040）。
- **OpenCode 本地会话：** 仅在受信 `agent-sessions` native worker 中以固定 `rusqlite 0.44.0` + bundled SQLite 3.55.0 只读访问固定候选 `~/.local/share/opencode/opencode.db`，保留旧 JSON；manifest 仅精确授权 DB 文件与旧根。`ResolveReadPath` 由宿主复用 `filesystem_read`/canonical containment，只返回路径、不打开 DB；旧宿主经 `pipit.host.path_service` 探测后安全退回旧 JSON。WAL 已提交数据可读且不写/不 checkpoint；`session`/`session_v2` 按 ID/时间合并，最多 400 条、查询 1..50 且只按标题匹配（ADR-0041）。
- **IDE 最近项目：** POSIX 路径不再被错误小写折叠，Windows 盘符/UNC/反斜杠路径保留不区分大小写；新增 path-only `ResolveHome` 与权限根共用同一 canonical 宿主 HOME，旧宿主/失败回退本地。补齐 VS Code 系 `openedPathsList`/`backupWorkspaces`/`workspaceIdentifier`/`file://` 解码与畸形 URI 防护，以及 JetBrains `recentProjectDirectories.xml` 和多产品根；诊断只输出有界计数（ADR-0042）。
- **VS Code 状态库只读适配：** `com.pipit.ide-projects` 升至 `0.3.0`，manifest 精确授权 17 条唯一文件（6 条 `storage.json`、2 条 JetBrains 根、6 条平台 `User/globalStorage/state.vscdb`、3 条跨平台 shared `state.vscdb`）。`filesystem_read` 上限由 16 提为 24，协议解析、RPC 解码与 SDK native 初始化一致；16/17/24 接受、25 拒绝，wire 格式/权限语义不变。仅受信 IDE worker 复用 bundled `rusqlite 0.44.0`，通过既有 `ResolveReadPath` 后以只读/query_only、50ms `busy_timeout`、50ms 单库 progress 截止和 150ms 总预算查询固定 `ItemTable` key；value ≤256 KiB、entries ≤500，只取本地 `folderUri` 与 `.code-workspace`，忽略 `fileUri`/label 并排除 remote/畸形项。shared 有效（含空数组）为唯一历史源，缺失/无 key 才走 global，损坏/无效不复活旧 global；锁/损坏/超限/旧宿主安全降级，诊断仅计数（ADR-0044）。
- **搜索框视觉：** 新增 `SearchFieldSurface`，同一主题只用一层填充、一条 `1px` 边框和 `12px` 圆角，无渐变/高光/阴影/发光/第二焦点环；填充在 idle/hover/focus 恒定，只切中性 hover 边框与受控 accent 细线，图标/清除按钮保持中性。`render_preview -- search-field` 以真实窗口信号生成深/浅 × idle/hover/focus 六张 `720x490` 预览，图片被 `artifacts/` 忽略；未改 `UiThemePalette`/协议（ADR-0043）。
- **依赖与许可证：** `Cargo.lock` 中的 `rusqlite 0.44.0`、`libsqlite3-sys 0.41.0`（bundled SQLite 3.55.0）、`fallible-iterator 0.3.0`、`fallible-streaming-iterator 0.1.9`、`vcpkg 0.2.15` 仅由分别打包的 `pipit-plugin-agent-sessions` 与 `pipit-plugin-ide-projects` 各自链接；主进程/UI/SDK/broker/supervisor/`plugin-host` 不含它们。`THIRD_PARTY_NOTICES.md` 与 `LICENSES/` 已同步两处 native worker 的 MIT/公开领域声明。
- **验证：** `cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked` 通过；Windows 实测 **584 passed / 0 failed**（33 组；`pipit-ui` 46、`agent-sessions` 25、`ide-projects` 81、`protocol` 42、`sdk` 20）。真实 SQLite/WAL 只读、锁/50ms/150ms 预算、shared/global/legacy 状态机、17 条 manifest 初始化和真实临时 profile smoke 通过；四首方插件 pack/validate/install/smoke/uninstall 隔离验证通过。IDE worker 2,569,728 bytes、包 2,575,245 bytes（≤6/8 MiB，SHA-256 见 ADR-0044）。非 SQLite 部分 `aarch64-apple-darwin` 检查通过；六张搜索框预览已实际生成并目视核对，`git diff --check` 通过。
- **未验证边界：** 真实 Mac 上 Swift/NSEvent/Carbon、AppKit 激活、bundled SQLite 的 clean build/链接与 GUI 流程未执行；Windows 真实桌面 hook/单窗焦点/托盘/Alt+F4 未人工 E2E；真实活跃 OpenCode 写者并发、Insiders/VSCodium 实机 WAL 与并发访问未实测；自定义 `--user-data-dir`/`--shared-data-dir`/portable 路径明确不支持。Windows 上两个 bundled SQLite 插件到 `aarch64-apple-darwin` 均仅因缺 Apple C 编译器失败，不等同于 macOS 通过。

## 平台边界重构（已完成）

- 新增 `pipit-platform-api` 与 `pipit-platform`。启动器和 UI 已不再直接依赖 `pipit-platform-windows`；配置、数据、缓存及插件目录统一经平台路径服务解析。
- 平台入口增加运行期能力状态，热点键等动作在调用前检查当前适配器能力；Linux 适配器对未实现能力返回明确错误，不再复用 Windows 占位成功值。
- 已移除固定 Windows 主机三元组的仓库级工具链文件；Windows 发布作业显式选择 GNU 工具链，macOS/Linux 使用本机工具链。
- macOS 的 AppKit、Accessibility、Keychain、Carbon 热键与 LaunchAgent 实现已迁入 `pipit-platform-macos`，Swift 桥接也随 crate 迁移；Windows 适配器不再包含 macOS 源码或目标分支。
- `pipit-platform` 在 Windows 目标只引入 `pipit-platform-windows`，在 macOS 目标只引入 `pipit-platform-macos`；Linux 仍使用显式未实现适配器。启动器和 UI 无需因平台选择增加条件编译。
- 验证（Windows 主机）：`cargo fmt --all -- --check`、workspace Clippy、workspace 378 项测试、macOS `aarch64-apple-darwin` 目标检查与定向 Clippy 均通过；依赖树已确认两个目标不会同时引入对方的适配器。Swift 原生链接与真机运行由 macOS 打包工作流执行。

## macOS 全局热键适配与静默回退修复（2026-12-24，待真机验收）

- 背景：macOS 设置页热键曾显示 `Win`/`Ctrl` 文案，录制器把 `meta` 拼成 `Win+`；默认热键注册失败时启动/注册层会静默改试 `Ctrl+Alt+Space`，且失败原因未进入设置页，导致 `Command+Space` 等组合无法按预期设置或冲突后被改写（ADR-0037）。
- 协议与持久化：`HotkeySpec` 的 `win` 改为 `meta`；`parse` 接受 `Ctrl/Control`、`Alt/Option/Opt`、`Shift` 与 `Win/Windows/Super/Meta/Cmd/Command`，`canonical()` 固定输出 `Ctrl → Alt → Shift → Meta → Key`（`Command+Space` → `Meta+Space`）。`settings.conf` 的 `hotkey` 与 `scope_hotkey.*` 统一写 canonical token；旧 `Alt+Space`、`Ctrl+Alt+Space`、`Win+Space` 配置继续可读。删除 `HotkeySpec::label()` 与 `fallback_ctrl_alt_space()`。
- 平台显示、预设与错误：`pipit-platform-api`/`pipit-platform` 按平台统一生成显示名与预设；Windows 为 `Ctrl/Alt/Shift/Win` + `Alt+Space`/`Ctrl+Space`/`Ctrl+Alt+Space`/`Alt+Q`，macOS 为 `Control/Option/Shift/Command` + `Option+Space`/`Control+Option+Space`/`Option+Q`/`Control+Option+Q`（canonical 分别为 `Alt+Space`/`Ctrl+Alt+Space`/`Alt+Q`/`Ctrl+Alt+Q`）。`Command+Space` 与 `Control+Space` 不做默认预设但可录制/解析/尝试注册。注册 API 返回类型化 `HotkeyRegistrationError::{Conflict, Invalid, Backend(String)}`：Windows `1409` 与 Carbon `-9878` 映射 `Conflict`，无效修饰/按键映射 `Invalid`，其后端文案裁剪到 240 字符。macOS `Command+Space` 冲突提示说明其已被系统或其他应用占用（默认通常为 Spotlight），Pipit 不修改系统设置，并指引到「系统设置 → 键盘 → 键盘快捷键 → 聚焦」手动调整或改用 `Option+Space`/`Control+Option+Space`；不做占用预查询。
- 录制器与设置页：录制器输出中立 `Meta+`，保留修饰键单独按下不提交、Esc 取消；预设按钮由宿主快照提供 canonical spec 与平台标签，激活态按 canonical spec/平台标签比较；快照包含当前 canonical spec、是否已注册、状态文案、非阻塞警告/错误文案与预设列表，启动或重绑失败时设置页持续展示原因。
- 启动与事务式重绑：启动只尝试保存（或默认 `Alt+Space`）的精确热键，失败不写 `settings.conf`、不改内存/状态热键、不尝试 `Ctrl+Alt+Space` 或任何 fallback，`hotkey_guard` 保持空并记录可见错误；即时重绑在旧 guard 存活时注册新键，仅注册成功且 `settings.save()` 成功后才替换 guard/更新设置，注册或保存失败保留旧 guard 与旧 settings；新 spec 与当前已注册 guard 相同时幂等成功且不自我释放。作用域热键按 scope 保活独立 `GlobalHotkey` guard：设置/修改在旧 guard 与旧配置存活时仅注册新增/变更键，保存成功后才提交并释放旧 guard；清除先保存成功再释放旧 guard；跨作用域/主热键冲突、注册失败或保存失败均回滚整个编辑并保留全部旧 guard 与旧设置，反馈含 scope 与热键信息；同 spec 已生效时幂等不重注册不保存。插件/作用域重建路径保活未变更 guard，逐项失败输出可见警告（stderr/设置页反馈），不静默替换键位。
- 验证（Windows 主机 + 交叉检查）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（506 passed / 0 failed）、`cargo check --workspace --target aarch64-apple-darwin --all-targets --locked`、`cargo clippy -p pipit-ui -p pipit --target aarch64-apple-darwin --all-targets --locked -- -D warnings` 与 `git diff --check` 通过；测试覆盖别名/canonical、平台显示与预设、冲突码纯映射、主热键与作用域热键事务重绑/回滚/幂等、启动失败不 fallback、重建警告路径、录制器 `Meta` token、macOS 快照标签/预设与错误提示。
- 残余边界：真实 macOS 上的 Carbon 注册、Spotlight 冲突提示、设置页录制/预设交互与注册状态展示仍待 Mac 真机人工验收；实现阶段未修改 macOS 系统快捷键设置，未新增第三方依赖，未改插件协议/SDK/权限/模型/打包、版本号、发布说明、tag 或 Release；该修复已随 `v0.6.2` 正式发布（2026-12-24），正式工作流已成功完成 macOS runner 构建与测试，但真实 Mac GUI 人工验收仍未完成。

## 首方插件随应用打包与自动同步（2026-12-24，待真实 Mac/UI 验收）

- 固定发现路径与可信目录：`pipit-platform-api::paths::bundled_plugin_packages_dir(HostOs, exe)` 仅按当前可执行文件解析：Windows `<exe 目录>\plugin-packages`；macOS 仅 `.../<名称>.app/Contents/MacOS/<exe>` → `.../<名称>.app/Contents/Resources/plugin-packages`，裸 `target/release/pipit`、`dist/pipit` 返回 `None`。目录缺失按空结果；只检查最多 8 个直接条目，仅接受普通文件、非符号链接、`.pipitpkg`、文件名 stem 与包 ID 一致且 ID 属于四个固定首方 ID、通过 archive/manifest/当前 `NativeTarget` 校验的包；未知/坏包/文件名不符/重复 ID/错误目标/符号链接或非普通文件全部跳过并记入报告且绝不删除（ADR-0038）。
- `bundled` 身份与 UI：`InstalledPlugin.bundled` 只由当前应用随附目录中通过校验的首方 ID 集合计算（非持久化，不依赖清单作者）；用户目录已有更高版本仍为 bundled，裸 exe 下所有插件 `bundled=false`。`SettingsInstalledPluginItem`/`SettingsInstalledPluginRow`/Slint 行同步 `bundled`；插件中心显示“随附首方”徽标与详情说明，不显示卸载按钮；宿主 GUI handler 与 CLI 卸载均拒绝 bundled（返回可见错误且不删除包/worker/state/设置/数据），普通用户插件与裸 exe 卸载保持原语义。启动同步失败的 `bundled_warning` 通过 `SettingsSnapshot` 在插件中心非阻塞显示；CLI 同步警告写 stderr 后继续。
- 同步与状态规则：GUI 正常启动在 `load_installed()`/catalog/plugin runtime 之前同步一次；CLI `list/smoke/enable/disable/install/uninstall` 动作前同步，`validate/pack/init` 不同步。无同 ID 或既有文件无法解析时安装随附包；已有有效版本低于随附版本升级；版本相等保留现有字节；已有更高版本保留；版本号用数值点分比较（`0.10.0 > 0.9.0`），无法识别时保守保留现有有效包。`state.conf` disabled 集合在安装/升级/显式安装中保留（仅显式 `enable` 清除），新装默认 enabled。
- 原子替换与 worker：`materialize_native_worker_in` 不再提前删除旧 worker；同步/显式安装先物化新 worker，再写同目录临时包文件并 `sync_all`，通过平台原子替换（Windows `ReplaceFileW`/`MoveFileExW`，macOS 同目录 `rename`）提交目标，成功后才清理该 ID 旧 worker；失败清理新临时/新 worker 并保留旧包/旧 worker，单包失败不影响其他包。加载/同步阶段按当前包引用摘要回收该 ID 孤儿 worker（不影响其他 ID）。`install_package_file_in` 替换同 ID 包时保留 disabled 状态。
- CLI：`plugin list` 保留原列顺序并在末列追加 `source=bundled|user`，空列表输出 `No plugins installed.`；`plugin smoke` 仅允许已启用插件；`plugin uninstall <id>` 对可信随附 ID 返回非零错误且不删除；`plugin install <PATH>` 对可信随附 ID 仅接受严格高于当前已安装版本，低于/等于/无法比较返回非零错误，更新保留 disabled；普通用户插件安装/重复安装继续保留 disabled。
- 打包/安装/工作流：`scripts/validate-first-party-plugins.ps1` 新增 `-PackOnly`（共享首方列表与 pack 逻辑，并校验 `plugin list` 裸 exe 的 `source=user`）；`tools/install.ps1` 默认经 `-PackOnly` 产出四包并复制到安装目录 `plugin-packages/`（隔离 `APPDATA` 下自动创建开始菜单目录），`-SkipBuild` 缺 release exe 或四个 `.pipitpkg` 时明确报错。`tools/build-macos.sh` 在签名验证后确认 `.app/Contents/Resources/plugin-packages/` 四包；`release.yml` 与 `macos-package.yml` 新增空 profile 首次 `plugin list`（不执行 install）、disable 持久化、Windows 隔离 `install.ps1 -SkipBuild` 四包布局/安装目录首启同步、macOS `.app` 资源路径与裸 `dist/pipit` 不加载随附包的验证步骤。
- 验证（Windows 主机）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（518 passed / 0 failed）、`cargo check --workspace --target aarch64-apple-darwin --all-targets --locked`、`cargo clippy -p pipit-ui -p pipit --target aarch64-apple-darwin --all-targets --locked -- -D warnings` 与 `git diff --check` 通过。本机 `scripts/validate-first-party-plugins.ps1 -PackOnly` 成功产出四个首方包；完整 `scripts/validate-first-party-plugins.ps1` 在隔离环境中通过 pack/validate/install/list(`source=user`)/smoke/uninstall，并输出 `VALIDATED: 4 first-party packages packed, installed, queried, and uninstalled in isolation.`。`cargo build --release --locked -p pipit -p pipit-plugin-host` 通过后，以隔离 `LOCALAPPDATA`/`APPDATA` 运行 `tools/install.ps1 -SkipBuild -NoLaunch -NoStartWithWindows`：安装目录 `plugin-packages/` 含四个 `.pipitpkg`，安装的 `pipit.exe plugin list` 首次自动同步四项 `enabled`/`source=bundled`；`plugin disable com.pipit.agent-sessions` 后再次 list 仍为 disabled/source=bundled；`plugin uninstall` 该 bundled 插件退出码 1 且文件保留；裸 `target\release\pipit.exe` 在空隔离 profile 下输出 `No plugins installed.` 且不出现 `source=bundled`。
- 残余边界：真实 macOS 上的 `.app` 首启同步、`Contents/Resources/plugin-packages` 资源布局、插件中心随附徽标/隐藏卸载按钮/失败警告视觉与交互仍待 Mac 真机人工验收；实现阶段未修改 `.pipitpkg` 格式、插件 SDK/RPC/权限/沙箱/worker 协议、版本号、发布说明、tag/Release 或远程；Windows/macOS clean runner 上的首方包打包/隔离验证、首次同步与停用持久化验证，Windows clean runner 的 `install.ps1` 安装器布局验证，以及 macOS clean runner 的 `.app/Contents/Resources/plugin-packages` 资源布局验证已由最终 `v0.6.2` 工作流实际执行通过，但 CI 实跑不等同于真实 Mac GUI 人工验收；该变更已随 `v0.6.2` 正式发布（2026-12-24）。

## macOS 弹窗透明修复（2026-12-24，待真机验收）

- 修复 macOS 弹窗外层黑色背景/黑色描边：根因是软件渲染器的 `softbuffer 0.4.8` CoreGraphics 呈现丢弃 alpha，使透明边距与半透明阴影变成不透明黑块。macOS 现改用 Slint Skia/WGPU 渲染器，保留透明、无边框和关闭原生阴影的 winit 属性钩子；Windows 继续使用软件渲染器，插件协议、SDK、权限、Worker 与宿主通信均未改动（ADR-0036）。
- 依赖按目标隔离：`crates/ui` 与 `apps/launcher` 在 macOS 启用 `renderer-skia`、其他平台启用 `renderer-software`；`render_preview` 的软件渲染器只在 dev-dependency 中启用，macOS normal/release 依赖树仅含 Skia。`Cargo.lock` 仅新增 Skia 解析所需的 `gbm 0.18.0`、`gbm-sys 0.4.0` 及依赖边，无既有版本升级。
- 验证（Windows 主机）：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked`（482 passed / 0 failed）、`cargo check --workspace --target aarch64-apple-darwin --all-targets --locked`、`cargo clippy -p pipit-ui --target aarch64-apple-darwin --all-targets --locked -- -D warnings` 及 `git diff --check` 通过；特性树确认 Windows 仅 `renderer-software`、macOS normal/release 仅 `renderer-skia`。
- 残余验收：真实 Mac 上的透明合成、圆角/阴影、窗口焦点与拖拽、输入法和插件声明式页面视觉尚未人工验证；macOS Skia 包体/构建耗时、ad hoc 打包与 `macos-package.yml` 全流程已随 `v0.6.1` 正式工作流在 macOS runner 执行，但真实 Mac GUI 人工验收仍未完成。未修改 `v0.6.0` 已发布资产；该修复已随 `v0.6.1` 正式发布（2026-12-24）。

## 原生插件多目标协议（已完成）

- `runtime = native` 包改用 `native/<target-triple>/plugin[.exe]`，同一包最多携带 8 个原生目标；宿主按自身 Rust target 自动选择。旧根目录 `plugin.exe` 继续作为 Windows x86-64 legacy 包兼容。
- 归档按目标平台校验 PE、Mach-O 或 ELF 文件头；macOS 与 Linux 在释放 worker 后设置可执行权限。macOS 安装入口不再无条件拒绝原生插件，四个第一方插件业务源码无需修改。
- 验证（Windows 主机）：`cargo test --workspace`（378 项）、workspace Clippy、macOS `aarch64-apple-darwin` 的协议、启动器及四个第一方插件定向检查、Linux `x86_64-unknown-linux-gnu` 平台测试编译通过。真实 Mach-O worker 的构建、打包和运行由 macOS 打包工作流执行；产物仍为临时签名，未公证。

## 双平台打包与 CI（已接入）

- `tools/build-macos.sh` 同时构建启动器、WASM 宿主和四个第一方原生插件，按 `native/<target-triple>/` 打包 `.pipitpkg`，在隔离 profile 中安装并查询，再把插件包、文档和校验和装入 macOS ZIP 与 `Pipit.app/Contents/Resources`。
- `.github/workflows/macos-package.yml` 在 `macos-latest` 的 arm64 runner 上执行格式、Clippy、全量测试和上述打包验证，并上传 zip、`.app`、独立二进制、插件包、`SHA256SUMS.txt` 与 `SHA256SUMS-macOS-arm64.txt` 作为 Actions artifact；它仍支持手动触发，同时可被 `release.yml` 作为复用工作流调用。`Release package` 在 `v*` tag 上同时构建 Windows x64 与 macOS arm64，由单一 `publish-release` job 在双平台资产齐全后按 draft → 上传/校验 → 发布的顺序创建或更新同一 GitHub Release；macOS 发布资产为 ZIP 与不重名的校验清单，Windows 既有资产名与 `SHA256SUMS.txt` 保持兼容。
- IDE 项目插件同时支持 Windows 与 macOS 的 VS Code/VSCodium/JetBrains 最近项目路径、POSIX 项目路径和 macOS 应用名称；旧 Windows 包与行为保持兼容。

更新时间：2026-12-26（v0.7.0 正式发布）

## 当前阶段

**当前版本 0.7.0（发布日期：2026-12-26；Windows 11 x64 一等支持 + macOS Apple Silicon 实验性支持；已发布 tag `v0.7.0` 与 GitHub Release）。**

`Cargo.toml` 与 `Cargo.lock` 的 workspace 包版本均为 `0.7.0`，`com.pipit.ide-projects` 为 `0.4.0`；版本说明见 `docs/release-notes/v0.7.0.md`，插件与升级契约见 ADR-0035，macOS Skia 渲染器隔离见 ADR-0036，热键平台语义与事务注册见 ADR-0037，首方插件随附发现/同步见 ADR-0038；`v0.6.2` 之后合入 `main` 的平台原生输入、单窗生命周期、本地记录、搜索框与 Zed/Sublime 按需 IDE 扩展见 ADR-0039 至 ADR-0045。

```text
%LOCALAPPDATA%\Programs\Pipit\pipit.exe
```

登录后由当前用户开机自启项（Windows `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`，参数 `--hidden`）在托盘常驻；按 Windows `Alt + Space`（macOS 默认 `Option + Space`）显示或隐藏。

## v0.6.2 正式发布收口（2026-12-24）

### 发布与工作流

- 最终 tag `v0.6.2`（annotated tag object `e8999470d2f31159adde0f50de7ea40df07ea780`）指向 commit `ab1fa141387e2ff75afa713c27c8e1499836db23`；`main` 与 `origin/main` 也指向 `ab1fa14`。
- 首次 tag 指向 `d842ee16baa1daede6e76662a1ec63231a1a949f` 时，`Release package` run `51561862894` 的 Windows x64 成功，但 macOS arm64 在 `cargo test --workspace --locked` 的 `paths::tests::bundled_plugins_are_resolved_only_from_the_host_executable_layout` 失败（Windows 反斜杠字面量在 Unix `Path` 下无效），`publish-release` 被跳过，未创建 `v0.6.2` Release。
- 测试修复 commit `ab1fa141387e2ff75afa713c27c8e1499836db23` 经独立审查 PASS（仅 `crates/platform-api/src/paths.rs` 测试模块 `#[cfg(windows)]` + 注释），合并 `main` 后将 `v0.6.2` 标签重打到该修复提交，触发最终工作流。
- 最终正式工作流 `Release package` run `51565517701`（https://github.com/Floating-Dreaming/pipit/actions/runs/51565517701），最终 `attempt=3`，结论 success，`event=push`，`head_sha=ab1fa14`：`windows-x64` 成功（attempt 1 保留，20m32s）；`macos-arm64 / macos-arm64` 最终 attempt 3 成功（12m36s；attempt 1/2 均因 GitHub 在分配 runner 前排队 15 分钟后取消，工作流队列重跑后取得 runner 成功）；`publish-release` 成功（16s）。
- Windows clean runner `cargo test --workspace --locked` 518 passed / 0 failed（job `159390843134`）；macOS clean runner 同为 `cargo test --workspace --locked` 508 passed / 0 failed（job `159390839074`，平台门控测试数差异）；两平台均 0 failed（33 组 `test result: ok`），macOS 的 `paths::tests::bundled_plugins_are_resolved_only_from_the_host_executable_layout` 实测通过。
- 两个平台 clean runner 实际执行了格式/Clippy、release 构建、首方插件打包/隔离验证与新增的首启/停用持久化验证；Windows clean runner 执行 `install.ps1` 安装器布局验证，macOS clean runner 执行 `tools/build-macos.sh` 与 `.app/Contents/Resources/plugin-packages` 资源布局验证。
- GitHub Release：https://github.com/Floating-Dreaming/pipit/releases/tag/v0.6.2，`name` 为 `Pipit v0.6.2`，`publishedAt` 为 `2026-12-24T11:16:45Z`；正式版本、非草稿、非 prerelease，10 个资产齐全，发布正文无 `{{...}}` 占位符。

### 正式发布资产（已下载复核）

- Windows x64：
  - `Pipit-v0.6.2-windows-x64.zip`：10,124,615 bytes，SHA-256 `32be607166180948d65e538fb84aefdb376cfae2a5b265c3809e555450760a93`
  - `pipit.exe`：17,391,104 bytes，SHA-256 `19e2bbd1f511af8f4aea06511362152abba554fd37923de1ffbf61e434c83020`
  - `pipit-plugin-host.exe`：1,448,960 bytes，SHA-256 `a9f4d89f449fad97c9d878f1fc3a0dcb49ccdc17550776084edc0ec70d816149`
  - `com.pipit.agent-sessions.pipitpkg`：501,775 bytes，SHA-256 `6e369e4c628990a0a6ee636ace20ca9eab32e2815d4e4f76b8c29698a7a58686`
  - `com.pipit.developer-tools.pipitpkg`：432,220 bytes，SHA-256 `3a5fafb5cd7b6a21db06f545a5318941c73f12bed5c7e6fb667286098626db30`
  - `com.pipit.ide-projects.pipitpkg`：552,816 bytes，SHA-256 `80278923ca1eb1d54f1f5a70c0cf30999a9fb96b4de407422583375d2f119f80`
  - `com.pipit.system-tools.pipitpkg`：467,140 bytes，SHA-256 `41df36e5f0497391fa6d60f297be09e0d8f9ab5ff92d91db37093e961bf31c7d`
  - `SHA256SUMS.txt`：663 bytes，SHA-256 `0dc5746ca56da3a3b73d1b957aac1536dc331acbadddba714bc4406157588a8e`
- macOS Apple Silicon（实验性，ad hoc 临时签名、未公证）：
  - `Pipit-v0.6.2-macOS-arm64.zip`：12,563,123 bytes，SHA-256 `05d6bf017b9e4a0d9e05fc84830d1143ee1a16c21078c7ebf25e888a28bc3edd`
  - `SHA256SUMS-macOS-arm64.txt`：95 bytes，SHA-256 `abd296242acf51962198ed35a1a69c4ae58b575ed152042554a1eccbd383a197`

### 下载后复核与验收边界

- GitHub 资产 size/digest 与实际下载一致；Windows `SHA256SUMS.txt` 7 项与 macOS 校验清单 1 项全部匹配；10 个资产名称与数量同 Release 一致。
- Windows ZIP 含 15 个文件条目，内部 `pipit.exe`、`pipit-plugin-host.exe` 与四个 `.pipitpkg` 的哈希分别与独立资产一致。macOS ZIP 含 31 个文件条目，两个 Mach-O arm64 二进制（magic `cf fa ed fe`），`Info.plist` 版本 `0.6.2`，`Pipit.app/Contents/Resources/plugin-packages/` 与顶层 `plugin-packages/` 四包一一同哈希，签名元数据 `CodeResources` 与文档/许可证齐全。
- 正式 `pipit.exe --version` 输出 `pipit 0.6.2 (Slint 1.19.1)`。
- 正式 Windows ZIP 解压目录在隔离 `LOCALAPPDATA`/`APPDATA` 下首次 `plugin list` 自动同步四项 `enabled`/`source=bundled`；`plugin disable com.pipit.agent-sessions` 后再次 list 保持 `disabled`/`source=bundled` 且其余三项 enabled；bundled `plugin uninstall` 退出码 1 且包/状态保留；仅复制两个 exe 的裸目录在新 profile 下输出 `No plugins installed.` 且无 `source=bundled`。
- 真实 Mac 上的 Carbon 注册/Spotlight 冲突提示/设置页录制与预设交互、`.app` 首启同步与插件中心“随附首方”徽标/隐藏卸载/警告视觉与交互仍未人工验收；macOS 包仍为 ad hoc 临时签名、未公证；Windows 未代码签名；原生 worker 仍是受信本地代码而非安全沙箱。CI 已实跑检查与 clean runner 验证不等同于真实 Mac GUI 人工验收。

## v0.6.2 发布准备（2026-12-24，tag 前阶段）

### 版本、文档与范围

- `Cargo.toml` 的 `[workspace.package] version` 从 `0.6.1` 升至 `0.6.2`；`Cargo.lock` 仅同步继承 workspace 版本的 15 个项目包条目（`0.6.1` → `0.6.2`），第三方依赖版本与校验和零变化。`THIRD_PARTY_NOTICES.md` 当前版本文字更新为 v0.6.2，许可与归属正文保持不变。
- README 当前版本、Windows/macOS 当前下载资产名（`Pipit-v0.6.2-windows-x64.zip`、`Pipit-v0.6.2-macOS-arm64.zip`）、源码构建与发布标签说明更新到 v0.6.2，ADR 指针更新为最新到 ADR-0038；保留 v0.6.0/V4 历史语义与既有功能说明。
- 新增 `docs/release-notes/v0.6.2.md`：首行为 `**Pipit {{TAG}}**` 并标注 2026-12-24，包含 `Release package` 所需的全部 9 个且仅这 9 个校验占位符；未修改已发布的 `v0.6.1.md`、`v0.6.0.md` 与 v0.5.x 说明。
- `docs/decisions.md` 的 ADR-0037 与 ADR-0038 状态更新为已纳入 `v0.6.2` 发布准备，保留真实 macOS 人工验收与 Windows 干净 runner CI 验证待完成等边界；ADR-0036 及更早 ADR 未改。
- 本版包含两项已合入 `main` `b794f59` 的变更：macOS 全局热键平台语义/`Command+Space` 可解析与冲突提示/移除静默回退（含作用域热键事务化，ADR-0037）；四个首方插件随应用打包、启动/CLI 前自动同步、可信 `bundled` 身份、插件中心徽标与卸载限制、安装器及双平台工作流首启验证（ADR-0038）。插件包清单/协议、SDK、权限、Worker 与 `com.pipit.*` 首方插件版本未变（`agent-sessions` 0.2.1、`developer-tools` 0.1.0、`ide-projects` 0.2.0、`system-tools` 0.1.0）。

### 已验证事实

- PM 在 `main` `b794f59` 上实测通过：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（518 passed / 0 failed，33 组 test result）、`cargo check --workspace --target aarch64-apple-darwin --all-targets --locked`、`cargo clippy -p pipit-ui -p pipit --target aarch64-apple-darwin --all-targets --locked -- -D warnings`、`cargo build --release --locked -p pipit -p pipit-plugin-host`；`scripts/validate-first-party-plugins.ps1` 完整隔离验证通过（`VALIDATED: 4 first-party packages packed, installed, queried, and uninstalled in isolation.`）。
- 隔离烟测覆盖：裸 exe 无 bundled（`No plugins installed.` 且无 `source=bundled`）；`dist`/ZIP 布局首次 `plugin list`（未执行手工 install）自动同步四项 `enabled`/`source=bundled`；`plugin disable` 后再次 list/同步保持 `disabled`/`source=bundled` 且其他项 enabled；bundled `plugin uninstall` 退出码 1 且包/状态保留；`tools/install.ps1 -SkipBuild -NoLaunch -NoStartWithWindows` 隔离安装后 `plugin-packages/` 四包齐全且安装目录 `pipit.exe plugin list` 首次同步四项 `enabled`/`source=bundled`。
- 本轮 `release/v0.6.2` 发布准备门禁：`cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（518 passed / 0 failed）与 `git diff --check` 通过。
- Tag 前阶段仅完成本地发布准备 commit（当时未 push、未创建 `v0.6.2` tag、未触发双平台构建工作流或创建/更新 GitHub Release）；后续 `v0.6.2` tag 已触发 `Release package` 并完成正式发布，见上方「v0.6.2 正式发布收口（2026-12-24）」。

### 验收边界

- 真实 macOS 上的 Carbon 热键注册、Spotlight 冲突提示、设置页录制/预设/注册状态交互、`.app/Contents/Resources/plugin-packages` 首次同步、插件中心“随附首方”徽标/隐藏卸载按钮/同步警告的视觉与交互仍属发布后待人工验收项；macOS 包仍为 ad hoc 临时签名、未公证。
- Windows/macOS GitHub Actions 新增的首次同步/停用持久化验证，Windows clean runner 的安装器布局验证与 macOS clean runner 的 `.app` 资源布局验证已在最终 `v0.6.2` 正式 run 的干净 runner 上执行通过；Windows 未代码签名，原生插件仍是受信本地代码而非安全沙箱。
- Tag 前阶段的未 push/未 tag/未 Release 状态已被后续正式发布取代；上方正式收口记录最终 tag、Release、资产与复核结果，本段作为历史保留。

## v0.6.1 正式发布收口（2026-12-24）

### 发布与工作流

- `v0.6.1` tag 指向 `aeb69a80909e94b1254c9a6cb69e49089765b58f`。
- 正式工作流 `Release package` run `51508548795`（https://github.com/Floating-Dreaming/pipit/actions/runs/51508548795）完成：`windows-x64` 成功（12m29s）、`macos-arm64 / macos-arm64` 成功（8m48s）、`publish-release` 成功（16s）。
- GitHub Release：https://github.com/Floating-Dreaming/pipit/releases/tag/v0.6.1，`publishedAt` 为 `2026-12-24T04:37:14Z`；正式版本、非草稿、非 prerelease，10 个资产齐全，发布正文无 `{{...}}` 占位符。

### 正式发布资产（已下载复核）

- Windows x64：
  - `Pipit-v0.6.1-windows-x64.zip`：10,077,545 bytes，SHA-256 `c51d24741fdfc2ca174da9ebbbeb89366fdfe6a719b05fd81f962fe100733c4b`
  - `pipit.exe`：17,277,440 bytes，SHA-256 `5c4d14cf273a6d717eca3de5b70b6c4ba27b68e32dda596a666d6d77c8166255`
  - `pipit-plugin-host.exe`：1,448,960 bytes，SHA-256 `ed0c2d6f146b778d9a4b9d571914a432399909efc7866d9c3015f21c155ad5ec`
  - `com.pipit.agent-sessions.pipitpkg`：501,775 bytes，SHA-256 `9b6be102cb9811f9a8a6b37e9350e11fadff9306d9d50e5cfb8d53d80fce5a56`
  - `com.pipit.developer-tools.pipitpkg`：431,708 bytes，SHA-256 `6b0a0d7430d5f76193d000fe99b3950a1e7645afa6545f6be6f78ef0d98cf4a9`
  - `com.pipit.ide-projects.pipitpkg`：552,816 bytes，SHA-256 `4fe2b09ebc0257d89d7fb773300f8b5ce0e2bc3da807199354aeda1bd5b837d5`
  - `com.pipit.system-tools.pipitpkg`：467,140 bytes，SHA-256 `521472e7ce001f8ebdf2457f8bf29a0bd89704c36fbe0f2648aad64d150302cf`
  - `SHA256SUMS.txt`：663 bytes，SHA-256 `8a3c8cb3e29f6eb53b8e7f5d64252a63dc8d423bff0e2d505df978f160baaa51`
- macOS Apple Silicon（实验性，ad hoc 临时签名、未公证）：
  - `Pipit-v0.6.1-macOS-arm64.zip`：12,515,466 bytes，SHA-256 `316da93a1bb07ca94eeeab2ccd4c378572dc9f59681e2aea7a6e220cc0dbaebf`
  - `SHA256SUMS-macOS-arm64.txt`：95 bytes，SHA-256 `6226cc3d5b895333ffd35d4643479ef599b9497c3d2d525597766e38c0484dbe`

### 下载后复核与验收边界

- Windows `SHA256SUMS.txt` 7 项全部匹配；macOS 校验清单与正式 ZIP 匹配。
- Windows ZIP 含 15 个文件条目，包内 `pipit.exe`、`pipit-plugin-host.exe` 与四个插件包哈希同外层资产一致。macOS ZIP 含 31 个文件条目，`Pipit.app`、两个 Mach-O、四个插件包、文档和许可证齐全。
- 正式 `pipit.exe --version` 输出 `pipit 0.6.1 (Slint 1.19.1)`；正式 Windows 资产在隔离 profile 完成 UI benchmark（`package_version=0.6.1`、`renderer=software`、退出码 0）及四个插件 validate/install/list/代表性 smoke/uninstall（17 条命令全部退出码 0）。
- 真实 Mac 上的弹窗透明合成、圆角/阴影、窗口焦点/拖拽、中文输入法与声明式页面视觉仍未人工验收；macOS 包仍为 ad hoc 临时签名、未公证。CI 成功不等同于真实 Mac GUI 人工验收。

## v0.6.1 发布准备（2026-12-24，tag 前阶段）

### 版本与范围

- 工作区包版本从 `0.6.0` 升至 `0.6.1`：`Cargo.toml` 的 `[workspace.package] version = "0.6.1"`，`Cargo.lock` 仅同步 15 个继承 workspace 版本的包条目，第三方依赖版本未变化。`THIRD_PARTY_NOTICES.md` 当前版本文字更新为 v0.6.1，第三方许可与归属正文保持不变。
- macOS 的 `pipit-ui`/launcher 使用 Slint Skia/WGPU 渲染器（`renderer-skia` / `"skia"`），修复软件渲染器 CoreGraphics 呈现丢弃 alpha 导致的弹窗透明黑底与黑色描边；Windows 与其他非 macOS 目标继续使用 `renderer-software` / `"software"`。`render_preview` 的软件渲染器只在 `pipit-ui` dev-dependency 中启用于 examples/tests，不进入 macOS normal/release 依赖树。
- 插件、协议、SDK、权限、Worker、热键与宿主通信路径均未改动：首方插件包保持 `com.pipit.agent-sessions` 0.2.1、`com.pipit.developer-tools` 0.1.0、`com.pipit.ide-projects` 0.2.0、`com.pipit.system-tools` 0.1.0；V4 上下文动作与 settings 行为不变。
- 新增 `docs/release-notes/v0.6.1.md`：首行为 `**Pipit {{TAG}}**` 并标注 2026-12-24，包含 `Release package` 所需的全部 9 个且仅这 9 个校验占位符；未修改已发布的 `v0.6.0.md` 与 v0.5.x 说明。

### Windows 本机真实启动/UI 基准烟测与首方插件包验证

- 已完成 Windows 本机真实启动/UI 基准烟测（隔离 profile 启动基于 `b0a0a0c` 的本地候选 `dist\pipit.exe`；`run-info.txt` 记录 `package_version=0.6.0`、`renderer=software`、`backend=winit`、`target_os=windows`、`target_arch=x86_64`、`items=10`、`target_samples=10`、`idle_ms=500`）：`visible_warm` 私有工作集 7,352,320 bytes（约 7.01 MiB）、工作集 29,057,024 bytes（约 27.71 MiB）；10 次查询从注入到模型提交 45–263 µs；`visible_event_loop_probe` 131,193 µs（约 131 ms）。该烟测在版本号升至 0.6.1 之前对同一提交的二进制执行。
- 四个首方插件包在隔离 profile 中完成 pack、validate、install、smoke 查询与 uninstall：`com.pipit.agent-sessions` 0.2.1、`com.pipit.developer-tools` 0.1.0、`com.pipit.ide-projects` 0.2.0、`com.pipit.system-tools` 0.1.0（脚本结论 `VALIDATED: 4 first-party packages packed, installed, queried, and uninstalled in isolation.`）。
- 本轮发布准备门禁：`cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked`（482 passed / 0 failed）与 `git diff --check` 通过。
- Tag 前阶段仅完成本地发布准备 commit（当时未 push、未创建 tag、未创建或更新 GitHub Release）；后续 `v0.6.1` tag 已成功触发 `Release package` 并完成正式发布，见上方「v0.6.1 正式发布收口（2026-12-24）」。真实 Mac 上的弹窗透明合成、圆角/阴影、窗口焦点/拖拽、输入法与声明式页面视觉仍属发布后人工验收项；macOS 包仍为 ad hoc 临时签名、未公证，正式工作流已成功完成 macOS runner 构建与打包，但真实 Mac GUI 人工验收仍未完成。

## v0.6.0 发布收口（2026-12-23）

### 版本与资产

- 工作区包版本从 `0.5.1` 升至 `0.6.0`：`Cargo.toml` 的 `[workspace.package] version = "0.6.0"`，`Cargo.lock` 仅同步 15 个继承 workspace 版本的包条目，第三方依赖版本未变化。`THIRD_PARTY_NOTICES.md` 当前版本文字更新为 v0.6.0，第三方许可与归属正文保持不变。
- Windows 11 x64 资产名示例：`Pipit-v0.6.0-windows-x64.zip`、`pipit.exe`、`pipit-plugin-host.exe`、`com.pipit.agent-sessions.pipitpkg`、`com.pipit.developer-tools.pipitpkg`、`com.pipit.ide-projects.pipitpkg`（插件版本 0.2.0）、`com.pipit.system-tools.pipitpkg` 与 `SHA256SUMS.txt`。
- macOS Apple Silicon 实验性资产名示例：`Pipit-v0.6.0-macOS-arm64.zip` 与 `SHA256SUMS-macOS-arm64.txt`；签名仍为 ad hoc 临时签名，未经 Developer ID 签名或 Apple 公证。
- 新增 `docs/release-notes/v0.6.0.md`：首行为 `**Pipit {{TAG}}**` 并标注 2026-12-23，包含 `Release package` 所需的全部 9 个校验占位符，未修改已发布的 `v0.5.0.md` 与 `v0.5.1.md`。

### 主要能力与契约

- 插件清单 V4：`PIPIT-PLUGIN-V4`、`host_api = ^2`（可选元数据）；解析器兼容 V1–V3。`[context_action.<id>]` 只允许 `runtime = native` 或 `wasm`（`declarative` 拒绝），每插件最多 16 个，ID 唯一；`targets` 为 `file`/`folder` 非空子集，`platforms` 省略默认 `windows, macos`，`priority` 省略默认 50、取值 0–100；静态声明不会启动 worker，也不授予新权限。V1–V3 清单出现 `context_action` 节会被拒绝并提示需要 V4 头。
- `ContextActionArgument` 固定 JSON schema 版本 1：`schema_version`、`action_id`、`target {kind, path}`、`selection {item_key, source}`，整段上限 8192 字节；`pipit_plugin_sdk::context::ContextActionArgument::encode_json` 输出顺序稳定的紧凑 JSON，`decode_json` 严格拒绝缺失、未知、重复、类型错误、尾随内容/逗号与超限值。协议字段 `target.path` 上限 4096 字节，宿主实际目标路径上限 2048 字节。
- 宿主文件/文件夹上下文动作：只给受信宿主文件/文件夹结果目标，插件结果/应用/URL/命令/窗口/进程不附带目标；打开动作面板时才从启用的 native/wasm 插件收集静态动作，按目标/平台过滤；同一目标按 `priority DESC, plugin_id ASC, action_id ASC` 排序，最多 24 项。面板固定顺序为宿主动作 → 插件上下文动作 → 结果辅助动作。
- 动作分页与滚动：总数 ≤9 时单页全部显示；>9 时每页 8 个实际动作并追加“更多操作（N）…”“返回”导航项；弹层保持原窗口内受限高度与固定标题，列表区间可滚轮/拖拽滚动并在溢出时显示滚动指示，键盘选中项自动滚入可见区域。
- 执行前快照重验：重新核对当前选中结果键、完整宿主目标、平台、命令、动作 targets/platforms、插件存在/启用/运行时/版本/名称/权限、动作 ID 与完整声明；任一变化都拒绝执行、不调用 worker，并显示固定提示“目标或插件已变化，请重试”。通过后才把固定 JSON 传入 `ActionRequest.argument`。
- `com.pipit.ide-projects` 0.2.0：数据驱动 provider 表覆盖 VS Code、VS Code Insiders、VSCodium 与 IntelliJ IDEA、PyCharm、WebStorm、GoLand、CLion、Rider、RustRover、PhpStorm、DataGrip、RubyMine 共 13 个 IDE；提供 `ide-projects`、`vscode`、`idea`、`jetbrains` 4 个 scope 与 13 个静态文件夹动作（`open_vscode` / `open_idea` priority 90，其余 70；全部 `command = open_from_context`、`targets = folder`、`platforms = windows, macos`）。
- IDE 行为：读取 VS Code `storage.json` 与 JetBrains `recentProjects.xml` / `recentProjectDirectories.xml`，不做全盘扫描；Remote / SSH / WSL / Dev Container 工作区不参与本地最近项目匹配。优先聚焦同 provider 唯一最高分可见窗口；无匹配、标题并列、聚焦失败或远端标题标记时回退结构化 CLI 单路径 argv。`vscode_program=auto` 默认各产品自身命令，显式 `code`/`code-insiders`/`codium` 覆盖整个 VS Code 系列；`idea_program` 只影响 IntelliJ IDEA。失败错误包含 provider 与尝试候选，仅 JetBrains 追加 Toolbox Shell scripts 提示。
- IDE 上下文 handler：严格解码，仅接受 `Folder`，13 个 action ID 精确映射 provider，只使用 `target.path`、忽略 selection/标题；独立校验非空 UTF-8、≤2048 字节（独立于旧 1024 字节扫描上限，1025–2048 可用）、无控制字符/U+FFFD、无 `..` 分量、绝对本地路径，拒绝相对路径与 Remote/SSH/WSL/Dev Container URI。旧 `open` 的 `{provider_id|ide, path}` 与旧查询/缓存/排序语义保持兼容。
- 文档更新：`docs/plugin-package-spec.md` 增补 V4 头、`context_action` 字段与默认值、目标/平台/权限语义、分页/失效行为与 `ContextActionArgument` 契约；`docs/plugin-sdk-guide.md` 增补 `decode_json`/`encode_json` 严格校验与最小 native 处理器示例；`docs/decisions.md` 新增 ADR-0035；`plugins/first-party/ide-projects/README.md` 更新 13 IDE、4 scope、设置、13 动作、Toolbox、远端排除与 macOS 待验收边界；README、状态与发布说明同步到 0.6.0。

### 插件升级顺序与验证

- **升级顺序：** 用户必须先升级 Pipit 宿主到 v0.6.0，再安装或更新 `com.pipit.ide-projects` 0.2.0。v0.6.0 宿主继续兼容 V1–V3 旧插件；旧宿主不能读取 V4 清单或执行 V4 上下文动作。v0.6.0 的 Windows/macOS 发布 ZIP 均包含 0.2.0 插件包；单独下载插件时在宿主升级后执行 `pipit plugin install <包路径>`。
- **当前验证：** `cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo test --workspace --locked`（482 passed / 0 failed）与 `git diff --check` 已通过；`docs/release-notes/v0.5.0.md` 与 `v0.5.1.md` 无 diff。
- **当前边界：** 13 个文件夹动作是静态声明，不按本机是否安装对应 IDE 动态隐藏；窗口标题匹配与聚焦为 best-effort；Remote / SSH / WSL / Dev Container 工作区不参与本地最近项目匹配，带远端标记的窗口标题也不参与本地聚焦匹配；JetBrains Toolbox 可能需要启用 Shell scripts；macOS 发布包仍为 ad hoc 临时签名且未公证，真实 Mac 上的 GUI/IDE 聚焦与启动仍需人工验收。宿主目标路径 ≤2048 字节，协议字段上限 4096 字节；原生 worker 是用户安装的受信独立进程，不是安全沙箱。

## 本地 macOS ARM64 构建

macOS 支持处于实验阶段，见 ADR-0030 和 ADR-0031。构建使用本机 Xcode 和 Rust 1.100.1 的 aarch64-apple-darwin 工具链。仓库根目录执行 `tools/build-macos.sh`，脚本优先选择 `target/toolchain/bin`，其次沿用已设置的 `RUSTUP_TOOLCHAIN` 或 rustup 的 default/active 工具链（CI 安装并设为默认的 1.100.1，不再强制 stable）。输出为 `dist/Pipit.app` 和同目录的 ZIP，两个可执行文件均位于 `Contents/MacOS`。签名仅用于本机，未公证。

双击打开，使用 Option + 空格呼出或隐藏。快捷键冲突时默认尝试 Control + Option + 空格，也可从菜单栏打开。Esc 隐藏，菜单栏可退出。Mac 上默认关闭失焦隐藏，以免启动时短暂的焦点切换导致窗口立即隐藏，可在设置中启用。搜索常用目录时可能出现 macOS 文件访问提示。可用 `~/Library/Application Support/Pipit/folders.txt` 添加搜索目录。

### Mac 版功能与验证

- 剪贴板历史默认关闭，在「设置 → 插件 → 剪贴板历史」启用。只记录开启之后的新文本，最多 100 条、总计 512 KiB。默认退出清空。选择加密保存时，密钥保存在登录钥匙串，密文位于用户数据目录的 `clipboard.dat`。输入 `clip` 检索。
- 输入「窗口管理」进入布局页。未授权时可以切换应用。分屏前先将应用放在固定位置，在「系统设置 → 隐私与安全性 → 辅助功能」中允许 Pipit，再重新打开窗口页。已用独立测试窗口核对左右半屏、左上、右上、居中、最大化、还原。原生最小化与辅助功能按钮在本机的测试窗口都未使窗口最小化，暂未验证成功。
- 应用图标通过 NSWorkspace 读取。应用扫描时为前 512 项生成图标，超出限制或无法读取时回退文字。文件选择、确认框、系统主题和进程指标已有本地实现。原生包只选择匹配当前 Rust target 的执行文件，不能运行 Windows 的 `plugin.exe`；电源命令及插件 HTTP 仍不支持。
- 插件 `process_spawn` 在 macOS 可用：程序名先经插件权限白名单，再按 PATH/常见目录与 `/Applications`、`~/Applications` 的 `.app` 解析；带路径参数的 `.app` 启动走 `/usr/bin/open -a <bundle> <path...>`（`-` 开头 flag 经 `--args` 传），无参数桌面模式优先 `.app`，终端模式经 `osascript` 在 Terminal 中执行。基本构建与测试链路已由 macOS arm64 CI run `51216890834`（`bbb869d`）及正式发布 run `51222873971`（`v0.5.1`）验证全绿；真实 Mac 上的窗口/终端/IDE/辅助功能交互与权限提示仍属实验性，需真机验收。
- 打包需要 Xcode 的 Swift 编译器。原生自测使用独立粘贴板与临时内存密钥，无需读取通用剪贴板或用户钥匙串。执行 `swiftc crates/platform-macos/swift/*.swift tools/test-macos.swift -o target/mac-checks && target/mac-checks`。

下文记录上游 Windows 状态。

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
- 无依赖单位换算：长度、质量、温度、数据、速度、时间、美制体积与 30 种货币离线汇率，支持中英文单位、货币符号与连接词。
- 默认关闭的剪贴板文本历史：事件驱动、敏感格式过滤、内存有界、去重、`clip` 搜索与再次复制。另提供用户主动开启的 DPAPI 加密持久化：最多 100 条 / 512 KiB，关闭或清空即删除；可配置开启下方剪贴板二级页面。
- 窗口管理：明确归属首方内置原生插件 `builtin.windows`（与 `builtin.processes` 分离），`win` 搜索/切换窗口；布局集中在窗口页面与动作面板，支持最大化、最小化、恢复、左右半屏、左右四分屏、居中。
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
- 历史记录类型与图标（ADR-0020）：搜索历史 TSV 扩展为 9 列并兼容旧 3 列，记录文件类型、分组、图标类型和目标绝对路径；首页「建议 / 最近」显示「文件 / 应用 / …」标签，优先使用真实 Shell 图标并回落语义图标。剪贴板相关查询继续不落盘。
- 汇率换算（ADR-0020）：`units.rs` 内置 2026-12-18 ECB 参考汇率离线快照（30 种货币），支持 `$100 to ¥`、`100 USD to CNY` 与中文货币名，结果明确标注非实时交易价，不访问网络。
- 宿主声明式页面与开发工具（ADR-0020）：新增 JSON 工具（校验、格式化、压缩、转义、去转义、读取文件、复制结果）与文本/文件 Diff 页面（逐行高亮、变更统计、读取本地 UTF-8 文件）；输入 64 KiB、JSON 深度 48、Diff 单侧 600 行上限，由 `builtin.transforms` 插件门控并在停用时销毁页面。
- 剪贴板二级页面与软件设置作用域（ADR-0020）：剪贴板插件新增 `plugin.clipboard_page` 开关；搜索 `clip` / `clipboard` / `jqb` / `jtb` / `剪贴板` / `剪切板` / `剪切` 时优先给出「打开剪贴板历史」并回车进入下方页面，支持筛选、Enter 复制、右键固定/取消固定、取消全部固定与清空。全局搜索新增末位「软件设置」作用域 tab（`pipit_settings`），空查询可浏览全部 `Pipit` 分组项，普通搜索把软件设置分组排在最后并降低设置/监控/关于的排序权重。
- 失效快捷方式提示（ADR-0020）：打开本地 `.lnk` / `.url` 前探测目标是否仍存在，缺失时弹出原生确认并可仅将快捷方式本身移到回收站、从应用/文件快照移除，不删除目标文件或应用。
- 图标与主题打磨（ADR-0020）：内置插件、内置主题与 `.pipitpkg` 主题/插件拥有各自语义图标并带首字符回退；插件包新增 `[plugin] icon` 字段；默认暗色配色对齐 VS Code 风格（`#1E1E1E` / `#252526` / `#0078D4`），收紧面板与行圆角；磨砂质感和窗口阴影拆为 `appearance.frosted` / `appearance.shadow` 独立开关，作用于启动器、设置窗与操作面板。
- 会话记忆、作用域计数修复、按需生命周期与全局视觉重做（ADR-0021）：修复切换作用域 tab 导致计数消失的问题并支持 `←`/`→`（光标在首尾/空输入或 `Alt+←`/`Alt+→`）切换分类；新增隐藏后记忆输入词（唤出全选）与当前二级页面（JSON/Diff/剪贴板/窗口）开关（默认开启）；`IconImage` 改为 `Arc<[u8]>` + `48×48` 规范尺寸、`PipitSettings`/`PipitAbout` 改为按需创建与关闭即销毁、窗口/进程快照隐藏即释放、移除 46 条扫描线与软件模糊阴影、缓存已安装插件并节流文件增量刷新；隐藏滚动条本体视觉、去除突兀边框/分割线、全高无缝设置侧边栏、精简底栏与精确 `8×42px` 列表高度防底行裁切、重做 JSON/Diff/剪贴板/窗口页布局与全部 4 套内置 + 6 套 `.pipitpkg` 主题配色。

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

- 七项体验修复与新增回归（ADR-0020，2026-12-19）：
  - `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（253 通过：launcher 173、platform-windows 49、processes 8、system-settings 4、ui 19）、`cargo build --release -p pipit` 全部通过。
  - 离屏渲染复核四页面（`render_preview` `page-json` / `page-diff` / `page-clipboard` / `page-windows`）与设置页（外观、插件、剪贴板详情、主题、搜索），确认无截断、无重叠；修复剪贴板详情页触发词被裁切，操作面板投影跟随阴影开关。
  - release：Pipit 0.1.0，15,880,192 bytes；SHA-256 `0abb48162aada5abfa805483b3a0e6039a656a2a916b28fbee5aab4e80ac94da`。构建时旧版 `pipit.exe` 仍在运行，因此未强制结束进程覆盖安装。
  - 测试覆盖：历史 9 列元数据与旧 3 列兼容、剪贴板查询脱敏、离线汇率、JSON/Diff 有界解析与错误定位、剪贴板页面开关与入口排序、软件设置作用域及分组后置、`builtin.windows` 独立入口、失效 `.lnk` / `.url` 解析与确认删除、插件图标 token 与回退、磨砂/阴影设置。
- 会话记忆、按需生命周期与全局视觉/主题重做回归（ADR-0021，2026-12-20）：
  - `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（259 通过：launcher 178、platform-windows 49、processes 8、system-settings 4、ui 20）、`cargo build --release -p pipit` 全部通过；7 个示例 `.pipitpkg` 经 release `plugin validate` 全部通过。
  - 离屏渲染逐页复核深/浅色首页与筛选栏、JSON/Diff 工具页、浅色剪贴板页及深/浅色设置页，确认无底行裁切、无滚动条本体、无突兀边框/分割线、工具栏左右对齐且状态提示不重复。
  - release：Pipit 0.1.0，15,800,832 bytes；SHA-256 `d7260c46c6d4c99ba849ca88270e50ab193b9b60e5b9792e6d3df9780eb955af`（旧版 `pipit.exe` 仍在运行，未强制终止覆盖安装）。
- `git diff -U3` 统一差异视图升级（2026-12-20）：
  - `devtools.rs` 实现标准 `-U3` hunk 分组（`--- a/original`、`+++ b/modified`、`@@ -a,b +c,d @@`、删先增后、双栏 1-based 行号与标准 patch 复制输出），新增 hunk 分组/行号/无差异单测。
  - `launcher.slint` 升级为双栏行号 gutter + 符号列 + 代码列视图、顶部 `+N` / `-M` 统计徽章、空态引导与「清空」按钮。
  - `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（261 通过：launcher 180、platform-windows 49、processes 8、system-settings 4、ui 20）、`cargo build --release -p pipit` 全部通过。
  - release：Pipit 0.1.0，15,889,920 bytes；SHA-256 `aed393b5e01290d09509855b131bdd96fd010571692b32f8b5a0b9f55b30c9dd`。
- 架构分层解耦与插件系统 v3 升级（ADR-0022，2026-12-20）：
  - 新增 `crates/protocol`（`#![forbid(unsafe_code)]`：共享视图模型、`HotkeySpec`、有界 ZIP 归档读取器、`.pipitpkg` v1/v2/v3 清单与冲突检测）和 `crates/catalog`（`#![forbid(unsafe_code)]`：`SearchText`、`Frecency`），切断 `commands`/`scopes`/`theme`/`search_history`/`settings` 对 UI 和 Windows 平台层的反向依赖。
  - 抽取 `crates/platform-windows/src/dpapi.rs`，插件 `secret = true` 配置改为 DPAPI 加密存储（`plugin-data/<id>.secrets.dat`），彻底清除明文落盘并禁止向设置 UI 回显明文；新增内存级 `PluginSettingsCache`，消除热路径逐次读盘。
  - 打通 `.pipitpkg` v3 核心可定制能力：`[permissions]` 与 `host_api` 展示、类型化配置表单（`string`/`secret`/`bool`/`select`/`number`/`path`）、多动作 `Ctrl+K`（`[command.<id>.action.<aid>]`）、声明式宿主 `list`/`detail` 页面（`[page.<id>]`）、两级无环作用域校验、关键词覆写与冲突横幅提示、两层语义主题槽位与 WCAG 对比度保护。
  - 新增综合示例包 `plugins/examples/dev-workbench.pipitpkg`（v3），同步更新 `docs/plugin-package-spec.md` 与 `docs/decisions.md`（ADR-0022）。
  - `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（278 通过：launcher 173、catalog 11、platform-windows 50、processes 8、protocol 12、system-settings 4、ui 20）、`cargo build --release -p pipit` 及 8 个示例 `.pipitpkg` `plugin validate` 全部通过。
  - release：Pipit 0.1.0，16,284,672 bytes；SHA-256 `fec507768208c70f5b21a1252614bbb7659bf4c251e9804dca4ac7e1a0c2813c`（检测到旧版 `pipit.exe` PID 17720 正在运行，未强制终止覆盖安装）。
- 搜索分类统一与设置信息架构重构（ADR-0023，2026-12-20）：
  - 主搜索分类栏统一为 `全部 / 应用 / 文件 / 工具 / 系统 / 网页`（二级分类归并至父级：`文件` 下 `文件夹/文件内容`、`工具` 下 `剪贴板`、`系统` 下 `窗口/进程/系统设置/软件设置`），第三方插件命令归组至 `工具`（副标题保留 `插件 · <名>`），新增 `sub_scope_chips_with_overrides` 保证二级分类实时计数。
  - 设置窗精简为 5 个清晰模块：`常规` / `外观`（含内置主题与 `.pipitpkg` 主题插件的安装、切换与卸载）/ `搜索` / `插件`（统一插件中心：合并内置能力与第三方 `command`/`hybrid` 功能插件，提供 `全部 / 内置 / 第三方` 筛选，徽标不计纯主题插件）/ `性能监控`（移除全 0 的分插件监控表，仅保留整体软件健康）。
  - 消除重复设置项：全局唤起快捷键只保留在 `常规`，内置模块开关只保留在 `插件`，`搜索` 专注分类显示、文件索引目录、应用启动策略、网页搜索与快捷链接；`常规` 新增独立 `behavior.search_history` 开关、`清空搜索历史` 与 `重置排序学习` 分离。
  - `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（277 通过：launcher 172、catalog 11、platform-windows 50、processes 8、protocol 12、system-settings 4、ui 20）、`cargo build --release -p pipit` 及新版设置 4 页离屏预览目视复核全部通过。
  - release：Pipit 0.1.0，16,230,912 bytes；SHA-256 `9a4fd6f9cf313d0e6535faccf852e252110dcf4e814eec11462bc230311a0368`。
  - 后续调整（未构建 release，待用户确认后再构建）：
    - 将纯主题 `.pipitpkg` 插件（`kind == "theme"`）的安装/应用/卸载从「插件」移至「外观」，「插件」筛选改为 `全部 / 内置 / 第三方` 并新增 `functional_plugins_count` 修正侧边栏徽标数。
    - 内置插件 UI 由 10 张卡片收口为 6 张（`应用搜索 / 文件搜索 / 网页搜索 / 开发者工具 / 剪贴板历史 / 系统工具`），底层保留独立子开关与跨平台 crate；`开发者工具` 与 `系统工具` 二级页集中管理各自子开关与触发词。
    - 统一所有插件行（内置与第三方）为紧凑两行 `PluginCard`（`52px`），移除名称后的 `· 内置` 后缀，改用 `TagBadge` 标签胶囊（`内置` / `第三方` / `插件`），主题卡片标题同步采用 `TagBadge`。
    - 修复 Slint `VerticalLayout` 对 `for` 循环中隐藏项累加幽灵间距的缺陷，并打磨插件详情页与类型化配置卡布局。
- WASM 插件生态闭环、开机自启、可配置托盘/菜单栏快捷入口与性能/生命周期优化（ADR-0024，2026-12-20）：
  - 新增 `crates/protocol/src/rpc.rs`、`crates/capability-broker`、`workers/plugin-host`（基于纯 Rust `wasmi = 2.0.6`，燃料与 16 MiB 内存限额）、`crates/plugin-supervisor`（懒启动、LRU、超时强杀、熔断、空闲 30s 回收）、`sdk/rust`、`wit/pipit-plugin.wit`、`docs/plugin-sdk-guide.md` 与独立模板 `plugins/examples/wasm-hello/`。
  - 支持 ZIP 包 `assets/icon.png` 解码渲染（`48×48` RGBA，仅缓存已启用插件）、`plugin.wasm` 校验与安装、`notify` / `wasm_command` 动作及 `pipit plugin init / pack` CLI；动态 WASM 查询仅在用户显式激活该插件作用域时触发。
  - 新增跨平台开机自启（Windows `HKCU\...\Run` + 清理遗留 Startup `.lnk`，macOS `LaunchAgents` plist）与可配置/插件可注入的任务栏托盘/菜单栏快捷入口（`[tray.<id>]` + 「设置 → 常规」开关）；示例包 `dev-workbench.pipitpkg` 已注入 `[tray.workbench]`。
  - 性能与生命周期优化：`plugin_runtime.rs` 集中管控注册/停用/卸载（停用即杀 worker、释放图标与设置/密钥缓存、卸载清 KV）；设置快照读取内存缓存消除重复 DPAPI 解密；缓存主题键跳过冗余写入；空闲回收定时器按需启停。
  - `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`（全部 11 个 crate 0 警告）、`cargo test --workspace`（289 通过：pipit 173、capability-broker 2、catalog 11、platform-windows 52、plugin-host E2E 2、plugin-sdk 1、processes 8、protocol 16、system-settings 4、ui 20）及 release 构建/覆盖安装全部通过。
  - release：`pipit.exe` 16,611,328 bytes（SHA-256 `8db35e0e0469537831fb941919bf0357060f4513ed579381794377270ba1275c`）；`pipit-plugin-host.exe` 1,428,480 bytes（SHA-256 `4c6f85a9be11d87135cc9b6e404c983356001ee1e420247b1dbaf6d41f90fcf5`）；已通过 `tools/install.ps1` 覆盖安装到 `%LOCALAPPDATA%\Programs\Pipit\`（哈希一致），并刷新安装 `dev-workbench.pipitpkg`（共 7 个插件启用）。
  - `--hidden` 启动 3 秒采样：私有内存 `25.78 MB`（低于 `35 MB` 门限）、工作集 `50.71 MB`、句柄 `361`、活跃 `pipit-plugin-host` 子进程 `0`。
- ADR-0025 搜索分类 Tab 统一与「设置 → 搜索」重构（2026-12-20，**已构建并覆盖安装**）：
  - 主分类与 6 个内置插件 1:1 对齐（`all / apps / files / tools / clipboard / system / web`），文件合并文件名/文件夹/文件内容，系统工具合并窗口/进程/系统设置/Pipit 设置；忽略遗留子作用域 `scope.pinned.*`，`normalize_scope_id` 保留旧别名兼容。
  - 新增 `search.hide_empty_tabs`（默认开启）自动隐藏 0 结果 Tab 与 `scope.order` 排序配置；`Tab` / `←` / `→` 仅在可见主分类间循环。
  - 「设置 → 搜索」重做为统一 `52px` 图标卡片（`SemanticIcon` + `TagBadge` + `↑`/`↓` 排序 + 显隐开关），并移除 `refresh_current_view_cached` 中误拦截刷新的 `if !state.settings.search_history_enabled { return; }` 早退。
  - 验证：`cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（290 通过、0 失败）全部通过。
  - release：`pipit.exe` `16,643,584` bytes（SHA-256 `0e3235736340dc78cf729ef6ae38b2a65af5eb2b4ebbfcce471174351c46ab5d`）；`pipit-plugin-host.exe` `1,428,480` bytes（SHA-256 `2088ad2bcf7c8c7e9e79ca377547a66939c3c9a47bb0b9c6a97bb44c6190a655`），已通过 `tools/install.ps1 -SkipBuild` 覆盖安装到 `%LOCALAPPDATA%\Programs\Pipit\`（源与目标哈希一致）。
  - `--hidden` 启动 3 秒采样：私有内存 `25.9 MB`（低于 `35 MB` 门限）、工作集 `50.88 MB`、句柄 `361`、活跃 `pipit-plugin-host` 子进程 `0`。
- v0.2.0 GitHub Release 发布（2026-12-20）：
  - 工作区版本升至 `0.2.0`；GitHub Actions `Release package` run #5 在 `v0.2.0` 标签上完成格式检查、clippy、290 项测试、release 构建与发布，正式 Release 已发布。
  - 资产：`Pipit-v0.2.0-windows-x64.zip`（8,794,816 bytes，SHA-256 `abff50d5fa85d79bb3173dba2238b9dcb512d9c67e691a6fde513cd35cd0169f`）、`pipit.exe`（16,648,704 bytes，SHA-256 `0643ee2e743d465967c8189dbe58a173fdc32ce01d882746c76a39c11cd63e4b`）、`pipit-plugin-host.exe`（1,428,992 bytes，SHA-256 `438b9e14c04c553d0bffe186ea351eaff744fc7ef4e9b369f9bcf8090820dc8a`）与 `SHA256SUMS.txt`；zip 内同时包含 README、第三方声明、5 份许可证与插件规范/开发指南。
  - Release 页面：https://github.com/Floating-Dreaming/pipit/releases/tag/v0.2.0

- ADR-0026 搜索排序、文件二级分类、结果预览与方向键四区导航（2026-12-20，**已构建并覆盖安装**）：
  - 名称匹配规则拆分为可配置的 9 级优先序（`search.priority`，设置页支持上下移动）；严格分档排序修正 `profile_info` 排在 `pipit` 之前的问题；进程 `PID` 说明不再参与匹配；窗口与进程结果继续降档在可启动匹配之后。
  - 拉丁名称支持连续片段与多词首字母（`Clash Verge` → `cl`/`ver`/`ge`/`cv`，不支持 `ch`）；中文名称支持全拼与拼音首字母，不匹配英文别名；文件内容搜索复用同一规则。
  - 文件作用域拆分为 `文件夹 / 名称 / 内容` 三级路径（`文件 › 名称`）；移除二级分类“全部”胶囊并重做为轻量文字 Tab 加 accent 下划线；超出每类预览条数时显示“查看全部”行，点击或回车进入该分类查看全部结果并隐藏重复标题。
  - 新增 `results.limit`（10/20/50，默认 50）与 `results.section_limit`（3/5/8/10，默认 5）；`suggestions.limit` 仅用于首页历史与建议。
  - 方向键新增四区导航（输入框 / 一级分类 / 二级分类 / 结果）：`↓` 从输入框进入分类，`↑/↓` 往返并可从结果第一项回到输入框；`←/→` 在当前层级切换分类，`Tab`/`Shift+Tab` 切换一级分类；切换分类不再重写查询文本，保持光标位置。
  - 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（301 通过、0 失败）与 `cargo build --release -p pipit -p pipit-plugin-host` 全部通过。
  - 本地 release：`pipit.exe` 16,755,712 bytes（SHA-256 `9e8f5a07d9e0703ee88aba8a78daf30dd1a8ba7ff6763582513c9124350709c6`）；`pipit-plugin-host.exe` 1,428,480 bytes（SHA-256 `59fb1059e2b452af0056d25de21da4c31a0bc917f1375e1f8a728d2f659aa5cd`）；已通过 `tools/install.ps1 -SkipBuild -NoLaunch` 覆盖安装并核验哈希；`--hidden` 启动 3 秒采样私有内存 `26.00 MB`（低于 `35 MB` 门限）、工作集 `51.34 MB`。离屏预览目视复核二级分类文字 Tab 与下划线样式通过。
  - v0.3.0 GitHub Release 发布（2026-12-20）：GitHub Actions `Release package` 在 `v0.3.0` 标签上完成格式检查、clippy、301 项测试、release 构建与发布，正式 Release 已发布。
  - 资产：`Pipit-v0.3.0-windows-x64.zip`（8,833,214 bytes，SHA-256 `6d96ce1e6e45a19d8d4f43364a5c25cd811f9592149ca935a45a1e3fb377edaf`）、`pipit.exe`（16,760,832 bytes，SHA-256 `b6f5f1b82d3fd97e1ab7dbbf63f2b3208dff1cc20c45b26958ce9487814d34ea`）、`pipit-plugin-host.exe`（1,428,992 bytes，SHA-256 `9ab629d0a120ac1d4e8e4050f4eccc3f4decd3106058a37085983c059ee6c999`）与 `SHA256SUMS.txt`（内容与上述三项一致）。
  - Release 页面：https://github.com/Floating-Dreaming/pipit/releases/tag/v0.3.0

- ADR-0027 搜索短词边界、关键词冲突聚合、设置页内 Tab 与液态玻璃（2026-12-20，**已构建并覆盖安装**）：
  - `SearchText` 对 1–2 个 ASCII 字母数字查询只接受词首、词尾或词首字母序列，点号后的扩展名不参与主文件名的组合首字母；文件名使用路径主文件名加独立后缀关键词，进程 `.exe` 后缀不参与短词边界与组合首字母匹配。`pi` 不再命中 `mapping` 内部、`package.json` 的内容哈希噪声或进程说明中的 `PID`；`cl / ver / ge / cv` 可用，`ch` 不命中。
  - 文件内容搜索复用同一规则，长行按重叠窗口扫描，短词预筛不再短路；每文件取最佳命中行，按匹配质量、文件名相关度、上下文与出现位置排序后再截断 50 条。
  - 分类快捷前缀先按顶层分支聚合后再检测跨分支冲突，`nr` 与“内容”归入 `files:content`，父子分类不再误报；真实重叠时设置页显示暖色说明。
  - “常规”新增“界面与启动 / 托盘与热键 / 空白页与建议 / 结果与排序”页内 Tab，“搜索”新增“分类管理 / 文件目录 / 启动策略 / 网页与直达”页内 Tab，切换自动回到顶部；“隐藏无结果的分类 Tab”迁至“常规 → 界面与启动”。
  - 设置窗口加入动态渐变光晕、斜向高光与半透明玻璃卡片；动画仅在窗口可见且启用液态玻璃/磨砂时运行，浅色与深色预览均已目视复核。
  - 验证：`cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`（0 警告）、`cargo test --workspace`（311 通过、0 失败）、release 构建与覆盖安装全部通过。
  - release：`pipit.exe` 17,063,424 bytes（SHA-256 `E96540BF9F9EF5B2E47DFE39E5EECE542521702D419D2690FE9713E4C83E45F7`），`pipit-plugin-host.exe` 1,428,480 bytes（SHA-256 `59FB1059E2B452AF0056D25DE21DA4C31A0BC917F1375E1F8A728D2F659AA5CD`）；源与 `%LOCALAPPDATA%\Programs\Pipit\` 安装产物哈希一致。`--hidden` 3 秒采样私有内存 26.59 MB（低于 35 MB 门限）、工作集 51.95 MB、句柄 356、活跃 worker 0。

- ADR-0028 图标缓存版本隔离、旧缓存迁移与容量淘汰（2026-12-20，**已随 v0.4.0 发布**）：
  - 当前 48×48 图标保存在 `%LOCALAPPDATA%\Pipit\icons\v2`，旧目录不参与 320 项配额；只统计当前格式有效文件，满额淘汰最旧项，临时与无关文件不再阻塞写入。
  - 首次读取可识别的无后缀、`-64.png` 与 `-48.png` 旧缓存时，将其规范化到 48×48 并写入 `v2`，不重新进入 Windows Shell；全新配置可创建多级缓存目录。
  - 保留本机 320 个旧文件的实测：v0.3 隐藏态私有工作集 `23.30 MB`、总工作集 `51.57 MB`、句柄 `353`；v0.4 首次迁移为 `10.23 MB`、`36.59 MB`、`331`，再次启动为 `7.25 MB`、`25.82 MB`、`222`。显示主窗口再次启动为私有工作集 `11.48 MB`、总工作集 `34.79 MB`、句柄 `255`。
  - 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings` 通过；`cargo test --workspace --locked` 为 316 项通过、0 失败；release 构建、覆盖安装与安装产物哈希核对通过。
  - 本机构建：`pipit.exe` 17,067,520 bytes（SHA-256 `dd2cd4f7db245220775585ef5457254fff65637f26ea8641032d36cb5332067a`），`pipit-plugin-host.exe` 1,428,480 bytes（SHA-256 `5c387bc2865084de368884db7c08df72d0b39dd3874c5ad0b303e2e4031403b5`）。完整方法见 `docs/benchmarks/2026-12-20-pipit-v0.4.0-memory.md`。
  - v0.4.0 GitHub Release 发布（2026-12-20）：GitHub Actions `Release package` run `50632712736` 在 `v0.4.0` 标签上完成格式检查、clippy、316 项测试、release 构建与正式发布；下载资产已逐项核对。
  - 发布资产：`Pipit-v0.4.0-windows-x64.zip`（8,948,760 bytes，SHA-256 `faabefbca46283b524a830f3103a067f9a793ea1a2a8b654bea92e236678236d`）、`pipit.exe`（17,072,640 bytes，SHA-256 `8fe47ad89524dbbe989b9e1b0466041f53dd5b80b4baa3f10f44b135447c86d5`）、`pipit-plugin-host.exe`（1,428,992 bytes，SHA-256 `ecb07fe898efe0359481d3fcb972c9ab929788aaf0a9dd1950161119c822abfa`）与 `SHA256SUMS.txt`；zip 内同时包含 README、第三方声明、5 份许可证及插件规范/开发指南。
  - Release 页面：https://github.com/Floating-Dreaming/pipit/releases/tag/v0.4.0

## 已知边界

- 图标提取缓存上限 320 个，复杂 UWP 或权限受限项会回退到字母/汉字图标。
- 文件索引不是完整 NTFS 索引；只覆盖常用目录与 `folders.txt` 中最多 32 个目录，超出预算的目录不会完整列出。
- 窗口与进程列表在唤出时刷新，不进行后台轮询；因此已打开的列表只保证本次唤出时刻的状态。
- 默认剪贴板历史仅内存保存；只有主动开启“加密保存”版本才会用当前用户 DPAPI 写入 `clipboard.dat`。
- 汇率使用 2026-12-18 ECB 参考汇率离线快照，不是实时行情；后续可替换为手动更新或受控联网刷新。
- 磨砂质感是 Slint 软件渲染下的渐变 + 细扫描线近似，不是真实背景模糊；关闭阴影会移除启动器、设置窗与操作面板的投影层。
- 失效快捷方式探测是 best-effort：仅解析本地 `.lnk` LinkInfo 与 `file:` / 本地绝对路径 `.url`，UWP、网络快捷方式或含 `%` 环境变量的路径继续交给 Shell 尝试。
- JSON / Diff 页面上限为 64 KiB 输入、JSON 48 层嵌套、Diff 单侧 600 行；第三方 WASM 插件声明自定义页面仍未支持，声明式 `[page.*]` 页面由宿主统一渲染。
- Quicklink 目前通过命令和本地 TSV 编辑，没有图形化表单。
- 声明式与 WASM 插件运行时已实现；插件市场、OCR、AI、账号/同步与代码签名尚未实现。
- IDE 文件夹上下文动作不按本机是否安装对应 IDE 动态隐藏；标题匹配/窗口聚焦是 best-effort，Remote / SSH / WSL / Dev Container 工作区不参与本地最近项目匹配，JetBrains Toolbox 可能需要启用 Shell scripts；macOS 仍为 ad hoc 临时签名且未公证，真实 GUI/IDE 行为待人工验收。
- 宿主上下文目标路径上限为 2048 字节（协议 `ContextActionArgument.target.path` 字段上限 4096 字节、整段 JSON 上限 8192 字节）；原生 worker 是用户安装的受信独立进程，不是安全沙箱。
- `protocol` / `catalog` / `capability-broker` / `plugin-supervisor` / `sdk/rust` / `workers/plugin-host` 已拆分；查询与动作状态仍集中在 `apps/launcher`，`kernel` / `storage` 尚未独立。
- Slint Royalty-free 2.0 的署名条件已通过“关于 Pipit”窗口中的 `AboutSlint` 实现；wasmi 许可已登记在 `THIRD_PARTY_NOTICES.md`，完整第三方许可清单与签名流程仍需在正式分发前补齐。

## 下一步

1. 为文件/应用快照增加 OS 变更通知（当前为唤出时刷新与手动刷新）。
2. 将查询/排序/动作状态迁入 `kernel`，持久化迁入 `storage`（热目录已迁入 `catalog`）。
3. 完善 Rust SDK/WIT 与 WASM 插件能力（自定义声明式页面、签名与更新机制）。
4. 增加图形化 Quicklink 编辑、OCR、24 小时泄漏与 10 分钟隐藏空闲验收。
5. 完成完整第三方许可清单、签名与正式安装包。

## 更新规则

- 功能或验证状态变化时更新本页与对应 benchmark 记录。
- 不把内部状态计时写成真实上屏延迟。
- UI 路线、安全边界或范围顺序变化时同步更新 `docs/decisions.md`。
- 2026-12-26 v0.7.0 正式发布收口（`main`）：
  - 新增 v0.7.0 正式发布记录：最终 tag `v0.7.0`（annotated tag object `9529e66826b669037e7315dae4981bdedb68aa17`）指向 `029ad0b6838b5edd60c82b0bd4a2106209b70c29`，`main` 与 `origin/main` 同指向 `029ad0b`；首次 tag 指向 `25e6053` 时 run `51894479379` 的 macOS 测试期望失败且未发布，修复 commit `029ad0b`（仅 `plugins/first-party/ide-projects/src/main.rs` 测试模块按平台生成期望 argv）合并并重打标签后，最终 `Release package` run `51896123874` 成功（`windows-x64`、`macos-arm64`、`publish-release` 均 success），GitHub Release `v0.7.0` 正式发布（10 个资产，无占位符），issue #2 已 completed 关闭。
  - 将 v0.7.0 发布准备段补注为 tag 前历史；ADR-0039 至 ADR-0045 更新为已随 `v0.7.0` 正式发布并保留真实 Zed/ST4 数据、CLI 启动/窗口聚焦、真实 macOS GUI、ad hoc 未公证与 Windows 未签名边界。
  - 验证：本次仅修改 `docs/status.md` 与 `docs/decisions.md`，`git diff --check` 通过；未修改 release notes、tag、Release 或资产。
- 2026-12-24 v0.6.2 正式发布收口（分支 `record/v0.6.2-release`）：
  - 新增 v0.6.2 正式发布记录：最终 tag `v0.6.2`（annotated tag object `e8999470d2f31159adde0f50de7ea40df07ea780`）指向 `ab1fa141387e2ff75afa713c27c8e1499836db23`，`main` 与 `origin/main` 同指向 `ab1fa14`；首次 tag 指向 `d842ee1` 时 run `51561862894` 的 macOS 路径测试失败且未发布，修复 commit `ab1fa14`（仅 `crates/platform-api/src/paths.rs` 测试 `#[cfg(windows)]` + 注释）经独立审查 PASS 后合并并重打标签；最终 `Release package` run `51565517701` attempt 3 成功（`windows-x64` attempt 1 成功 20m32s，`macos-arm64` attempt 3 成功 12m36s，前两次因 GitHub runner 排队 15 分钟取消后工作流队列重跑，`publish-release` 16s）。Windows clean runner 执行 `cargo test --workspace --locked` 518 passed / 0 failed，macOS clean runner 执行同命令 508 passed / 0 failed（平台门控测试数差异），两平台均 0 failed 且 macOS 路径测试实测通过；两个平台 clean runner 实际执行首方插件打包/隔离、首启与停用持久化验证，Windows clean runner 执行 `install.ps1` 安装器布局验证，macOS clean runner 执行 `.app/Contents/Resources/plugin-packages` 资源布局验证。GitHub Release 正式发布（`publishedAt` 2026-12-24T11:16:45Z）、10 项资产齐全且正文无占位符；记录 10 个资产字节数与 SHA-256，以及独立下载复核（Windows 清单 7 项、macOS 清单 1 项、ZIP 条目与内部哈希、`pipit.exe --version` 输出 `pipit 0.6.2 (Slint 1.19.1)`）与 Windows 隔离 profile 首启同步/停用保留/卸载拒绝/裸目录烟测结果。
  - 将 v0.6.2 发布准备段标为 tag 前历史（当时未 push/tag/Release，最终已由上方正式发布收口取代）；ADR-0037 与 ADR-0038 更新为已随 `v0.6.2` 正式发布并保留真实 Mac GUI/人工交互、ad hoc 未公证、Windows 未签名与原生 worker 受信边界；CI 实跑通过不等同于真实 Mac 人工验收。
  - 验证：`git diff --check`、`cargo fmt --all -- --check` 通过；本次仅修改 `docs/status.md` 与 `docs/decisions.md`，未修改 release notes、tag、Release 或资产。
- 2026-12-24 v0.6.2 发布准备（分支 `release/v0.6.2`，tag 前阶段）：
  - `Cargo.toml` 的 `[workspace.package] version` 从 `0.6.1` 升至 `0.6.2`；`Cargo.lock` 仅同步继承 workspace 版本的 15 个项目包条目，第三方依赖版本/校验和零变化；`THIRD_PARTY_NOTICES.md` 当前版本文字更新为 v0.6.2，许可与归属正文不变。
  - README 当前版本、Windows/macOS 当前资产名、源码构建和发布标签说明更新到 v0.6.2，ADR 指针更新为最新到 ADR-0038；新增 `docs/release-notes/v0.6.2.md`（首行 `**Pipit {{TAG}}**`，日期 2026-12-24，包含全部 9 个且仅这 9 个校验占位符），已发布的 v0.6.1/v0.6.0/v0.5.x 说明保持原文。
  - ADR-0037 与 ADR-0038 状态更新为已纳入 `v0.6.2` 发布准备（保留真机/干净 runner 验收边界，ADR-0036 及更早未改）；status 记录本版热键与随附首方插件两项变更、`b794f59` 上的 518 passed / 0 failed 门禁、首方校验脚本与隔离安装/首启烟测事实。
  - 验证：`cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（518 passed / 0 failed）与 `git diff --check` 通过；当时未 push、未创建 tag 或 GitHub Release（后续已随 `v0.6.2` 正式发布，见上方收口条目）。
- 2026-12-24 首方插件随应用打包、自动同步与集成（分支 `fix/mac-hotkey-bundled-plugins`，ADR-0038）：
  - `pipit-platform-api` 增加可执行文件派生随附目录纯函数与 Windows/macOS 原子替换辅助；新增 `bundled_plugins` 可信发现/版本矩阵/逐插件事务同步与 worker 安全清理，`plugin_packages` 拆分可注入目录的原子写入/worker 物化/disabled 保留逻辑与 `InstalledPlugin.bundled`。
  - GUI 启动与 CLI `list/smoke/enable/disable/install/uninstall` 前自动同步（`validate/pack/init` 不同步）；`plugin list` 末列追加 `source=bundled|user`；显式 install 对随附 ID 只接受严格更高版本；bundled 卸载在 CLI 与宿主 handler 均被拒绝。
  - UI 增加 `bundled` 字段、随附首方徽标/说明、隐藏卸载按钮及 `SettingsSnapshot.bundled_warning` 非阻塞警告；`SettingsInstalledPluginItem`/Row/Slint/`render_preview` 同步。
  - `validate-first-party-plugins.ps1` 增加 `-PackOnly` 与裸 exe list 断言；`install.ps1` 产出并复制四个随附包、`-SkipBuild` 缺失明确报错；`build-macos.sh` 校验签名后资源四包；Windows/macOS 工作流增加空 profile 首次同步、disable 持久化、Windows 安装器布局/首启与 macOS `.app`/裸 exe 验证。
  - 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（518 passed / 0 failed）、macOS 交叉检查/定向 Clippy、`git diff --check` 通过；Windows 本机 `-PackOnly`、完整首方验证脚本、隔离 `install.ps1 -SkipBuild` 与首次 `plugin list`/disable/卸载保护/裸 exe 烟测通过；真实 Mac 首启/UI 交互与干净 runner 工作流仍待人工/CI 验收。
- 2026-12-24 macOS 全局热键适配与静默回退修复（分支 `fix/mac-hotkey-bundled-plugins`，ADR-0037）：
  - `HotkeySpec` 改为 `meta` 语义并按 `Ctrl → Alt → Shift → Meta → Key` canonical 持久化，兼容 `Control/Option/Cmd/Command/Win/Windows/Super/Meta` 别名与旧配置；删除 `label()` 与 `fallback_ctrl_alt_space()`。
  - 平台层统一生成 Windows/macOS 显示名、预设、修饰键提示与类型化注册错误；macOS `Command+Space` 冲突给出 Spotlight/系统设置指引，Pipit 不改系统设置、不做占用预查询。
  - 启动只注册精确保存键且失败不 fallback/不写配置；即时重绑事务化（注册+保存成功才替换 guard，失败保留旧 guard/settings，同键幂等）；作用域热键按 scope 保活独立 guard 事务化设置/修改/清除，冲突/注册/保存失败回滚并保留旧 guard/设置，重建告警可见。
  - UI 录制器输出 `Meta+`，设置页预设来自宿主快照，快照包含注册状态、状态文案与非阻塞错误提示；README 同步平台热键差异与 Spotlight 边界。
  - 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（506 passed / 0 failed）、`cargo check --workspace --target aarch64-apple-darwin --all-targets --locked`、`cargo clippy -p pipit-ui -p pipit --target aarch64-apple-darwin --all-targets --locked -- -D warnings` 与 `git diff --check` 通过；真实 Mac 注册/Spotlight 冲突/设置页交互待人工验收；未改版本号、插件打包、发布说明、tag 或远程。
- 2026-12-24 v0.6.1 正式发布收口（分支 `record/v0.6.1-release`）：
  - 新增 v0.6.1 正式发布记录：tag `v0.6.1` 指向 `aeb69a8`，`Release package` run `51508548795`（`windows-x64`、`macos-arm64`、`publish-release` 均成功），GitHub Release 正式发布、10 项资产齐全；记录 Windows/macOS 正式资产字节数与 SHA-256，以及独立下载复核、正式 Windows 资产隔离 profile 烟测与四插件验证结果。
  - 将 v0.6.1 发布准备段标为 tag 前阶段；ADR-0036 更新为已随 `v0.6.1` 正式发布；真实 Mac 弹窗透明/视觉/IME/窗口交互仍待人工验收，ad hoc 签名与未公证边界不变。
  - 验证：`git diff --check`、`cargo fmt --all -- --check` 通过；未修改 release notes、tag、Release 或任何资产。
- 2026-12-24 v0.6.1 发布准备（分支 `release/v0.6.1`，tag 前阶段）：
  - `Cargo.toml`、`Cargo.lock`（仅 15 个 workspace 包版本）与 `THIRD_PARTY_NOTICES.md` 更新到 0.6.1；README 当前版本、Windows/macOS 资产名、源码构建和发布标签说明更新到 v0.6.1；新增 `docs/release-notes/v0.6.1.md`（首行 `**Pipit {{TAG}}**`，日期 2026-12-24），已发布的 v0.6.0/v0.5.x 说明保持原文。
  - ADR-0036 更新为已纳入 `v0.6.1` 发布准备（现已正式发布，见上）；记录 Windows 本机真实启动/UI 基准烟测与四首方插件包隔离验证；真实 Mac 视觉/IME/窗口交互仍待人工验收，ad hoc 签名与未公证边界不变。
  - 验证：`cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked`（482 passed / 0 failed）与 `git diff --check` 通过；当时未 push、未创建 tag 或 GitHub Release（现已随 `v0.6.1` 发布）。
- 2026-12-23 v0.6.0 文档与发布收口（分支 `release/docs-v0.6.0`）：
  - `Cargo.toml`、`Cargo.lock`（仅 15 个 workspace 包版本）与 `THIRD_PARTY_NOTICES.md` 更新到 0.6.0；新增 `docs/release-notes/v0.6.0.md`（首行 `**Pipit {{TAG}}**`，日期 2026-12-23，包含全部 9 个发布占位符），已发布的 `v0.5.0.md`、`v0.5.1.md` 保持原文。
  - 新增 ADR-0035（插件清单 V4 与静态上下文动作契约），同步 `docs/plugin-package-spec.md`、`docs/plugin-sdk-guide.md`、`plugins/first-party/ide-projects/README.md`、README 与 `docs/status.md`；版本、能力、升级顺序、风险披露与限制均按合入实现核对。
  - 验证：`cargo fmt --all -- --check`、`cargo check --workspace --locked`、`cargo test --workspace --locked`（482 passed / 0 failed）、`git diff --check` 通过。
- 2026-12-23 v0.5.1 双平台发布准备（`2bb91ff`、`6a3b98d`，已合入 main）：
  - `Cargo.toml`、`Cargo.lock`、README 与 `THIRD_PARTY_NOTICES.md` 更新到 0.5.1；`docs/release-notes/unreleased.md` 转为 `docs/release-notes/v0.5.1.md`，已发布的 `v0.5.0.md` 原文保持不变。
  - `Release package` 改为 Windows x64 与 macOS arm64 同 run 构建，并在单一 `publish-release` job 中以 draft → 上传/校验 → 发布顺序创建或更新 Release；macOS 挂载 `Pipit-v0.5.1-macOS-arm64.zip` 与 `SHA256SUMS-macOS-arm64.txt`。README/发布说明补充 macOS 临时签名、未公证与单实例唤醒尚未实现的边界。
  - 验证：Windows host `cargo fmt --all -- --check`、workspace Clippy、`cargo test --workspace --locked`（389 项）、`aarch64-apple-darwin` workspace Clippy 通过；macOS `Build macOS package` run `51216890834`（`bbb869d`）格式、Clippy、全量测试、构建、校验和与 artifact 上传全绿。
  - 发布完成：`Release package` run `51222873971`（tag `v0.5.1`，commit `737770c`）的 `windows-x64`、`macos-arm64` 与 `publish-release` 全部成功；Release 已非草稿，共 10 项资产，notes 无未替换占位符。Windows 清单 8 项与 macOS ZIP 清单逐项重算一致：`Pipit-v0.5.1-windows-x64.zip`（SHA-256 `f1b35f232eb23c84b9d954ce9daa43a5e07b36d4b67bae52b18a7e8860f82350`）、`Pipit-v0.5.1-macOS-arm64.zip`（`ffc14525a7db3bfb40710e0aa145fd30cd506cda69bd75f7eeddb65ebf35adec`）；两个 ZIP 均检查包含预期应用/二进制、插件包与文档。Release 页面：https://github.com/Floating-Dreaming/pipit/releases/tag/v0.5.1
- 2026-12-22 审查修复（FIX-01，`d7dd34c`、`9e15f58`、`fab4b0d`、`1603b2f`，main 已合入，未发布）：
  - `tools/build-macos.sh` 不再强制 `RUSTUP_TOOLCHAIN=stable`，沿用已设置的工具链或 rustup default/active（CI 为 1.100.1）。
  - macOS 插件 `process_spawn` 补齐：`crates/platform-macos/src/plugin_launch.rs` 解析 PATH/常见目录与 `/Applications`、`~/Applications` 的 `.app`（含 `IntelliJ IDEA*.app` 有界扫描）；`.app` 项目路径以 `open -a <bundle> <path...>` 文档语义打开、flag 走 `--args`；无参数桌面启动优先 `.app`；终端模式经 `osascript` 在 Terminal 执行。Windows 行为不变。
  - 发布边界：`docs/release-notes/v0.5.0.md` 恢复为已发布 tag 原文；post-v0.5.0 说明另存 `docs/release-notes/unreleased.md`；`release.yml` 去掉 `v0.5.0` 默认 tag；README 的 v0.5.0 段不再包含未发布的 macOS/ide-projects。
  - 验证（Windows 主机，Rust 1.100.1）：`cargo fmt --all -- --check`、workspace Clippy、`cargo test --workspace --locked`（389 项）、`aarch64-apple-darwin` workspace Clippy 通过；`git diff v0.5.0 -- docs/release-notes/v0.5.0.md` 为空。真实 macOS 运行与 `macos-package.yml` 全流程仍待验证。
- 2026-12-22 双平台安装包与 macOS CI：
  - 新增 `scripts/validate-first-party-plugins.sh`，在隔离 HOME 下执行四个原生包的 validate、install、smoke 和 uninstall；macOS 构建脚本在生成应用包前调用该验证。
  - `.github/workflows/macos-package.yml` 使用 `macos-latest` arm64 runner 产出并上传 macOS 包；签名仍为 `codesign -s -`，不满足 Gatekeeper 分发公证。
- 2026-12-22 原生插件多目标包（ADR-0033）：
  - `runtime = native` 包改用 `native/<target-triple>/plugin[.exe]`，宿主按当前目标自动选择；旧根目录 `plugin.exe` 仍作为 Windows x86-64 legacy 包兼容。
  - macOS/Linux 释放 worker 后设置可执行权限；四个第一方插件业务源码未改，均通过 `aarch64-apple-darwin` 编译检查。
  - 验证通过：`cargo test --workspace`（378 项）、workspace Clippy、macOS 目标定向检查与 Linux 平台测试编译。真实 Mach-O worker 的打包、签名、公证和运行仍需在 Mac 主机验收。
- 2026-12-22 IDE 项目外挂插件（`com.pipit.ide-projects` 0.1.0）：
  - 独立原生 worker 读取 VS Code / VS Code Insiders / VSCodium 的 `storage.json` 与 JetBrains 的 `recentProjects.xml` / `recentProjectDirectories.xml`，提供统一 `ide-projects` 及 `vscode` / `idea` 子 scope；不执行全盘扫描。
  - 回车动作先枚举可见窗口，按 IDE 进程与项目标题匹配并聚焦已有窗口；未命中时通过宿主能力启动 `code` / `idea` 等已声明命令。所有路径解析、进程启动和窗口控制均经过现有能力边界。
  - 打包产物：`artifacts/plugin-packages/com.pipit.ide-projects.pipitpkg`（485,579 bytes，SHA-256 `6b5c711153d1a530177771644abf9bd8c993467562fba73a7e1a60d5b873cf81`）。
  - 验证通过：插件 11 项单元测试、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（366 项）及 `scripts/validate-first-party-plugins.ps1`（四包隔离 validate / install / smoke / uninstall）。窗口聚焦与未命中启动使用 fake host 覆盖；未按 Enter 启动或聚焦真实 IDE 窗口，也未在真实 IntelliJ IDEA 最近项目数据上验收。
  - 边界：只会发现 IDE 本地最近项目状态，不扫描任意未打开过的目录；IDEA 启动依赖可用的 `idea` / `idea64` 启动器。窗口聚焦依赖 IDE 标题包含项目名，自定义标题隐藏项目名时退回 IDE 自身单实例打开行为。
- 2026-12-20 至 2026-12-22 插件协议 v3 与首方独立包验证（ADR-0029，未发布）：
  - 原生 Rust worker 已接入统一 SDK 与进程监督器，归档 `runtime = native` 要求 `plugin.exe`；宿主按内容摘要释放 worker，支持运行中同 ID 升级并清理旧版本。
  - 能力面新增有界文件根读取、结构化进程启动、窗口控制、进程控制、电源/清空回收站/系统设置；宿主保留目标 guard、设置 URI 校验和二次确认。进程名称还支持 Windows `App Paths`，桌面应用不要求手工暴露完整路径。
  - 动态动作统一为 `plugin_command`，RPC 版本为 3；插件子 scope 可挂到 `host:<scope>`，静态导航不依赖空结果预热。动态查询已移到独立服务线程，带请求 ID、取消、超时和旧结果丢弃；UI 缓存键保留宿主完整 scope ID，修复了异步结果刚返回就因 worker 原始 scope ID 覆盖缓存键而被清空并重复查询的问题。
  - 首方包：`plugins/first-party/agent-sessions` 0.2.1（Codex / Claude Code / OpenCode；每个 Agent 可独立配置终端、IDE 或桌面模式及桌面启动程序；终端精确恢复、IDE 开项目、桌面仅启动；Codex 读取 `session_index.jsonl` 的 `thread_name`，Claude 优先 `customTitle`/`summary`，OpenCode 读取 `title`；查询只匹配会话名，不匹配会话 ID、项目目录或 Agent 名称；未命名会话不会用 ID 充当标题；多词加权搜索、UTF-8 字节上限、跳过注入上下文、只读会话前缀且不再按文件大小漏扫）、`developer-tools`（6 个工具 scope，复用 `crates/devtools-core`）、`system-tools`（5 个系统 scope，能力通过 broker）。
  - 打包产物：`artifacts/plugin-packages/com.pipit.agent-sessions.pipitpkg`（501,622 bytes，SHA-256 `5365057d3b58d2fb4bc09493dd5820205d553f1dba879bedba203a16809ae8eb`）、`com.pipit.developer-tools.pipitpkg`（432,116 bytes，SHA-256 `d2d74f468dcade0fa3640e6abeb1a647f9c1ae820025d9d5c45ffbf191d37864`）、`com.pipit.system-tools.pipitpkg`（467,037 bytes，SHA-256 `a62b0648da71977e3a006c94e38651f8889c7ff78c7ef9aeffd011410791d6f1`）。
  - 验证通过：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（355 项）和 `scripts/validate-first-party-plugins.ps1`。隔离脚本覆盖三包 validate、install、查询与 uninstall；Agent 会话 fixture 覆盖会话名索引、按 ID 查询必须为 0 条、超长中文标题、34 MiB 填充会话、中文多词搜索及每 Agent 独立模式。安装版对本机真实 Codex 数据扫描到 18 条，GUI 搜索 `pipit` 返回 2 个真实会话名；用完整会话 ID、ID 片段和项目目录查询均为 0 条。
  - 未覆盖/迁移边界：系统工具和开发者工具的独立包链路已拆出，但宿主旧入口暂仍双轨保留，不能在卸载包后消失；移除旧入口需要一次 GUI 回归。系统危险动作仅做 mock 映射和只读 query，未自动触发真实锁屏、关机、注销、清空回收站或结束进程。原生插件是受信代码而非沙箱；桌面端只保证启动，不保证定位指定会话。本机 Claude/OpenCode 无真实会话数据，且 Claude CLI 未安装；未按 Enter 启动任何真实 Agent、IDE 或终端窗口，也未对三者逐一完成真实恢复动作验收。包尚无发布签名。
