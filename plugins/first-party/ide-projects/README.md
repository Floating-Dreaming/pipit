# IDE 项目

`com.pipit.ide-projects` 0.5.0 是 Pipit 的独立原生 worker 插件（`PIPIT-PLUGIN-V5`、`host_api = ^2`；顶层 `ide-projects` scope 声明 `inline = true`，作为受信首方插件参与未锁定全局查询的 inline 通道），用于搜索并打开 15 个本地 IDE 的最近项目，以及在文件夹上下文菜单中用对应 IDE 打开文件夹：

- VS Code 系列：VS Code、VS Code Insiders、VSCodium。
- JetBrains：IntelliJ IDEA、PyCharm、WebStorm、GoLand、CLion、Rider、RustRover、PhpStorm、DataGrip、RubyMine。
- Zed（仅稳定版）。
- Sublime Text（Sublime Text 4 数据目录；仍沿用旧 ST3 数据目录的 ST4 按其官方优先级读取）。

## 行为

- 项目来源是 IDE 自己的本地最近项目状态，不执行全盘扫描；按 scope 只读取对应来源，每个来源独立缓存 5 秒；查询文本不参与选源，空闲不轮询：
  - **VS Code 系列**优先读取共享存储 `~/.vscode-shared/sharedStorage/state.vscdb`、`~/.vscode-insiders-shared/sharedStorage/state.vscdb`、`~/.vscode-oss-shared/sharedStorage/state.vscdb`，再按产品读取 `User/globalStorage/state.vscdb`（Windows `~/AppData/Roaming/<Code|Code - Insiders|VSCodium>/User/globalStorage/state.vscdb`，macOS `~/Library/Application Support/<Code|Code - Insiders|VSCodium>/User/globalStorage/state.vscdb`）；同时读取各产品的 `User/globalStorage/storage.json` 维持当前窗口/profile 状态。共享 DB 有效（包括空 `entries`）时它是该产品唯一历史来源，不再读取 global DB 或 `storage.json.openedPathsList`；共享 DB 不存在或无该 key 时才尝试 global DB；DB 损坏、缺表/列、锁超时、超限、非法 UTF-8/JSON 或 schema 不匹配时跳过该产品 DB 历史（共享 DB 失败不再用 global DB 兜底），继续保留当前窗口数据并回退到 `storage.json` 与其它产品/JetBrains。
  - `state.vscdb` 只读、`query_only` 打开，仅查询 `ItemTable` 的 `history.recentlyOpenedPathsList`，单值最多 256 KiB、最多 500 项，单库查询 50ms 超时、所有 VS Code DB 共享 150ms 预算；只接受 `folderUri` 与以 `.code-workspace` 结尾的 `workspace.configPath` 本地 `file:` URI，忽略 `fileUri`/未知字段并排除远程/SSH/WSL/畸形项。
  - 自定义 `--user-data-dir`、`--shared-data-dir` 或 portable 数据目录不受支持；不读取 `auth.json`、其他扩展 key、备份 DB、`workspaceStorage` 或 profile 专属 DB。
  - **JetBrains** 从 Windows `%APPDATA%\JetBrains` 或 macOS `~/Library/Application Support/JetBrains` 的已知产品配置目录中读取 `recentProjects.xml` 与 `recentProjectDirectories.xml`，同一产品按数值版本选择最新配置；最多读取 32 个 XML 文件、总计 2 MiB。
  - **Zed**（稳定版）：Windows `~/AppData/Local/Zed/db/0-stable/db.sqlite`、macOS `~/Library/Application Support/Zed/db/0-stable/db.sqlite`。经宿主 `resolve_read_path` 校验后以只读连接、`query_only` 打开，只执行固定 SQL 查询 `workspaces` 表中未绑定远程连接的本地路径，单值最多 64 KiB、最多 200 行，单库 50ms busy/查询预算；WAL 已提交记录可读且不写/不 checkpoint，不读其他表。多根工作区行按已存在目录拆项，不恢复多根分组；Zed Preview 不支持。
  - **Sublime Text**：按官方优先级先选 `Sublime Text` 数据目录，目录不存在再选 `Sublime Text 3` 数据目录（Windows `~/AppData/Roaming/<目录>/Local/Session.sublime_session`，macOS `~/Library/Application Support/<目录>/Local/Session.sublime_session`）。只读 session 头 64 KiB 与尾 1 MiB 的固定窗口，提取 `folder_history` 与 `workspaces.recent_workspaces`；不解析中段未保存正文，不读取 `.sublime-project` / `.sublime-workspace` 文件内容，只把已有 `.sublime-project` 或同名派生且存在的 project 作为项目入口。`Session.sublime_session` 是上游未承诺的私有格式，按 best-effort 处理，布局不符时无结果降级；Sublime Dev 独立数据目录与自定义数据目录不支持。
- **本地存在性**：所有 provider 的候选在入库前用 `metadata` 检查（目录或对应入口文件必须已存在、必须是本地绝对路径），最多检查 500 个候选、保留 400 个；动作执行前再次检查。不递归、不盘扫、不读取项目内容；不区分映射网络盘，扫描与动作之间仍存在 TOCTOU 窗口。
- **远程/非本地**：Remote / SSH / WSL / Dev Container 工作区不参与本地最近项目匹配；VS Code 只接受 `file://` 本地 URI，Zed 排除远程连接行与 UNC/WSL 路径，Sublime 拒绝相对/URI/UNC/超长或含控制字符的路径。
- **已打开窗口优先（best-effort）**：回车或执行上下文动作时，先枚举可见窗口，仅匹配对应 IDE 进程，并比较窗口标题中的项目路径或项目名，只有唯一最高分才聚焦；并列不算匹配。聚焦成功时切换到已有窗口而不重复启动；没有匹配、标题并列、聚焦失败或远端标题标记（如 `[ssh:`、`[wsl:`、`[dev container:`）时回退到结构化 CLI 启动。Zed 窗口须同时含产品名与项目名并排除 Preview/Dev 标题；Sublime 窗口标题含 `Sublime Text` 与项目名/stem。自定义标题隐藏项目名或同名多窗口无法区分时由 IDE 的 CLI/单实例行为兜底，不保证窗口级聚焦成功。
- **CLI 启动**：只向候选程序传结构化 argv，不拼接 shell；按候选顺序尝试，第一个成功即停止，失败才尝试下一个。Zed 使用官方 `zed`（macOS 为 `zed --stable <dir>`）；Sublime Text 使用官方 `subl` helper（`subl <folder>` 或 `subl --project <file>`），需用户自行安装并可在 PATH 调用。全部候选失败或启动设置非法时，错误只含 provider 名称、候选程序名与安装提示（JetBrains Toolbox Shell scripts、Zed 官方 CLI、Sublime `subl` helper），不含项目/数据库/session 路径。
- 项目全局最多 400 条、查询 `limit` 限制 1..50；结果保留 `provider_id` 与旧 `ide` 别名兼容，旧 `open` 动作的 `{provider_id|ide, path}` 参数保持可用。

## Scope

- `ide-projects`：根 scope，首次查询才加载全部 15 个 provider 的来源。
- `vscode`：只加载 VS Code、VS Code Insiders、VSCodium（3 个）。
- `idea`：只加载 IntelliJ IDEA。
- `jetbrains`：只加载 10 个 JetBrains 产品。
- `zed`：只加载 Zed 稳定版（1 个）。
- `sublime`：只加载 Sublime Text（1 个）。

## 设置

- `vscode_program`：选项 `auto, code, code-insiders, codium`，默认 `auto`。`auto` 使用各 VS Code 系列产品自己的命令（VS Code → `code`、Insiders → `code-insiders`、VSCodium → `codium`）；显式选择 `code`、`code-insiders` 或 `codium` 时会覆盖整个 VS Code 系列，保留旧显式值的兼容行为。
- `idea_program`：选项 `idea, idea64`，默认 `idea`，仅影响 IntelliJ IDEA；显式值将所选命令置前，其余候选作为回退。PyCharm、WebStorm 等其他 JetBrains 产品始终使用各自命令，不受该设置影响。
- Zed 与 Sublime Text 没有新设置；JetBrains Toolbox 安装的 IDE 可能需要在 Toolbox 设置中启用 Shell scripts。

## 文件夹上下文动作

以下 15 个动作是 manifest 中的静态声明（协议上限 16），全部为 `command = open_from_context`、`targets = folder`、`platforms = windows, macos`：

| Action ID | 标签 | Priority |
| --- | --- | --- |
| `open_vscode` | Open in VS Code | 90 |
| `open_idea` | Open in IntelliJ IDEA | 90 |
| `open_vscode_insiders` | Open in VS Code Insiders | 70 |
| `open_vscodium` | Open in VSCodium | 70 |
| `open_pycharm` | Open in PyCharm | 70 |
| `open_webstorm` | Open in WebStorm | 70 |
| `open_goland` | Open in GoLand | 70 |
| `open_clion` | Open in CLion | 70 |
| `open_rider` | Open in Rider | 70 |
| `open_rustrover` | Open in RustRover | 70 |
| `open_phpstorm` | Open in PhpStorm | 70 |
| `open_datagrip` | Open in DataGrip | 70 |
| `open_rubymine` | Open in RubyMine | 70 |
| `open_zed` | Open in Zed | 60 |
| `open_sublime` | Open in Sublime Text | 60 |

- 动作**不会**按本机是否安装对应 IDE 动态隐藏：在已声明平台（Windows、macOS）的所有文件夹上都会列出全部 15 项；未安装或启动失败时由上述错误提示给出 provider、已尝试候选与安装提示。Zed/Sublime 动作优先级 60，排在既有 IDE 动作（90/70）之后，不替换或挤出既有动作。
- `open_from_context` 使用 `pipit_plugin_sdk::context::ContextActionArgument::decode_json` 严格解码固定 JSON schema，只接受 `Folder` 目标，并将 `action_id` 精确映射到对应 provider；未知或跨产品错配的 action 会被拒绝。
- 目标路径只取宿主提供的 `target.path`，完全忽略 `selection.item_key` / `selection.source` 以及界面标题，也不会持久化 selection 或从 selection 反推路径。
- 路径在插件内再次校验：非空 UTF-8、不超过 2048 字节（宿主限制，独立于旧 `open`/项目扫描的 1024 字节上限，因此 1025–2048 字节的合法路径可用）、无 NUL/控制字符或替换字符 U+FFFD、无 `..` 分量、绝对本地路径（Windows drive/UNC 或 POSIX）。相对路径以及 Remote / SSH / WSL / Dev Container URI 会被拒绝。
- 解码并校验成功后先做一次存在性 metadata 检查，再构造对应 `IdeProvider` 的 `Project`，复用既有 `open_project`：唯一窗口聚焦优先，必要时按 provider 候选启动结构化 CLI，仅传结构化 argv。

## 权限与平台

- `filesystem_read`：**23 条（上限 24）唯一精确文件/目录**：6 条 VS Code 系列 `storage.json`、2 条 JetBrains 配置根、6 条平台 `User/globalStorage/state.vscdb`、3 条跨平台 shared `state.vscdb`、2 条 Zed 稳定版 `0-stable/db.sqlite`（Windows/macOS 各一）、4 条 Sublime `Local/Session.sublime_session`（ST4/ST3 数据目录 × Windows/macOS）。不含父目录通配、通配符、`-wal`/`-shm`、Preview、Sublime Dev 或敏感文件。
- `process_spawn`：仅白名单内 25 个命令行名称（`code, code-insiders, codium`、10 个 JetBrains 产品各自的命令及 `64` 变体、`zed`、`subl`），不接受路径或通配符。
- `window_control`：仅 `list, focus`。
- 宿主不打开数据库、不执行 SQL、不新增 RPC/权限 API；`rusqlite 0.44.0` + bundled SQLite 3.55.0 只链接进本独立 worker，且仍属受信 native worker 边界而非安全沙箱。
- Windows 与 macOS 均已声明平台能力；macOS 真机上的 GUI/IDE 窗口聚焦与启动行为仍需人工验收。

## 兼容与升级

0.5.0 使用插件清单 V5（顶层 `ide-projects` scope `inline = true`），需要支持 V5 清单与首方 inline 通道的 Pipit 宿主；`host_api = ^2`、`filesystem_read` 上限 24 与宿主路径服务要求同 0.4.0。v0.6.2 及更早宿主的 `filesystem_read` 上限是 16，无法加载 0.3.0/0.4.0 的 23 条清单；请先把 Pipit 升级到 v0.7.0，再安装或更新 `com.pipit.ide-projects` 0.4.0。v0.7.0 宿主继续兼容 V1–V3 插件与旧的 16 条及以下权限清单。旧宿主没有 `pipit.host.path_service` 时插件会跳过 DB 读取并回退 `storage.json` 与 JetBrains 配置（保留的降级路径）。

## 验证

```powershell
cargo test -p pipit-plugin-ide-projects --locked
cargo check -p pipit-plugin-ide-projects --target aarch64-apple-darwin --locked
```

Windows 本机单元/集成测试与 `scripts/validate-first-party-plugins.ps1` 隔离验证通过（110 项插件测试）；Zed 与 Sublime 的 fixture 为合成数据，真实应用数据、CLI 启动/窗口聚焦与真实 macOS clean build 仍待真机或 CI 验证。
