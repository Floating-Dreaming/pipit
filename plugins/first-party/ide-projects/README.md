# IDE 项目

`com.pipit.ide-projects` 0.3.0 是 Pipit 的独立原生 worker 插件（`PIPIT-PLUGIN-V4`、`host_api = ^2`），用于搜索并打开 13 个本地 IDE 的最近项目，以及在文件夹上下文菜单中用对应 IDE 打开文件夹：

- VS Code 系列：VS Code、VS Code Insiders、VSCodium。
- JetBrains：IntelliJ IDEA、PyCharm、WebStorm、GoLand、CLion、Rider、RustRover、PhpStorm、DataGrip、RubyMine。

## 行为

- 项目来源是 IDE 自己的本地最近项目状态，不执行全盘扫描：
  - VS Code 系列优先读取共享存储 `~/.vscode-shared/sharedStorage/state.vscdb`、`~/.vscode-insiders-shared/sharedStorage/state.vscdb`、`~/.vscode-oss-shared/sharedStorage/state.vscdb`，再按产品读取 `User/globalStorage/state.vscdb`（Windows `~/AppData/Roaming/<Code|Code - Insiders|VSCodium>/User/globalStorage/state.vscdb`，macOS `~/Library/Application Support/<Code|Code - Insiders|VSCodium>/User/globalStorage/state.vscdb`）；同时读取各产品的 `User/globalStorage/storage.json` 维持当前窗口/profile 状态。共享 DB 有效（包括空 `entries`）时它是该产品唯一历史来源，不再读取 global DB 或 `storage.json.openedPathsList`；共享 DB 不存在或无该 key 时才尝试 global DB；DB 损坏、缺表/列、锁超时、超限、非法 UTF-8/JSON 或 schema 不匹配时跳过该产品 DB 历史（共享 DB 失败不再用 global DB 兜底），继续保留当前窗口数据并回退到 `storage.json` 与其它产品/JetBrains。
  - `state.vscdb` 只读、`query_only` 打开，仅查询 `ItemTable` 的 `history.recentlyOpenedPathsList`，单值最多 256 KiB、最多 500 项，单库查询 50ms 超时、所有 VS Code DB 共享 150ms 预算；只接受 `folderUri` 与以 `.code-workspace` 结尾的 `workspace.configPath` 本地 `file:` URI，忽略 `fileUri`/未知字段并排除远程/SSH/WSL/畸形项。旧宿主没有路径服务时跳过 DB，旧 JSON 行为不变。
  - 自定义 `--user-data-dir`、`--shared-data-dir` 或 portable 数据目录不受支持；不读取 `auth.json`、其他扩展 key、备份 DB、`workspaceStorage` 或 profile 专属 DB。
  - JetBrains 从 Windows `%APPDATA%\JetBrains` 或 macOS `~/Library/Application Support/JetBrains` 的已知产品配置目录中读取 `recentProjects.xml` 与 `recentProjectDirectories.xml`，同一产品按数值版本选择最新配置。
- Remote / SSH / WSL / Dev Container 工作区不参与本地最近项目匹配：VS Code 只接受 `file://` 本地 URI，远端工作区条目会被忽略。
- 已打开窗口优先（best-effort）：回车或执行上下文动作时，先枚举可见窗口，仅匹配对应 IDE 进程，并比较窗口标题中的项目路径或项目名，只有唯一最高分才聚焦；并列不算匹配。聚焦成功时切换到已有窗口而不重复启动；没有匹配、标题并列、聚焦失败或远端标题标记（如 `[ssh:`、`[wsl:`、`[dev container:`）时回退到结构化 CLI 启动。自定义标题隐藏项目名或无法区分项目时，由 IDE 的 CLI/单实例行为兜底，不保证窗口级聚焦成功。
- CLI 启动只向候选程序传一个项目路径参数，不拼接 shell；按候选顺序尝试，第一个成功即停止，失败才尝试下一个。全部候选失败或启动设置非法时，错误包含 provider 名称与实际尝试的候选；JetBrains 产品追加“请在 JetBrains Toolbox 启用 Shell scripts”提示，非 JetBrains 产品不追加。
- 查询结果保留 `provider_id` 与旧 `ide` 别名兼容，旧 `open` 动作的 `{provider_id|ide, path}` 参数保持可用。最近项目缓存 5 秒，最多 400 项；JetBrains 最多读取 32 个 XML 文件、总计 2 MiB。

## Scope

- `ide-projects`：根 scope，覆盖全部 13 个产品。
- `vscode`：VS Code、VS Code Insiders、VSCodium。
- `idea`：仅 IntelliJ IDEA。
- `jetbrains`：全部 10 个 JetBrains 产品。

## 设置

- `vscode_program`：选项 `auto, code, code-insiders, codium`，默认 `auto`。`auto` 使用各 VS Code 系列产品自己的命令（VS Code → `code`、Insiders → `code-insiders`、VSCodium → `codium`）；显式选择 `code`、`code-insiders` 或 `codium` 时会覆盖整个 VS Code 系列，保留旧显式值的兼容行为。
- `idea_program`：选项 `idea, idea64`，默认 `idea`，仅影响 IntelliJ IDEA；显式值将所选命令置前，其余候选作为回退。PyCharm、WebStorm 等其他 JetBrains 产品始终使用各自命令，不受该设置影响。
- JetBrains Toolbox 安装的 IDE 可能需要在 Toolbox 设置中启用 Shell scripts，才能通过命令行启动器打开。

## 文件夹上下文动作

以下 13 个动作是 manifest 中的静态声明，全部为 `command = open_from_context`、`targets = folder`、`platforms = windows, macos`：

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

- 动作**不会**按本机是否安装对应 IDE 动态隐藏：在已声明平台（Windows、macOS）的所有文件夹上都会列出全部 13 项；未安装或启动失败时由上述错误提示给出 provider、已尝试候选与（JetBrains）Toolbox 提示。
- `open_from_context` 使用 `pipit_plugin_sdk::context::ContextActionArgument::decode_json` 严格解码固定 JSON schema，只接受 `Folder` 目标，并将 `action_id` 精确映射到对应 provider；未知或跨产品错配的 action 会被拒绝。
- 目标路径只取宿主提供的 `target.path`，完全忽略 `selection.item_key` / `selection.source` 以及界面标题，也不会持久化 selection 或从 selection 反推路径。
- 路径在插件内再次校验：非空 UTF-8、不超过 2048 字节（宿主限制，独立于旧 `open`/项目扫描的 1024 字节上限，因此 1025–2048 字节的合法路径可用）、无 NUL/控制字符或替换字符 U+FFFD、无 `..` 分量、绝对本地路径（Windows drive/UNC 或 POSIX）。相对路径以及 Remote / SSH / WSL / Dev Container URI 会被拒绝。
- 解码并校验成功后构造对应 `IdeProvider` 的 `Project`，复用既有 `open_project`：唯一窗口聚焦优先，必要时按 provider 候选启动结构化 CLI，仅传单个路径 argv。

## 权限与平台

- `filesystem_read`：仅列出 VS Code 三产品的精确 `storage.json`（6）、精确 `state.vscdb`（6）、共享 `state.vscdb`（3）以及 JetBrains 配置根目录（2），共 17 条，不扩为全盘读取、不包含父目录通配或敏感文件。
- `process_spawn`：仅白名单内的 23 个 IDE 命令行名称（`code, code-insiders, codium` 与 10 个 JetBrains 产品各自的命令及 `64` 变体），不接受路径或通配符。
- `window_control`：仅 `list, focus`。
- Windows 与 macOS 均已声明平台能力；macOS 真机上的 GUI/IDE 窗口聚焦与启动行为仍需人工验收。

## 兼容与升级

需要 Pipit v0.6.0（插件清单 V4 与宿主上下文动作支持）。请先将 Pipit 升级到 v0.6.0，再安装或更新 `com.pipit.ide-projects` 0.3.0；旧宿主没有 `pipit.host.path_service` 时会跳过 `state.vscdb` 只读读取并继续使用 `storage.json` 与 JetBrains 配置；v0.6.0 宿主仍兼容 V1–V3 插件，但旧宿主不能执行 V4 的上下文动作。

## 验证

```powershell
cargo test -p pipit-plugin-ide-projects --locked
cargo check -p pipit-plugin-ide-projects --target aarch64-apple-darwin --locked
```
