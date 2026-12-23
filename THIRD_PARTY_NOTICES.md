# Third-party notices

This file records the principal third-party notices for Pipit v0.5.1. It is not yet the complete transitive notice bundle for an external binary release; release packaging must generate and review notices for all transitive Rust crates before distribution.

## Slint 1.19.1

Pipit uses Slint under the **Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0**. The license text is preserved in [`LICENSES/Slint-Royalty-free-2.0.md`](LICENSES/Slint-Royalty-free-2.0.md).

Before distributing Pipit binaries, the distributor must satisfy the attribution condition by either:

1. displaying the `AboutSlint` widget in a top-level-menu-accessible About screen or dialog (or on the splash screen when no such screen exists), or
2. displaying the Slint attribution badge prominently on the public download page.

Pipit includes an accessible **关于 Pipit** window that displays the official `AboutSlint` widget; the tray menu and the `关于 Pipit` command open it. A public download page is still not defined, so external release packaging must preserve this About surface or add the public attribution badge before distribution.

## pinyin 0.11.0

Pipit uses the `pinyin` crate (MIT) for local Pinyin and initials search. Its license text is preserved in [`LICENSES/pinyin-MIT.txt`](LICENSES/pinyin-MIT.txt). The crate is compiled into the binary; it does not add a runtime, network dependency, or subprocess.

## qrcode 0.14.1

Pipit uses the `qrcode` crate (MIT OR Apache-2.0, `svg` feature only) to render QR codes for text selected in the launcher. License texts are preserved in [`LICENSES/qrcode-MIT.txt`](LICENSES/qrcode-MIT.txt) and [`LICENSES/qrcode-Apache-2.0.txt`](LICENSES/qrcode-Apache-2.0.txt). It is compiled into the binary and adds no runtime or network dependency.

## wasmi 2.0.6

Pipit's out-of-process WASM plugin host (`pipit-plugin-host.exe`) uses `wasmi` 2.0.6 together with `wasmi_core`, `wasmi_ir`, `wasmi_collections` (MIT OR Apache-2.0), `wasmparser` 0.228.0 (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT), `spin` 0.9.9, and `libm` 0.2.16. These crates are linked only into `pipit-plugin-host.exe`, not the main launcher. The MIT license text for wasmi is preserved in [`LICENSES/wasmi-MIT.txt`](LICENSES/wasmi-MIT.txt); the Apache License 2.0 text is preserved in [`LICENSES/qrcode-Apache-2.0.txt`](LICENSES/qrcode-Apache-2.0.txt).

