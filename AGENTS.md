# Repository Instructions

Project: Pipit. Product, package, CLI, and executable identifiers use `pipit`.

## Scope

These instructions apply to the entire repository.

## Read First

Before making architectural or implementation decisions, read:

1. `README.md`
2. `docs/product-brief.md`
3. `docs/architecture-and-mvp.md`
4. `docs/implementation-guide.md`
5. `docs/decisions.md`
6. `docs/m0-work-plan.md`
7. `docs/status.md`

The design documents are the source of truth. If implementation reveals a conflict or an unverified assumption, update the relevant document and `docs/decisions.md` rather than silently diverging.

## Current Assignment

Start with `M0-01` in `docs/m0-work-plan.md`. Do not jump ahead to file indexing, macOS, marketplace, sync, AI, or legacy plugin compatibility before M0 exit gates pass.

The repository is intentionally documentation-only at handoff. The first implementation task is creating the minimal Cargo workspace and vertical slice.

## Non-Negotiable Constraints

- Use Rust for the core, UI, workers, and plugin SDK.
- The UI uses Slint as the primary candidate. Confirm license suitability, Chinese IME behavior, hidden memory, and first-frame latency during M0. Record the go/no-go result.
- Keep third-party code out of the main process. The UI thread must never synchronously call a plugin.
- A normal keystroke must not start a third-party worker. Global search reads host-owned hot catalog data and trusted native evaluators only.
- Third-party dynamic providers use `suggest` and/or `scoped`. They do not participate in global `inline` search.
- Logical built-in plugins and third-party plugins share the same registration model. Built-ins may be statically linked or use native workers when trust and latency justify it.
- Plugins use the Rust SDK and run out of process, either as WASM Component Model workers with an enforced capability sandbox or as user-trusted native workers with host-mediated capability checks. Never load plugin code into the main process.
- No Node, Chromium, WebView, JavaScript runtime, Electron compatibility, DOM plugins, or uTools/Raycast compatibility in v0.1.
- v0.1 targets Windows 11 x64 first. Keep the core platform-independent so macOS can be added later.
- Local-first: no account, cloud sync, marketplace backend, telemetry upload, or remote dependency for core use.
- Clipboard history is opt-in, ignores sensitive clipboard formats, and never enters logs.
- HTML-like arbitrary plugin UI is prohibited. Plugins use the host's declarative views and capability broker.

## Engineering Rules

- The hot path is synchronous only inside the main process and trusted native code. Every external provider is asynchronous, cancellable, and bounded.
- Use generation-based cancellation for queries. Never allow stale plugin results to overwrite a newer query.
- No unbounded queue, cache, result list, worker count, catalog contribution, log, or plugin storage.
- The kernel must remain UI-framework agnostic. Slint types do not appear in `kernel`, `catalog`, `protocol`, `storage`, or provider APIs.
- Prefer explicit versioned data structures over generic dynamic maps for cross-process contracts.
- Keep platform-specific code under the Windows platform crate or tightly scoped `#[cfg(windows)]` modules.
- Do not add a dependency for convenience without checking binary size, memory behavior, license, and whether it pulls in a runtime or event loop.
- Do not add an async runtime to the main hot path unless profiling demonstrates a need. A small fixed scheduler and channels are preferred.
- No background polling when an OS event source exists. Clipboard, app changes, and hotkeys are event-driven.
- Every performance-sensitive change must update or run the benchmark harness when the harness exists.
- Add tests for behavior and invariants, not only snapshots.
- Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, and relevant tests before marking a work item complete.

## Architecture Boundaries

- `crates/ui`: Slint views and rendering adapters. It may depend on `kernel` public view models, but `kernel` never depends on Slint.
- `crates/kernel`: query sessions, scopes, ranking orchestration, action dispatch, view stack, result merging. No OS UI APIs and no third-party execution.
- `crates/catalog`: hot catalog, aliases, pinyin fields, frecency, pinning.
- `crates/protocol`: manifest, descriptors, Frame/Event, binary RPC, WIT-facing types and compatibility rules.
- `crates/storage`: SQLite migrations, namespaces, blob storage, quotas.
- `crates/platform-windows`: hotkey, window activation, app enumeration, clipboard event source, system actions.
- `crates/plugin-supervisor`: installation validation, Worker processes, health, circuit breakers, graceful termination.
- `crates/capability-broker`: permission checks and host-mediated network, secrets, opening resources, notifications.
- `workers/plugin-host`: Wasmtime host for exactly one activated third-party plugin instance in v0.1.
- `plugins/first-party/*`: separately packaged Rust workers exercising the same manifest, scope, action, capability and packaging contracts as external plugins. Native workers are supervised as separate executables and are trusted code, never loaded in-process.
- `workers/builtin-*`: trusted native background/query Workers for built-ins such as clipboard.
- `plugins/builtin/*`: first-party providers, actions, and declarative views using the same logical contracts.
- `sdk/rust`: plugin author SDK. Do not leak Wasmtime or host-internal types into the SDK.

## Performance and Safety Gates

- Hidden main-process private memory target: `<= 35 MB`.
- Visible total process tree target: `<= 65 MB`, excluding user-activated dynamic plugins.
- Hotkey to first frame: P95 `<= 30 ms`.
- Keystroke to next-frame hot result: P95 `<= 16 ms`.
- Hot-catalog matching for 20,000 entries: P95 `<= 4 ms` on the benchmark machine.
- Idle CPU: `< 0.1%` average over 10 minutes with no polling.
- Third-party WASM Worker idle exit: 30 seconds by default.
- Default plugin limits are in `docs/architecture-and-mvp.md`; changes require documented evidence.
- A hostile test plugin that loops, allocates, crashes, floods messages, or hangs on network must not block the main search loop.

## Working Method

- Update `docs/status.md` when a milestone or work item changes state.
- Keep changes focused on the active work item. Mention unrelated defects instead of fixing them silently.
- Record benchmark commands, machine details, and raw measurements under `docs/benchmarks/` once the harness exists.
- Do not copy code, assets, branding, or proprietary plugin implementations from uTools or Raycast.

