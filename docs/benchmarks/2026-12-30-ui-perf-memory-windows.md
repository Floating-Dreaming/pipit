# 2026-12-30 v0.13.2 内存 / 性能与 UI 修复实测（Windows 11 x64）

- 分支：`fix/ui-perf-v0.13.4`（基于 `origin/main` `0fffdd5`，ADR-0068）
- 目的：复核用户反馈的 v0.13.2 内存涨到 100+ MB、卡顿、设置页 CPU、整面板拖拽、多层边框与圆角；并排查浏览器历史 / Agent 会话搜不到的问题。

## 1. 基准（real-catalog 20k，release）

```powershell
cargo build --release -p pipit --locked
.\target\release\pipit.exe --real-catalog-benchmark `
  --benchmark-dir docs\benchmarks\2026-12-30-ui-perf-windows\run1 `
  --samples 360 --idle-ms 1000
```

- 原始数据：`docs/benchmarks/2026-12-30-ui-perf-windows/run1/`（`dataset.txt`、`queries.csv`、`startup.csv`、`memory.csv`、`run-info.txt`）
- `callback_to_model_commit_us`（360 次查询）：**P50 2.40 ms / P95 4.50 ms / max 5.60 ms**（≤ 16 ms 门限；`docs/benchmarks/2026-12-29-nav-inline-windows.md` 基线 P95 5.07–5.31 ms）。
- 主进程内存（MiB，`private_working_set` / `working_set`）：
  - `after_model_loaded`：38.2 / 52.6
  - `visible_warm`：43.6 / 66.4
  - `after_query_sweep`：44.2 / 68.1
  - `hidden_immediately`：44.2 / 68.2
  - `after_event_loop`：41.1 / 65.1
  - `after_component_drop`：6.2 / 30.4
- 启动：`component_created` 26.9 ms、`catalog_dataset_loaded` 202.6 ms、`model_loaded` 230.2 ms、`visible_event_loop_probe` 292.0 ms。
- 说明：该基准为 demo/real-catalog 路径，不加载 inline 插件 worker；进程树内存见下节隔离实例实测。

## 2. 隔离实例真机实测（复制用户 v0.13.2 数据目录，独立 `LOCALAPPDATA`）

- 环境：Windows 11 x64，150% DPI，release 二进制，Slint 1.19.1 `renderer=software`。

### 2.1 设置页空闲 CPU（之前 100%）

- v0.13.2（`%LOCALAPPDATA%\Programs\Pipit\pipit.exe`）：打开设置后前 8s 为 0%，第 9–12s 起主进程持续 **100% 单核**（`PipitSettings` 9s/13s Timer 触发漂移光晕 + 扫光条的连续 x/y 动画，软件渲染器全窗重绘）。
- 新构建：打开设置后连续 11s 采样 **0%**（无 Timer / 无 `animate`，仅静态 accent 光晕）。

### 2.2 整面板拖拽（之前仅顶部空条可拖）

- v0.13.2 真实鼠标注入：拖动顶栏图标左侧空区移动 (+96, +64) 物理像素；拖动搜索输入区 / 底栏均为 `moved=0,0`。
- 新构建：`WindowMoveArea` 包裹整个面板后：
  - 拖动搜索输入区：窗口移动（+67, +42 逻辑采样）；
  - 拖动底栏空白：窗口移动（+67, +34）；
  - 设置页内容区拖动：窗口移动（+47, +34）；
  - 点击输入框后键入仍追加文本（`code` → `codex`），清空按钮、行点击、设置按钮由 `pipit-ui` 像素/事件单测覆盖并通过。

### 2.3 内存（inline worker 生命周期）

- v0.13.2 隔离实例：输入触发 4 个首方 inline worker（developer-tools / ide-projects / system-tools / web-search），单进程工作集 3.8–5.1 MB，合计约 **16.6 MB**，空闲后约 17–27s 才退出（30s 超时）；主进程活跃工作集约 48.8 MB，进程树合计约 **65.3 MB**（用户机器若叠加剪贴板图片/更多 worker 会更高）。
- 新构建：
  - `inline_idle_timeout = 5s`，最后一次输入后 worker 在约 2–5s 内退出（实测 t=3s 时 `workers=0`，进程树回到主进程 48.6 MB）；
  - 队列让位（`yield_if_idle`）保证 lane 满时排队插件不再等 30s；
  - 隐藏窗口 / 「释放空闲缓存」立即调用 `release_idle_workers()`（最终 GUI 测试中设置页停留 11s 后 `workers=0`）；
  - `PerfMonitor.tree_ws_mb` 改用 Toolhelp32 汇总当前进程与子进程工作集（Windows 单测覆盖）。
- 主进程优化：空 inline 结果不再触发 `refresh_current_view_cached`（每个查询最多省去 8–10 次全量视图重建）；查询级隐式内容扫描 debounce 300ms → **650ms**、预算 1500→**300 文件** / 512→**160 KiB**（显式 `in:` / `find:` 保持 1500 文件 / 512 KiB）；设置页移除全屏漂移动画。

### 2.4 浏览器历史与 Agent 会话排查

- 浏览器历史：用户安装的 v0.13.2 内置 web-search worker 在本机数据上对 `github` / `code` / `http` 均返回 `count=0`（v0.13.2 的 `discover_history_sources` 对 User Data 深扫 3 层，400 条上限被 `Cache`/`ZxcvbnData` 等耗尽，永远扫不到 `Default\History`；commit `f0525ee` 已在 v0.13.3 修复，用户尚未升级）。将当前分支 `plugins/first-party/web-search` 重新打包（`plugin pack` / `plugin validate`）替换后，同一用户数据上 `history --query github` 返回 **10 条**（Chrome/Edge 的 GitHub 历史），全局查询 `github` 显示「浏览器历史」分组（截图 `pipit-result-github.png`）。
- 当前 Pipit **没有读取浏览器当前打开标签页（tabs）的数据源**：web-search 只索引 Chromium/Firefox/Safari 历史数据库（标题 + URL）与搜索引擎 URL 模板；窗口切换只列顶层窗口，不拆浏览器标签页。
- Agent 会话：用户 `%LOCALAPPDATA%\Pipit\installed-plugins\state.conf` 中留有 12/27 写入的 `com.pipit.agent-sessions=disabled`，插件处于停用状态，因此全局搜索不会启动它。`pipit plugin enable com.pipit.agent-sessions` 启用后，`plugin smoke` 对 `pipit` / `code` / `修复` / `opencode` 各返回 8–10 条 Codex/Claude/OpenCode 会话；全局查询 `github` 显示「Agent 会话 11」分组。已在本机真实配置中恢复启用，重启 Pipit 后生效。
