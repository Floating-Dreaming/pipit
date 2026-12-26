//! Unit tests for `kernel::state`.

use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use crate::frecency::Frecency;
use crate::kernel::test_support::test_kernel_state;

fn temp_file(name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "pipit-kernel-state-{}-{name}-{}.tsv",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ))
}

#[test]
fn flush_debounced_state_writes_pending_frecency_changes() {
    let path = temp_file("flush");
    let _ = fs::remove_file(&path);
    let mut state = test_kernel_state();
    state.frecency = Frecency::load_from(Some(path.clone()));

    state.frecency.record(42);
    let first = fs::read_to_string(&path).expect("first record writes immediately");
    state.frecency.record(42);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        first,
        "a record inside the debounce window must not rewrite the file"
    );

    state.flush_debounced_state();
    let text = fs::read_to_string(&path).unwrap();
    let fields: Vec<&str> = text.trim_end().split('\t').collect();
    assert_eq!(fields.get(..2), Some(&["42", "2"][..]), "{text:?}");
    let _ = fs::remove_file(&path);
}
