//! Golden images, shared by the test binaries that draw.
//!
//! `DOLF_UPDATE_GOLDENS=1` rewrites `tests/golden/*.png`; otherwise every image is compared with
//! its golden with a per-channel tolerance of 8 and at most 0.5 % bad pixels.

use std::path::PathBuf;

use dolf_render::testing::{images_match, read_png, write_png};

pub(crate) struct Image {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(format!("{name}.png"))
}

pub(crate) fn updating_goldens() -> bool {
    std::env::var_os("DOLF_UPDATE_GOLDENS").is_some_and(|v| v == "1")
}

/// Writes the golden (`DOLF_UPDATE_GOLDENS=1`) or compares `img` with it.
pub(crate) fn check_golden(name: &str, img: &Image) {
    let path = golden_path(name);
    if updating_goldens() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_png(&path, img.width, img.height, &img.rgba).unwrap();
        return;
    }
    let (w, h, golden) = read_png(&path)
        .unwrap_or_else(|e| panic!("missing golden {name} ({e}); run with DOLF_UPDATE_GOLDENS=1"));
    assert_eq!(
        (w, h),
        (img.width, img.height),
        "golden {name}: size differs"
    );
    let max_bad = (img.width as usize * img.height as usize) / 200;
    if !images_match(&img.rgba, &golden, 8, max_bad) {
        let actual = std::env::temp_dir().join(format!("dolf-{name}.actual.png"));
        write_png(&actual, img.width, img.height, &img.rgba).unwrap();
        panic!("golden {name} differs; actual image written to the temp directory");
    }
}
