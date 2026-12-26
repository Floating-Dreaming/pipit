# 2026-12-26 真实目录（20,000 项）Windows 热路径基准

- 目的：在 `pipit-kernel` 抽取后的 `main` 上，用真实 `Catalog`（Linux/Windows 产品同款搜索后端）和约 20,000 条真实+合成应用/文件数据，经 Slint UI 真实热路径测量 `callback -> model commit` 延迟，补齐此前只有 1,000 条合成 demo 数据（[`2026-12-19-m0-01-windows.md`](2026-12-19-m0-01-windows.md)，P95 1.31 ms）的证据空档。
- 分支 / 基线：`bench/real-catalog`，基于 `40c7c70`。
- 结论摘要：
  - `callback -> model commit` 在真实 20k 目录上 P50 **13.4 ms**、P95 **42.0 ms**、P99 **48.0 ms**（raw-run1，360 次；raw-run2 为 P50 14.9 ms / P95 47.9 ms / P99 55.9 ms）。远高于 `keystroke -> next frame` P95 ≤ 16 ms 产品目标，也高于 20,000 条热目录匹配 P95 ≤ 4 ms 的目标。
  - 主要成本在 `Catalog::search_with_settings` 的线性匹配/克隆/排序（追加探针显示单次搜索 10–40 ms），不是 `RowStore` 差异更新：空查询首页路径（`home_suggestions_with_settings`）为 P50 1.1 ms / P95 1.3 ms。
  - 20,000 项目录本身带来约 92.5 MiB 私有工作集增量（`after_model_loaded` 94.9 MiB，`visible_warm` 100.0 MiB），高于 35/65 MB 内存门；产品默认文件索引上限为 6,000，本基准是 20k 压力场景，不能直接等同于发布默认配置的内存。
- 本文只报告问题，不修改 `crates/kernel` 的排序/匹配实现。

## 1. 环境与构建

| 项目 | 实测值 |
|---|---|
| 系统 | Windows 11 家庭版 中文版，Version `10.0.26300`，64 位 |
| CPU / 内存 | AMD Ryzen 7 5800H，8 核 16 线程；14,877,257,728 bytes（约 13.87 GiB）物理内存 |
| Rust / Cargo | `rustc 1.100.1 (20ddd0171 2026-11-25)`；`cargo 1.100.1` |
| 目标 / 链接 | `x86_64-pc-windows-gnu`，`rust-lld` |
| UI | Slint 1.19.1，`renderer=software`，winit 后端 |
| 构建产物 | `target\release\pipit.exe`，17,937,920 bytes，SHA-256 `878a9de40d216abe017a4f4de750cece91a62f85a7352fb3de439998391e28d6` |
| 运行方式 | 本机交互式 Windows 桌面，release `pipit` 进程；无插件加载（benchmark 模式使用默认 `AppSettings`，不启用 clipboard/插件） |

## 2. 复现命令

```powershell
cargo build --release -p pipit --locked

# 两次独立运行，每次 360 个查询样本（18 个固定查询 × 20 轮）
target\release\pipit.exe --real-catalog-benchmark `
  --benchmark-dir docs\benchmarks\2026-12-26-real-catalog-windows\raw-run1 `
  --samples 360 --idle-ms 1000
target\release\pipit.exe --real-catalog-benchmark `
  --benchmark-dir docs\benchmarks\2026-12-26-real-catalog-windows\raw-run2 `
  --samples 360 --idle-ms 1000

# 仅计时内核搜索入口的补充探针（best of 5）
cargo test --release -p pipit --locked real_catalog_search_cost_probe -- --ignored --nocapture
```

新增 CLI 开关：`--real-catalog-benchmark`（要求同时提供 `--benchmark-dir`，不能与 `--items` 同用）。每次运行依次：创建 Slint 组件 → 构建真实目录数据集（`catalog_dataset_loaded`）→ 首页模型装入 → 显示窗口 → 50 ms 事件循环探针 → 1 s 预热 → `--idle-ms` 空闲观察 → 360 次查询（4 ms 重复定时器按固定查询集循环注入）→ `hide()` → 退出并释放组件。退出码均为 0。

产物（每个 run 目录）：`run-info.txt`、`dataset.txt`、`query-schedule.csv`、`queries.csv`、`startup.csv`、`memory.csv`。

## 3. 数据集

`benchmark::build_real_catalog(20_000)` 通过产品同款 `Catalog::new()` 与 `set_apps` / `set_files` / `set_windows` / `set_processes` 装填，`dataset.txt` 记录如下：

| 组成 | 数量 | 来源 |
|---|---:|---|
| 真实已安装应用 | 99 | `pipit_platform_windows::scan_installed_apps(2_000)`，与产品相同的 `app-<hex>` key 映射与去重 |
| 真实文件索引 | 1,707 | `file_index::scan_common_files(6_000)`，扫描本机用户 profile 的 Desktop / Documents / Downloads / Pictures / Videos / Music / OneDrive（及自定义目录配置） |
| 真实窗口快照 | 4 | `pipit_platform_windows::list_windows(500)`，构建数据集时快照，避免基准期间触发 `pipit-volatile-refresh` 后台线程 |
| 真实进程快照 | 300 | `pipit_processes::list(300)` |
| 合成应用 | 3,901 | 24 个中/英文应用名基底 × 8 个变体 × 序号，例如「系统设置 Pro 0001」「代码编辑器 企业版 0002」「Edge Lite 0003」 |
| 合成文件/目录 | 14,293 | 20% 目录、80% 文件；文件/目录按序号奇偶交替为中/英文名；中文基底 16 个 × 6 种扩展名（`.md/.txt/.docx/.pdf/.xlsx/.pptx`），英文基底 20 个 × 10 种扩展名（`.rs/.ts/.tsx/.json/.toml/.md/.py/.css/.html/.sql`） |
| 目录条目总计 | **20,000** | 真实应用 + 真实文件 + 合成 | 
| 其中含拼音标题 | **10,712（53.6%）** | 以 `SearchText::from_text(name).has_pinyin()` 计数 |
| 图标 | 无 | 基准数据 `AppEntry.icon` / `FileEntry.icon` 均为 `None`，不覆盖图标解码/缓存路径 |
| 真实目录构建耗时 | 0.34 s（run1）/ 0.62 s（run2） | `startup.csv` 的 `catalog_dataset_loaded` |

合成条目使用互不冲突的 id 区间（应用 `100_000+`，文件 `1_000_000+`；真实应用/文件的 id 顶位为 1，内置命令 id 很小），路径位于 `C:\PipitBench\Programs` 与 `C:\PipitBench\Files`，不读写真实文件，也不把真实文件名写入任何产物。

## 4. 查询集与计时方法

固定 18 个查询（`query-schedule.csv` 的 `query_index` 对应 `queries.csv` 的 `(sequence - 1) % 18`）：

| index | 查询 | 类别 |
|---:|---|---|
| 0 | （空） | 首页路径 `home_suggestions_with_settings` |
| 1 | `s` | 单字母短拉丁（触发短词规则） |
| 2 | `系统` | 中文标题 |
| 3 | `xitong` | 全拼 |
| 4 | `xt` | 拼音首字母（短拉丁） |
| 5 | `wenjian` | 全拼 |
| 6 | `wj` | 拼音首字母（短拉丁） |
| 7 | `xiangmu` | 文件全拼 |
| 8 | `bg` | 文件拼音首字母（短拉丁） |
| 9 | `报告` | 中文文件 |
| 10 | `报告 docx` | 多词：中文 + 扩展名关键词 |
| 11 | `code` | 拉丁应用名 |
| 12 | `main` | 拉丁文件名（结果很少） |
| 13 | `vs` | 短拉丁 |
| 14 | `terminal` | 拉丁应用名 |
| 15 | `系统 设置` | 多词中文 |
| 16 | `xitong pro` | 多词：全拼 + 拉丁变体 |
| 17 | `zzz-no-match` | 本地无匹配（产品仍会追加网页搜索兜底行，最终 2 行） |

计时方式与既有 M0-01 基准一致，但后端为真实 `Catalog`：

- 基准定时器调用 `LauncherWindow::commit_query_for_benchmark(query)` 触发 Slint `QueryEdited` 回调（`at = Instant::now()`，即 `injection_to_callback` 的起点）；回调内 `shell::events::query::on_query_edited` 走真实路径：`scope_registry.parse_scoped_query` → `compute_scoped_view`（`search_backend_with_home` → `Catalog::search_with_settings`、分组/分页/作用域 chip/来源提示、`results.limit` 截断）→ `view.set_scope_state` → `view.set_rows`（`RowStore::replace` 子序列差异 + Slint `VecModel` 提交 + 选中预览更新）→ `set_status`，随后记录 `callback_to_model_commit_us`。
- `matched_rows` 是 `rows` 中非标题行的数量（受 `settings.results.limit` 截断，所以只有 2–13 行）；它不是 `Catalog` 内部匹配总数（内部匹配会先截断到 `MAX_RESULTS = 200`）。
- 计时不含操作系统键盘排队，也不含软件渲染器实际绘制/上屏（`request_redraw` 后立即返回）；因此只能说明「热路径状态提交」延迟，不能写成「输入到下一帧呈现」。

## 5. 结果

### 5.1 总体（360 样本 / run，微秒）

| 指标 | run | P50 | P95 | P99 | 最大 | 平均 |
|---|---|---:|---:|---:|---:|---:|
| 注入 → 回调 (`injection_to_callback_us`) | run1 | 7 | 12 | 19 | 28 | 8 |
|  | run2 | 10 | 17 | 25 | 30 | 11 |
| 回调 → 模型提交 (`callback_to_model_commit_us`) | run1 | **13,370** | **42,032** | **47,985** | 52,298 | 18,758 |
|  | run2 | **14,884** | **47,884** | **55,916** | 72,209 | 21,118 |
| 注入 → 模型提交 (`injection_to_model_commit_us`) | run1 | 13,378 | 42,037 | 47,997 | 52,310 | 18,766 |
|  | run2 | 14,894 | 47,901 | 55,932 | 72,230 | 21,129 |
| 注入 → 请求重绘 (`injection_to_redraw_requested_us`) | run1 | 13,378 | 42,037 | 47,997 | 52,311 | 18,766 |
|  | run2 | 14,895 | 47,902 | 55,932 | 72,231 | 21,130 |

两次运行的 `P95` 分别为 42.0 ms 和 47.9 ms，差异约 14%，与同机并发编译负载有关（见第 7 节）；但都远高于 4 ms / 16 ms 目标，结论不受运行间抖动影响。

### 5.2 按查询类型（`callback_to_model_commit_us`，每查询每 run 20 样本）

| index | 查询 | run1 P50 | run1 P95 | run2 P50 | run2 P95 | `matched_rows` |
|---:|---|---:|---:|---:|---:|---:|
| 0 | 空（首页） | 1,095 | 1,256 | 1,260 | 1,386 | 10 |
| 1 | `s` | 41,458 | 45,186 | 47,584 | 56,398 | 10 |
| 2 | `系统` | 12,718 | 14,072 | 14,206 | 19,435 | 6 |
| 3 | `xitong` | 12,989 | 14,664 | 14,461 | 17,893 | 6 |
| 4 | `xt` | 31,789 | 34,335 | 35,651 | 45,507 | 6 |
| 5 | `wenjian` | 11,093 | 12,310 | 12,654 | 17,142 | 8 |
| 6 | `wj` | 42,632 | 49,649 | 47,960 | 55,930 | 8 |
| 7 | `xiangmu` | 12,090 | 15,140 | 13,742 | 15,942 | 12 |
| 8 | `bg` | 30,926 | 34,608 | 35,248 | 38,136 | 13 |
| 9 | `报告` | 13,428 | 16,207 | 14,888 | 20,339 | 7 |
| 10 | `报告 docx` | 13,000 | 15,212 | 14,197 | 18,498 | 6 |
| 11 | `code` | 14,771 | 17,783 | 16,164 | 21,404 | 6 |
| 12 | `main` | 13,936 | 16,110 | 15,176 | 18,496 | 4 |
| 13 | `vs` | 31,076 | 33,605 | 34,742 | 39,119 | 6 |
| 14 | `terminal` | 11,291 | 12,136 | 12,368 | 15,166 | 6 |
| 15 | `系统 设置` | 13,434 | 15,222 | 14,367 | 16,861 | 8 |
| 16 | `xitong pro` | 12,411 | 13,184 | 13,530 | 15,615 | 8 |
| 17 | `zzz-no-match` | 10,333 | 11,414 | 11,246 | 13,091 | 2 |

特征：

- 首页（空查询）走 `home_suggestions_with_settings`，P50 约 1.1–1.3 ms，符合既有 UI 热路径量级。
- 中文/全拼查询稳定在约 11–16 ms；短拉丁与拼音首字母（`s`、`xt`、`wj`、`bg`、`vs`）约 30–56 ms，因为这些 term 命中面极广。
- `main` 只有 4 行结果、`zzz-no-match` 只有 2 行，但耗时仍约 10–16 ms，说明耗时与最终展示行数无关，而是全量目录扫描本身。

### 5.3 内核搜索入口探针（补充证据）

`real_catalog_search_cost_probe` 在相同 20k 数据集上只计时 `Catalog::search_with_settings(query, &Frecency::default(), &AppSettings::default())`（best of 5，不含 scope/view/Slint）：

| 查询 | 最佳耗时 (µs) | 截断后结果数 |
|---|---:|---:|
| （空） | 4,706 | 4,122 |
| `s` | 37,645 | 200 |
| `系统` | 12,405 | 200 |
| `xitong` | 12,073 | 200 |
| `xt` | 30,565 | 200 |
| `wenjian` | 10,935 | 172 |
| `wj` | 40,533 | 200 |
| `xiangmu` | 10,662 | 200 |
| `bg` | 29,878 | 200 |
| `报告` | 12,250 | 200 |
| `报告 docx` | 11,354 | 160 |
| `code` | 12,763 | 200 |
| `main` | 12,591 | 4 |
| `vs` | 29,709 | 177 |
| `terminal` | 10,415 | 166 |
| `系统 设置` | 11,766 | 200 |
| `xitong pro` | 11,045 | 44 |
| `zzz-no-match` | 10,043 | 2 |

对比第 5.2 节：`main` 的 `callback -> model commit` 13.9 ms 中约 12.6 ms 是 `search_with_settings`；`s` 的 41.5 ms 中约 37.6 ms 是搜索本身；`zzz-no-match` 的 10.3 ms 中约 10.0 ms 是搜索。剩余约 1–4 ms 包含 `compute_scoped_view` 的分组/chip/来源提示、`set_rows` 的 `RowStore` 差异与 Slint 模型提交、状态文本更新。

## 6. 发现的热路径问题（仅报告，未修改内核逻辑）

1. **20k 目录的匹配/排序成本超标（主要瓶颈）**
   - `Catalog::search_with_settings` 对每个查询线性遍历 `commands` + `apps` + `plugin_commands` + `files` + `windows` + `processes`，对本机 20k 数据即使只有 2–4 条结果也要约 10–13 ms（`main` 12.6 ms，`zzz-no-match` 10.0 ms），高命中短拉丁查询达到 30–41 ms；对应目标为 20,000 条热目录匹配 P95 ≤ 4 ms。
   - 高命中查询更慢的原因在 `crates/kernel/src/commands.rs::search_with_settings`：对**每一个命中条目**都克隆 `LauncherItem`（多段 `String`）、`Action`（含 `PathBuf`/`String`）和 `secondary_actions` 构造 `SearchResult`，对全部命中排序后才在最后 `truncate(MAX_RESULTS = 200)`；`s`/`xt`/`wj` 等短查询会命中上万条，造成大量无用克隆与排序（探针中 `wj` 40.5 ms vs `main` 12.6 ms）。
   - 扫描本身的固定开销（约 10 ms/20k 条目）来自 `match_rule_detail` / `SearchText::match_score` 逐条逐规则匹配：`match_score` 与 `keyword_matches_term` 在每条命令上重复 `term.to_lowercase()` 分配；`text_matches_term` 对短拉丁 term 逐个遍历 `latin_words`；每条命令有多个 `keywords`/`keyword_search` 参与规则循环。若产品真实目录达到 20k，这一路径需要索引化/首轮过滤/延迟克隆（只对 Top-K 构造 `SearchResult`），但本任务按约束未修改内核。
2. **20k 目录内存成本**
   - `after_model_loaded` 私有工作集 94.9 MiB（相对 `after_component_created` 2.3 MiB 增加约 92.5 MiB），`visible_warm` 100.0 MiB；`after_component_drop` 回落到 8.5 MiB，说明增量主要来自 `Catalog` 中 20k 条目的 `SearchText`/字符串索引（约 4.9 KiB/条）。
   - 这高于隐藏 ≤35 MB / 可见 ≤65 MB 的产品门；但需注意产品默认 `scan_common_files` 上限是 6,000 文件而非 20,000，因此本数据只说明「20k 全量热目录」与当前内存门不兼容，不能直接等同默认配置的发布内存。
3. **`RowStore` 差异/UI 模型提交不是当前瓶颈**
   - 空查询首页路径（`home_suggestions_with_settings` + `set_rows`）P95 约 1.3–1.4 ms；非空查询中 `search_with_settings` 已占 10–38 ms，剩余 UI/组装的 1–4 ms 很难单独归因于 `RowStore::replace`。在结果被 `results.limit` 截断到 2–13 行的当前配置下，没有看到 `RowStore` 差异成本异常的证据；若解除 `results.limit` 展示 200 行，需要另行测量 `RowStore`。
4. **启动成本**
   - 构建 20k 数据集耗时 0.34 s（run1）/ 0.62 s（run2），`model_loaded` 0.37 s / 0.67 s；产品若同步构建 20k 索引需考虑后台构建或增量加载（本基准在 show 之前同步构建，仅用于测量热路径）。

## 7. 方法学与限制

- 这是**热路径状态提交**基准：计时从 Slint `QueryEdited` 回调起点到 `set_rows`/`set_status` 返回，不含 OS 键盘队列、IME 组合、winit 事件循环调度、软件渲染器绘制和上屏呈现；不能替代 `keystroke -> next frame`（≤16 ms）和 `hotkey -> first frame`（≤30 ms）的外部呈现验收。
- 基准模式使用 `AppSettings::default()`、空插件集、clipboard 关闭、无真实图标（图标路径未覆盖）；`Frecency`/`SearchHistory`/`QuickLinks` 来自本机 profile（`benchmark` 仅读取，不写入）；真实窗口/进程为数据集构建时的快照。
- 合成数据词表固定、重复前缀多（有利于观察拼音/短词命中的压力，但与真实用户目录分布不同）；真实应用 99 个、真实文件 1,707 个来自本机，换机器数字会变化，但 20,000 总数和 10,712 拼音条目是确定性的。
- 两次运行期间同机并行有其它 worktree 的编译任务，run2 整体约慢 14%；报告保留两次原始值，不取其中较好的一次当作唯一结论。
- 探针为 best of 5 单次运行数据，仅用于解释瓶颈位置；主要统计结论以 `raw-run1` / `raw-run2` 的 `queries.csv` 为准。
- 仅 Windows x64 + 软件渲染实测；macOS 未测。

## 8. 产物

- 原始数据：[`2026-12-26-real-catalog-windows/raw-run1/`](2026-12-26-real-catalog-windows/raw-run1/) 与 [`raw-run2/`](2026-12-26-real-catalog-windows/raw-run2/)，各含 `run-info.txt`、`dataset.txt`、`query-schedule.csv`、`queries.csv`、`startup.csv`、`memory.csv`。
- 本次工作树改动：`apps/launcher/src/benchmark.rs`（真实目录数据集构建、查询集、recorder 新增 `dataset.txt`/`query-schedule.csv` 与探针测试）、`apps/launcher/src/main.rs`（`--real-catalog-benchmark` 接线）、`crates/kernel/src/cli.rs`（新增开关与校验）。
