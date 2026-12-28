//! Prints what a scan of the real logs adds up to, to check it against another count. Only
//! numbers and model names; nothing is written.
//!
//! `cargo run --release -p dolf-usage --example totals`

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use dolf_usage::{LocalClock, Roots, scan};

fn main() {
    let Some(home) = dolf_platform::paths::home_dir() else {
        return;
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
    let roots = Roots::new(
        &home,
        std::env::var_os("CLAUDE_CONFIG_DIR").as_deref(),
        std::env::var_os("CODEX_HOME").as_deref(),
    );
    let start = Instant::now();
    let usage = scan(
        &roots,
        None,
        &mut LocalClock::system(now),
        &AtomicBool::new(false),
    );
    let Some(usage) = usage else {
        return;
    };
    println!("{:?} in {:?}", usage.stats, start.elapsed());
    let mut models: BTreeMap<_, [u64; 8]> = BTreeMap::new();
    for r in &usage.rows {
        let t = models.entry((r.agent, r.model.as_str())).or_default();
        for (sum, n) in t.iter_mut().zip([
            r.input,
            r.cached,
            r.output,
            r.turns.into(),
            r.tasks.into(),
            r.ms,
            r.cost_nano,
            r.unpriced.into(),
        ]) {
            *sum += n;
        }
    }
    for ((agent, model), t) in models {
        println!(
            "{agent:?} {model}: input {} (cached {}) output {} turns {} tasks {} ms {} nano-usd {} unpriced {}",
            t[0], t[1], t[2], t[3], t[4], t[5], t[6], t[7]
        );
    }
    for l in usage.limits {
        println!("{l:?}");
    }
}
