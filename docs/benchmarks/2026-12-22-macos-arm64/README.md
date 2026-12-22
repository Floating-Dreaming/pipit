# Mac 本地构建采样

macOS 27.2.1，Apple Silicon，Rust 1.100.1，Release。本次使用独立 HOME 和合成数据，验证性能计数器和测试流程，不代表真实应用目录扫描或驻留时的性能。

```sh
dist/Pipit.app/Contents/MacOS/pipit --items 20000 --samples 20 --idle-ms 200 --benchmark-dir docs/benchmarks/2026-12-22-macos-arm64
```

内存 CSV 沿用上游列名。Mac 上四列内存依次对应 TASK_VM_INFO 的 internal、phys_footprint、resident_size 和 external，不能直接与 Windows 同名计数器等同比较。重绘请求时间不等于屏幕显示延迟。
