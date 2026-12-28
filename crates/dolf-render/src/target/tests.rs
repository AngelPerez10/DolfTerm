use dolf_term::Rgb;

use super::clear_color;

#[test]
fn clear_color_is_normalised_and_opaque() {
    assert_eq!(
        clear_color(Rgb {
            r: 0,
            g: 255,
            b: 51
        }),
        [0.0, 1.0, 0.2, 1.0]
    );
}
