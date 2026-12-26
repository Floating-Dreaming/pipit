# 2026-12-26 翻译插件特性 Windows 本地基准烟测

- 目的：对 `main`（T9/T10 合并后，v0.7.0 版本号未变）做一次 UI 基准烟测，确认新增 suggest 来源提示/动态查询/详情页改动未破坏启动、可见内存与按键到模型提交热路径。
- 环境：Windows 11 x64；release 构建 `pipit 0.7.0 (Slint 1.19.1)`、软件渲染器（`renderer=software`、`backend=winit`）；隔离 `LOCALAPPDATA`/`APPDATA`/`USERPROFILE`/`HOME`（空 profile、无插件安装/启用）；`items=10` 合成结果（demo 模式），`samples=10`，`idle_ms=500`。
- 命令：

```powershell
# 在隔离环境变量下执行
target\release\pipit.exe --items 10 --samples 10 --idle-ms 500 --benchmark-dir <out>
```

- 退出码：0；产物 `run-info.txt`、`memory.csv`、`startup.csv`、`queries.csv`。

## 内存（`memory.csv` 摘要）

| 阶段 | private_working_set_bytes | working_set_bytes |
|---|---:|---:|
| `after_component_created` | 2,318,336 | 15,351,808 |
| `visible_warm` | 7,036,928（约 6.71 MiB） | 29,171,712（约 27.82 MiB） |
| `visible_idle_end` | 7,036,928 | 29,179,904 |
| `after_query_sweep` | 7,086,080 | 29,908,992 |
| `after_event_loop` | 3,891,200 | 26,779,648 |

- 对比目标：隐藏主进程私有内存 ≤35 MB、可见总进程树 ≤65 MB（本次为 demo 模式单进程烟测，无插件 worker；不是完整发布基准）。

## 启动（`startup.csv`）

| 阶段 | duration_us |
|---|---:|
| `component_created` | 27,770 |
| `model_loaded` | 28,390 |
| `show_returned` | 28,874 |
| `visible_event_loop_probe` | 104,664 |

## 查询（`queries.csv`，10 次）

- injection→callback：3–49 µs；callback→model commit：28–160 µs；injection→model commit：31–209 µs；injection→redraw requested：32–209 µs。
- 仅 10 个样本的烟测，非 P95 统计结论；demo 模式不覆盖第三方/翻译网络插件查询路径（该路径已由 lane/防抖/缓存单测覆盖）。

## 残余

- 真实翻译查询（有道 HTTP、8000ms 超时、详情页打开/复制）与真实 GUI 交互（中文 IME、suggest 入口、单击详情）仍需人工验收；完整 20k 热目录 1000 项基准与 24h/10k 查询稳定性属后续发布基准范围。
