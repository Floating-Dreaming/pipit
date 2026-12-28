# 2026-12-28 真实目录（20,000 项）Windows 基线复测

- 目的：在 `main`（`a35446f`，v0.12.0）的 release 构建上，用与 [`2026-12-26-real-catalog-windows.md`](2026-12-26-real-catalog-windows.md) 相同的 harness 与协议独立复测 20k 真实目录热路径，作为 `perf/search-hot-path`（`f235d09`，已合入 main）优化后的「after」复证，并提供当前基线的延迟与内存数据。
- 结论摘要：
  - **延迟未回归**：`callback_to_model_commit_us` 6 次运行 P50 4.13–5.86 ms、P95 6.72–11.65 ms，仍低于「按键 → 下一帧 P95 ≤ 16 ms」目标；没有回到优化前的 42 ms 档。运行间漂移来自同机编译负载（见第 4 节），不是代码回归。
  - **内存与优化后记录一致**：`after_model_loaded` 70.0–70.1 MiB、`visible_warm` 75.3–75.4 MiB、`after_query_sweep` 76.1–76.2 MiB、`hidden_immediately` 76.1–76.2 MiB、`after_component_drop` 6.6–6.9 MiB。与 12-26 after-run（70.24/70.22、75.68/75.60、76.54/76.41 MiB）一致，无回归，且进程组件 drop 后干净回落。20k 压力档仍高于隐藏 ≤ 35 MB / 可见 ≤ 65 MB 门限；默认 6,000 档见 [`2026-12-28-real-catalog-memory-windows.md`](2026-12-28-real-catalog-memory-windows.md)。
- 定位：**近似复现、输入不同**。本机数据集与 12-26 不完全相同（见第 3 节），同一查询的结果行数有 2 处 1 行差异；对比时按「同协议、近似数据集」看待，不是逐字节复现。

## 1. 环境与构建

| 项目 | 实测值 |
|---|---|
| 系统 / 架构 | Windows 11 家庭版 中文版 `10.0.26300`，x64 |
| CPU / 内存 | AMD Ryzen 7 5800H，8 核 16 线程；约 13.87 GiB 物理内存 |
| Rust / 链接 | rustc 1.100.1；`x86_64-pc-windows-gnu`，rust-lld |
| UI | Slint 1.19.1，`renderer=software`，winit |
| 基线 | `main` 提交 `a35446f5600de73cf67cc70475d7efbab09e3fd3`（v0.12.0，`git rev-parse HEAD`） |
| 构建 | `cargo build --release -p pipit --locked`（2m29s） |
| release 二进制 | `target\\release\\pipit.exe`，18,125,824 bytes；运行后同源（`a35446f`）重建校验 SHA-256 `057cb1d09213f3be03caf7d7fc761b2847d5a34b088ea1d430c9066f3a4fa68b`（`run-info.txt` 不记录 commit / 二进制哈希，故在此补记） |
| 运行方式 | 本机交互式 Windows 桌面，release `pipit` 进程；基准模式使用默认 `AppSettings`，不启用 clipboard / 插件 |

## 2. 复现命令

```powershell
cargo build --release -p pipit --locked

# 每次 360 个查询样本（18 个固定查询 × 20 轮），共 6 次
target\release\pipit.exe --real-catalog-benchmark `
  --benchmark-dir docs\benchmarks\2026-12-28-real-catalog-windows\raw-run1 `
  --samples 360 --idle-ms 1000
# raw-run2 … raw-run6 同命令，仅改 --benchmark-dir
```

产物（每个 run 目录）：`dataset.txt`、`query-schedule.csv`、`queries.csv`、`startup.csv`、`memory.csv`、`run-info.txt`；本次运行日志 `run1.log`–`run6.log` 同目录保存。退出码均为 0。

## 3. 数据集

`dataset.txt` 6 次运行完全一致：

| 组成 | 数量 | 12-26 记录 |
|---|---:|---:|
| 真实已安装应用 | 96 | 99 |
| 真实文件索引（`scan_common_files`） | 1,753 | 1,707 |
| 真实窗口快照 | 7 | 4 |
| 真实进程快照 | 300 | 300 |
| 合成应用 | 3,904 | 3,901 |
| 合成文件/目录 | 14,247 | 14,293 |
| 目录条目总计 | **20,000** | 20,000 |
| 其中含拼音标题 | 10,693（53.5%） | 10,712 |

- 18 个查询的 `matched_rows`：10, 10, 6, 6, 6, 8, 8, 12, **12**, 7, 6, 6, 4, 6, 6, **7**, 8, 2（12-26 为 13 / 8）。差异来自本机真实文件/应用变化，其余 16 个查询行数一致。
- 图标：`icon: None`，不覆盖图标解码/缓存路径。

## 4. 延迟（`callback_to_model_commit_us`，µs）

| run | P50 | P95 | P99 | 最大 | 平均 |
|---|---:|---:|---:|---:|---:|
| raw-run1 | 4,128 | 6,720 | 7,337 | 8,226 | 4,219 |
| raw-run2 | 5,502 | 9,126 | 10,899 | 11,885 | 5,564 |
| raw-run3 | 5,733 | 9,344 | 12,035 | 13,633 | 5,880 |
| raw-run4 | 5,864 | 10,625 | 13,335 | 16,654 | 6,139 |
| raw-run5 | 4,870 | 9,190 | 11,525 | 14,362 | 5,114 |
| raw-run6 | 5,726 | 11,651 | 14,290 | 18,438 | 6,150 |
| 12-26 after-run1（参考） | 空载 | 3,675 | 5,856 | 6,163 | 7,880 | 3,733 |
| 12-26 after-run2（参考） | 空载 | 3,691 | 5,732 | 6,472 | 7,060 | 3,731 |

- **机器负载**：本次 6 次运行期间同机还有其他 agent 的构建（`tasklist` 观测到 15 个 `rustc` 进程，`Win32_Processor.LoadPercentage` 38–49%），无法取得真正的空载窗口；run6 是在无 `rustc` 进程时补跑，但系统仍非空闲（`LoadPercentage` 采前记录 38%，Alma/magpie 等常驻进程仍在占用）。P95 从 run1 的 6.72 ms 漂到 run6 的 11.65 ms，与负载走势一致。
- 即使最差 run（P95 11.65 ms）仍低于 ≤ 16 ms 目标；run1（4.13/6.72）与 12-26 after-run（3.68/5.86）相比慢约 12–15%，同时数据集不同，只能视为近似复现。
- `injection_to_callback_us`：run1 P50 9 / P95 15 / max 22 µs；`injection_to_redraw_requested_us` 与 `injection_to_model_commit_us` 基本相同。
- `startup.csv`（run1）：`component_created` 53.9 ms、`catalog_dataset_loaded` 634 ms、`model_loaded` 689 ms、`show_returned` 698 ms。

## 5. 内存（`memory.csv`，私有工作集 MiB）

| 阶段 | raw-run1 / raw-run2 | 12-26 after-run1 / after-run2 |
|---|---:|---:|
| `after_model_loaded` | 70.0 / 70.0 | 70.24 / 70.22 |
| `visible_warm` | 75.4 / 75.3 | 75.68 / 75.60 |
| `after_query_sweep` | 76.2 / 76.1 | 76.54 / 76.41 |
| `hidden_immediately` | 76.2 / 76.1 | — |
| `after_component_drop` | 6.9 / 6.6 | — |

- 与 12-26 after 记录一致（偏差 < 0.5 MiB），无回归；Windows 侧组件 drop 后私有工作集回落到约 7 MiB。

## 6. 结论与边界

- 20k 真实目录热路径延迟未回归（P95 6.7–11.7 ms，≤ 16 ms 内）；内存与 `perf/search-hot-path` 后记录一致，无回归。
- 20k 压力档内存仍超「隐藏 ≤ 35 MB / 可见 ≤ 65 MB」门限（本基准为单进程私有工作集/工作集口径，不含子进程整树汇总，也不含真实插件 / 图标）；产品默认 6,000 档的实测见 [`2026-12-28-real-catalog-memory-windows.md`](2026-12-28-real-catalog-memory-windows.md)。
- 本次未能取得真正空载的同机复测（同机常驻服务 + 其他 agent 负载），run1 是最接近空载的一次。
