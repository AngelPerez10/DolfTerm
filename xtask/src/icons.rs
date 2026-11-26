//! `cargo xtask icons [--check]`: rasterises `assets/icon/dolfterm.svg` with resvg into the
//! versioned `dolfterm.ico` and a hand-written Win32 `.res` (no `rc.exe`) that `build.rs` links
//! into `dolfterm.exe`. The output is byte-for-byte deterministic.

use std::path::Path;

use anyhow::{Context, bail};
use resvg::{tiny_skia, usvg};

/// Icon sizes in pixels, one `RT_ICON` / `.ico` entry each.
pub(crate) const SIZES: &[u32] = &[16, 20, 24, 32, 40, 48, 64, 256];

const SVG: &str = "assets/icon/dolfterm.svg";
const ICO: &str = "crates/dolf-app/res/dolfterm.ico";
const RES: &str = "crates/dolf-app/res/dolfterm.res";

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const LANG_EN_US: u16 = 0x0409;

/// Width or height byte of an icon directory entry: 256 is stored as 0.
fn dim_byte(size: u32) -> u8 {
    u8::try_from(size).unwrap_or(0)
}

/// Builds an `.ico` whose entries are PNG images: `(size in px, PNG bytes)`.
#[must_use]
pub(crate) fn write_ico(icons: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let count = u16::try_from(icons.len()).unwrap_or(u16::MAX);
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6 + 16 * icons.len();
    for (size, png) in icons {
        let dim = dim_byte(*size);
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bit count
        out.extend_from_slice(&u32::try_from(png.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(&u32::try_from(offset).unwrap_or(u32::MAX).to_le_bytes());
        offset += png.len();
    }
    for (_, png) in icons {
        out.extend_from_slice(png);
    }
    out
}

fn pad4(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

/// Appends one 32-bit `.res` resource with numeric type and name.
fn push_resource(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    out.extend_from_slice(&[0xFF, 0xFF]);
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&[0xFF, 0xFF]);
    out.extend_from_slice(&id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&LANG_EN_US.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    pad4(out);
}

/// Builds a Win32 `.res`: the empty 32-byte header, one `RT_ICON` per image (ids 1..=n, in the
/// given order) holding the raw PNG, and `RT_GROUP_ICON` id 1 listing them. Each icon is
/// `(size in px, PNG bytes)`.
#[must_use]
pub(crate) fn write_res(icons: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&[0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0]);
    out.extend_from_slice(&[0; 16]);
    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&u16::try_from(icons.len()).unwrap_or(u16::MAX).to_le_bytes());
    for ((size, png), id) in icons.iter().zip(1u16..) {
        push_resource(&mut out, RT_ICON, id, 0x1010, png);
        let dim = dim_byte(u32::from(*size));
        group.extend_from_slice(&[dim, dim, 0, 0]);
        group.extend_from_slice(&1u16.to_le_bytes());
        group.extend_from_slice(&32u16.to_le_bytes());
        group.extend_from_slice(&u32::try_from(png.len()).unwrap_or(u32::MAX).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    push_resource(&mut out, RT_GROUP_ICON, 1, 0x1030, &group);
    out
}

/// Rasterises `svg` to a square `size` x `size` PNG.
pub(crate) fn render_png(svg: &str, size: u32) -> anyhow::Result<Vec<u8>> {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).context("invalid SVG")?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size).context("cannot allocate a pixmap")?;
    #[allow(clippy::cast_precision_loss)]
    let scale = size as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().context("cannot encode the PNG")
}

/// The generated `(ico, res)` bytes for `svg`.
pub(crate) fn generate(svg: &str) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    let mut ico_input = Vec::new();
    let mut res_input = Vec::new();
    for &size in SIZES {
        let png = render_png(svg, size)?;
        res_input.push((u16::try_from(size)?, png.clone()));
        ico_input.push((size, png));
    }
    Ok((write_ico(&ico_input), write_res(&res_input)))
}

/// Regenerates the versioned `.ico` and `.res`, or with `check` fails if they differ.
pub(crate) fn run(check: bool) -> anyhow::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("xtask has no parent directory")?;
    let svg = std::fs::read_to_string(root.join(SVG)).context("cannot read the icon SVG")?;
    let (ico, res) = generate(&svg)?;
    for (path, fresh) in [(ICO, ico), (RES, res)] {
        let target = root.join(path);
        if check {
            if std::fs::read(&target).ok().as_deref() != Some(fresh.as_slice()) {
                bail!("{path} is out of date; run `cargo xtask icons`");
            }
        } else {
            std::fs::write(&target, fresh).with_context(|| format!("cannot write {path}"))?;
            println!("wrote {path}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn u16_at(b: &[u8], i: usize) -> u16 {
        u16::from_le_bytes([b[i], b[i + 1]])
    }
    fn u32_at(b: &[u8], i: usize) -> u32 {
        u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
    }

    #[test]
    fn ico_header_lists_every_size() {
        let ico = write_ico(&[(16, vec![1, 2, 3]), (256, vec![4, 5])]);
        assert_eq!(
            (u16_at(&ico, 0), u16_at(&ico, 2), u16_at(&ico, 4)),
            (0, 1, 2)
        );
        assert_eq!(ico[6], 16);
        assert_eq!(ico[22], 0, "256 is stored as 0");
        assert_eq!(u32_at(&ico, 6 + 8), 3);
        assert_eq!(u32_at(&ico, 6 + 12), 38);
        assert_eq!(&ico[38..], &[1, 2, 3, 4, 5]);
    }

    #[test]
    fn res_has_group_and_icons_aligned() {
        let res = write_res(&[(16, vec![9; 5]), (256, vec![8; 7])]);
        assert_eq!(&res[..8], &[0, 0, 0, 0, 32, 0, 0, 0]);
        assert_eq!(&res[8..12], &[0xFF, 0xFF, 0, 0]);
        let mut pos = 32;
        let mut seen = Vec::new();
        while pos < res.len() {
            assert_eq!(pos % 4, 0, "resource starts aligned");
            let data = u32_at(&res, pos) as usize;
            assert_eq!(u32_at(&res, pos + 4), 32);
            let (kind, id) = (u16_at(&res, pos + 10), u16_at(&res, pos + 14));
            seen.push((kind, id));
            if kind == 14 {
                let body = &res[pos + 32..pos + 32 + data];
                assert_eq!(
                    (u16_at(body, 0), u16_at(body, 2), u16_at(body, 4)),
                    (0, 1, 2)
                );
                assert_eq!(body[6], 16);
                assert_eq!(body[6 + 14], 0);
                assert_eq!(u16_at(body, 6 + 12), 1);
                assert_eq!(u16_at(body, 6 + 14 + 12), 2);
            }
            pos += (32 + data).div_ceil(4) * 4;
        }
        assert_eq!(pos, res.len());
        assert_eq!(seen, vec![(3, 1), (3, 2), (14, 1)]);
    }

    #[test]
    fn icons_are_deterministic() {
        let svg = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/icon/dolfterm.svg"),
        )
        .unwrap();
        let first = generate(&svg).unwrap();
        let second = generate(&svg).unwrap();
        assert_eq!(first, second);
        assert!(first.0.len() > 1000);
    }
}
