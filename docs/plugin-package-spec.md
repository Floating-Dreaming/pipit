# Pipit 插件包格式规范 (`.pipitpkg` v5)

> 2026-12-20 增补：原生 `runtime = native`、受信 capability、`plugin_command` 与 `host:<scope>` 父级以本文末尾“原生 worker 与协议 v3 增补”为准；下方旧表中仍出现 `wasm_command` 和仅 WASM 运行时的描述已被该增补取代。2026-12-23 增补：`PIPIT-PLUGIN-V4` 清单头、静态 `[context_action.<id>]` 与 `ContextActionArgument` 契约以文末“V4 清单与上下文动作增补”为准。2026-12-26 增补：`PIPIT-PLUGIN-V5` 清单头、scope 级 `suggest`、`required` 设置、`query_timeout_ms`、动态详情/动态动作、RPC v4/SDK v4 与五首方 Optional 生命周期以文末“V5 清单增补（2026-12-26）”为准。

> 2026-12-27 增补：V5 `[scope.<id>] inline = true|false` 字段只对随附受信首方插件参与全局 inline 搜索生效，第三方声明会被解析但在路由/接受阶段忽略；见文末“V5 清单增补（2026-12-26）”的 `[scope.<id>] inline` 小节。

Pipit 插件完全独立于主仓库源码，使用 **`.pipitpkg`** 插件包格式分发与安装（完整向后兼容 `PIPIT-PLUGIN-V1`、`PIPIT-PLUGIN-V2`、`PIPIT-PLUGIN-V3` 与 `PIPIT-PLUGIN-V4`，当前清单头为 **`PIPIT-PLUGIN-V5`**，同时支持**单文件文本包**与 **ZIP 归档包**）。开发者无需修改 Pipit 源码，只需生成 `.pipitpkg` 文件并执行：

```powershell
pipit plugin validate path\to\my-plugin.pipitpkg
pipit plugin install path\to\my-plugin.pipitpkg
```

## 容器与文件要求

- 扩展名必须为 `.pipitpkg`。
- 支持两种容器格式（按文件头自动识别）：
  1. **UTF-8 纯文本包**：最大 `256 KiB`，首行非空内容必须为 `PIPIT-PLUGIN-V5`（兼容 `V4` / `V3` / `V2` / `V1`），注释行以 `#` 开头。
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
| `host_api` | 否 | 兼容的宿主 API 版本范围，例如 `^3`（V5 建议）、`^2`（V4 建议）或旧包使用的 `^1` |
| `icon` | 否 | 1–24 位小写字母/数字/`-` 组成的语义图标 token；缺省或未知时回退到内置图标或插件名首字符 |
| `runtime` | 否 | `declarative`（默认）、`wasm`（需以 ZIP 打包并包含有效的 `plugin.wasm`；在独立 `pipit-plugin-host` 沙箱进程中运行）或 `native`（独立原生 worker，ZIP 需包含匹配目标的 `native/<target-triple>/plugin[.exe]`，详见下方 v3/V4 增补） |
| `query_timeout_ms` | 否 | V5：查询超时毫秒，1000..=8000，默认 2000；超过 2000 必须声明非空 `[permissions] network`（详见下文 V5 增补） |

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
| `required` | V5：`true`/`false`，默认 `false`；仅允许用于 `string`/`secret`，生效值为空时宿主显示配置引导并打开该插件设置页，不启动 worker（详见下文 V5 增补） |

## 命令与多动作（`[command.<id>]` / `[command.<id>.action.<aid>]`）

- 最多 64 个命令；`action` 支持 `open_url`（仅 `http://`/`https://`）、`copy_text`、`fill_query`、`open_page`（必须引用同包内已声明的 `[page.<id>]`）、`notify`（需 `[permissions] notify = true`）、`wasm_command`（仅允许 `runtime = wasm`）。
- `surfaces`：V1–V4 允许在 command 上声明 `suggest`、`scoped`（禁止第三方声明 `inline`），但宿主不消费 command 级 `surfaces`；V5 拒绝 command 级 `surfaces`，来源提示改由 `[scope.<id>]` 的 `surfaces = suggest` 声明（详见下文 V5 增补）。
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
- V5 允许 scope 级 `surfaces = suggest`、`suggest_label`、`suggest_priority` 声明宿主来源提示；scope 级仅接受 `suggest`，`surfaces` 中的 `inline` 永远拒绝，详见下文 V5 增补。
- V5 允许 scope 级 `inline = true|false`（缺省 `false`）声明全局内联搜索范围；仅随附受信首方插件生效，第三方声明会被忽略，详见下文 V5 增补 `[scope.<id>] inline`。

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

- `plugin list` 保留原有列顺序（`id`、版本、`enabled|disabled`、`kind`、`runtime`、命令数），在 `source=` 前增加 `bundled=required|optional|none`，末列仍为 `source=bundled|user`；空列表输出 `No plugins installed.`。
- `plugin list/smoke/enable/disable/install/uninstall` 会先执行随附首方插件同步；`validate`、`pack`、`init` 不同步。同步警告写入 stderr 后继续。
- 随附首方插件来自应用随附目录：Windows 为 `<pipit.exe 目录>\plugin-packages`，macOS 仅当可执行文件为 `.../<名称>.app/Contents/MacOS/<exe>` 时的 `.../<名称>.app/Contents/Resources/plugin-packages`；裸开发/便携 exe 无随附目录，所有插件 `source=user`，可正常卸载。当前 Windows 随附 5 个包（4 个 Required + `com.pipit.translate` Optional），macOS 保持 4 个包且不含翻译。
- 随附插件分 `Required` 与 `Optional`：`Required` 在插件中心显示“随附首方”，可停用、不可卸载（CLI `plugin uninstall` 返回非零错误且不删除包、worker、state、设置或数据）；`Optional`（当前仅 `com.pipit.translate`）可停用、可卸载，卸载在 `state.conf` 写入 `<id>=uninstalled` 墓碑并删除设置/密钥/缓存，重启/升级不自动重装，设置页「恢复内置插件」或显式安装可恢复。显式 `plugin install` 对 Required ID 仅接受严格高于当前已安装版本，对 Optional ID 接受任意有效包并清除墓碑；停用状态（`state.conf` 的 disabled）在自动同步、升级及显式安装中永久保留，只有显式 `enable` 清除。完整规则见下文 V5 增补。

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
| `filesystem_read` | 最多 24 个绝对路径或 `~/...` 根 | 只允许根内文件/目录；拒绝 `..`；单次读取上限 256 KiB，枚举上限 1000 项/深度 8、累计扫描上限 2000 项 |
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

> 2026-12-26 起当前清单头为 `PIPIT-PLUGIN-V5`（见文末「V5 清单增补（2026-12-26）」）；本节描述 V4 增补内容，对 V4 与 V5 包继续适用。

### 清单头与兼容性

- `PIPIT-PLUGIN-V4` 曾是 2026-12-23 至 2026-12-26 的清单头；解析器仍接受 `PIPIT-PLUGIN-V1`、`PIPIT-PLUGIN-V2` 与 `PIPIT-PLUGIN-V3`。文本包和 ZIP 包使用同一套 V4 解析规则。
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

- **发现来源与校验：** 仅从可执行文件推导随附目录（规则与 CLI 章节一致），不扫描 CWD、PATH 或环境变量；目录不存在视为空。只检查最多 8 个直接条目，仅接受普通文件、非符号链接、`.pipitpkg`、文件名 stem 等于包 ID、包 ID 属于 `com.pipit.agent-sessions` / `com.pipit.developer-tools` / `com.pipit.ide-projects` / `com.pipit.system-tools` / `com.pipit.web-search` / `com.pipit.translate` 且通过 archive、manifest 与当前 `NativeTarget` 校验的包。前五个 ID 为 `Required`，`com.pipit.translate` 为 `Optional`（仅 Windows 随附）；未知 ID、文件名不符、重复 ID、坏包、错误目标、符号链接或非普通文件一律跳过并报告，不删除未知文件，不在宿主中执行不可信包。
- **可信身份：** `InstalledPlugin.bundled` 仅在已安装包的原始字节与当前应用随附目录中通过校验的同 ID 随附包逐字节一致时计算（非持久化）；不依据 `author = Pipit`、manifest 字段或 `state.conf` 判断。用户目录已有更高版本或同 ID 但字节不同的包为普通用户插件（`bundled=false`、`bundled_policy=None`）；裸 exe 下全部 `bundled=false`；`Required` 卸载在 CLI 与宿主 UI handler 均被拒绝，`Optional` 允许停用、卸载并受 `uninstalled` 墓碑保护；普通用户插件及伪造同 ID 包卸载保持原语义。
- **同步规则：** GUI 正常启动在插件目录扫描/catalog/runtime 之前同步一次；CLI 管理命令在动作前同步。无同 ID 安装或既有文件无法解析时安装随附包；已有有效版本低于随附版本时升级；版本相等保留现有包（即使字节/摘要不同，但只有与随附包字节一致时才计为 `bundled`）；已有更高版本或版本号无法按数值点分比较时保留现有有效包（同样不授予 bundled）。`state.conf` 的 disabled 集合在安装/升级/显式安装中保留；新装默认 enabled。`uninstalled` 墓碑仅对 `Optional` 生效，遇到墓碑跳过自动安装/升级并跨应用升级保留；完整状态机、恢复与列表规则见下文 V5 增补。
- **原子性与 worker：** 原生包先物化新 `plugin-workers/<id>.<digest>[.exe]` 而不删除旧 worker；包写入安装目录同文件系统临时文件并 `sync_all`，随后原子替换目标（Windows `ReplaceFileW`/`MoveFileExW`，macOS 同目录 `rename`），成功后才清理该 ID 的旧 worker。失败时清理新临时文件与新 worker，保留旧包与旧 worker；单包失败不阻塞其他包。加载/同步时按当前包引用摘要回收该 ID 的孤儿 worker，清理不影响其他插件。
- **可观测性：** 同步返回有界报告（installed/upgraded/kept/failed，失败项含插件 ID 与裁剪错误）；CLI 将警告写到 stderr 后继续，GUI 在插件中心通过 `SettingsSnapshot.bundled_warning` 非阻塞显示。`validate`、`pack`、`init` 不触发同步。

## V5 清单增补（2026-12-26）

> 本节与 ADR-0046～ADR-0050 对应；V1–V4 清单继续按原有规则解析与安装。V5 是硬门：旧宿主无法解析 `PIPIT-PLUGIN-V5`，必须先把宿主升级到支持 V5 的版本，再安装或更新 V5 插件包。

### 清单头与兼容性

- 当前清单头为 `PIPIT-PLUGIN-V5`；解析器继续接受 `PIPIT-PLUGIN-V1`～`PIPIT-PLUGIN-V4`，文本包与 ZIP 包使用同一解析规则。
- 下列 V5 字段在 V1–V4 清单中出现时明确拒绝并提示需要 `PIPIT-PLUGIN-V5`：
  - `[scope.<id>] surfaces`、`suggest_label`、`suggest_priority`、`inline`；
  - `[setting.<key>] required`；
  - `[plugin] query_timeout_ms`。
- V5 **拒绝 command 级 `[command.<id>] surfaces`** 并提示迁移到 `[scope.<id>]`；V1–V4 继续接受旧 command `surfaces`（如 v3 示例包），但宿主不会据此生成来源提示。
- `host_api = ^3` 是 V5 的兼容元数据与文档约定；实际能力门仍是 `PIPIT-PLUGIN-V5` 清单头。`host_api` 不替代版本校验。
- 解析器在 `PluginPackage` 中记录 `manifest_version`（1..=5），供宿主选择 RPC/WASM ABI 版本。

### `[plugin] query_timeout_ms`（V5）

- 可选整数，单位毫秒，范围 `1000..=8000`，缺省 `2000`。
- 取值 `> 2000` 时必须同时声明非空 `[permissions] network`；否则解析拒绝。
- 仅影响该插件的动态 `query` 调用超时；动作 `execute` 超时保持 5 秒，HTTP capability 超时保持 5 秒、响应上限 256 KiB、请求体上限 64 KiB。
- 超过 8000、非整数或在无网络权限时超过 2000 均拒绝并报告具体字段。

### `[setting.<key>] required`（V5）

- 可选布尔值，`true` / `false`，缺省 `false`；`required = true` 仅允许用于 `type = string` 或 `type = secret`（含 `secret = true` 等价写法），其他类型声明 `required = true` 直接拒绝（`required = false` 可接受）。
- `required = true` 表示生效值为空时宿主在进入该插件任意 scope 前显示配置引导行，并提供 `open_plugin_settings` 动作打开该插件设置页；此时宿主不提交查询、不启动 worker。
- 来源提示仍可显示该插件的静态入口；设置保存后重新加载插件设置缓存，返回搜索即可使用。
- 配置引导不新增权限；密钥仍按现有 `secret` 设置经 Windows DPAPI / macOS Keychain 保存，不写入 `.conf`、不回显到设置 UI 与日志。

### `[scope.<id>] surfaces / suggest_label / suggest_priority`（V5）

| 字段 | 必填 | 约束 |
| --- | --- | --- |
| `surfaces` | 否 | 逗号分隔；scope 级仅允许 `suggest`；`inline` 永远拒绝，`scoped` 不在此声明（scope 自身即 scoped 入口）。 |
| `suggest_label` | 否 | 仅当 `surfaces` 含 `suggest` 时允许；去除首尾空白后非空，≤64 个字符，不得含控制字符；只允许 `{query}` 占位符，拒绝 `{setting.*}` 等其他占位符。 |
| `suggest_priority` | 否 | 仅当 `surfaces` 含 `suggest` 时允许；0–100 的整数（ASCII 数字），缺省 `50`。 |

- 来源提示由宿主根据已加载的静态清单与插件启用状态生成；`disabled`、未安装或被墓碑标记的插件不进入候选。
- 生成条件：查询文本 trim 后非空；当前解析为全局 `all` 且未命中内联关键词或工具 token；目标 scope 不等于当前 scope。
- 选择与排序：每个插件最多保留 1 条提示；按 `suggest_priority` 降序、`plugin_id` 升序、`scope_id` 升序排序；总上限 3 条；同目标 scope 去重。
- 文案：有 `suggest_label` 时将其中的 `{query}` 替换为截断后的显示用 query（最多 48 字符，超出加 `…`）；否则使用宿主默认 `在「{scope.label}」中搜索 “{query}”`；整行标题不超过 96 字符；实际传给 scope 的是完整 trimmed query。
- 展示：追加在本地结果之后的「在其他来源」分组末尾，不占用 `results.limit`，不参与 `section_limit` 预览与“查看全部”，不受 `hide_empty_tabs` 影响；不启动 worker、不联网、不进入搜索历史或常用度。
- 默认选中：本地结果为空时默认选中首条来源提示（Enter 直接进入对应 scope）；存在本地结果时提示行不自动选中，需用 `↓` 选中或使用作用域关键词/tab（例如 `fy 你好`/翻译 tab）。
- 交互：Enter 或点击提示行后锁定目标 scope、保留当前输入与光标并立即发起该 scope 的动态查询；`Esc`/清空作用域仍按现有规则返回全局搜索。
- 设置：`search.source_hints=true` 默认开启；关闭后不生成任何来源提示，其他行为不变。

### `[scope.<id>] inline`（V5，仅随附受信首方插件）

| 字段 | 必填 | 约束 |
| --- | --- | --- |
| `inline` | 否 | 严格 `true` / `false`，缺省 `false`；仅 V5 清单接受，V1–V4 出现时解析拒绝并提示需要 `PIPIT-PLUGIN-V5`。 |

- `inline` 与 `surfaces` 独立：`surfaces` 仍只接受 `suggest`，`surfaces = inline` 永远拒绝；scope 级布尔 `inline` 是本轮新增的可信首方全局内联声明。
- **信任门控：** 宿主只在插件已启用、`InstalledPlugin.bundled == true`（已安装包字节与随附包逐字节一致）且属于随附固定首方 ID（`BUNDLED_PLUGIN_IDS`，`runtime` 非 `declarative`）时消费 `inline = true`；判定依据是随附包字节来源、随附目录校验与 bundled policy，不是 `author = Pipit` 或 manifest 字段。第三方、用户目录未随附、同 ID 伪造安装或声明式插件声明 `inline = true` 可通过 V5 解析/安装，但在路由和目标选择阶段被忽略，不能进入全局查询，也不启动 worker。
- **全局查询语义：** 仅对未锁定、未命中关键词/scope 路由的全局 `all` query 生效（锁定 scope、显式内容搜索等保持既有语义）。宿主先同步计算本地热目录结果，随后经既有 `DynamicQueryRequest` 管线（300 ms 防抖、8 项/256 KiB/60 s 缓存、请求 generation）向每个启用的受信首方插件的每个 `inline = true` scope 异步查询；缺失 `required` 设置值的插件跳过且不启动 worker；停用/卸载插件不产生结果；第三方 worker 不会因普通按键启动。
- **请求与接受：** 同一插件的多个 inline scope 合并为至多 16 项的有界批量查询；请求携带 generation、request ID、插件 ID、raw scope ID 与 query。宿主仅接受 generation、request ID、插件、scope、query 完全匹配且插件仍为启用受信首方并仍声明该 inline scope 的结果；过期/不匹配结果丢弃。单 scope 成功结果写缓存；插件返回错误时清除该请求且不写缓存。inline 会话最多 64 个 slot、每 scope 最多接受 20 条结果，结果以稳定 ID 合并在本地结果之前（首组显示为「内联结果」分组，与 scoped/动态插件的「插件」分组标题区分）；scoped 查询继续保持原有动态结果路径。
- **首方清单：** `plugins/first-party/developer-tools/manifest.pipit`（V5）为 `encode`/`generate`/`calculate`/`convert`/`json`/`diff` 六个 scope 声明 `inline = true`；`plugins/first-party/system-tools/manifest.pipit`（V5）为 `settings` scope 声明 `inline = true`，其余 scope 不参与全局 inline；`plugins/first-party/web-search/manifest.pipit`（V5）挂 `parent = host:web`，仅 `history` scope 声明 `inline = true`（只读浏览器历史搜索，结果动作为 `open_url`），`google`/`bing`/`baidu`/`github`/`wiki` 引擎 scope 不参与全局 inline。`encode` scope 只回答显式 `base64`/`b64`/`urlencode`/`hex` 等前缀命令，不再对任意裸文本自动 Base64；其前缀词及 `generate`/`json` 的 `color`/`timestamp`/`pretty`/`compact`/`validate` 等前缀词不作为 scope `keywords`，避免全局显式前缀被关键词路由剥离。JSON/Diff 交互页面仍保留为启动器静态命令/页面并受 `com.pipit.developer-tools` 启用状态门控（未迁入插件）。

### 动态结果、`secondary_actions` 与 `detail`（V5）

V5 的 `QueryItem` / `DynamicPluginItem` 在原有字段之后增加：

- `secondary_actions: Vec<DynamicActionSpec>`：可选，最多 6 项；进入动作面板（`Ctrl+K`/右键）并排在宿主上下文动作之后。
- `detail: Option<DynamicDetail>`：可选，内嵌在查询结果中随 `QueryResult` 一次返回；宿主点击详情时不再向 worker 发起额外请求。

类型与上限：

| 类型/字段 | 约束 |
| --- | --- |
| `DynamicActionSpec.label` | 非空，≤64 字符/256 字节，不得含控制字符。 |
| `DynamicActionSpec.action_kind` | 白名单：`copy_text`、`open_url`、`notify`、`enter_scope`、`retry_query`、`open_plugin_settings`、`plugin_command`。未知 kind 在 V5 中拒绝。 |
| `DynamicActionSpec.action_value` | 按 kind 解释；`copy_text`/`open_url`/`notify` 沿用 RPC 字符串上限；文本载荷允许 `\n`/`\t`，拒绝其它控制字符与 NUL；`enter_scope` 为同插件 raw scope ID（≤48 字节且单行）；`retry_query` 可为空；`open_plugin_settings` 可为空；`plugin_command` 为命令 ID。 |
| `DynamicActionSpec.action_argument` | ≤8192 字节；文本载荷允许 `\n`/`\t`，拒绝其它控制字符与 NUL；`plugin_command` 沿用现有 `ActionRequest.argument` 契约。 |
| `DynamicDetail.title` / `subtitle` | title ≤256 字节；subtitle ≤512 字节；允许为空；允许 `\n`/`\t`，拒绝其它控制字符与 NUL。 |
| `DynamicDetail.blocks` | 最多 24 个块；`detail` 总大小按 `encoded_bytes()` 计算，即所有文本字段（title、subtitle、各块字符串、各动作 spec 的四个字符串）UTF-8 字节合计，不含结构/长度前缀开销，须 ≤16 KiB；SDK 与宿主必须复用同一口径；仅允许下列纯文本块，禁止 HTML/Markdown 链接/图片。 |
| `heading` | `text` trim 后非空，≤256 字节；允许 `\n`/`\t`，拒绝其它控制字符与 NUL。 |
| `paragraph` | `text` trim 后非空，≤4096 字节；允许 `\n`/`\t`，拒绝其它控制字符与 NUL。 |
| `key_value` | `key` trim 后非空且单行，≤128 字节；`value` trim 后非空，≤4096 字节；文本字段允许 `\n`/`\t`，拒绝其它控制字符与 NUL；`copyable` 布尔。 |
| `list` | 可选 `title`（存在时 trim 后非空，≤128 字节，允许 `\n`/`\t`）；最多 16 项，每项 trim 后非空且 ≤512 字节，总文本 ≤4096 字节；允许 `\n`/`\t`，拒绝其它控制字符与 NUL。 |
| `copyable` | `label` trim 后非空且单行，≤64 字符；`text` trim 后非空，≤4096 字节；文本字段允许 `\n`/`\t`，拒绝其它控制字符与 NUL；宿主提供复制按钮。 |
| `notice` | `tone` 为 `info`/`warning`/`error`，`text` trim 后非空，≤1024 字节；允许 `\n`/`\t`，拒绝其它控制字符与 NUL。 |
| `DynamicDetail.actions` | 最多 6 项，每项为 `DynamicActionSpec` + `primary: bool`（至多 1 个 `primary = true`）；详情页工具栏由宿主渲染。 |
| 单次查询总约束 | 最多 16 个结果可携带 detail；所有 detail 的 `encoded_bytes()` 合计 ≤64 KiB；RPC 帧上限仍为 512 KiB，Init 帧 2 MiB。 |

- 动作字段通用规则：`label` 单行（无控制字符）；`action_value`/`action_argument` 为文本载荷，允许 `\n`/`\t`、拒绝其它控制字符与 NUL；逐 kind 语义（scope 存在性、URL 安全、命令存在性、插件自身设置等）由宿主执行前校验。
- `encoded_bytes()` 口径：所有文本字段的 UTF-8 字节长度之和，不计块 tag、长度前缀、option/bool 等线上结构开销；宿主与 SDK 必须复用同一计算公式（`pipit_protocol::detail::DynamicDetail::encoded_bytes`）。

动作语义（宿主执行前逐项校验）：

- `copy_text`：复制 `action_value`。列表默认动作复制后隐藏面板；详情页动作复制后保留详情并更新状态。
- `open_url`：仅允许 `http://`/`https://` 且通过现有安全 URL 校验；不用于替代“查看详情”。
- `notify`：显示宿主通知；沿用既有通知语义。
- `enter_scope`：`action_value` 必须是**同一插件清单已声明的 raw scope id**；宿主映射到完整 `plugin_id:scope_id`，关闭详情（若在详情页）、保留当前 query 并立即进入/查询该 scope；不允许跨插件或未声明 scope。
- `retry_query`：绕过结果缓存重新查询当前 scope/query；仅对当前插件当前 scope 有效。
- `open_plugin_settings`：只能打开当前插件自身的设置详情页；不接受任意插件 ID。
- `plugin_command`：沿用现有 `execute` 流程，`action_value` 为 `command_id`，`action_argument` 为 `ActionRequest.argument`；不自动刷新详情。

详情页与点击语义：

- 宿主用声明式页面渲染 `DynamicDetail`（heading/paragraph/key_value/list/copyable/notice），负责滚动、文本换行、可复制块复制与键盘导航；不执行插件提供的任意 UI。
- 带 `detail` 的结果：指针单击打开应用内详情（`single_click_open=false` 时单击仅选中、双击打开）；Enter 始终执行默认动作（翻译为 `copy_text`，复制并隐藏）；`Ctrl+K`/右键动作面板追加宿主“查看详情”项与动态 `secondary_actions`。
- 无 `detail` 的结果（含 V1–V4 动态结果）保持原有点击/Enter 行为不变。
- 详情页 `Esc` 关闭并返回搜索，保留当前 query/scope；插件被卸载或重载后对应详情页关闭。

### RPC v4 / SDK v4 / ABI v4 与升级顺序

- RPC 协议版本在原有 v3 基础上增加 v4；帧头仍为 2 字节 LE 版本 + 消息体，帧上限保持 512 KiB（Init 2 MiB）。
- 宿主↔native worker 按 `PluginPackage.manifest_version` 选择：`< 5` 发版本 3，`>= 5` 发版本 4。SDK v4 的 native worker 从 Init 帧读取版本并同时支持 3/4，回复同版本布局；旧 SDK v3 worker 只接受 v3，继续可与新宿主工作。V5 包必须使用 SDK v4。
- 宿主与随包发布的 `pipit-plugin-host` 统一使用 RPC v4；`plugin-host` 对 WASM guest 通过可选导出 `pipit_abi_version()` 探测：返回 `4` 时按 ABI v4 解码（含 `secondary_actions`/`detail`），无导出按 v3 布局解码以兼容旧 WASM 插件。新 SDK 的 WASM 模块导出 `pipit_abi_version() = 4`。
- `wit/pipit-plugin.wit` 同步到 `0.2.0`，增加详情块/动态动作/query-item 新字段与带 Content-Type 的 HTTP 调用说明；当前构建不直接消费 WIT，实际 ABI 以 SDK 导出与 RPC 编解码为准。
- 升级顺序：V5 包只能安装到支持 V5 的宿主；旧宿主会在清单头阶段拒绝。V1–V4 包继续由新宿主加载；新宿主不会把 V5 的 detail/secondary 字段暴露给旧包。
- 旧 SDK v3 源码/Cargo 工程升级到 SDK v4 时，`QueryItem` 字面量需补 `secondary_actions: Vec::new()` 与 `detail: None`；已编译的旧 native/SDK v3 二进制无需重建即可在新宿主运行。

### 五首方包、Optional 生命周期与 CLI

- 随附目录中可信 ID 为六个：`com.pipit.agent-sessions`、`com.pipit.developer-tools`、`com.pipit.ide-projects`、`com.pipit.system-tools`、`com.pipit.web-search`（以上 `Required`）与 `com.pipit.translate`（`Optional`，白名单仅此一个）。`Optional` 当前仅 Windows 随附；macOS 构建、安装包与便携 zip 保持五个包且不包含翻译。
- 五个 `.pipitpkg`（`com.pipit.agent-sessions.pipitpkg`、`com.pipit.developer-tools.pipitpkg`、`com.pipit.ide-projects.pipitpkg`、`com.pipit.system-tools.pipitpkg`、`com.pipit.translate.pipitpkg`）随 Windows 便携 zip 与安装包装在 `plugin-packages/` 里，不再作为单独的发布资产上传（v0.12.0 起发布资产只有安装程序、Windows 便携 zip、macOS zip、`SHA256SUMS.txt` 与 `update-manifest.txt`）；`scripts/validate-first-party-plugins.ps1`、`tools/install.ps1`、`release.yml` 同步为 6 包。macOS 的 `tools/build-macos.sh`、`scripts/validate-first-party-plugins.sh`、`macos-package.yml` 保持 5 包且不含翻译。
- `com.pipit.translate` 使用 V5 清单、`runtime = native`、`host_api = ^3`、`query_timeout_ms = 8000`；权限仅 `network = openapi.youdao.com` 与 `secrets = true`；不声明 `storage`，不落盘翻译内容/历史。插件清单、scope 列表与详情内容由插件实现负责。
- `state.conf` 墓碑：仅 Optional ID 使用 `<id>=uninstalled`；`disabled` 与 `uninstalled` 互斥。Optional 卸载时先原子写入墓碑，再删除包、worker、`plugin-data/<id>.conf`、`<id>.secrets.dat` 与 KV 存储；失败回滚墓碑并报错，进程中断后下次启动/加载发现“已墓碑但包仍在”时完成清理且不自动重装。卸载确认必须提示设置、密钥与缓存将删除。
- 同步规则：Optional 有墓碑时跳过自动安装/升级并跨应用升级保留；无墓碑时按 Required 的版本比较规则安装/升级/保留，并保留 `disabled`。显式 `plugin install <PATH>` 对 Optional 接受任意有效包，成功后清除墓碑（原本 disabled 仍保留；原本已卸载则默认启用）。Required 显式安装仍只接受严格更高版本；Required 卸载仍被拒绝。设置页「恢复内置插件」列出随附目录中校验通过且当前未安装的 Optional 包；恢复时清除墓碑、安装并默认启用。
- `plugin list` 输出格式：
  ```text
  <id>\t<version>\t<enabled|disabled>\t<kind>\t<runtime>\t<N> commands\tbundled=<required|optional|none>\tsource=<bundled|user>
  ```
  `Required`：`bundled=required source=bundled`；`Optional`：`bundled=optional source=bundled`；用户插件（含裸 exe 无随附目录下的翻译）：`bundled=none source=user`。空列表仍输出 `No plugins installed.`。
- CLI 行为：`plugin uninstall <optional-id>` 成功输出 `UNINSTALLED <id>` 并写墓碑；后续 `plugin list`（同步后）不再列出且不会自动重装；显式 `plugin install <随附目录>/<id>.pipitpkg` 可恢复。`plugin smoke` 在翻译未配置密钥时只返回配置引导/空结果，不联网。
