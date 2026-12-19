use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../../assets/pipit.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let icon = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .join("../../assets/pipit.ico");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(&icon.to_string_lossy())
        .set("ProductName", "Pipit")
        .set("FileDescription", "Pipit keyboard launcher")
        .set("CompanyName", "Pipit")
        .set("OriginalFilename", "pipit.exe")
        .set("ProductVersion", env!("CARGO_PKG_VERSION"))
        .set("FileVersion", env!("CARGO_PKG_VERSION"));
    if let Err(error) = resource.compile() {
        panic!("failed to embed Windows resources: {error}");
    }
}
