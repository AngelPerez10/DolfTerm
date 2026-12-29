use dolf_term::{
    CellFlags, CursorShape, GridSize, RenderCursor, RenderFrame, Rgb, Scroll, Terminal,
    TerminalConfig,
};

fn term(cols: u16, rows: u16) -> Terminal {
    Terminal::new(GridSize::new(cols, rows), &TerminalConfig::default())
}

fn frame(t: &Terminal) -> RenderFrame {
    let mut f = RenderFrame::default();
    t.render_into(&mut f);
    f
}

#[test]
fn frame_has_grid_dimensions() {
    let f = frame(&term(10, 3));
    assert_eq!((f.cols, f.rows, f.cells.len()), (10, 3, 30));
}

#[test]
fn sgr_colors_are_resolved() {
    let mut t = term(10, 2);
    t.advance(b"\x1b[31mA\x1b[38;2;1;2;3mB\x1b[48;5;21mC\x1b[0mD");
    let f = frame(&t);
    let r = f.row(0);
    assert_eq!(
        r[0].fg,
        Rgb {
            r: 0xf8,
            g: 0x71,
            b: 0x71
        }
    );
    assert_eq!(r[1].fg, Rgb { r: 1, g: 2, b: 3 });
    assert_eq!(
        r[2].bg,
        Rgb {
            r: 0,
            g: 0,
            b: 0xff
        }
    );
    assert_eq!(
        r[3].fg,
        Rgb {
            r: 0xe5,
            g: 0xe5,
            b: 0xe5
        }
    );
    assert_eq!(r[3].bg, Rgb::default());
}

#[test]
fn inverse_is_applied() {
    let mut t = term(5, 1);
    t.advance(b"\x1b[7mX");
    let c = frame(&t).row(0)[0];
    assert!(c.flags.contains(CellFlags::INVERSE));
    assert_eq!(
        (c.fg, c.bg),
        (
            Rgb::default(),
            Rgb {
                r: 0xe5,
                g: 0xe5,
                b: 0xe5
            }
        )
    );
}

#[test]
fn bold_and_underline_flags() {
    let mut t = term(5, 1);
    t.advance(b"\x1b[1;4mX");
    let c = frame(&t).row(0)[0];
    assert!(c.flags.contains(CellFlags::BOLD) && c.flags.contains(CellFlags::UNDERLINE));
}

#[test]
fn wide_char_uses_two_cells() {
    let mut t = term(6, 1);
    t.advance("日x".as_bytes());
    let r = frame(&t).row(0).to_vec();
    assert_eq!(r[0].ch, '日');
    assert!(r[0].flags.contains(CellFlags::WIDE));
    assert!(r[1].flags.contains(CellFlags::WIDE_SPACER));
    assert_eq!(r[1].ch, ' ');
    assert_eq!(r[2].ch, 'x');
}

#[test]
fn osc4_palette_override_is_reflected() {
    let mut t = term(5, 1);
    t.advance(b"\x1b]4;1;rgb:10/20/30\x07\x1b[31mR");
    assert_eq!(
        frame(&t).row(0)[0].fg,
        Rgb {
            r: 0x10,
            g: 0x20,
            b: 0x30
        }
    );
}

#[test]
fn plain_cells_follow_dynamic_colours_on_each_snapshot() {
    let mut t = term(12, 2);
    t.advance(b"A\tB\x1b[8mC\x1b[m");
    let mut f = frame(&t);
    let original = f.cells.clone();
    assert_eq!(f.row(0)[1].ch, ' ');
    assert_eq!(f.row(0)[8].ch, 'B');
    assert!(f.row(0)[9].flags.contains(CellFlags::HIDDEN));

    t.advance(b"\x1b]10;rgb:12/34/56\x07\x1b]11;rgb:21/43/65\x07");
    t.render_into(&mut f);
    for cell in &f.cells {
        assert_eq!(
            cell.fg,
            Rgb {
                r: 0x12,
                g: 0x34,
                b: 0x56
            }
        );
        assert_eq!(
            cell.bg,
            Rgb {
                r: 0x21,
                g: 0x43,
                b: 0x65
            }
        );
    }

    t.advance(b"\x1b]110\x07\x1b]111\x07");
    t.render_into(&mut f);
    assert_eq!(f.cells, original);
}

#[test]
fn cursor_position_and_visibility() {
    let mut t = term(10, 3);
    t.advance(b"ab\r\ncd");
    assert_eq!(
        frame(&t).cursor,
        Some(RenderCursor {
            row: 1,
            col: 2,
            shape: CursorShape::Block
        })
    );
    t.advance(b"\x1b[?25l");
    assert_eq!(frame(&t).cursor, None);
}

#[test]
fn cursor_shape_follows_decscusr() {
    let mut t = term(5, 1);
    t.advance(b"\x1b[6 q");
    assert_eq!(frame(&t).cursor.map(|c| c.shape), Some(CursorShape::Beam));
}

#[test]
fn cursor_hidden_while_scrolled_into_history() {
    let mut t = term(5, 2);
    t.advance(b"1\r\n2\r\n3\r\n4");
    t.scroll(Scroll::Lines(1));
    assert_eq!(frame(&t).cursor, None);
}

#[test]
fn render_into_reuses_allocation() {
    let t = term(80, 24);
    let mut f = RenderFrame::default();
    t.render_into(&mut f);
    let cap = f.cells.capacity();
    t.render_into(&mut f);
    assert_eq!(f.cells.capacity(), cap);
}

#[test]
fn dimmed_colour_is_two_thirds_intensity() {
    assert_eq!(
        Rgb {
            r: 0xe5,
            g: 0xcd,
            b: 0
        }
        .dimmed(),
        Rgb {
            r: 153,
            g: 137,
            b: 0
        }
    );
    assert_eq!(
        Rgb {
            r: 255,
            g: 255,
            b: 255
        }
        .dimmed(),
        Rgb {
            r: 170,
            g: 170,
            b: 170
        }
    );
}

#[test]
fn sgr_dim_keeps_the_base_colour_and_sets_the_flag() {
    // The engine never stores Named(Dim*) colours: SGR 2 only sets the flag, and the renderer
    // applies `Rgb::dimmed` to the foreground.
    let mut t = term(5, 1);
    t.advance(b"\x1b[2;31mR");
    let c = frame(&t).row(0)[0];
    assert!(c.flags.contains(CellFlags::DIM));
    assert_eq!(
        c.fg,
        Rgb {
            r: 0xf8,
            g: 0x71,
            b: 0x71
        }
    );
}
