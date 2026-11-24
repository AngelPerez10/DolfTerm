//! Runs every `tests/fixtures/*.vt` stream through `Terminal` and compares `screen_text()` with `*.screen`.
use dolf_term::{GridSize, Terminal, TerminalConfig};
use std::fs;
use std::path::Path;

fn unescape(src: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut chars = src.chars().filter(|c| *c != '\n' && *c != '\r');
    let mut buf = [0u8; 4];
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        match chars.next().ok_or("dangling backslash")? {
            'e' => out.push(0x1b),
            'r' => out.push(b'\r'),
            'n' => out.push(b'\n'),
            't' => out.push(b'\t'),
            'a' => out.push(0x07),
            '\\' => out.push(b'\\'),
            'x' => {
                let h: String = chars.by_ref().take(2).collect();
                if h.len() != 2 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(format!("bad hex escape {h}"));
                }
                out.push(
                    u8::from_str_radix(&h, 16).map_err(|e| format!("bad hex escape {h}: {e}"))?,
                );
            }
            other => return Err(format!("unknown escape {other}")),
        }
    }
    Ok(out)
}

fn run(path: &Path) -> Result<(), String> {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("?")
        .to_owned();
    let raw = fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))?;
    let (head, body) = raw
        .split_once('\n')
        .ok_or(format!("{name}: missing size line"))?;
    let dims = head
        .trim()
        .strip_prefix("size=")
        .ok_or(format!("{name}: bad size line"))?;
    let (c, r) = dims.split_once('x').ok_or(format!("{name}: bad size"))?;
    let cols: u16 = c.parse().map_err(|_| format!("{name}: bad cols"))?;
    let rows: u16 = r.parse().map_err(|_| format!("{name}: bad rows"))?;
    let bytes = unescape(body).map_err(|e| format!("{name}: {e}"))?;
    let expected =
        fs::read_to_string(path.with_extension("screen")).map_err(|e| format!("{name}: {e}"))?;
    let mut t = Terminal::new(GridSize::new(cols, rows), &TerminalConfig::default());
    t.advance(&bytes);
    let got = t.screen_text();
    if got == expected {
        Ok(())
    } else {
        Err(format!(
            "fixture `{name}` mismatch\n--- expected ---\n{expected:?}\n--- got ---\n{got:?}\n"
        ))
    }
}

#[test]
fn all_fixtures_match() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut vts: Vec<_> = fs::read_dir(&dir)
        .expect("fixtures dir")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "vt"))
        .collect();
    vts.sort();
    assert!(
        vts.len() >= 15,
        "expected at least 15 fixtures, found {}",
        vts.len()
    );
    let failures: Vec<String> = vts.iter().filter_map(|p| run(p).err()).collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn unescape_handles_hex_and_rejects_malformed_escapes() {
    assert_eq!(unescape(r"\x41\e").as_deref(), Ok(&[0x41, 0x1b][..]));
    assert!(unescape(r"\x4").is_err());
    assert!(unescape(r"\x+4").is_err());
    assert!(unescape(r"\xZZ").is_err());
    assert!(unescape(r"\q").is_err());
    assert!(unescape(r"abc\").is_err());
}
