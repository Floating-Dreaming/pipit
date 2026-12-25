fn main() {
    println!("cargo:rerun-if-changed=ui/theme.slint");
    println!("cargo:rerun-if-changed=ui/scrollbar.slint");
    println!("cargo:rerun-if-changed=ui/icons.slint");
    println!("cargo:rerun-if-changed=ui/search_field.slint");
    println!("cargo:rerun-if-changed=ui/launcher.slint");
    println!("cargo:rerun-if-changed=ui/settings.slint");
    slint_build::compile("ui/launcher.slint").unwrap();
}
