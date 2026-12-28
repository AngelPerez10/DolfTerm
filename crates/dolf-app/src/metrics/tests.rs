use super::*;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn recorder() -> (tempfile::TempDir, Recorder) {
    let dir = tempfile::tempdir().unwrap();
    let rec = Recorder::new(dir.path().to_path_buf());
    (dir, rec)
}

fn json(rec: &Recorder) -> serde_json::Value {
    serde_json::from_str(&rec.to_json()).unwrap()
}

fn present(rec: &mut Recorder, at: Instant) {
    rec.on_present(at, || Some(ms(150))).unwrap();
}

/// `key_latency_ms` as one entry per key sent, `None` for a key that was not measured.
fn keys(rec: &Recorder) -> Vec<Option<f64>> {
    json(rec)["key_latency_ms"]
        .as_array()
        .unwrap()
        .iter()
        .map(serde_json::Value::as_f64)
        .collect()
}

fn close_to(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-6)
}

#[test]
fn latency_is_recorded_after_output_and_present() {
    let (_dir, mut rec) = recorder();
    let t0 = Instant::now();
    // A present before any key measures nothing.
    present(&mut rec, t0);
    rec.on_key(t0 + ms(10));
    // Output and a present that the key is waiting for.
    rec.on_output(t0 + ms(13));
    present(&mut rec, t0 + ms(18));
    // Later presents do not measure the same key again.
    present(&mut rec, t0 + ms(40));
    let samples = keys(&rec);
    assert_eq!(samples.len(), 1, "{samples:?}");
    assert!(close_to(samples[0], 8.0), "{samples:?}");
    assert_eq!(json(&rec)["presents"], 3);
}

#[test]
fn present_without_output_after_the_key_does_not_measure_it() {
    let (_dir, mut rec) = recorder();
    let t0 = Instant::now();
    // Output that arrived before the key does not answer it.
    rec.on_output(t0);
    rec.on_key(t0 + ms(5));
    present(&mut rec, t0 + ms(8));
    // Sent but not measured yet.
    assert_eq!(keys(&rec), [None]);
    rec.on_output(t0 + ms(20));
    present(&mut rec, t0 + ms(25));
    let samples = keys(&rec);
    assert_eq!(samples.len(), 1, "{samples:?}");
    assert!(close_to(samples[0], 20.0), "{samples:?}");
}

#[test]
fn key_without_output_is_dropped_after_one_second() {
    let (_dir, mut rec) = recorder();
    let t0 = Instant::now();
    rec.on_key(t0);
    rec.on_key(t0 + ms(900));
    // Output 1.2 s after the first key: too late for it, in time for the second.
    rec.on_output(t0 + ms(1200));
    present(&mut rec, t0 + ms(1210));
    // In key order; the dropped key stays as `null`, so it can be counted as missing.
    let samples = keys(&rec);
    assert_eq!(samples.len(), 2, "{samples:?}");
    assert_eq!(samples[0], None);
    assert!(close_to(samples[1], 310.0), "{samples:?}");
    // A key never answered is dropped at a present more than a second later.
    rec.on_key(t0 + ms(2000));
    present(&mut rec, t0 + ms(3500));
    rec.on_output(t0 + ms(3600));
    present(&mut rec, t0 + ms(3610));
    let samples = keys(&rec);
    assert_eq!(samples.len(), 3, "{samples:?}");
    assert_eq!(samples[2], None);
}

#[test]
fn idle_presents_count_between_markers() {
    let (_dir, mut rec) = recorder();
    let t0 = Instant::now();
    present(&mut rec, t0);
    rec.on_marker(MARK_IDLE_START, 1);
    present(&mut rec, t0 + ms(1));
    present(&mut rec, t0 + ms(2));
    rec.on_marker(MARK_IDLE_END, 2);
    present(&mut rec, t0 + ms(3));
    // Probes do not open or close the idle window.
    rec.on_marker(7, 3);
    present(&mut rec, t0 + ms(4));
    let v = json(&rec);
    assert_eq!(v["presents"], 5);
    assert_eq!(v["idle_presents"], 2);
}

#[test]
fn marker_probes_record_their_delivery_qpc() {
    let (_dir, mut rec) = recorder();
    rec.on_marker(MARK_IDLE_START, 10);
    rec.on_marker(2, 1_000);
    rec.on_marker(51, 2_500);
    rec.on_marker(MARK_IDLE_END, 3_000);
    let v = json(&rec);
    assert_eq!(
        v["marker_delivered_qpc"],
        serde_json::json!([[2, 1_000], [51, 2_500]]),
        "{v}"
    );
}

#[test]
fn metrics_json_has_expected_fields() {
    let (dir, mut rec) = recorder();
    let t0 = Instant::now();
    rec.on_present(t0, || Some(Duration::from_micros(123_500)))
        .unwrap();
    rec.finish().unwrap();
    let text = std::fs::read_to_string(dir.path().join(METRICS_FILE)).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let obj = v.as_object().unwrap();
    let mut keys: Vec<_> = obj.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "first_frame_ms",
            "idle_presents",
            "key_latency_ms",
            "marker_delivered_qpc",
            "presents"
        ]
    );
    assert!((v["first_frame_ms"].as_f64().unwrap() - 123.5).abs() < 1e-6);
    assert_eq!(v["key_latency_ms"].as_array().unwrap().len(), 0);
    assert_eq!(v["presents"].as_u64(), Some(1));
    assert_eq!(v["idle_presents"].as_u64(), Some(0));
    assert_eq!(v["marker_delivered_qpc"].as_array().unwrap().len(), 0);
}

#[test]
fn ready_is_created_when_shell_output_is_presented() {
    let (dir, mut rec) = recorder();
    let ready = dir.path().join(READY_FILE);
    let t0 = Instant::now();
    rec.on_agents(false).unwrap();
    present(&mut rec, t0);
    assert!(!ready.exists(), "ready before any shell output");
    rec.on_output(t0 + ms(5));
    assert!(!ready.exists(), "ready before the output was presented");
    present(&mut rec, t0 + ms(9));
    assert!(ready.is_file());
    // Later presents do not try again.
    present(&mut rec, t0 + ms(20));
}

#[test]
fn ready_waits_for_the_agents_and_their_frame() {
    let (dir, mut rec) = recorder();
    let ready = dir.path().join(READY_FILE);
    let t0 = Instant::now();
    rec.on_output(t0);
    present(&mut rec, t0 + ms(1));
    assert!(!ready.exists(), "ready before the agents were delivered");
    // Delivered with a redraw: ready comes with the frame that shows them.
    rec.on_agents(true).unwrap();
    assert!(!ready.exists(), "ready before the agents' frame");
    present(&mut rec, t0 + ms(2));
    assert!(ready.is_file());

    // Delivered without a redraw, after the output was presented: ready at once.
    let (dir, mut rec) = recorder();
    rec.on_output(t0);
    present(&mut rec, t0 + ms(1));
    rec.on_agents(false).unwrap();
    assert!(dir.path().join(READY_FILE).is_file());

    // Delivered before any output: ready still waits for the output's present.
    let (dir, mut rec) = recorder();
    rec.on_agents(false).unwrap();
    present(&mut rec, t0);
    assert!(!dir.path().join(READY_FILE).exists());
    rec.on_output(t0 + ms(1));
    present(&mut rec, t0 + ms(2));
    assert!(dir.path().join(READY_FILE).is_file());
}

#[test]
fn metrics_files_are_never_overwritten() {
    let (dir, mut rec) = recorder();
    let ready = dir.path().join(READY_FILE);
    let metrics = dir.path().join(METRICS_FILE);
    std::fs::write(&ready, "old ready").unwrap();
    std::fs::write(&metrics, "old metrics").unwrap();
    let t0 = Instant::now();
    rec.on_output(t0);
    rec.on_agents(false).unwrap();
    assert!(rec.on_present(t0 + ms(1), || Some(ms(1))).is_err());
    assert!(rec.finish().is_err());
    assert_eq!(std::fs::read_to_string(&ready).unwrap(), "old ready");
    assert_eq!(std::fs::read_to_string(&metrics).unwrap(), "old metrics");
    // A second close attempt does nothing more.
    assert!(rec.finish().is_ok());
}

#[test]
fn unknown_first_frame_is_null() {
    let (_dir, mut rec) = recorder();
    rec.on_present(Instant::now(), || None).unwrap();
    assert!(json(&rec)["first_frame_ms"].is_null());
}
