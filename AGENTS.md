# Repository Instructions

Project: Pipit (v0.8.x). Product, package, CLI, and executable identifiers use `pipit`.

## Scope

These instructions apply to the entire repository. Code comments, docs, and UI copy mix English and Simplified Chinese; match the surrounding language when editing.

## Current State

- Pipit is a local-first desktop keyboard launcher written in Rust with a Slint UI. Windows 11 x64 is the first-class target; macOS Apple Silicon is experimental (ad hoc signed, not notarized). No Node, Chromium, WebView, or JavaScript runtime.
- `apps/launcher` builds the main `pipit` executable: bootstrap/wiring (`main.rs`), shell adapters (`shell/`: Slint/platform handles, `ShellHost`, `ShellActionEffects`), benchmark, IME log, QR preview, and session/process metrics helpers. `crates/kernel` (`pipit-kernel`) holds host-owned domain logic: search backend, settings, scopes, actions, pages, CLI (`pipit plugin init/pack/validate/install/list/smoke/uninstall`), plugin package/runtime domain logic. `crates/ui` holds the Slint views.
- Plugins always run out of process and are never loaded into the main process:
  - `wasm`: `wasm32-unknown-unknown` modules run by `workers/plugin-host` (`pipit-plugin-host`, wasmi 2.0.6). The guest ABI is a raw binary ABI (v3/v4, ABI version probed via optional `pipit_abi_version()` export), not the Component Model. `wit/pipit-plugin.wit` is contract documentation only and is not consumed by the build. The host enforces the capability sandbox and fuel/memory/time limits.
  - `native`: trusted Rust workers built with `sdk/rust` (`serve_native`), supervised as separate executables over versioned binary RPC (v3/v4). Permissions are host-mediated, not a security sandbox.
  - `declarative` / theme plugins: manifest-only, no code.
- Manifests use `PIPIT-PLUGIN-V5` (with V1–V4 still accepted). Manifest V5 pairs with RPC v4, SDK v4, and WASM ABI v4; keep documented backward compatibility for older packages and workers. V5 scope `inline = true|false` (default false; V1–V4 reject) is honoured only for enabled, bundled, non-declarative first-party plugins from the fixed bundled allowlist; third-party/declarative declarations parse but are ignored in routing/acceptance.
- First-party plugins under `plugins/first-party/*` are bundled `.pipitpkg` packages built with the same manifest/SDK contracts as external plugins. Windows bundles six (five Required: `agent-sessions`, `developer-tools`, `ide-projects`, `system-tools`, `web-search`; one Optional: `translate`); macOS bundles five (no `translate`). `developer-tools`, `system-tools`, and `web-search` (history scope) use V5 manifests and mark their eligible scopes `inline = true` so they answer unscoped global queries via the trusted async inline lane. `scripts/validate-first-party-plugins.ps1` / `.sh` verify pack/validate/install/query/uninstall in isolation.
- Only part of the originally planned crate split exists: `kernel`, `catalog`, `protocol`, `capability-broker`, `plugin-supervisor`, `platform*`, `processes`, and `ui` are separate crates; there are no `system-settings`, `devtools-core`, `storage`, `plugins/builtin/*`, or `workers/builtin-*` crates (that pure code now lives inside the `developer-tools` and `system-tools` first-party plugins). `pipit-kernel` no longer `#[path]`-includes plugin engine/catalog sources or evaluates calculator/units/transforms/system settings inline; only `apps/launcher/src/devtools.rs` includes `developer-tools/src/engine/devtools.rs` for the remaining static JSON/Diff pages/actions, gated by the developer-tools plugin enable flag. `pipit-kernel` must never depend on `slint`, `pipit-ui`, `pipit-platform*`, or `apps/launcher`; OS access goes through `pipit_kernel::host::KernelHost` (launcher installs `ShellHost` at startup) and action OS effects through `kernel::effects::ActionEffects` (launcher implements `ShellActionEffects`).
- `docs/m0-work-plan.md` is historical; M0 is complete. Current state and verification records are in `docs/status.md` and `docs/decisions.md` (ADRs).

## Read First

Before making architectural or implementation decisions, read:

1. `README.md`
2. `docs/product-brief.md`
3. `docs/architecture-and-mvp.md`
4. `docs/implementation-guide.md`
5. `docs/decisions.md`
6. `docs/status.md`
7. `docs/plugin-sdk-guide.md` and `docs/plugin-package-spec.md` for plugin work

The design documents are the source of truth. If implementation reveals a conflict or an unverified assumption, update the relevant document and `docs/decisions.md` rather than silently diverging.

## Workspace Layout

- `apps/launcher` (`pipit`): launcher executable, search orchestration, settings (`settings.rs`), CLI, benchmark harness (`benchmark.rs`).
- `crates/kernel` (`pipit-kernel`): host-owned domain logic (search backend, scopes, actions, pages, settings, plugin packages/runtime, trusted inline query lane, hotkey domain) plus the `host::KernelHost` and `kernel::effects::ActionEffects` ports; depends only on platform-independent crates (`protocol`, `catalog`, `capability-broker`, `plugin-supervisor`, `processes`). Pure developer-tool evaluators and system-settings catalogs are owned only by the first-party plugins under `plugins/first-party/{developer-tools,system-tools}/src/`; kernel does not compile or include them.
- `crates/ui` (`pipit-ui`): Slint views and rendering adapters; depends on `pipit-protocol` and `pipit-platform` view types.
- `crates/protocol` (`pipit-protocol`): UI-agnostic, platform-independent contracts: plugin manifests, descriptors, binary RPC frames, dynamic detail/action types, hotkeys, view types.
- `crates/catalog` (`pipit-catalog`): pinyin/search text normalization and frecency ranking.
- `crates/capability-broker` (`pipit-capability-broker`): permission checks and host-mediated capabilities (network allowlist + SSRF blocking, secrets, filesystem reads, process spawn, window/process/system actions, notifications).
- `crates/plugin-supervisor` (`pipit-plugin-supervisor`): out-of-process worker lifecycle, bounded per-plugin lanes, timeouts, idle exit, circuit breakers, graceful termination.
- `crates/platform`, `crates/platform-api`, `crates/platform-windows`, `crates/platform-macos`: target-selected host services and OS adapters (hotkeys, clipboard, window activation, apps, icons, autostart, HTTP, DPAPI/Keychain). Keep platform-specific code in the platform crates.
- `crates/processes`: process enumeration/termination. Pure developer-tool evaluators (`plugins/first-party/developer-tools/src/engine/`) and system-settings catalogs (`plugins/first-party/system-tools/src/catalog/`) are standard-library-only modules owned by those plugins (kernel no longer includes them; launcher includes only `engine/devtools.rs` for JSON/Diff static pages/actions).
- `workers/plugin-host` (`pipit-plugin-host`): wasmi host running one activated WASM plugin instance per process.
- `sdk/rust` (`pipit-plugin-sdk`): plugin author SDK (zero host/runtime internals; do not leak wasmi, protocol internals, or supervisor types). Modules: root (`PipitPlugin`, `QueryItem` with 9 fields, `export_plugin!`), `detail` (dynamic detail/action types and validation), `context` (fixed JSON context-action contract), `native` (`serve_native`), `host` (capability calls).
- `plugins/first-party/*`: bundled native first-party plugin workers (`agent-sessions`, `developer-tools`, `ide-projects`, `system-tools`, `web-search`, `translate`); `developer-tools`/`system-tools` manifests are V5 and declare `inline = true` scopes. `plugins/examples/` holds declarative `.pipitpkg` examples and the `wasm-hello` WASM example.

## Non-Negotiable Constraints

- Use Rust for core, UI, workers, and plugin SDK; the UI uses Slint. No Node, Chromium, WebView, JavaScript runtime, Electron/DOM compatibility, or uTools/Raycast compatibility.
- Keep third-party code out of the main process. The UI thread must never synchronously call a plugin.
- A normal keystroke must not start a third-party worker. Global search synchronously reads host-owned catalog data, then may asynchronously query only enabled bundled trusted first-party plugins whose V5 scopes declare `inline = true` (debounced, cached, bounded, generation/request-ID/plugin/scope/query checked; disabled/missing-required-setting skipped). Third-party dynamic providers are async, cancellable, bounded, and use `suggest`/`scoped`; they never participate in global `inline` search.
- Plugins use the Rust SDK and run out of process: WASM with an enforced capability sandbox, or user-trusted native workers with host-mediated capability checks. Never load plugin code into the main process.
- Local-first: no account, cloud sync, marketplace backend, telemetry upload, or remote dependency for core use.
- Clipboard history is opt-in, ignores sensitive clipboard formats, and never enters logs; encrypted persistence is opt-in only.
- HTML-like arbitrary plugin UI is prohibited. Plugins use declarative metadata/views, typed dynamic detail blocks, and the capability broker.
- Windows 11 x64 comes first; keep core crates platform-independent and gate OS-specific code to the platform crates or tightly scoped `#[cfg(...)]` modules.

## Engineering Rules

- The hot path is synchronous only inside the main process and trusted native code. Every external provider is asynchronous, cancellable, and bounded.
- Use generation/request-ID cancellation for queries. Never allow stale plugin results to overwrite a newer query.
- No unbounded queue, cache, result list, worker count, catalog contribution, log, or plugin storage.
- Core crates (`kernel`, `catalog`, `protocol`, `platform-api`, `capability-broker`, `plugin-supervisor`) stay UI-framework agnostic; `pipit-kernel` and `pipit-protocol` must not depend on Slint, `pipit-ui`, or `pipit-platform*`; Slint types do not appear outside `crates/ui` and `apps/launcher`.
- Prefer explicit versioned data structures over generic dynamic maps for cross-process contracts; when adding fields, follow the manifest/RPC/SDK/ABI compatibility rules in `docs/plugin-package-spec.md`.
- Do not add a dependency for convenience without checking binary size, memory behavior, license, and whether it pulls in a runtime or event loop. Update `THIRD_PARTY_NOTICES.md` and `LICENSES/` when adding a third-party dependency.
- Do not add an async runtime to the main hot path unless profiling demonstrates a need; small fixed threads, channels, and bounded queues are preferred.
- No background polling when an OS event source exists. Clipboard, app changes, and hotkeys are event-driven.
- Every performance-sensitive change must update or run the benchmark harness (`apps/launcher/src/benchmark.rs`) and record results under `docs/benchmarks/`.
- Add tests for behavior and invariants, not only snapshots.
- Keep changes focused on the active work item. Mention unrelated defects instead of fixing them silently.

## Build and Gates (Windows)

Prerequisites (see `README.md`, "从源码构建 → Windows"): Rust 1.100.1 with the `x86_64-pc-windows-gnu` target (`rustup override set 1.100.1-x86_64-pc-windows-gnu`) and MinGW-w64 `dlltool.exe` / `windres.exe` on `PATH`. `.cargo/config.toml` selects `rust-lld` as the linker.

Run before marking work complete:

- `cargo fmt --all`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test --workspace --locked`

The root workspace has no `default-members`, so bare `cargo test` / `cargo build` cover every member (launcher, crates, first-party plugins, SDK, plugin-host). Use `-p <package>` for a single target, e.g. `cargo build --release -p pipit -p pipit-plugin-host`. For bundled plugin changes, also run `scripts/validate-first-party-plugins.ps1` (Windows) or `.sh` (macOS).

## Performance and Safety Gates

- Hidden main-process private memory target: `<= 35 MB`.
- Visible total process tree target: `<= 65 MB`, excluding user-activated dynamic plugins.
- Hotkey to first frame: P95 `<= 30 ms`.
- Keystroke to next-frame hot result: P95 `<= 16 ms`.
- Hot-catalog matching for 20,000 entries: P95 `<= 4 ms` on the benchmark machine.
- Idle CPU: `< 0.1%` average over 10 minutes with no polling.
- Third-party WASM worker idle exit: 30 seconds by default.
- Default plugin limits are in `docs/architecture-and-mvp.md` and `docs/plugin-package-spec.md`; changes require documented evidence.
- A hostile test plugin that loops, allocates, crashes, floods messages, or hangs on network must not block the main search loop.

## Working Method

- Update `docs/status.md` when a milestone or work item changes state; record decisions as ADRs in `docs/decisions.md`.
- Record benchmark commands, machine details, and raw measurements under `docs/benchmarks/`.
- Do not copy code, assets, branding, or proprietary plugin implementations from uTools or Raycast.
