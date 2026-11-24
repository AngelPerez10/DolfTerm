//! Handle-count test lives in its own test binary: handle counts are process-wide, so sharing a
//! process with other concurrently running tests (threads, pipes, files) makes the upper bound flaky.

use dolf_platform::current_process_metrics;

#[test]
fn handle_count_tracks_open_files() {
    let dir = tempfile::tempdir().unwrap();
    let before = current_process_metrics().unwrap().handle_count;
    let files: Vec<_> = (0..10)
        .map(|i| std::fs::File::create(dir.path().join(i.to_string())).unwrap())
        .collect();
    assert!(current_process_metrics().unwrap().handle_count >= before + 10);
    drop(files);
    assert!(current_process_metrics().unwrap().handle_count <= before + 2);
}
