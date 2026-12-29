use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=swift");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "macos" {
        return;
    }
    let target = env::var("TARGET").unwrap_or_default();
    let host = env::var("HOST").unwrap_or_default();
    if host != target {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let target = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64-apple-macosx11.0",
        "x86_64" => "x86_64-apple-macosx11.0",
        arch => panic!("unsupported macOS architecture: {arch}"),
    };
    let compiler = Command::new("xcrun")
        .args(["--find", "swiftc"])
        .output()
        .unwrap();
    assert!(compiler.status.success(), "Xcode Swift compiler required");
    let swiftc = PathBuf::from(String::from_utf8(compiler.stdout).unwrap().trim());
    let lib = swiftc.parent().unwrap().join("../lib/swift/macosx");
    let status = Command::new("xcrun")
        .args(["--sdk", "macosx", "swiftc"])
        .args([
            "-target",
            target,
            "-O",
            "-parse-as-library",
            "-emit-library",
            "-static",
            "-module-name",
            "PipitMac",
            "-module-cache-path",
        ])
        .arg(out.join("swift-cache"))
        .args([
            "swift/Desktop.swift",
            "swift/Windows.swift",
            "swift/Http.swift",
            "-o",
        ])
        .arg(out.join("libPipitMac.a"))
        .status()
        .unwrap();
    assert!(status.success(), "failed to compile Pipit macOS services");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-search=native=/usr/lib/swift");
    println!("cargo:rustc-link-lib=static=PipitMac");
}
