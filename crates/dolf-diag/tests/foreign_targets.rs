mod common;

#[test]
fn foreign_targets_are_never_written() {
    let dir = tempfile::tempdir().unwrap();
    let guard = dolf_diag::init(dir.path(), "info", Some("trace")).unwrap();
    tracing::event!(target: "vte", tracing::Level::ERROR, "raw-bytes-marker");
    tracing::event!(target: "dolf_test", tracing::Level::ERROR, "own-marker");
    drop(guard);
    let content = common::read_logs(dir.path());
    assert!(content.contains("own-marker"));
    assert!(!content.contains("raw-bytes-marker"));
}
