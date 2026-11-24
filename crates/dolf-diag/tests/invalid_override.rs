mod common;

#[test]
fn invalid_override_falls_back_to_default() {
    let dir = tempfile::tempdir().unwrap();
    let guard = dolf_diag::init(dir.path(), "info", Some("=[nope")).unwrap();
    tracing::info!(target: "dolf_test", "fallback-marker");
    drop(guard);
    assert!(common::read_logs(dir.path()).contains("fallback-marker"));
}
