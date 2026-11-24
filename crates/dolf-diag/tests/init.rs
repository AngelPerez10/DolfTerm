#[test]
fn init_writes_log_file() {
    let dir = tempfile::tempdir().unwrap();
    let guard = dolf_diag::init(dir.path(), "info").unwrap();
    tracing::info!(session = 7, "probe-marker");
    drop(guard);
    let content: String = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    assert!(content.contains("probe-marker"));
}
