mod common;

#[test]
fn panic_hook_logs_length_not_text() {
    let dir = tempfile::tempdir().unwrap();
    let guard = dolf_diag::init(dir.path(), "info", None).unwrap();
    dolf_diag::install_panic_hook();
    let result = std::panic::catch_unwind(|| panic!("secret-payload-text"));
    assert!(result.is_err());
    drop(guard);
    let content = common::read_logs(dir.path());
    assert!(content.contains("panic"));
    assert!(content.contains("payload_len"));
    assert!(!content.contains("secret-payload-text"));
}
