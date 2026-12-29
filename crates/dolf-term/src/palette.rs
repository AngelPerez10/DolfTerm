//! Default xterm 256-colour palette, used to answer OSC 4/10/11/12 queries when the
//! application has not overridden the colour.

/// RGB triple.
pub(crate) type Rgb8 = (u8, u8, u8);

const BASE16: [Rgb8; 16] = [
    (0x92, 0x92, 0x95),
    (0xf8, 0x71, 0x71),
    (0x5b, 0xd4, 0x87),
    (0xef, 0xc8, 0x66),
    (0x4c, 0x9f, 0xfe),
    (0xce, 0x92, 0xe9),
    (0x51, 0xc9, 0xcf),
    (0xe5, 0xe5, 0xe5),
    (0xae, 0xae, 0xaf),
    (0xff, 0x96, 0x96),
    (0x83, 0xe7, 0xa9),
    (0xff, 0xe4, 0x8b),
    (0x91, 0xc5, 0xff),
    (0xea, 0xb5, 0xff),
    (0x89, 0xe9, 0xee),
    (0xff, 0xff, 0xff),
];

/// Default foreground (index 256).
const FOREGROUND: Rgb8 = (0xe5, 0xe5, 0xe5);
/// Default background (index 257).
const BACKGROUND: Rgb8 = (0x00, 0x00, 0x00);

/// Default colour for a terminal colour index: 0..=255 palette, 256 foreground,
/// 257 background, 258 cursor; anything else falls back to the foreground. The dim colours
/// (259..=266, 268) never reach this: `render::resolve_color` derives them from their base.
pub(crate) fn default_color(index: usize) -> Rgb8 {
    match index {
        0..=15 => BASE16[index],
        16..=231 => {
            let n = index - 16;
            let level = |v: usize| {
                if v == 0 {
                    0
                } else {
                    u8::try_from(55 + v * 40).unwrap_or(255)
                }
            };
            (level(n / 36), level(n / 6 % 6), level(n % 6))
        }
        232..=255 => {
            let v = u8::try_from(8 + (index - 232) * 10).unwrap_or(255);
            (v, v, v)
        }
        257 => BACKGROUND,
        _ => FOREGROUND,
    }
}

#[cfg(test)]
mod tests {
    use super::default_color;

    #[test]
    fn cube_and_gray_corners() {
        assert_eq!(default_color(16), (0, 0, 0));
        assert_eq!(default_color(21), (0, 0, 255));
        assert_eq!(default_color(196), (255, 0, 0));
        assert_eq!(default_color(231), (255, 255, 255));
        assert_eq!(default_color(232), (8, 8, 8));
        assert_eq!(default_color(255), (238, 238, 238));
        assert_eq!(default_color(1), (0xf8, 0x71, 0x71));
        assert_eq!(default_color(257), (0, 0, 0));
    }
}
