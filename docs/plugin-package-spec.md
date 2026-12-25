# Pipit 插件包格式规范 (`.pipitpkg` v4)

> 2026-12-20 增补：原生 `runtime = native`、受信 capability、`plugin_command` 与 `host:<scope>` 父级以本文末尾“原生 worker 与协议 v3 增补”为准；下方旧表中仍出现 `wasm_command` 和仅 WASM 运行时的描述已被该增补取代。2026-12-23 增补：`PIPIT-PLUGIN-V4` 清单头、静态 `[context_action.<id>]` 与 `ContextActionArgument` 契约以文末“V4 清单与上下文动作增补”为准。

Pipit 插件完全独立于主仓库源码，使用 **`.pipitpkg`** 插件包格式分发与安装（完整向后兼容 `PIPIT-PLUGIN-V1`、`PIPIT-PLUGIN-V2` 与 `PIPIT-PLUGIN-V3`，当前清单头为 **`PIPIT-PLUGIN-V4`**，同时支持**单文件文本包**与 **ZIP 归档包**）。开发者无需修改 Pipit 源码，只需生成 `.pipitpkg` 文件并执行：

```powershell
pipit plugin validate path\to\my-plugin.pipitpkg
pipit plugin install path\to\my-plugin.pipitpkg
```

## 容器与文件要求

- 扩展名必须为 `.pipitpkg`。
- 支持两种容器格式（按文件头自动识别）：
  1. **UTF-8 纯文本包**：最大 `256 KiB`，首行非空内容必须为 `PIPIT-PLUGIN-V4`（兼容 `V3` / `V2` / `V1`），注释行以 `#` 开头。
  2. **ZIP 归档包**（`PK\x03\x04`）：归档文件最大 `8 MiB`、总解压大小上限 `8 MiB`、最多 64 个条目，支持 Stored 与 Deflate（Method 8）并逐项校验 IEEE CRC-32；拒绝目录穿越、重复条目与加密条目。根目录包含清单文件（`manifest.pipit` / `manifest.txt` / `manifest.ini`），可选 `assets/icon.png` 与未来预留的 `plugin.wasm`。

## 插件类型（`kind`）

- `command`：命令插件（必须定义至少一个 `[command.<id>]`、`[scope.<id>]` 或 `[page.<id>]`；`runtime = wasm` 清单除外）
- `theme`：主题插件（必须定义 `[theme]`）
- `hybrid`：复合插件（同时定义 `[theme]` 与至少一个功能节）

## 元数据字段（`[plugin]`）

| 字段 | 必填 | 约束 |
| --- | --- | --- |
| `id` | 是 | 3–64 位小写字母/数字/`.`/`-`/`_`，不可使用 `builtin.` 前缀，不可包含 `..` |
| `name` | 是 | 显示名称，≤ 64 字符 |
| `version` | 是 | 版本号（仅字母/数字/`.`/`-`/`+`），≤ 32 字符 |
| `author` | 否 | 作者名称 |
| `description` | 否 | 插件用途简介 |
| `kind` | 否 | `command` / `theme` / `hybrid`（缺省自动推断） |
| `host_api` | 否 | 兼容的宿主 API 版本范围，例如 `^2`（V4 建议）或旧包使用的 `^1` |
| `icon` | 否 | 1–24 位小写字母/数字/`-` 组成的语义图标 token；缺省或未知时回退到内置图标或插件名首字符 |
| `runtime` | 否 | `declarative`（默认）、`wasm`（需以 ZIP 打包并包含有效的 `plugin.wasm`；在独立 `pipit-plugin-host` 沙箱进程中运行）或 `native`（独立原生 worker，ZIP 需包含匹配目标的 `native/<target-triple>/plugin[.exe]`，详见下方 v3/V4 增补） |

## 能力权限（`[permissions]`，v3）

| 字段 | 约束 |
| --- | --- |
| `network` | 逗号分隔域名白名单（最多 16 个），禁止协议头、路径、查询参数和裸 `*` |
| `storage` | `true`/`false`，独立存储命名空间 |
| `secrets` | `true`/`false`，声明使用 DPAPI 加密凭据 |
| `clipboard_write` | `true`/`false`，写入剪贴板 |
| `open` | `true`/`false`，请求宿主打开资源 |
| `notify` | `true`/`false`，系统通知 |

## 主题定义（`[theme]`，两层语义模型）

极简语义层（推荐 3–5 行即可完成高可读度主题）与高级覆写层共存，宿主会自动执行 **WCAG 对比度保护**（主文字 `>= 4.5:1`，次文字 `>= 3.0:1`）和软件渲染不透明度兜底：

| 层级 | 字段 |
| --- | --- |
| 语义层（v3 推荐） | `base`（`dark`/`light`）、`surface`、`accent`、`text`、`danger`、`success`、`warning`、`row_radius`（`4`–`14`） |
| 高级覆写层（v2 兼容） | `panel_bg`、`panel_bg_bottom`、`sidebar_bg`、`card_bg`、`text_primary`、`text_secondary`、`border_color`、`glass_tint`、`liquid_glass`、`panel_radius`（`10`–`24`） |

## 类型化配置项（`[setting.<key>]`）

每个插件最多 16 项，宿主会在「设置 → 插件 → 详情」自动渲染对应控件：

| 字段 | 说明 |
| --- | --- |
| `label` | 表单标签文本 |
| `description` | 可选说明文案 |
| `type` | `string`（默认）/ `secret` / `bool` / `select` / `number` / `path` |
| `options` | `type = select` 必填，逗号分隔预设选项（最多 12 项） |
| `min` / `max` | `type = number` 可选数值上下界 |
| `default` | 默认值（解析期按类型校验） |
| `placeholder` | 输入框占位提示 |
| `secret` | `true` 时等价于 `type = secret`；值经 **Windows DPAPI 加密** 存入 `plugin-data/<id>.secrets.dat`，不会明文写入 `.conf` 或回显到设置 UI |

## 命令与多动作（`[command.<id>]` / `[command.<id>.action.<aid>]`）

- 最多 64 个命令；`action` 支持 `open_url`（仅 `http://`/`https://`）、`copy_text`、`fill_query`、`open_page`（必须引用同包内已声明的 `[page.<id>]`）、`notify`（需 `[permissions] notify = true`）、`wasm_command`（仅允许 `runtime = wasm`）。
- `surfaces`：允许 `suggest`、`scoped`（禁止第三方声明 `inline`）。
- **辅助动作**：每个命令最多声明 6 个 `[command.<cmd_id>.action.<act_id>]`（字段：`label`、`action`、`value`），自动进入 `Ctrl+K` 动作面板。
- 模板占位符：`{query}`、`{date}`、`{time}`、`{uuid}`、`{setting.<key>}`；展开 `open_url` 时会移除控制/空白字符并对查询参数位做百分号编码及二次安全 URL 校验。

## 声明式宿主页面（`[page.<id>]`，v3）

每个插件最多 8 个页面，由宿主统一渲染、键盘导航与主题适配（零 JS / 零 WebView）：

- `[page.<id>]`：`kind`（`list` / `detail`）、`title`、`subtitle`、`placeholder`（`list`）、`body`（`detail`，最大 16 KiB，支持模板展开）。
- `[page.<id>.item.<item_id>]`（`list` 专用，最多 64 项）：`title`、`subtitle`、`icon`、`action`、`value`。
- `[page.<id>.action.<act_id>]`（顶部工具栏，最多 6 项）：`label`、`primary`、`danger`、`action`、`value`。

## 作用域定义（`[scope.<id>]`）

- 最多 16 个作用域，注册到宿主统一 `ScopeRegistry`；**严格禁止循环 `parent` 引用与超过 2 层的嵌套**。
- 支持用户在 `settings.conf` 中通过 `scope.keywords.<scope_id>=kw1,kw2` 覆写触发词，冲突会在「设置 → 搜索」顶部横幅自动提示。

## 示例插件包

- v3 综合示例：[dev-workbench.pipitpkg](file:///d:/code/pipit/plugins/examples/dev-workbench.pipitpkg)
- 命令插件：[hello-tools.pipitpkg](file:///d:/code/pipit/plugins/examples/hello-tools.pipitpkg)
- 主题插件（6 套）：`nord-frost`、`rose-glass`、`emerald-glass`、`obsidian-amber`、`matcha-milk`、`tokyo-neon`

## 任务栏 / 菜单栏快捷入口（`[tray.<id>]`）

每个插件最多声明 8 个托盘/菜单栏快捷入口（Windows 右键托盘 / macOS 点击菜单栏图标显示），用户可在「设置 → 常规」独立开关：

- `[tray.<id>]`：`title`（≤ 40 字符）、`action`、`value`、`default_enabled`（默认 `true`）、可选 `icon`。
- 支持上述全部 6 种 `action`；插件停用或卸载时自动从托盘菜单移除。

## CLI 管理命令

```powershell
pipit plugin init <dir> [--wasm]
pipit plugin pack <dir> [--out <path.pipitpkg>]
pipit plugin validate <path.pipitpkg>
pipit plugin install <path.pipitpkg>
pipit plugin list
pipit plugin enable <plugin-id>
pipit plugin disable <plugin-id>
pipit plugin uninstall <plugin-id>
```

- `plugin list` 保留原有列顺序（`id`、版本、`enabled|disabled`、`kind`、`runtime`、命令数），在末列增加 `source=bundled|user`；空列表输出 `No plugins installed.`。
- `plugin list/smoke/enable/disable/install/uninstall` 会先执行随附首方插件同步；`validate`、`pack`、`init` 不同步。同步警告写入 stderr 后继续。
- 随附首方插件（当前固定四个固定 ID）来自应用随附目录：Windows 为 `<pipit.exe 目录>\plugin-packages`，macOS 仅当可执行文件为 `.../<名称>.app/Contents/MacOS/<exe>` 时的 `.../<名称>.app/Contents/Resources/plugin-packages`；裸开发/便携 exe 无随附目录，所有插件 `source=user`，可正常卸载。
- 随附插件在插件中心显示“随附首方”，可停用，不可卸载（CLI `plugin uninstall` 返回非零错误且不删除包、worker、state、设置或数据）；显式 `plugin install` 对随附 ID 仅接受严格高于当前已安装版本，低于/等于/无法比较返回非零错误；停用状态（`state.conf` 的 disabled）在自动同步、升级及显式安装中永久保留，只有显式 `enable` 清除。

开发动态 WASM 插件请参阅 [plugin-sdk-guide.md](file:///d:/code/pipit/docs/plugin-sdk-guide.md)。
## 原生 worker 与协议 v3 增补

### 运行时与归档

- `runtime = native` 表示独立原生 Rust worker。ZIP 包在 `manifest.pipit` 外必须包含至少一个 `native/<target-triple>/plugin`（Windows 为 `plugin.exe`）；同一包最多携带 8 个目标。每个原生可执行文件上限 6 MiB，整个归档和总解压大小各上限 8 MiB。
- 首选的 Rust 目标三元组包括 `x86_64-pc-windows-gnu`、`x86_64-pc-windows-msvc`、`aarch64-apple-darwin`、`x86_64-apple-darwin`、`x86_64-unknown-linux-gnu`、`x86_64-unknown-linux-musl`、`aarch64-unknown-linux-gnu` 与 `aarch64-unknown-linux-musl`。宿主只选择与自身编译目标匹配的二进制；没有当前目标时安装给出包含可用目标列表的明确错误。
- 旧包的根目录 `plugin.exe` 继续兼容，并视为 Windows x86-64 legacy 目标；仍校验 `MZ` 头。目标路径中的 macOS 二进制校验 Mach-O 魔数，Linux 二进制校验 ELF 魔数，Windows 二进制校验 PE `MZ` 头。
- `runtime = wasm` 仍要求 `plugin.wasm`（1 MiB）；`runtime = declarative` 不启动 worker。
- 原生 worker 是用户选择安装的受信代码，以独立进程运行，不加载进 Pipit 主进程。它可以绕过宿主 API 直接访问系统，因此 capability 权限不是对恶意原生代码的安全沙箱；只有 WASM worker 具有强制隔离边界。
- 宿主把原生 worker 释放到平台数据目录的 `plugin-workers` 下，文件名包含插件 ID 与内容摘要；Windows 追加 `.exe`，macOS/Linux 不带扩展名并设置仅当前用户可执行的权限。更新包可生成新摘要文件而不覆盖正在运行的旧 worker；卸载会清理该 ID 的已释放 worker。

### 权限字段

这些字段位于 `[permissions]`，未列出的能力默认拒绝：

| 字段 | 值 | 宿主约束 |
| --- | --- | --- |
| `storage` / `secrets` / `clipboard_write` / `open` / `notify` | `true` / `false` | 沿用原能力 |
| `network` | 域名列表 | 沿用 HTTPS 域名白名单、专用地址与响应上限 |
| `filesystem_read` | 最多 16 个绝对路径或 `~/...` 根 | 只允许根内文件/目录；拒绝 `..`；单次读取上限 256 KiB，枚举上限 1000 项/深度 8、累计扫描上限 2000 项 |
| `process_spawn` | 最多 32 个可执行文件名 | 只接受名称，不接受目录、盘符或 `..`；不拼接通用 shell；参数有数量和长度上限 |
| `window_control` | `list, focus, layout` | 操作目标窗口前核对 HWND 与标题 guard |
| `process_control` | `list, terminate` | 结束进程前重新核对 PID+名称，并由宿主再次确认 |
| `system_actions` | `lock`, `recycle_bin`, `empty_recycle_bin`, `sleep`, `restart`, `shutdown`, `logoff`, `settings` | 电源、注销、清空回收站等由宿主再次确认；设置动作只接受受支持 URI scheme |

`filesystem_read` 还可通过宿主路径服务把**已由同一权限根覆盖**的路径解析为 canonical 路径，并返回与权限根展开共用的 canonical HOME；该服务只做路径解析，不打开文件、不执行 SQL，也不扩大任何读取权限。SDK 必须先检查 `pipit.host.path_service == "1"`，旧宿主不得收到新调用；插件失败时应回退自己的旧版路径逻辑。真正的数据库只读读取仍由插件 worker 按精确 manifest 路径完成。

原生包可声明且使用这些字段；WASM 包只能经宿主 API 使用同样的字段。应用启动按白名单名称从 `PATH`、已知安装位置和 Windows `App Paths` 解析；不把完整任意路径作为配置值传给宿主。

### 动态命令与 scope 父级

- 动态动作类型统一为 `plugin_command`。`[command.<id>]` 的 `action = plugin_command` 仍只允许 `wasm` 或 `native` 运行时；查询结果的 `action_kind` 也使用 `plugin_command`。旧 `wasm_command` 不再接受。
- `[scope.<id>]` 的 `parent` 可写本插件的 scope ID，或写 `host:apps`、`host:files`、`host:tools`、`host:clipboard`、`host:system`、`host:web`。父级宿主 scope 必须存在；插件子 scope 会出现在该宿主一级 tab 下，不额外生成一级 tab。
- 插件 scope 的导航 chip 使用静态 manifest 元数据，`hide_empty_tabs = true` 不要求先查询所有动态子 scope。进入动态 scope 后才按需查询；结果异步返回，过期请求不会覆盖新查询。
- 二级 tab 推荐结构：插件根 scope（如 `agent-sessions`）聚合所有条目，子 scope（`codex`、`claude`、`opencode`）分别限制查询范围。根与子 scope 都是普通 manifest 声明，不是宿主硬编码。

### CLI 验收

```powershell
pipit plugin validate <path.pipitpkg>
pipit plugin install <path.pipitpkg>
pipit plugin smoke <plugin-id> <raw-scope-id> [--query TEXT] [--limit N]
pipit plugin uninstall <plugin-id>
```

`plugin smoke` 只执行查询并把结果打印为 TSV，不自动执行 item 的 action，适合在隔离环境中验证 provider、权限和结果映射。涉及锁屏、关机、重启、清空回收站、结束进程的动作必须用 mock 单元测试或人工确认测试，不得放进无人值守冒烟脚本。

## V4 清单与上下文动作增补

### 清单头与兼容性

- `PIPIT-PLUGIN-V4` 是当前清单头；解析器仍接受 `PIPIT-PLUGIN-V1`、`PIPIT-PLUGIN-V2` 与 `PIPIT-PLUGIN-V3`。文本包和 ZIP 包使用同一套 V4 解析规则。
- V4 才允许声明 `[context_action.<action_id>]`。若 V1–V3 清单中出现 `context_action` 节，解析会明确拒绝并提示需要 `PIPIT-PLUGIN-V4` 头，不会静默忽略动作。
- 旧宿主不能读取 V4 清单，因此用户必须先把 Pipit 宿主升级到支持 V4 的版本（v0.6.0 或更高），再安装或更新带 V4 上下文动作的插件；v0.6.0 宿主仍兼容旧 V1–V3 包。
- 清单中的 `host_api` 是可选的兼容元数据，V4 示例为 `host_api = ^2`；真正的 V4 能力门是清单头版本。

### `[context_action.<action_id>]`

V4 静态声明宿主文件/文件夹上下文动作；每个插件最多 **16** 个，动作 ID 不得重复。每个动作只描述“在何种宿主目标/平台显示什么命令”，不会启动 worker，也不会授予新权限。

```ini
PIPIT-PLUGIN-V4
[plugin]
id = com.example.context-demo
name = Context Demo
version = 1.0.0
runtime = native
host_api = ^2

[context_action.open_my_tool]
label = Open in My Tool
command = open_from_context
targets = folder
platforms = windows, macos
priority = 70
```

| 字段 | 必填 | 约束 |
| --- | --- | --- |
| `<action_id>`（节名） | 是 | 1–48 位小写 ASCII 字母/数字或 `.`、`-`、`_`，全插件唯一。 |
| `label` | 是 | 去除首尾空白后非空，最多 64 个字符，不能包含控制字符。 |
| `command` | 是 | 合法 command ID（1–48 位小写 ASCII 字母/数字或 `.`、`-`、`_`）；执行时作为 `ActionRequest.command_id` 传给插件 worker。它不需要另外声明为 `[command.<id>]` 搜索命令。 |
| `targets` | 是 | 逗号分隔的非空子集，仅允许 `file`、`folder`，不允许空项或重复项（大小写不敏感）。 |
| `platforms` | 否 | 逗号分隔的非空子集，仅允许 `windows`、`macos`，不允许空项或重复项；省略时默认 `windows` 与 `macos`。 |
| `priority` | 否 | 0–100 的整数（ASCII 数字），省略时默认 `50`。 |
| 其他字段 | — | 未知字段、重复字段、重复节均被拒绝。 |

- **运行时限制：** `[context_action.<id>]` 只允许 `runtime = native` 或 `runtime = wasm`；`runtime = declarative`（含缺省 runtime）声明上下文动作会导致清单解析失败。
- **权限：** 上下文动作不新增权限字段；执行动作时仍受该插件已声明的 `process_spawn`、`window_control`、`filesystem_read` 等能力白名单约束。V4 不会因为声明了动作而允许任意命令、路径或网络访问。

### 宿主目标、筛选与显示规则

1. **目标来源：** 上下文动作只附加于宿主自己拥有的文件/文件夹结果（例如本地文件搜索的 `host.files` / `host.path` 目标）。插件结果、应用、URL、命令、窗口与进程不会获得上下文目标。
2. **目标校验：** 宿主目标路径必须是非空 UTF-8、绝对路径、无控制字符、无 `..` 分量，且 **不超过 2048 字节**。这是宿主限制，比协议/SDK 的 `ContextActionArgument` 字段上限 4096 字节更严格；宿主不会把 `file://`、Remote/SSH/WSL/Dev Container URI 或相对路径当作本地目标。
3. **静态收集：** 打开动作面板时，宿主仅从已安装且已启用的 `native`/`wasm` 插件收集静态动作，并按目标类型（`file` / `folder`）与当前平台（`windows` / `macos`）过滤；查询和翻页不会启动 worker。
4. **排序与上限：** 对同一目标，动作按 `priority` 降序、`plugin_id` 升序、`action_id` 升序排列，最多保留 24 项。动作面板总顺序固定为：宿主内置动作（如复制标题等）→ 插件上下文动作 → 结果的既有辅助动作。
5. **分页与滚动：** 动作总数不超过 9 时单页全部显示；超过 9 时每页显示 8 个实际动作，并追加“更多操作（N）…”与“返回”导航项。动作弹层高度受限、标题固定，列表区域可滚动（支持鼠标滚轮/拖拽）并在溢出时显示滚动指示；键盘上下移动会把选中项滚入可见区域。
6. **执行前重验：** 动作被选中执行时，宿主会重新核对当前选中结果键、完整目标（路径、类型、来源与结果键）、平台、命令、动作的目标/平台过滤、插件仍存在且启用、运行时为 `native`/`wasm`、插件版本/名称/权限未变，以及动作声明仍存在且完全相同。任何一项变化都拒绝执行、不调用插件，并显示固定提示“目标或插件已变化，请重试”。
7. **执行：** 重验通过后，宿主把固定 JSON 作为 `ActionRequest.argument` 传给插件的 `execute`，命令 ID 为动作声明的 `command`。

### 动作参数固定 JSON 契约（`ContextActionArgument`）

`schema_version = 1`；字段固定且编码顺序稳定：

```json
{"schema_version":1,"action_id":"open_vscode","target":{"kind":"folder","path":"D:\\code\\pipit"},"selection":{"item_key":"42","source":"host.files"}}
```

| 字段 | 约束 |
| --- | --- |
| `schema_version` | JSON 整数，必须为 `1`。 |
| `action_id` | 1–48 位小写 ASCII 字母/数字或 `.`、`-`、`_`。 |
| `target.kind` | `file` 或 `folder`。 |
| `target.path` | 非空字符串；协议/SDK 字段上限 **4096 字节**，宿主实际只产生 **≤2048 字节**的本地绝对目标（见上）。 |
| `selection.item_key` | 非空字符串，最多 256 字节；宿主使用结果键，仅作上下文标识，不能当作路径。 |
| `selection.source` | 1–64 位小写 ASCII 字母/数字或 `.`、`_`、`-`、`:`（例如 `host.files`、`host.path`）。 |
| 整段 JSON | 编码后最多 8192 字节。 |

- `ContextActionArgument::encode_json` 校验字段后输出紧凑、字段顺序固定的 JSON（`schema_version`、`action_id`、`target.kind`、`target.path`、`selection.item_key`、`selection.source`），正确转义引号、反斜杠与控制字符。
- `ContextActionArgument::decode_json` 严格校验：输入必须是一个 JSON 对象；字段可任意顺序，但必须且只能包含上述字段，缺失、未知、重复或类型错误均拒绝；拒绝尾随内容、尾随逗号、超出字节上限、非法 ID 与空/超长值。
- 插件不得从 `selection.item_key`、`selection.source`、结果标题或窗口标题反推目标路径；需要路径时只信任 `target.path`，并在执行前按自身业务再校验（例如 IDE 插件只接受 `folder` 目标、本地绝对路径且 ≤2048 字节）。`selection` 仅可作为宿主提供的关联元数据，不得持久化用于权限判断。

SDK 侧对应 `pipit_plugin_sdk::context` 模块，详见 [plugin-sdk-guide.md](plugin-sdk-guide.md)。

## 随附首方插件与启动同步（bundled）

- **发现来源与校验：** 仅从可执行文件推导随附目录（规则与 CLI 章节一致），不扫描 CWD、PATH 或环境变量；目录不存在视为空。只检查最多 8 个直接条目，仅接受普通文件、非符号链接、`.pipitpkg`、文件名 stem 等于包 ID、包 ID 属于 `com.pipit.agent-sessions` / `com.pipit.developer-tools` / `com.pipit.ide-projects` / `com.pipit.system-tools` 且通过 archive、manifest 与当前 `NativeTarget` 校验的包。未知 ID、文件名不符、重复 ID、坏包、错误目标、符号链接或非普通文件一律跳过并报告，不删除未知文件，不在宿主中执行不可信包。
- **可信身份：** `InstalledPlugin.bundled` 仅由当前应用随附目录中通过校验的上述 ID 计算（非持久化）；不依据 `author = Pipit` 或 `state.conf` 判断。用户目录已有更高版本仍为 bundled；裸 exe 下全部 `bundled=false`；卸载 bundled 插件在 CLI 与宿主 UI handler 均被拒绝，普通用户插件卸载保持原语义。
- **同步规则：** GUI 正常启动在插件目录扫描/catalog/runtime 之前同步一次；CLI 管理命令在动作前同步。无同 ID 安装或既有文件无法解析时安装随附包；已有有效版本低于随附版本时升级；版本相等保留现有包（即使字节/摘要不同）；已有更高版本或版本号无法按数值点分比较时保留现有有效包。`state.conf` 的 disabled 集合在安装/升级/显式安装中保留；新装默认 enabled。
- **原子性与 worker：** 原生包先物化新 `plugin-workers/<id>.<digest>[.exe]` 而不删除旧 worker；包写入安装目录同文件系统临时文件并 `sync_all`，随后原子替换目标（Windows `ReplaceFileW`/`MoveFileExW`，macOS 同目录 `rename`），成功后才清理该 ID 的旧 worker。失败时清理新临时文件与新 worker，保留旧包与旧 worker；单包失败不阻塞其他包。加载/同步时按当前包引用摘要回收该 ID 的孤儿 worker，清理不影响其他插件。
- **可观测性：** 同步返回有界报告（installed/upgraded/kept/failed，失败项含插件 ID 与裁剪错误）；CLI 将警告写到 stderr 后继续，GUI 在插件中心通过 `SettingsSnapshot.bundled_warning` 非阻塞显示。`validate`、`pack`、`init` 不触发同步。
