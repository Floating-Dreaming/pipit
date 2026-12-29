# Third-party notices

This file records the principal third-party notices for Pipit v0.12.2. It is not yet the complete transitive notice bundle for an external binary release; release packaging must generate and review notices for all transitive Rust crates before distribution.

## Slint 1.19.1

Pipit uses Slint under the **Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0**. The license text is preserved in [`LICENSES/Slint-Royalty-free-2.0.md`](LICENSES/Slint-Royalty-free-2.0.md).

Before distributing Pipit binaries, the distributor must satisfy the attribution condition by either:

1. displaying the `AboutSlint` widget in a top-level-menu-accessible About screen or dialog (or on the splash screen when no such screen exists), or
2. displaying the Slint attribution badge prominently on the public download page.

Pipit includes an accessible **关于 Pipit** page that embeds the official `AboutSlint` widget inside the single launcher window; the tray menu and the `关于 Pipit` command open that page. A public download page is still not defined, so external release packaging must preserve this About surface or add the public attribution badge before distribution.

## pinyin 0.11.0

Pipit uses the `pinyin` crate (MIT) for local Pinyin and initials search. Its license text is preserved in [`LICENSES/pinyin-MIT.txt`](LICENSES/pinyin-MIT.txt). The crate is compiled into the binary; it does not add a runtime, network dependency, or subprocess.

## qrcode 0.14.1

Pipit uses the `qrcode` crate (MIT OR Apache-2.0, `svg` feature only) to render QR codes for text selected in the launcher. License texts are preserved in [`LICENSES/qrcode-MIT.txt`](LICENSES/qrcode-MIT.txt) and [`LICENSES/qrcode-Apache-2.0.txt`](LICENSES/qrcode-Apache-2.0.txt). It is compiled into the binary and adds no runtime or network dependency.

## wasmi 2.0.6

Pipit's out-of-process WASM plugin host (`pipit-plugin-host.exe`) uses `wasmi` 2.0.6 together with `wasmi_core`, `wasmi_ir`, `wasmi_collections` (MIT OR Apache-2.0), `wasmparser` 0.228.0 (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT), `spin` 0.9.9, and `libm` 0.2.16. These crates are linked only into `pipit-plugin-host.exe`, not the main launcher. The MIT license text for wasmi is preserved in [`LICENSES/wasmi-MIT.txt`](LICENSES/wasmi-MIT.txt); the Apache License 2.0 text is preserved in [`LICENSES/qrcode-Apache-2.0.txt`](LICENSES/qrcode-Apache-2.0.txt).

## rusqlite 0.44.0 / libsqlite3-sys 0.41.0 / bundled SQLite 3.55.0

The first-party `agent-sessions` and `ide-projects` native workers each use `rusqlite` 0.44.0 and `libsqlite3-sys` 0.41.0 (MIT) with the `bundled` feature, compiling and linking SQLite 3.55.0 into their own separately packaged worker executable. These crates and SQLite are linked only into `pipit-plugin-agent-sessions` and `pipit-plugin-ide-projects`, not the main launcher, UI, SDK, capability broker, supervisor, or `plugin-host`. The MIT license text for rusqlite and libsqlite3-sys is preserved in [`LICENSES/rusqlite-MIT.txt`](LICENSES/rusqlite-MIT.txt). SQLite is in the public domain; its copyright terms are published at <https://www.sqlite.org/copyright.html>.

The bundled build also brings the transitive crates `fallible-iterator` 0.3.0 and `fallible-streaming-iterator` 0.1.9 (MIT OR Apache-2.0), whose MIT texts are preserved in [`LICENSES/fallible-iterator-MIT.txt`](LICENSES/fallible-iterator-MIT.txt) and [`LICENSES/fallible-streaming-iterator-MIT.txt`](LICENSES/fallible-streaming-iterator-MIT.txt). `vcpkg` 0.2.15 (MIT OR Apache-2.0; build-time helper only) is preserved in [`LICENSES/vcpkg-MIT.txt`](LICENSES/vcpkg-MIT.txt). The Apache License 2.0 text is preserved in [`LICENSES/qrcode-Apache-2.0.txt`](LICENSES/qrcode-Apache-2.0.txt).

## sha2 0.10.9 / RustCrypto 传递依赖（翻译插件 worker）

Pipit's first-party `translate` native worker (`pipit-plugin-translate.exe`) uses `sha2` 0.10.9 together with `digest` 0.10.7, `block-buffer` 0.10.4, `crypto-common` 0.1.7, `cpufeatures` 0.2.17, and `typenum` 1.20.1 (MIT OR Apache-2.0), plus `generic-array` 0.14.7 (MIT), to compute the API request signature locally. These crates are linked only into `pipit-plugin-translate`, not the main launcher, UI, SDK, capability broker, supervisor, or `plugin-host`. Their MIT license texts are preserved in [`LICENSES/sha2-MIT.txt`](LICENSES/sha2-MIT.txt), [`LICENSES/digest-MIT.txt`](LICENSES/digest-MIT.txt), [`LICENSES/block-buffer-MIT.txt`](LICENSES/block-buffer-MIT.txt), [`LICENSES/crypto-common-MIT.txt`](LICENSES/crypto-common-MIT.txt), [`LICENSES/cpufeatures-MIT.txt`](LICENSES/cpufeatures-MIT.txt), [`LICENSES/typenum-MIT.txt`](LICENSES/typenum-MIT.txt), and [`LICENSES/generic-array-MIT.txt`](LICENSES/generic-array-MIT.txt). The Apache License 2.0 text is preserved in [`LICENSES/qrcode-Apache-2.0.txt`](LICENSES/qrcode-Apache-2.0.txt).

## Inno Setup 6.7.4（Windows 安装程序，构建期工具）

The Windows installer (`Pipit-<tag>-windows-x64-Setup.exe`) is compiled with Inno Setup 6.7.4 (Copyright (C) 1997-2026 Jordan Russell. All rights reserved. Portions Copyright (C) 2000-2026 Martijn Laan. All rights reserved.; Inno Setup License, <https://jrsoftware.org/files/is/license.txt>), a build-time tool that is not part of the Pipit source. The generated installer embeds the Inno Setup setup engine as permitted by that license. The Simplified Chinese wizard messages are vendored unmodified at [`installer/ChineseSimplified.isl`](installer/ChineseSimplified.isl) from the Inno Setup source tree at tag `is-6_7_4` (`Files/Languages/Unofficial/ChineseSimplified.isl`, maintained by Zhenghan Yang, same license, header retained).

