# Pipit 插件包格式规范 (`.pipitpkg` v3)

> 2026-12-20 增补：原生 `runtime = native`、受信 capability、`plugin_command` 与 `host:<scope>` 父级以本文末尾“原生 worker 与协议 v3 增补”为准；下方旧表中仍出现 `wasm_command` 和仅 WASM 运行时的描述已被该增补取代。

Pipit 插件完全独立于主仓库源码，使用 **`.pipitpkg`** 插件包格式分发与安装（完整向后兼容 `PIPIT-PLUGIN-V1`、`PIPIT-PLUGIN-V2` 与 **`PIPIT-PLUGIN-V3`**，同时支持**单文件文本包**与 **ZIP 归档包**）。开发者无需修改 Pipit 源码，只需生成 `.pipitpkg` 文件并执行：

```powershell
pipit plugin validate path\to\my-plugin.pipitpkg
pipit plugin install path\to\my-plugin.pipitpkg
```

## 容器与文件要求

- 扩展名必须为 `.pipitpkg`。
- 支持两种容器格式（按文件头自动识别）：
  1. **UTF-8 纯文本包**：最大 `256 KiB`，首行非空内容必须为 `PIPIT-PLUGIN-V3`（兼容 `V2` / `V1`），注释行以 `#` 开头。
  2. **ZIP 归档包**（`PK\x03\x04`）：最大 `2 MiB`、最多 64 个条目，支持 Stored 与 Deflate（Method 8）并逐项校验 IEEE CRC-32；拒绝目录穿越、重复条目与加密条目。根目录包含清单文件（`manifest.pipit` / `manifest.txt` / `manifest.ini`），可选 `assets/icon.png` 与未来预留的 `plugin.wasm`。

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
| `host_api` | 否 | 兼容的宿主 API 版本范围，例如 `^1` |
| `icon` | 否 | 1–24 位小写字母/数字/`-` 组成的语义图标 token；缺省或未知时回退到内置图标或插件名首字符 |
| `runtime` | 否 | `declarative`（默认）或 `wasm`（需以 ZIP 打包并包含有效的 `plugin.wasm`；在独立 `pipit-plugin-host` 沙箱进程中运行） |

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
