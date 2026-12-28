# 2026-12-28 Windows：keyword intern 前后内存复测（6,000 档 + 20k 档，含隐藏 10 s 态）

- 目的：验证 `gtask_258a9bc49f`（`keyword_search` intern 去重）在 Windows release 构建上对 6,000 档与 20,000 档内存的影响，并记录隐藏态（10 s）与延迟。
- 分支 / 基线：`perf/keyword-intern`（worktree `D:\\code\\pipit-wt\\keyword-intern`），基线 `main` 的 `a35446f`（v0.12.0）。
- 结论摘要：
  - **6,000 档达标且余量 ≥ 10 MiB**：隐藏 10 s 私有工作集 19.57 / 20.59 MiB（before 29.15 / 29.27 MiB），≤ 25 MiB，距 35 MiB 门限余量 ≥ 14.4 MiB（最差 run 20.59）。
  - **20k 档降幅约 31.8 MiB，仍超「隐藏 ≤ 35 MiB」门限**：`after_model_loaded` 70.0 → 38.2 MiB；`hidden_immediately` 76.3 → 44.6 MiB（仍超约 9.6 MiB）；`hidden_idle_end`（隐藏 10 s）35.6 → 20.3 MiB；可见稳态私有工作集 75.3 → 43.9 MiB，可见工作集 98.2 → 66.7 MiB（> 65 约 1.7 MiB，单进程口径）。**20k 不写成达标。**
  - 延迟同时下降：20k `callback_to_model_commit_us` P95 5.34 / 5.36 ms（before 7.2–11.7 ms 含负载），6,000 档 P95 2.16 / 2.25 ms。
- 口径限制：基准为默认 `AppSettings`、无插件、无图标、单进程（不含 `pipit-plugin-host` 等子进程整树汇总）；`hidden_idle_end` 由基准调用 `view.hide()` 后等待 `--hidden-idle-ms` 采得，不是 Esc 事件路径。

## 1. 改动与开关

- `crates/kernel/src/commands.rs`：新增 `KeywordEntry { text, search }` 与随 `Catalog` 存活的 `KeywordTable`（`HashMap<String, Arc<KeywordEntry>>`，非 static）；`Command.keywords` 由 `Vec<String>` + `Vec<SearchText>` 合并为 `Vec<Arc<KeywordEntry>>`；`Command::new(item, action, keywords: &[&str], keyword_table, priority)` 在构造时按小写 keyword intern；`set_apps` / `set_files` / `append_files` / `set_windows` / `set_processes` / 插件命令重建后 `prune_keyword_table()` 以 `Arc::strong_count > 1` 剪枝；读点 4 处改为 `keyword.text` / `keyword.search`（评分语义不变）。新增 `#[cfg(target_pointer_width = "64")]` 常量断言：`size_of::<SearchText>() == 240`、`size_of::<Command>() == 800`；测试 `identical_keywords_share_one_interned_entry` 断言同关键词共享同一 `Arc`。
- `crates/kernel/src/cli.rs` / `apps/launcher/src/main.rs`：新增基准开关 `--catalog-items <n>`（默认 20,000，范围 1..=20,000，仅与 `--real-catalog-benchmark` 同用）与 `--hidden-idle-ms <n>`（默认 0 = 原有行为；>0 时 hide 后等 n ms 记录 `hidden_idle_end` 再退出）。`REAL_CATALOG_TARGET` 仍是默认值。
- test-only 探针：`cargo test --release -p pipit-kernel --locked command_memory_probe -- --ignored --nocapture`（打印 `size_of`、keywords 条目/容量、唯一 keyword 与 Arc 去重条目数）。

## 2. 探针实测（20,041 条合成目录：4,000 app + 16,000 file + 41 内置）

```
size_of::<Command>() 800        （改前 824，−24 B）
size_of::<SearchText>() 240
keywords entries (len sum) 76270 / capacity sum 76270
unique keywords 219；unique keyword_search texts 202；unique interned entries (Arc identity) 227
Command struct bytes 16,032,800
keywords vec bytes 610,160       （改前 Vec<SearchText> 缓冲 18,304,800，−17.69 MiB）
```

## 3. 内存相位（`memory.csv`，MiB；before = main+开关，after = 本分支）

| 档位 | 阶段 | before run1 / run2 | after run1 / run2 |
|---|---|---:|---:|
| 6,000 | `after_model_loaded` | 24.87 / 24.83 | **14.64 / 14.66** |
| 6,000 | `visible_warm` | 29.70 / 29.62 | **19.43 / 19.47** |
| 6,000 | `after_query_sweep` | 30.75 / 30.76 | **20.43 / 20.59** |
| 6,000 | `hidden_idle_end` | 29.15 / 29.27 | **19.57 / 20.59** |
| 20k | `after_model_loaded` | 70.01 / 69.96 | **38.26 / 38.19** |
| 20k | `visible_warm` | 75.04 / 75.21 | **43.89 / 43.87** |
| 20k | `after_query_sweep` | 76.28 / 76.39 | **44.71 / 44.58** |
| 20k | `hidden_immediately` | 76.28 / 76.39 | **44.71 / 44.58** |
| 20k | `hidden_idle_end` | 35.61 / 35.69 | **20.44 / 20.29** |

（列口径：`private_working_set_bytes`；20k after 的 `working_set_bytes` 可见约 66.7 MiB，`private_commit_bytes` 隐藏后仍约 46.5 MiB。）

## 4. 复现命令

```powershell
cargo build --release -p pipit --locked
target\release\pipit.exe --real-catalog-benchmark --catalog-items 6000 `
  --hidden-idle-ms 10000 --benchmark-dir <dir> --samples 360 --idle-ms 1000
target\release\pipit.exe --real-catalog-benchmark --catalog-items 20000 `
  --hidden-idle-ms 10000 --benchmark-dir <dir> --samples 360 --idle-ms 1000
```

原始数据：`before-*`（k3 工作树里以 `--real-catalog-target` 旧名跑的等价数据）与 `after-*`（本分支最终构建）。

## 5. 验收对照

- 6,000 档隐藏态：20.59 MiB（最差 run）≤ 25 MiB，余量 14.4 MiB ≥ 10 MiB → **达标**。
- 20k 档：`after_model_loaded` 38.2 MiB ≤ 49 MiB；`hidden_immediately` 44.6 MiB ≤ 54 MiB；**仍超 35 MiB 门限约 9.6 MiB**（隐藏 10 s 后回落至 20.3 MiB）。
