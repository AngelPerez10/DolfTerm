//! Parser throughput: printable ASCII lines and truecolor SGR sequences (ARCHITECTURE.md §6).

use std::hint::black_box;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use dolf_term::{GridSize, Terminal, TerminalConfig};

const MIB: usize = 1 << 20;

/// 1 MiB of printable 80-column lines terminated by `\r\n`.
fn ascii_payload() -> Vec<u8> {
    let line: Vec<u8> = (0..80u8).map(|i| b' ' + 1 + (i % 94)).collect();
    let mut out = Vec::with_capacity(MIB + 82);
    while out.len() < MIB {
        out.extend_from_slice(&line);
        out.extend_from_slice(b"\r\n");
    }
    out.truncate(MIB);
    out
}

/// 1 MiB of `ESC[38;2;r;g;bmx` repeated with varied colour values.
fn sgr_payload() -> Vec<u8> {
    let mut out = Vec::with_capacity(MIB + 32);
    let mut i: u32 = 0;
    while out.len() < MIB {
        let (r, g, b) = (i % 256, (i * 7) % 256, (i * 13) % 256);
        out.extend_from_slice(format!("\x1b[38;2;{r};{g};{b}mx").as_bytes());
        i += 1;
    }
    out.truncate(MIB);
    out
}

fn bench_payload(c: &mut Criterion, name: &str, payload: &[u8]) {
    let mut term = Terminal::new(GridSize::new(120, 40), &TerminalConfig::default());
    let mut group = c.benchmark_group(name);
    group.throughput(Throughput::Bytes(MIB as u64));
    group.bench_function("advance_1mib", |b| {
        b.iter(|| term.advance(black_box(payload)));
    });
    group.finish();
}

fn parse(c: &mut Criterion) {
    bench_payload(c, "parse_ascii", &ascii_payload());
    bench_payload(c, "parse_sgr", &sgr_payload());
}

criterion_group!(benches, parse);
criterion_main!(benches);
