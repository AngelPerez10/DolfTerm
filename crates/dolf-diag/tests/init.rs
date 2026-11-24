mod common;

#[test]
fn init_writes_log_file() {
    let dir = tempfile::tempdir().unwrap();
    let guard = dolf_diag::init(dir.path(), "info", None).unwrap();
    tracing::info!(target: "dolf_test", session = 7, "probe-marker");
    drop(guard);
    assert!(common::read_logs(dir.path()).contains("probe-marker"));
}
