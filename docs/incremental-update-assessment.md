# 免安装增量更新可行性评估

日期：2026-12-28
范围：Windows x64 与 macOS Apple Silicon 的「免安装增量更新」——即用户不重新运行安装程序、应用在本地自行替换文件完成升级，并尽量减少每次更新下载的数据量。

相关实现与文档：`crates/kernel/src/update.rs`、`crates/protocol/src/archive.rs`、`crates/platform-windows/src/http.rs`、`crates/platform-macos/src/http.rs`、`apps/launcher/src/main.rs` 与 `apps/launcher/src/shell/events/update.rs`、`.github/workflows/release.yml`、`docs/decisions.md`（ADR-0056、ADR-0057、ADR-0059）。

## 一、结论

- **Windows x64 已经具备「免安装 + 按文件替换」**：安装版与便携版都通过更新器就地替换 7 个文件（`pipit.exe`、`pipit-plugin-host.exe` 与 5 个首方 `.pipitpkg`），不需要重跑安装程序，也不触碰卸载信息、快捷方式与注册表。当前缺的只是**按需下载**：只要有任何 1 个文件变化，就会下载整个约 12.65 MB 的便携 zip。
- **可行的增量下载方案有两种**：
  1. **按文件分别下载（推荐）**：清单列出每个文件自己的下载资产（分文件压缩包或压缩后的单文件），客户端只下载哈希不同的文件。改动集中在清单、下载循环与发布流水线，不引入第三方依赖，也不需要二进制差分工具。预计多数版本可把下载量从 12.65 MB 降到约 5–8 MB（节省约 40%–60%），只改插件时节省更多。
  2. **二进制差分（bsdiff / zstd patch）**：理论节省最大（典型 70%–90%），但需要为版本对生成与维护补丁、引入新依赖与许可证/体积成本、处理多个基线版本，收益相对 12 MB 的总量有限，**当前不建议做**。
- **macOS 侧不能直接复用**：`crates/platform-macos/src/http.rs` 的两个 HTTP 函数都返回未实现错误，`update::platform_supported()` 仅在 Windows 为真，UI/启动/自动检查全部被门控；此外 `.app` 为 ad-hoc 签名，替换包内文件会使签名失效，并涉及隔离属性（quarantine）、Gatekeeper、原子替换运行中的 `.app` 与工作区/权限问题。**macOS 不建议直接做「文件级增量」**；更合理的路径是先实现原生 HTTP 与整包替换 `.app`（预签名的新 `.app` 整体替换），再考虑是否对 `Contents/MacOS/pipit` 做分文件下载。**

## 二、当前实现现状

### 2.1 更新清单 v2 与客户端（仅 Windows）

- 清单头 `pipit-update-manifest v2`（`update.rs:42`），UTF-8、LF、无 BOM，大小与字段均有上限（清单 ≤64 KiB、文件数 ≤32、单文件 1..=64 MiB、整包 ≤64 MiB，见 `update.rs:44-58`）。
- 清单包含 `version`、`tag`、一条整包记录 `bundle=<zip 资产名> sha256=<...> size=<...>` 与 7 条文件记录 `file=<路径> sha256=<...> size=<...>`。客户端只接受 v2，v1 与未知字段一律拒绝。
- `plan_update_files`（`update.rs:752`）逐个比较本地文件的存在性、字节数与 SHA-256，只把缺失或变化的文件列入 `PlannedFile`；未变化文件跳过（`FileChange::Missing` / `Modified`）。
- `check_for_update`（`update.rs:785`）仅在版本更高时计算计划；只要 `files` 非空，`UpdateCheck::total_bytes` 就是**整个 bundle zip 的大小**（`update.rs:810-817`），UI 显示的预计下载量也是整包大小。
- `download_and_stage`（`update.rs:837`）：
  - 用 `host.send_http_get_follow_redirects` 下载整包 zip 到内存（`Vec<u8>`），上限为 `bundle.size + 1024` 字节；要求 HTTP 200、字节数严格相等、SHA-256 等于清单的 `bundle.sha256`。
  - 用 `pipit_protocol::archive::read_zip_entries` 做有界 ZIP 读取（只接受 stored/deflate、拒绝加密与 ZIP64、校验 CRC-32、只接受清单中的 7 个路径且区分大小写），每条解出文件再校验字节数与 SHA-256 后写入 `<数据目录>/update/<version>/`。
  - 所有文件成功后才写入 `.pipit-update-staging` 元数据清单（同一 v2 线格式，只列出实际暂存文件）；任何失败都会删除整个暂存目录。
- `apply_staged`（`update.rs:1281`）与 `apply_verified_staged`（`update.rs:1214`）：先对暂存目录做完整复验（无多余/缺失文件、字节数与 SHA-256 匹配、版本与目录名一致），然后把目标改名为 `<文件名>.old`、把暂存文件移入；任一步失败逆序回滚；`cleanup_stale_backups` 清理 `.old`/`.new` 残留。
- 启动路径：`apply_pending_staged_update`（`update.rs:1377`）在 `main.rs:205-235` 中于 UI 创建前执行，成功后释放单实例锁并重启自身；只有 `platform_supported()`（`update.rs:81`，`cfg!(target_os = "windows")`）为真时才执行。CLI `pipit update check|install` 以当前可执行文件所在目录作为安装目录（`main.rs:777-794`）。

### 2.2 发布流水线

- `release.yml` 的 `windows-x64` 作业在打包后生成 `dist/update-manifest.txt`（`release.yml:165-202`）：`bundle=` 指向 `Pipit-<tag>-windows-x64.zip`，`file=` 依次为 7 个安装文件（不含 README、`THIRD_PARTY_NOTICES.md`、`LICENSES/` 与插件文档）。
- `publish-release` 作业用内嵌 Python 逐行核对 v2 清单与 zip 中 7 个文件的 SHA-256/字节数（`release.yml:534-604`），并把清单与各发布资产一起上传。
- 发布资产（ADR-0057 + ADR-0059）：`Pipit-<tag>-windows-x64-Setup.exe`、`Pipit-<tag>-windows-x64.zip`、`Pipit-<tag>-macOS-arm64.dmg`、`Pipit-<tag>-macOS-arm64.zip`、`SHA256SUMS.txt`、`update-manifest.txt`，共 6 个。
- 下载地址固定为 `releases/latest/download/update-manifest.txt`；Windows 传输层只允许 `https://github.com` 与 `*.githubusercontent.com`，显式跟随重定向且最多 5 次（`crates/platform-windows/src/http.rs:99-113, 451-482`）。

### 2.3 规模数字

- v0.12.0 Release 准备实测：便携 zip 12,650,466 字节，Inno Setup 安装程序 9,726,376 字节，安装后 27 个文件合计 26,320,639 字节。
- 五个首方插件包（2026-12-28 本机构建产物）：agent-sessions 2,539,060、developer-tools 446,502、ide-projects 2,724,218、system-tools 477,907、translate 419,124 字节，合计 **6,606,811 字节（约占便携 zip 的 52%）**。`.pipitpkg` 自身是 deflate 压缩的 ZIP，在外层 zip 中基本无法再压缩。
- 便携 zip 中剩余约 **6.04 MB（48%）** 是 `pipit.exe`、`pipit-plugin-host.exe` 与少量文档的压缩贡献；其中 `pipit.exe` 是绝对大头（未压缩约 18–19 MB）。
- macOS v0.11.0 zip 为 16,672,925 字节（v0.12.0 的 DMG 体积待 CI 生成后记录）；macOS 包只含 4 个插件（不含 translate）。

## 三、「免安装增量更新」在两个平台的含义

### 3.1 Windows x64

- **便携 zip**：本来就是免安装——解压一次后，后续版本由更新器替换目录内 7 个文件；不需要重新解压整包，不写注册表、不创建快捷方式。
- **Inno Setup 安装版**：安装在 `%LOCALAPPDATA%\Programs\Pipit`，更新器同样只替换这 7 个文件，不运行安装程序、不触碰 `unins000.*`、快捷方式与自启项；用户数据始终在 `%LOCALAPPDATA%\Pipit`。
- 因此对 Windows 而言，「免安装增量」的增量只剩**下载增量**：当前即使只变一个文件也要下载 12.65 MB 整包。本地替换本身已经做到「只替换变化文件」（`plan_update_files`）。
- 约束：运行中的 `pipit.exe` 被 Windows 锁定，因此仍走「暂存 → 重启/下次启动时改名 `.old` 再替换」的两段式，不能绕过；安装程序本身未签名，SmartScreen 问题与更新下载无关。

### 3.2 macOS Apple Silicon

- 应用形态是 `Pipit.app`（ad hoc `codesign -f -s -`，未公证），由 DMG 或 zip 手动安装到「应用程序」或任意目录；数据在 `~/Library/Application Support/Pipit`。
- 「免安装」在 macOS 上意味着升级只是替换 `Pipit.app`，不跑 pkg 安装器。要做自动/增量更新，可选：
  - **整包替换 `.app`**：下载新的预签名 `Pipit.app`（或从其 zip/DMG 解出），在启动前把旧 `.app` 改名、把新 `.app` 移入并重启；保持签名完整，未来接 Developer ID/公证时也兼容。
  - **文件级增量（替换 `.app` 内文件）**：只下载变化的 `Contents/MacOS/pipit`、`pipit-plugin-host`、`Contents/Resources/plugin-packages/*.pipitpkg`，替换后必须在客户端重新 ad hoc 签名；这与未来正式签名/公证冲突，Gatekeeper 与 quarantine 行为也更难保证。
- 目前 macOS 侧完全没有自动更新传输：`crates/platform-macos/src/http.rs` 的 `send_http_request` 与 `send_http_get_follow_redirects` 都返回 `native HTTP is not implemented by the macOS adapter`，`platform_supported()` 为假，关于页显示「当前平台暂不支持自动更新」。

## 四、可选方案与预期节省

以 Windows v0.12.0 便携 zip（12,650,466 字节）为基准。以下百分比是按本机文件尺寸推算的**估算值**，未经真实发布构建实测。

### 方案 0：维持现状（整包下载 + 按文件替换）

- 下载量：只要有任何文件变化就是 12.65 MB。
- 优点：路径简单、已充分测试、单次请求、单次整包哈希校验；缺点是每次更新都重下插件包与大头 exe 的压缩数据。
- 如果只想要「免安装」语义，当前 Windows 已经满足；如果在意流量与更新耗时，需要方案 A/B/C。

### 方案 A：按文件分别下载（推荐）

- 做法：发布时把 7 个文件分别打包/压缩为独立资产（例如 `Pipit-<tag>-windows-x64-pipit.exe.zip` 等，或对已压缩的 `.pipitpkg` 直接上传原文件），清单新增每个文件自己的资产名（或 URL）与压缩后大小；客户端只对 `plan_update_files` 选出的文件逐个下载、校验压缩包/解出文件哈希后写入暂存区；未变化文件不下载。也可保留整包作为回退。
- **预期节省**：
  - 仅 `pipit.exe` 变化（最常见的发版情形）：约下载 5.5–6.0 MB，节省约 52%–57%。
  - 仅一个插件包变化：约 0.5–2.8 MB，节省约 78%–96%。
  - 多个插件 + 主程序都变化：接近整包大小，节省趋近 0%。
  - 综合典型版本（主程序必变、插件偶尔变化）估计节省 **40%–60%**。
- 优点：不引入新依赖（复用现有 SHA-256、纯 Rust zip 读取器与 HTTP 传输）；按文件粒度校验与既有暂存/回滚模型一致；未来新增第四方/更多文件时线性扩展。
- 代价：发布资产从 6 个增加到约 13 个（与 ADR-0057「精简资产页」的目标有张力，可以只增加分文件资产并接受页面变长，或选择方案 C）；客户端下载从「一个请求」变成「最多 7 个请求」，需要逐文件错误处理、重试/取消与整体失败清理；清单需要新版本（v3）或并行清单来兼容旧客户端（见第五节）。

### 方案 B：二进制差分（bsdiff / zstd patch）

- 做法：CI 为「上一版本 → 当前版本」的每个大文件生成补丁（对压缩后的二进制或插件内未压缩 native exe）；清单记录基版本、补丁资产名/哈希/大小与目标文件哈希；客户端下载补丁、读取本地旧文件、应用补丁、校验结果哈希，失败则回退整包。可只支持相邻版本（跳版本用户回退整包）或维护多基线。
- **预期节省**：`pipit.exe` 相邻版本差分在乐观情况下可能是 0.5–3 MB（相对整包 12.65 MB 节省 76%–96%）；插件包本身已是压缩容器，差分压缩字节基本无效，需要先解出内部 native 二进制再差分（补丁工具与流程更复杂，还需重新打包插件，实际上不现实）。综合下来，相比方案 A 的额外收益主要在主程序上，**估计再省 2–4 MB/次**，即总下载约 1–4 MB、节省 70%–90%，但**必须实测**才能确认（Rust 二进制布局变化、链接顺序、debuginfo/符号 stripping 都会让差分忽大忽小）。
- 代价：引入第三方差分库/工具并更新 `THIRD_PARTY_NOTICES.md`/`LICENSES/`；CI 需要保留上一版本产物或在构建时拉取上一版本 release 资产，生成与验证补丁增加构建时间与失败面；发布资产与清单进一步复杂（每版本多出 exe/host 补丁资产、基版本字段、回退规则）；补丁应用是新的攻击面（必须严格校验与回滚）；版本跳跃、用户修改过本地文件、旧产物缺失都要处理。
- 结论：为 12 MB 的更新包投入差分工具链不划算；除非未来 `pipit.exe` 显著变大或带宽/更新耗时成为主要痛点，否则不建议。

### 方案 C：对整包 zip 做 HTTP Range 按需读取（方案 A 的替代）

- 做法：保持单一 zip 资产不变，不新增分文件资产；客户端先请求 zip 中央目录（或依赖 GitHub 支持 Range），按需只拉取计划文件对应的本地文件头 + 压缩数据区间，再解压校验。
- 预期节省：与方案 A 相同（按文件压缩后大小之和，约 40%–60% 典型节省）。
- 代价：Windows HTTP 适配器目前没有 Range 请求头、206 响应与区间合并逻辑，需要扩展并保证重定向后 Range 仍生效、校验总长度（zip 条目大小）不被伪造；GitHub Release 资产的 CDN 重定向对 Range 的行为需要验证，且有回退到整包的路径。省掉「发布资产变多」的代价，但客户端复杂度比方案 A 高，且无法单独审计每个分文件的资产哈希。
- 评价：若在意 Release 页面保持 6 个资产，可作为方案 A 的替代；否则方案 A 更直接、可测试性更好。

### 对比

| 方案 | 典型下载量（v0.12 → 下一版） | 新依赖 | 发布资产数 | 主要风险 |
| --- | --- | --- | --- | --- |
| 0 现状 | 12.65 MB | 无 | 6 | 每次都下整包 |
| A 分文件下载 | 约 5–8 MB（省 40%–60%） | 无 | 约 13 | 清单兼容、多请求错误处理、资产页变长 |
| B 二进制差分 | 约 1–4 MB（估算，需实测） | bsdiff/zstd 类库 | 13+ | 工具链/基版本矩阵/补丁安全/CI 复杂度 |
| C zip Range | 约 5–8 MB | 无（扩展 HTTP 适配器） | 6 | Range/206 正确性、CDN 行为、解析复杂 |

## 五、客户端与 CI 工作量

### 5.1 方案 A（Windows）

- **CI / 发布**：`release.yml` 的 `windows-x64` 作业额外生成 7 个分文件资产（建议 `.exe` 用 zip/deflate 压缩，`.pipitpkg` 已是压缩包直接上传），生成包含每文件资产名/压缩大小的清单；`publish-release` 校验分文件资产与清单、加入 `SHA256SUMS.txt`（可选，至少校验存在与哈希）、加入 `expected_asset_names`/`upload_assets`；更新 `docs/release-notes/<tag>.md` 模板与 ADR。
- **清单兼容与迁移**：现有 `UpdateManifest::parse` 严格拒绝未知字段/行，v2 客户端读到 v3 头会提示格式错误。最稳妥的做法是**并行清单**：发布时同时生成 `update-manifest.txt`（保持 v2，旧客户端继续用整包）与新的 `update-manifest-v3.txt`（新客户端优先读取，404 时回退 v2）；等旧版本用户基本升级后再切换。这样不需要像 v1→v2 那样强制手工升级一次。若没有并行清单机制，则必须接受一次「旧客户端手动升级」。
- **客户端**：`download_and_stage` 改为按 `check.files` 逐个下载并校验；保持现有暂存清单、复验、`apply_staged` 与回滚逻辑不变；新增每文件大小上限与整体失败清理；`UpdateCheck` 增加实际下载字节估算（按压缩后大小）；`update_tests.rs` 增加分文件下载、部分失败、旧清单回退与哈希不匹配用例。
- 粗略工作量：**约 5–8 人日**（清单/解析与测试 1–2 天、客户端下载循环 2–3 天、CI/发布 + 文档 1–2 天、并行清单兼容 1 天）。

### 5.2 方案 B（Windows 二进制差分）

- 额外需要：选择并接入差分库/工具（CI 端生成、客户端应用）、为每个文件记录基版本或只支持「上一正式版 → 当前版」、处理跳版本回退整包、补丁校验与回滚、`THIRD_PARTY_NOTICES.md` / `LICENSES/` 更新、端到端测试（旧文件缺失/被修改/补丁损坏）。
- 粗略工作量：**约 9–14 人日**起步，且每次发布都依赖上一版产物可得；后续维护成本持续。不建议在方案 A 之前做。

### 5.3 macOS（自动更新 + 免安装增量）

无论是否做文件级增量，macOS 都需要先补齐基础能力：

1. **原生 HTTP**（`crates/platform-macos/src/http.rs` 两个函数当前均返回未实现）：在现有 macOS 平台层（ADR-0031 的 Swift 适配层或等价实现）加入 HTTPS GET、显式重定向（上限 5）、15 秒超时、字节上限、`github.com` / `*.githubusercontent.com` 白名单与状态码处理；并解除 `platform_supported()` 仅 Windows 的限制及 UI/启动/CLI 门控。粗略 3–5 人日。
2. **平台化清单与流水线**：v2 清单硬编码要求 `pipit.exe` 并且只面向 Windows 便携 zip；需要为 macOS 生成独立清单（例如 `update-manifest-macos-arm64.txt`，描述 `Pipit.app` 或包内文件，4 个插件、无 `.exe` 扩展名）或在 v3 中按平台分节；`release.yml` 的 macOS 作业生成并由 `publish-release` 校验；发布说明/ADR 更新。粗略 2–4 人日。
3. **整包 `.app` 替换（推荐先做）**：下载新的预签名 `.app` 压缩包 → 校验整包与解出文件哈希 → 暂存到 `~/Library/Application Support/Pipit/update/<version>/` → 下次启动（UI 前，单实例保护下）把旧 `Pipit.app` 改名为 `.old`、移入新 `.app`、重启；失败回滚。需处理：安装位置不可写（如 `/Applications` 需要权限或用户从只读 DMG/App Translocation 路径运行）、暂存与安装目录跨卷时不是原子 rename、LaunchServices/Dock 缓存、运行中的 `pipit-plugin-host` worker 退出、`.old` 清理。粗略 3–5 人日。
4. **真实 Mac 验证**：代码签名/`codesign --verify`、Gatekeeper、quarantine 属性、从 DMG 安装后的路径、首次启动授权、自动更新重启流程等。粗略 2–5 人日（且必须在真实 macOS 上做，本仓库当前无法在 Windows 上验证）。

- macOS **整包自动更新**合计约 **12–25 人日**（2–5 周一人，含验证）。
- 在此基础上再做 **文件级增量**（替换 `Contents/MacOS/pipit` 等并重新 ad hoc 签名）：额外 2–4 人日，但带来签名失效、未来公证不兼容与 quarantine 不确定性，**不建议优先做**。
- 方案 B（差分）在 macOS 上收益更小（总包约 16.7 MB，且签名与替换成本高），不建议。

## 六、依赖、许可证与体积成本

- **方案 A（分文件下载）**：不引入新 Rust 依赖，复用现有 `sha256` 纯 Rust 实现、`pipit_protocol::archive::read_zip_entries`（`miniz_oxide` 已在依赖中）与现有 Windows HTTP 适配器；客户端二进制体积基本不变；仅增加发布资产数量与 CI 脚本，无新许可证义务。
- **方案 B（二进制差分）**：需引入差分实现（bsdiff 类 Rust crate 或 `zstd` 的 patch 模式等）。选型时必须核对：许可证（常见 BSD/MIT，需加入 `LICENSES/` 与 `THIRD_PARTY_NOTICES.md`）、是否引入 C 代码与构建依赖（zstd 需要 C 编译器，Windows GNU 交叉构建要验证）、二进制体积增量（预计数十万字节级，需实测）与维护状态；CI 端还需要稳定的补丁生成器版本或 Rust 实现，保证跨平台结果一致。
- **方案 C（Range）**：无新依赖，但需扩展 Windows HTTP 适配器的请求头与 206 处理，并增加与真实 GitHub CDN 行为的集成测试。

## 七、macOS 专项风险（需要在真实 macOS 上验证）

1. **签名失效**：`tools/build-macos.sh` 先 `codesign -f -s - "$contents/MacOS/pipit-plugin-host"`，再 `codesign -f -s - "$app"`。只要替换 `Pipit.app` 内任何文件（可执行文件或插件包），bundle 签名立即失效；客户端若做文件级替换，必须在替换后对 helper 与 `.app` 重新 ad hoc 签名并 `codesign --verify --deep --strict`。整包替换预签名的新 `.app` 可避免此问题，也为将来 Developer ID 签名 + 公证留出路径。
2. **Gatekeeper 与 quarantine**：当前应用未公证，DMG/zip 从浏览器下载可能带 `com.apple.quarantine`，首次打开需要用户允许；由应用内 URLSession 下载的文件是否被附加 quarantine 属性、替换后是否触发 Gatekeeper 复检，需要在真机确认，不能用「静默移除 quarantine」掩盖信任问题。
3. **原子替换与运行中进程**：正在运行的 `Pipit.app` 不能原地覆盖其可执行文件；需在启动早期完成「旧 `.app` 改名 → 新 `.app` 移入 → 重启」，并确保 `pipit-plugin-host` 等子进程已退出。暂存目录与安装目录不在同一卷时 rename 会失败，需要复制到同卷临时名再替换；失败必须能回滚回旧 `.app`。
4. **安装位置**：用户可能把 `Pipit.app` 放在 `/Applications`（普通管理员用户可写，标准用户不可写）、`~/Applications`、桌面，甚至直接从只读 DMG 或 App Translocation 随机路径运行；更新器必须检测并给出明确失败/指引，而不是写到不可写目录。
5. **清单与格式差异**：macOS 包没有 `pipit.exe`，没有 translate 插件，目录结构是 `Pipit.app/Contents/...`；现有清单校验、保留名/路径规则与 Windows 安装目录假设不能直接套用。
6. **无原生 HTTP**：`crates/platform-macos/src/http.rs` 当前两个函数都返回错误，`platform_supported()` 为假；不先实现它，任何 macOS 自动/增量更新都无从谈起。macOS CI（`macos-package.yml`）目前只构建与校验安装包，不生成更新清单，也没有 macOS 更新测试。

## 八、建议与粗略工期

1. **现在（低成本、防误解）**：向用户说明 Windows 安装版与便携版都已经是「免安装升级」（只替换变化文件、不重跑安装程序），macOS 通过 DMG/zip 手动替换 `Pipit.app`。保留清单 v2 与整包下载不变。
2. **下一步（若希望减少每次更新下载量）**：在 Windows 上实施方案 A「按文件分别下载」，建议采用并行清单（v2 保留给旧客户端、新清单给新客户端）避免强制手工升级；同步设计发布资产命名与 `SHA256SUMS.txt`、更新发布说明占位符与 ADR。预计 **5–8 人日**。
3. **暂不做**：二进制差分（方案 B）投入产出比低，且明显增加发布与安全复杂度；等主程序体积或更新流量显著增长后再重新评估。ZIP Range（方案 C）只在必须维持 6 个发布资产时才值得考虑。
4. **macOS**：先补齐原生 HTTP 与整包 `.app` 自动替换，再评估是否需要文件级增量；目前的结论是**macOS 免安装增量更新技术上可行，但前置依赖（HTTP、签名/隔离、原子替换）与验证成本远高于收益**，短期保持手动 DMG/zip 更新更稳妥。粗略 **12–25 人日**（整包自动更新）才能达到可发布状态，且必须在真实 Mac 上验证。

## 九、未验证假设与待实测

- 分文件下载的 40%–60% 节省是按 v0.12.0 体积与本地插件包尺寸**估算**的，没有真实构建/传输实测；各版本实际变化文件集合会波动。
- 二进制差分的 70%–90% 节省完全是估算，需要用连续两个正式版本的 `pipit.exe` 实测 `bsdiff`/`zstd` 补丁大小后才能判断。
- macOS 的 URLSession 下载是否附加 quarantine、替换 `.app` 后 Gatekeeper/LaunchServices 的行为、ad hoc 重签名的稳定性，均未在本机（Windows）验证。
- 发布资产增加后对 GitHub Release 页面与用户下载选择的影响未评估；`README.md` 等用户文档中的资产列表需要随实际方案同步更新。
- 本评估未修改任何更新器、工作流或平台代码。
