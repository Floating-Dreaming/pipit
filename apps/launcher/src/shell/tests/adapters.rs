//! Unit tests for `shell::adapters`.

#[test]
fn missing_shortcut_target_requires_shortcut_extension_and_missing_error() {
    let shortcut = std::path::Path::new(r"C:\Users\Yang\Desktop\Ghost.lnk");
    assert!(super::missing_shortcut_target(
        shortcut,
        true,
        "ShellExecuteW failed to run path (code 2)"
    ));
    assert!(super::missing_shortcut_target(
        shortcut,
        true,
        "shortcut target does not exist"
    ));
    assert!(!super::missing_shortcut_target(
        shortcut,
        false,
        "shortcut target does not exist"
    ));
    assert!(!super::missing_shortcut_target(
        std::path::Path::new(r"C:\docs\report.pdf"),
        true,
        "path does not exist"
    ));
    assert!(!super::missing_shortcut_target(
        shortcut,
        true,
        "access denied (code 5)"
    ));
}

#[cfg(windows)]
#[test]
fn secrets_file_encrypts_with_dpapi_and_never_stores_plaintext() {
    crate::shell::host::install();
    let path = std::env::temp_dir().join(format!(
        "pipit-plugin-secret-test-{}.secrets.dat",
        std::process::id()
    ));
    let mut map = std::collections::HashMap::new();
    map.insert("token".to_owned(), "top-secret-token-xyz".to_owned());
    pipit_kernel::plugin_packages::save_secrets_file(&path, &map).expect("save encrypted secrets");
    let raw = std::fs::read(&path).expect("read encrypted secrets");
    assert!(raw.starts_with(pipit_kernel::plugin_packages::SECRETS_MAGIC));
    assert!(!raw.windows(20).any(|w| w == b"top-secret-token-xyz"));
    assert_eq!(pipit_kernel::plugin_packages::load_secrets_file(&path), map);
    let _ = std::fs::remove_file(&path);
}
