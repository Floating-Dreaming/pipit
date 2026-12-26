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
