# Pipit WASM Hello 示例插件

这是一个独立于主仓库 workspace 的 WASM 插件模板。

## 构建与安装

```powershell
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item manifest.pipit dist\manifest.pipit -Force
Copy-Item target\wasm32-unknown-unknown\release\pipit_wasm_hello.wasm dist\plugin.wasm -Force
pipit plugin pack dist --out wasm-hello.pipitpkg
pipit plugin validate wasm-hello.pipitpkg
pipit plugin install wasm-hello.pipitpkg
```
