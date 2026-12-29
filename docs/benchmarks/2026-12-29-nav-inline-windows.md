# 2026-12-29 N3（首方 inline + 剪贴板直出）前后基准：真实目录 20,000 项 Windows

- 目的：按 N3 契约 K6′ 第 7 条，对 `feat/nav-inline`（首方 inline：agent-sessions / ide-projects 顶层 scope，以及剪贴板直出兼容）在修复前后各跑一次 `--real-catalog-benchmark`，确认「按键 → 下一帧」P95 仍 ≤ 16 ms，并留存前后对比数字。
- 结论摘要：
  - **P95 均在门限内**：before（`efc13b8`）3 次运行 `callback_to_model_commit_us` P95 = 4.86–4.97 ms；after（N3 分支）3 次运行 P95 = 5.07–5.31 ms。两者都远低于 ≤ 16 ms 目标；差异在 0.1–0.4 ms 量级，与同机 run-to-run 波动一致。
  - **数据集完全一致**：6 次运行的 `dataset.txt` 逐字节相同（`diff` 通过），20,000 项目标不变。
  - 变慢/变快的方向：P50 2.95–3.09 ms → 2.96–3.24 ms；P95 4.86–4.97 ms → 5.07–5.31 ms。按「同机、同协议、近似空载」比较，N3 未引入有意义的回归；逐次 run 的最大单次样本 5.85–6.31 ms（after）与 5.89–6.77 ms（before）互有高低。
- 定位：**同机前后对比**；两次构建在不同 worktree 中各自 runs 之间共享同一台机器，运行期间无其它 `cargo`/`rustc` 进程，未做精确 CPU 亲和性绑定。

## 1. 环境与构建

| 项目 | 实测值 |
|---|---|
| 系统 / 架构 | Windows 11 家庭版 中文版，x64 |
| CPU / 内存 | AMD Ryzen 7 5800H（8 核 16 线程）；约 13.86 GiB 物理内存 |
| Rust / 链接 | rustc 1.100.1；`x86_64-pc-windows-gnu`，rust-lld |
| UI | Slint 1.19.1，`renderer=software`，winit |
| before 基线 | `origin/main` `efc13b8b70e320caca3f49509527896c5765c47d`（N1 合入后的 main），worktree `D:/code/pipit-wt/nav-bench-base` |
| after 分支 | `feat/nav-inline`（N3 提交，基线 `efc13b8` + K6′/K7 改动），worktree `D:/code/pipit-wt/nav-inline` |
| 构建 | 两侧各 `cargo build --release -p pipit --locked`（16:11–16:20 UTC 区间；并行构建，单侧约 5–7 分钟） |
| before 二进制 | `nav-bench-base/target/release/pipit.exe`，18,281,984 bytes；SHA-256 `6decfd70e530e3d885272476c91a1ee9e5b8d832b4e69806aab75252f46300bb` |
| after 二进制 | `nav-inline/target/release/pipit.exe`，18,288,640 bytes；SHA-256 `c847ff7ed626456eb01437b1f32e4b1003384937e4296695ea1d35378d4e5538` |
| 运行方式 | 本机交互式 Windows 桌面，release `pipit` 进程；基准模式使用默认 `AppSettings`（不启用 clipboard 历史条目、不加载随附插件，与 12-28 记录一致） |

## 2. 复现命令

```powershell
# before：基线 worktree（efc13b8）
cd D:\code\pipit-wt\nav-bench-base
cargo build --release -p pipit --locked
.\target\release\pipit.exe --real-catalog-benchmark `
  --benchmark-dir D:\code\pipit-wt\nav-inline\docs\benchmarks\2026-12-29-nav-inline-windows\before-run1 `
  --samples 360 --idle-ms 1000
# before-run2 / before-run3 同命令，仅改 --benchmark-dir

# after：N3 分支 worktree
cd D:\code\pipit-wt\nav-inline
cargo build --release -p pipit --locked
.\target\release\pipit.exe --real-catalog-benchmark `
  --benchmark-dir D:\code\pipit-wt\nav-inline\docs\benchmarks\2026-12-29-nav-inline-windows\after-run1 `
  --samples 360 --idle-ms 1000
# after-run2 / after-run3 同命令，仅改 --benchmark-dir
```

- 每次 360 个查询样本（18 个固定查询 × 20 轮）；6 次运行退出码均为 0。
- 产物：每个 run 目录下 `dataset.txt`、`queries.csv`、`query-schedule.csv`、`startup.csv`、`memory.csv`、`run-info.txt`（`package_version=0.13.2`、`slint_version=1.19.1`、`renderer=software`、`backend=winit`）。
- 运行日志均为空（stdout/stderr 无输出），退出码 0。

## 3. 数据集

6 次运行 `dataset.txt` 完全一致（`diff before-run1/dataset.txt after-run1/dataset.txt` 无差异）：

| 组成 | 数量 |
|---|---:|
| 真实已安装应用 | 95 |
| 真实文件索引 | 1,752 |
| 真实窗口快照 | 6 |
| 真实进程快照 | 300 |
| 合成应用 | 3,905 |
| 合成文件/目录 | 14,248 |
| 目录条目总计 | **20,000** |
| 其中含拼音标题 | 10,694 |

## 4. 延迟（`callback_to_model_commit_us`，µs）

| run | P50 | P95 | P99 | 最大 | 平均 |
|---|---:|---:|---:|---:|---:|
| before-run1 | 2,986 | 4,935 | 5,527 | 6,771 | 3,065.0 |
| before-run2 | 3,088 | 4,965 | 5,623 | 6,068 | 3,122.3 |
| before-run3 | 2,952 | 4,855 | 5,380 | 5,888 | 3,001.2 |
| after-run1 | 3,242 | 5,307 | 5,754 | 6,309 | 3,335.8 |
| after-run2 | 2,956 | 5,145 | 5,798 | 6,165 | 3,100.7 |
| after-run3 | 3,004 | 5,073 | 5,421 | 5,851 | 3,115.6 |

- 按键注入 → 回调（`injection_to_callback_us`）：before P50 4 / P95 8 µs（max 22–49 µs）；after P50 4–5 / P95 7–12 µs（max 20–30 µs）。
- `callback_to_model_commit_us` 的 after P95（5.07–5.31 ms）相对 before（4.86–4.97 ms）高约 0.1–0.4 ms，仍在 ≤ 16 ms 目标下留有约 3× 余量；同机逐次运行波动（P95 极差 before 0.11 ms、after 0.23 ms）说明该差异属于噪声量级。
- 本轮 `queries.csv` 仅记录延迟与命中行数，无逐行明细差异需要解释。

## 5. 启动与内存（参考，非门禁）

- `startup.csv`（after-run1）：`component_created` 29.1 ms、`catalog_dataset_loaded` 203.8 ms、`model_loaded` 233.6 ms、`show_returned` 237.8 ms、`visible_event_loop_probe` 301.4 ms。before 与 after 同一阶段未出现数量级差异。
- `memory.csv`（after-run1，私有工作集）：`after_model_loaded` 38.4 MiB、`visible_warm` 43.7 MiB、`after_query_sweep` 44.3 MiB、`after_component_drop` 6.5 MiB。20k 压力档内存口径与 12-28 记录同源，本次不重复展开。

## 6. 产物

- `before-run1/` … `before-run3/`：基线 `efc13b8` release 二进制 3 次运行原始 CSV。
- `after-run1/` … `after-run3/`：`feat/nav-inline`（N3）release 二进制 3 次运行原始 CSV。
