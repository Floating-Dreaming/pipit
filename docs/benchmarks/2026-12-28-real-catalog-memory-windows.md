# 2026-12-28 Windows 真实目录内存相位：默认 6,000 档与 20k 压力档

- 目的：在 `main`（`a35446f`，v0.12.0）的 release 构建上，用现有 `--real-catalog-benchmark` 分别测量「默认 6,000 档」与「20k 压力档」的内存相位，判断是否超过隐藏主进程私有内存 ≤ 35 MB、可见总进程树 ≤ 65 MB 门限，并确认现有 harness 能否测量「按 Esc 隐藏后 10 s」的内存。
- 结论摘要：
  - **6,000 档未超门限**：隐藏相位私有工作集 `hidden_immediately` 30.37 / 29.16 MiB、`after_event_loop` 27.32 / 26.12 MiB（run1 / run2），均 ≤ 35 MB；可见稳态私有工作集 29.56 / 29.53 MiB、总工作集 52.42 / 52.42 MiB，查询后峰值 30.37 / 30.64 MiB（私有）与 54.34 / 54.64 MiB（总），两种口径均 ≤ 65 MB。
  - **20k 档超过门限**：隐藏相位私有工作集 `hidden_immediately` 76.21 / 76.22 MiB、`after_event_loop` 73.17 / 73.17 MiB，> 35 MB；可见稳态私有工作集 75.40 / 75.30 MiB、总工作集 98.28 / 98.16 MiB，两种口径均 > 65 MB。
  - **现有 harness 不能测「按 Esc 隐藏后 10 s」**：目前只采样 `hidden_immediately`、`after_event_loop` 和 `after_component_drop`；隐藏后立即 `quit_event_loop()`，`--idle-ms` 只作用于可见空闲阶段，且基准是直接调用 `view.hide()` 而非 Esc 事件路径。需要的开关/采样点见第 6 节（只给方案，未改代码）。
- 方法学提醒：本基准的 6,000 档与 20k 档**都是 real-catalog benchmark 目录模型数据**（`AppSettings::default()`、不加载插件、无图标、无真实 worker）；6,000 档的合成填充方式见第 3 节。所以 6,000 档通过只证明「6,000 条热目录的模型加载 + 软件渲染基准路径」在门限内，不等于带真实配置/插件/图标缓存的完整产品启动在隐藏 10 s 后已验收。

## 1. 环境与构建

| 项目 | 实测值 |
|---|---|
| 系统 / 架构 | Windows 11 家庭版 中文版 `10.0.26300`，x64 |
| CPU / 内存 | AMD Ryzen 7 5800H，8 核 16 线程；约 13.87 GiB 物理内存 |
| Rust / 链接 | rustc 1.100.1；`x86_64-pc-windows-gnu`，rust-lld |
| UI | Slint 1.19.1，`renderer=software`，winit |
| 基线 | `main` 提交 `a35446f`（v0.12.0） |
| release 二进制 | `target\release\pipit.exe`，18,125,824 bytes，SHA-256 `057cb1d09213f3be03caf7d7fc761b2847d5a34b088ea1d430c9066f3a4fa68b`（20k 档使用未修改 main 构建） |

### 6,000 档的构建说明（重要）

现有 `--real-catalog-benchmark` 在 `apps/launcher/src/main.rs:409` 固定调用 `build_real_catalog(REAL_CATALOG_TARGET)`，而 `REAL_CATALOG_TARGET = 20_000`（`apps/launcher/src/benchmark.rs:13`），**没有** 6,000 档的 CLI 开关。为按任务要求在同一 harness 上实测 6,000 档，本次临时把 `benchmark.rs:13` 的常量从 `20_000` 改为 `6_000`，执行 `cargo build --release -p pipit --locked` 后运行两次；测完已还原该文件并恢复 main 的 20k release 二进制。业务代码未改动，最终工作树只新增本记录和原始数据目录。

## 2. 复现命令

```powershell
# 20k 压力档（main a35446f，未修改源码）
target\release\pipit.exe --real-catalog-benchmark `
  --benchmark-dir docs\benchmarks\2026-12-28-real-catalog-memory\pressure-20k-run1 `
  --samples 360 --idle-ms 1000
target\release\pipit.exe --real-catalog-benchmark `
  --benchmark-dir docs\benchmarks\2026-12-28-real-catalog-memory\pressure-20k-run2 `
  --samples 360 --idle-ms 1000

# 6,000 档：临时把 apps/launcher/src/benchmark.rs:13 的
# REAL_CATALOG_TARGET 从 20_000 改为 6_000，重新 cargo build --release -p pipit --locked
target\release\pipit.exe --real-catalog-benchmark `
  --benchmark-dir docs\benchmarks\2026-12-28-real-catalog-memory\default-6000-run1 `
  --samples 360 --idle-ms 1000
target\release\pipit.exe --real-catalog-benchmark `
  --benchmark-dir docs\benchmarks\2026-12-28-real-catalog-memory\default-6000-run2 `
  --samples 360 --idle-ms 1000

# 测完还原 benchmark.rs，恢复 main 二进制
```

每次运行均退出码 0；`memory.csv` 的采样口径为进程自身 `GetProcessMemoryInfo`（`private_working_set_bytes`、`private_commit_bytes`、`working_set_bytes`、`shared_commit_bytes`）。

## 3. 数据集

两档都由 `benchmark::build_real_catalog(target)` 构建：真实已安装应用 96、真实文件 1,753（`scan_common_files(6_000)` 在本机扫到的数量，不是 6,000）、真实窗口 7、真实进程 300，其余由 fixture 合成补齐到 target；`total` 是应用 + 文件条目数（不含窗口/进程/内置命令）。

| 数据集字段 | 6,000 档（run1/run2 相同） | 20k 档（run1/run2 相同） |
|---|---:|---:|
| `target` | 6,000 | 20,000 |
| `real_apps` | 96 | 96 |
| `real_files` | 1,753 | 1,753 |
| `real_windows` | 7 | 7 |
| `real_processes` | 300 | 300 |
| `synthetic_apps` | 1,104 | 3,904 |
| `synthetic_files` | 3,047 | 14,247 |
| `total` | 6,000 | 20,000 |
| `pinyin_entries` | 2,589 | 10,693 |
| 实际 `Command` 总数（含 41 内置命令 + 7 窗口 + 300 进程） | 6,348 | 20,348 |

说明：产品默认文件索引上限是 6,000 个文件；本机真实文件只有 1,753 个，因此 6,000 档用 benchmark 既有的「20% 合成应用份额 + 其余合成文件」规则补到 6,000 条应用/文件。它近似「文件索引打满 6,000 上限」的量级，但不是「6,000 个真实文件 + 96 应用」的精确分布，也不含插件命令、图标解码或真实 `AppSettings`。

## 4. 内存相位实测

单位 MiB；每格为 `run1 / run2`。完整逐字节数据见各 run 目录的 `memory.csv`。

### 4.1 私有工作集（`private_working_set_bytes`，隐藏门限主口径）

| 阶段（`memory.csv` phase） | 6,000 档 run1 / run2 | 20k 档 run1 / run2 |
|---|---:|---:|
| 组件创建后 `after_component_created` | 2.25 / 2.23 | 2.26 / 2.25 |
| 模型加载后 `after_model_loaded` | 24.88 / 24.85 | 70.03 / 70.07 |
| show 前 `before_show` | 24.88 / 24.86 | 70.05 / 70.09 |
| 窗口已显示 `shown_before_event_loop` | 24.89 / 24.86 | 70.31 / 70.37 |
| 可见事件循环后 `visible_after_event_loop` | 29.32 / 29.51 | 74.96 / 75.08 |
| 可见预热稳态 `visible_warm` | 29.56 / 29.53 | 75.40 / 75.30 |
| 可见空闲结束（稳态）`visible_idle_end` | 29.56 / 29.53 | 75.40 / 75.30 |
| 查询扫描结束 `after_query_sweep` | 30.37 / 30.64 | 76.21 / 76.22 |
| hide 后立即 `hidden_immediately` | 30.37 / 29.16 | 76.21 / 76.22 |
| 事件循环退出后（drop 前）`after_event_loop` | 27.32 / 26.12 | 73.17 / 73.17 |
| 组件与 state drop 后 `after_component_drop` | 5.94 / 6.11 | 6.74 / 6.86 |

### 4.2 总工作集（`working_set_bytes`，含共享页；可见整树口径参考）

| 阶段 | 6,000 档 run1 / run2 | 20k 档 run1 / run2 |
|---|---:|---:|
| 组件创建后 `after_component_created` | 14.91 / 14.89 | 14.91 / 14.90 |
| 模型加载后 `after_model_loaded` | 39.34 / 39.34 | 84.51 / 84.56 |
| 窗口已显示 `shown_before_event_loop` | 39.88 / 39.87 | 85.32 / 85.39 |
| 可见事件循环后 `visible_after_event_loop` | 51.92 / 52.14 | 97.58 / 97.70 |
| 可见预热稳态 `visible_warm` | 52.42 / 52.42 | 98.28 / 98.16 |
| 可见空闲结束（稳态）`visible_idle_end` | 52.42 / 52.42 | 98.28 / 98.16 |
| 查询扫描结束 `after_query_sweep` | 54.34 / 54.64 | 100.20 / 100.18 |
| hide 后立即 `hidden_immediately` | 54.37 / 53.20 | 100.23 / 100.22 |
| 事件循环退出后（drop 前）`after_event_loop` | 51.34 / 50.17 | 97.20 / 97.19 |
| 组件与 state drop 后 `after_component_drop` | 30.17 / 30.38 | 30.98 / 31.09 |

补充：`private_commit_bytes`、`shared_commit_bytes` 也在各 run 的 `memory.csv` 中；`shared_commit_bytes` 全程约 6.34 MiB，与数据集大小基本无关。模型加载增量（`after_model_loaded - after_component_created`）：6,000 档 22.62 / 22.61 MiB，20k 档 67.77 / 67.82 MiB；20k 档的每真实/合成条目平均约 3.38 KiB（含所有 Catalog 命令；仅按 20k 应用/文件算约 3.45 KiB）。

## 5. 门限判断（6,000 档 vs 20k 档）

门限来自 `docs/architecture-and-mvp.md`：隐藏主进程私有内存 ≤ 35 MB；文件面板可见时核心进程树 ≤ 65 MB。本基准只启动单个 `pipit.exe`（demo/benchmark 模式不加载插件，无子进程 worker），所以这里「进程树」就是主进程本身；同时列出私有工作集与总工作集，避免口径歧义。

| 档位 | 隐藏相位（主进程私有工作集） | 可见相位（稳态 / 查询后峰值） | 判定 |
|---|---|---|---|
| **6,000 档** | `hidden_immediately` 30.37 / 29.16 MiB；`after_event_loop` 27.32 / 26.12 MiB | 私有：稳态 29.56 / 29.53，查询后 30.37 / 30.64；总工作集：稳态 52.42 / 52.42，查询后 54.34 / 54.64 | **两项门限均通过**：隐藏最差 30.37 ≤ 35（余量 4.63 MiB），可见最差总工作集 54.64 ≤ 65（余量 10.36 MiB），私有可见 30.64 也远低于 65 |
| **20k 档** | `hidden_immediately` 76.21 / 76.22 MiB；`after_event_loop` 73.17 / 73.17 MiB | 私有：稳态 75.40 / 75.30，查询后 76.21 / 76.22；总工作集：稳态 98.28 / 98.16，查询后 100.20 / 100.18 | **两项门限均超过**：隐藏最小 73.17 > 35（超 38.17 MiB）；可见仅私有工作集 75.30 > 65，总工作集 98.16 > 65 |

注意：这里「隐藏相位」是 hide 调用后立即和事件循环刚退出时的读数，**不是**隐藏 10 s 后的读数；隐藏 10 s 的测法缺口见第 6 节。6,000 档的隐藏余量 4.63 MiB 是按最差的 `hidden_immediately` 算的；`after_event_loop` 余量约 7.7 MiB。

## 6. 现有 harness 能否测「按 Esc 隐藏后 10 s」内存？

**结论：不能。** 现有 `--real-catalog-benchmark` 没有隐藏后停留采样，也没有走 Esc 事件路径：

1. **没有 10 s 隐藏停留**：`apps/launcher/src/main.rs::start_query_sweep` 在查询扫描结束后依次执行 `view.hide()` → `record_memory("hidden_immediately")` → `slint::quit_event_loop()`。事件循环返回后立即记录 `after_event_loop`，随后 `drop(view)` / `drop(state)` 并记录 `after_component_drop`。`--idle-ms` 只控制可见状态从 `visible_warm` 到 `visible_idle_end` 的空闲观察窗口，不作用于隐藏后。
2. **没有走 Esc 隐藏路径**：基准直接调用 `view.hide()`（`crates/ui/src/lib.rs::hide_launcher_window`，会触发 `launcher_hidden`，进入 `shell/events/window.rs::on_launcher_hidden` 做状态清理）。真实 Esc 路径在 `apps/launcher/src/shell/events/query.rs::on_escape_pressed` 中还会先尝试关闭工具/重置作用域，且 Windows 上 hide 后会调用 `activate_window(last_foreground_window())` 恢复前一个前台窗口；基准不发送 Esc 键，也不执行这一步前景窗口恢复。
3. **没有子进程树采样**：`apps/launcher/src/windows_metrics.rs::sample_current_process` 只采样当前进程；基准模式不加载插件，所以本次「进程树 = 主进程」成立；如果测真实默认配置（带插件 worker），现有 `memory.csv` 不能直接给出总进程树内存。
4. **基准不是完整默认产品配置**：`demo_mode` 使用 `AppSettings::default()`、`installed_plugins = Vec::new()`、无图标、不同步 bundled 插件（见 `apps/launcher/src/main.rs` 的 `demo_mode` 分支）。因此 6,000 档测的是「目录模型 + 软件渲染基准路径」，不是带真实设置/插件/图标缓存的产品启动。

需要补的采样点/开关（仅方案，本次未改代码）：

- 在 CLI 增加 `--hidden-probe-ms <N>`（建议复用/校验上限，如 0–3,600,000，默认 0 保持现有行为；与 `--idle-ms` 分开，避免改变现有基准语义）。当 `start_query_sweep` 调用 `view.hide()` 后，不立即 `quit_event_loop()`，而是启动一个 `TimerMode::SingleShot` N ms 定时器；回调中记录 `hidden_after_<N>ms`（N=10,000 即「隐藏后 10 s」），然后退出事件循环。若要观察衰减曲线，可在同一隐藏停留窗口内增加有界采样点（如 `hidden_1s`、`hidden_5s`、`hidden_10s`），仍用一个 timer 序列或固定间隔重复 timer，避免无界采样。
- 在 `hidden_immediately` 之前/之后可保留现有相位，新增的 `hidden_after_10s` 记录在事件循环仍存活、真正的隐藏驻留之后；不要用 `after_event_loop` 或 `after_component_drop` 代替 10 s 隐藏态。
- 为严格对齐「按 Esc」：增加 `--benchmark-escape-hide`（或等价的测试 hook），从基准路径发出 `UiEvent::EscapePressed` / 调用 `on_escape_pressed`，并记录是否执行 Windows 前景窗口恢复。若只关心主进程内存，当前 `view.hide()` 与 Esc 路径共享 `hide_launcher_window` 和 `on_launcher_hidden`，但 Esc 分支的工具/作用域判断和前景窗口恢复仍需在正式验收时覆盖。
- 若要测「可见/隐藏总进程树」且包含默认插件 worker：在采样器增加按父子关系汇总子进程工作集（有界遍历）或改为启动真实安装版并记录进程树；当前 `memory.csv` 只有单进程。
- 为避免 6,000 档每次都要改常量：增加 `--real-catalog-items <N>`（或 `--real-catalog-target <N>`）传给 `build_real_catalog(target)`，并校验与 `--items` 互斥；同时可在 benchmark 记录 `target` 到 `run-info.txt`（现在只有 `dataset.txt` 有 `target`，run-info 仍写 `items=0`）。

## 7. 附：Command 字段成本临时实测（20k 档）

为回应 PM「顺手量一下 `Command` 的 per-field 成本，尤其是 `keyword_search` 占用」，在临时测量构建中（修改仅用于测量：在 `SearchText` 上临时加容量汇总方法、在 `Catalog` 上临时遍历所有命令累加字段容量并在 `main.rs` 打印；**已全部还原，未留在工作树**）对 `build_real_catalog(20_000)` 的 20,348 个 `Command`（20,000 应用/文件 + 7 窗口 + 300 进程 + 41 内置命令）统计实际容量。

| 字段 | 20k 合计 (MiB) | 每 Command (B) | 说明 |
|---|---:|---:|---|
| `keyword_search` 合计 | **22.39** | **1,153.7** | `Vec<SearchText>` 缓冲 17.08 MiB（880.4 B/条）+ 内部堆 5.30 MiB（273.3 B/条） |
| `Command` 结构体本身（含内联字段/各 Vec 头） | 15.99 | 824.0 | `size_of::<Command>() = 824` |
| `title_search` 堆部分 | 3.34 | 172.3 | 内联部分在结构体 824 B 内 |
| `keywords` Vec 缓冲 | 2.28 | 117.7 | |
| `keywords` 字符串堆 | 0.35 | 17.9 | |
| `item` 字符串（title/subtitle/description/group/icon 等） | 3.29 | 169.7 | |
| `match_haystack` | 2.62 | 135.0 | |
| `title_lower` / `subtitle_lower` / `group_lower` | 0.78 | 40.0 | |
| `context_target` 堆 | 0.89 | 46.0 | |
| `action` 常见路径/字符串堆 | 0.89 | 45.6 | 只统计常见变体，其他变体归入未计入部分 |
| 上述已计字段合计 | 52.82 | 2,721.9 | 占 `after_model_loaded - after_component_created` 67.8 MiB 的 78% |
| 未计入部分（`Vec<Command>` 容量、分配器开销、未覆盖 Action 变体等） | 约 14.98 | 约 765 | 由差值得到，非单独采样 |

- `keyword_search` 单项约 22.39 MiB，占 20k 档模型加载实测增量（约 67.8 MiB）的 **33.0%**，占上述已计字段容量的 **42.4%**；平均每条约 1.13 KiB。该值是当前 20k 数据集的实际容量成本（含重复的相同 keyword）；若按 operator/reviewer 的方向共享相同 keyword 的 `SearchText`，可省上限约 22 MiB 减去唯一 keyword 仍需保留的少量副本（本任务只测量，不实施优化）。
- 6,000 档 vs 20k 档模型增量差为 45.15 / 45.21 MiB（14,000 条差异，约 3.30–3.31 KiB/条），与 20k 档字段统计的每条约 2.72 KiB 已计字段 + 未计开销量级一致。

## 8. 产物

- 原始数据：
  - [`default-6000-run1/`](default-6000-run1/) 与 [`default-6000-run2/`](default-6000-run2/)
  - [`pressure-20k-run1/`](pressure-20k-run1/) 与 [`pressure-20k-run2/`](pressure-20k-run2/)
- 每个目录包含：`run-info.txt`、`dataset.txt`、`query-schedule.csv`、`queries.csv`、`startup.csv`、`memory.csv`。
- 本次工作树最终只新增本记录与上述原始数据目录；临时测量的源码修改均已还原，`apps/launcher/src/benchmark.rs` 与 `main` 一致（`REAL_CATALOG_TARGET = 20_000`）。

## 9. 限制

- 仅 Windows x64 + 软件渲染；macOS 未测。
- 基准使用真实本机应用/文件/窗口/进程快照 + 合成补齐，合成比例高（6,000 档合成 4,151 / 6,000，20k 档合成 18,151 / 20,000），换机器真实应用/文件数量会变化。
- 基准不加载插件、不启用图标解码、不读取真实 `AppSettings`（`demo_mode` 使用默认设置）；因此电子表格中的「6,000 档通过」不能替代带真实配置/插件/图标的完整产品 10 s 隐藏态验收。
- 隐藏相位是 `hidden_immediately` / `after_event_loop` 的即时读数，不是按 Esc 隐藏 10 s 的读数；后者需要第 6 节的开关。
- `after_component_drop` 后仍残留约 5.9–6.9 MiB 私有工作集（高于组件创建前的进程基线约 2.25 MiB），这是同进程 drop 后的残留，不等同于进程退出后的 RSS；本次未做分配器回收归因。
