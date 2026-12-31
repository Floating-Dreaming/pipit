# 2027-01-01 默认搜索分层与 Tab 按需搜索实测（Windows 11 x64）

- 分支：`fix/ui-perf-v0.13.4`（包含 ADR-0070/ADR-0071）；Windows 11 x64，release 二进制，Slint 1.19.1，renderer=software。
- 目的：验证默认「全部」只搜索热来源（应用/开发者工具/系统设置/网页快捷链接/命令）、深度来源仅在对应 Tab 或显式搜索时触发，并记录真实 20k 目录基准。

## 1. 基准（real-catalog 20k，release）

```powershell
cargo build --release -p pipit --locked
.\target\release\pipit.exe --real-catalog-benchmark `
  --benchmark-dir docs\benchmarks\2027-01-01-default-search-windows\run1 `
  --samples 360 --idle-ms 1000
```

- 原始数据：`docs/benchmarks/2027-01-01-default-search-windows/run1/`（`dataset.txt`、`queries.csv`、`startup.csv`、`memory.csv`、`run-info.txt`）。
- `callback_to_model_commit_us`（360 次查询）：**P50 117 us / P95 456 us / max 889 us**（≤ 16 ms 门限；基线见 `docs/benchmarks/2026-12-30-ui-perf-memory-windows.md` P95 4.50 ms）。
- 主进程内存（MiB，`private_working_set` / `working_set`）：
  - `after_model_loaded`：42.4 / 81.5
  - `visible_warm`：40.8 / 89.3
  - `after_query_sweep`：41.3 / 90.5
  - `hidden_immediately`：13.7 / 62.9
  - `after_event_loop`：10.7 / 59.9
  - `after_component_drop`：9.0 / 58.2
- 启动：`component_created` 28.4 ms、`catalog_dataset_loaded` 1187.0 ms、`model_loaded` 1215.9 ms、`visible_event_loop_probe` 1271.7 ms。
- 数据集（`dataset.txt`）：真实扫描到 **166 个 Windows 应用**（ADR-0070：开始菜单 + 桌面 + Shell `AppsFolder`）、1764 个文件、3 个窗口、300 个进程，其余由合成条目补足到 20,000；真实应用扫描数由 ADR-0070 记录的 95 提升到 166 在本基准中得到复核。
- 说明：该基准为 demo/real-catalog 路径，不加载插件 worker；默认搜索分层与按需枚举的收益通过 `cargo test` 中 kernel/shell 单测覆盖（默认策略过滤、Tab 强制刷新、内容扫描门控、worker 不随全局查询启动）。真实隔离实例的 UI 交互不在本次 Windows 主机重复录屏。
