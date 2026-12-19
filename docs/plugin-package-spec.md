# Pipit 插件包格式规范 (`.pipitpkg` v2)

Pipit 插件完全独立于主仓库源码，使用 **`.pipitpkg`** 插件包格式分发与安装（兼容 `PIPIT-PLUGIN-V1` 与 `PIPIT-PLUGIN-V2`）。其他 Agent 或开发者无需修改 Pipit 源码、无需接触内部目录，只需生成 `.pipitpkg` 文件并执行：

```powershell
pipit plugin validate path\to\my-plugin.pipitpkg
pipit plugin install path\to\my-plugin.pipitpkg
```

## 文件要求

- 扩展名必须为 `.pipitpkg`（UTF-8 编码，最大 `256 KiB`）。
- 首行非空内容必须为 `PIPIT-PLUGIN-V2`（兼容 `PIPIT-PLUGIN-V1`）。
- 注释行以 `#` 开头。

## 插件类型（`kind`）

- `command`：命令插件（必须定义至少一个 `[command.<id>]` 或 `[scope.<id>]`）
- `theme`：主题插件（必须定义 `[theme]`，无需命令）
- `hybrid`：复合插件（同时定义 `[theme]` 与至少一个 `[command.<id>]` / `[scope.<id>]`）

## 元数据字段（`[plugin]`）

| 字段 | 必填 | 约束 |
| --- | --- | --- |
| `id` | 是 | 3–64 位小写字母/数字/`.`/`-`/`_`，不可使用 `builtin.` 前缀，不可包含 `..` |
| `name` | 是 | 显示名称，≤ 64 字符 |
| `version` | 是 | 版本号（仅字母/数字/`.`/`-`/`+`），≤ 32 字符 |
| `author` | 否 | 作者名称 |
| `description` | 否 | 插件用途简介 |
| `kind` | 否 | `command` / `theme` / `hybrid`（缺省自动推断） |
| `icon` | 否 | 1–24 位小写字母/数字/`-` 组成的语义图标 token；缺省或未知时回退到内置图标或插件名首字符 |
| `runtime` | 否 | 默认 `declarative`；`wasm` 待独立 `plugin-host` Wasmtime 工作进程上线后开放 |

`icon` 推荐使用宿主内置语义 token：`app`、`file`、`folder`、`settings`、`system`、`power`、`clipboard`、`window`、`process`、`monitor`、`theme`、`theme-ice`、`theme-iris`、`theme-warm`、`calc`、`unit`、`convert`、`currency`、`web`、`link`、`command`、`code`、`about`、`qr`、`search`、`history`、`plugin`、`json`、`diff`。未声明 `icon` 时，主题包会按插件 ID 哈希分配一套主题图标，其它包使用 `plugin` 图标；声明了未知 token 时，界面回退显示插件名称首字符的圆角图标。

## 主题定义（`[theme]`）

| 字段 | 说明 |
| --- | --- |
| `base` | `dark` 或 `light` |
| `accent` | 强调色（`#RRGGBB` 或 `#RRGGBBAA`） |
| `panel_bg` / `panel_bg_bottom` | 主面板渐变底色 |
| `sidebar_bg` / `card_bg` | 侧边栏与卡片底色 |
| `text_primary` / `text_secondary` | 主次文字颜色 |
| `border_color` / `glass_tint` | 边框与液态玻璃高光色调 |
| `liquid_glass` | 主题是否推荐开启液态玻璃（`true`/`false`） |
| `panel_radius` | 面板圆角（`10`–`24`） |

## 插件专属配置项（`[setting.<key>]`）

每个插件最多 16 项，宿主会在「设置 → 插件 → 详情」中自动生成表单，并隔离存储在 `%LOCALAPPDATA%\Pipit\plugin-data\<id>.conf`。

| 字段 | 约束 |
| --- | --- |
| `label` | 表单标签文本 |
| `default` | 默认值 |
| `secret` | `true` 时在界面弱化显示提示 |

## 命令定义（`[command.<id>]`）

- 最多 64 个命令；`action` 仅允许 `open_url`（仅 `http://`/`https://`）、`copy_text`、`fill_query`。
- 支持模板占位符：`{query}`（URL 中自动百分号编码）、`{date}`、`{time}`、`{uuid}`、`{setting.<key>}`。
- `fill_query` 的 `value` 同样展开 `{query}` 与 `{setting.<key>}`；`[setting.*]` 的 `default` 会先并入模板上下文，用户在设置页保存的值覆盖默认值。当展开结果以尾随空白结尾（如下例展开为 `base64 `）时，宿主进入工具参数模式：前缀显示为可整体删除的胶囊，输入框只编辑参数并保持正确光标；参数为空时按 `Backspace`（或点击胶囊 `×` / 按 `Esc`）一次退出并恢复上一个搜索词与作用域。插件无需自带 UI，只通过配置和 `fill_query` 声明即可复用该流程。

```ini
[setting.prefix]
label = 工具前缀
default = base64

[command.encode]
title = 编码工具
keywords = encode, 编码
action = fill_query
value = {setting.prefix} {query}
```

上例安装后无需先打开设置页，默认前缀 `base64 ` 立即生效；在「设置 → 插件」把 `prefix` 改成 `urlencode` 并保存后，下一次搜索即改用新前缀进入同一套参数输入流程。`open_url` 的 `http://`/`https://` 校验仍针对模板原文执行，不能把 scheme 放进 `{setting.<key>}`。

## 作用域定义（`[scope.<id>]`）

插件可向 Pipit 的统一 `ScopeRegistry` 注册可配置的搜索分类与两级父子作用域（最多 16 个作用域）。用户可在「设置 → 搜索 → 快捷搜索栏与作用域热键」中控制是否固定到快捷栏，并绑定全局热键直达。

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `label` | 是 | 胶囊显示名称，≤ 32 字符 |
| `parent` | 否 | 同包内的父作用域 ID，用于组成二级作用域栏 |
| `keywords` | 否 | 逗号分隔的双向内联路由关键词（支持 `<kw> <query>` 和 `<query> <kw>`），最多 16 个 |
| `placeholder` | 否 | 锁定该作用域时的搜索框占位提示，≤ 80 字符 |
| `pinned` | 否 | 默认是否固定到快捷搜索栏（`true`/`false`，默认 `false`） |
| `action` / `value` | 否 | 可选声明式动作对（需同时填写），支持 `open_url` / `copy_text` / `fill_query` 与 `{query}` 等模板占位符 |

两级作用域示例（以未来的 Agent 会话插件契约为例）：

```ini
PIPIT-PLUGIN-V2
[plugin]
id = com.example.agent-sessions
name = Agent 会话
version = 1.0.0
kind = command

[scope.agent]
label = Agent 会话
keywords = agent, hh, 会话
placeholder = 搜索本地 Agent 会话…
pinned = true

[scope.opencode]
label = OpenCode
parent = agent
keywords = opencode, oc
placeholder = 搜索 OpenCode 会话…
action = copy_text
value = opencode search {query}
```

用户输入 `喂养 opencode` 或 `opencode 喂养` 均可直接命中 `OpenCode` 子作用域并剥离关键词。

> 注：任意本地目录动态扫描（如实时读取本地 Agent 会话文件）仍需等待独立 `plugin-host` Wasmtime 工作进程与能力代理上线后启用；当前阶段通过统一 `ScopeRegistry` 与 `[scope.*]` 契约预留完整接入能力。

## 示例插件包

- 命令插件：[hello-tools.pipitpkg](file:///d:/code/pipit/plugins/examples/hello-tools.pipitpkg)
- 主题插件（6 套）：
  - [nord-frost.pipitpkg](file:///d:/code/pipit/plugins/examples/nord-frost.pipitpkg)（深色冷青蓝）
  - [rose-glass.pipitpkg](file:///d:/code/pipit/plugins/examples/rose-glass.pipitpkg)（浅色玫瑰粉）
  - [emerald-glass.pipitpkg](file:///d:/code/pipit/plugins/examples/emerald-glass.pipitpkg)（深翠琉璃）
  - [obsidian-amber.pipitpkg](file:///d:/code/pipit/plugins/examples/obsidian-amber.pipitpkg)（黑曜琥珀）
  - [matcha-milk.pipitpkg](file:///d:/code/pipit/plugins/examples/matcha-milk.pipitpkg)（抹茶牛乳）
  - [tokyo-neon.pipitpkg](file:///d:/code/pipit/plugins/examples/tokyo-neon.pipitpkg)（东京霓虹）

## CLI 管理命令

```powershell
pipit plugin validate <path.pipitpkg>
pipit plugin install <path.pipitpkg>
pipit plugin list
pipit plugin enable <plugin-id>
pipit plugin disable <plugin-id>
pipit plugin uninstall <plugin-id>
```
