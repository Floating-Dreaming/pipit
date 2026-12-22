# IDE 项目

`com.pipit.ide-projects` 是 Pipit 的独立原生 worker 插件，用于搜索并快速打开 VS Code、VS Code Insiders、VSCodium 和 IntelliJ IDEA 的最近项目。

## 行为

- 项目来源是 IDE 自己的本地最近项目状态，不执行全盘文件扫描。
- VS Code 读取 `storage.json` 中最近窗口与工作区关联；IntelliJ IDEA 读取 JetBrains 配置目录下的 `recentProjects.xml` 和 `recentProjectDirectories.xml`。
- 回车时先查找对应 IDE 进程中标题包含该项目名称的可见窗口并聚焦；没有匹配窗口时才调用 IDE 命令行打开项目。
- 支持主 scope `ide-projects`，以及 `vscode`、`idea` 两个子 scope。

## 前置条件

- VS Code 的 `code`（或所选变体）命令可用；Pipit 也会解析 Windows 上常见的 VS Code 安装位置。
- IntelliJ IDEA 的 `idea` 或 `idea64` 命令可用。JetBrains Toolbox 用户需要在 Toolbox 设置中启用命令行启动器。
- 如果 IDE 自定义标题隐藏了项目名称，插件无法仅凭窗口标题确认已打开窗口，此时由 IDE 自身的单实例机制处理打开或聚焦。

## 验证

```powershell
cargo test -p pipit-plugin-ide-projects
powershell -ExecutionPolicy Bypass -File .\scripts\validate-first-party-plugins.ps1
```

生成的安装包位于 `artifacts\plugin-packages\com.pipit.ide-projects.pipitpkg`。
