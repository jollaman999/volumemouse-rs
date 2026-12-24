//! The OSD's colors other than the bar's, made from its background. Pure
//! arithmetic, the same on every OS and tested on any.

/// The backgrounds of the themes, 0xRRGGBB.
const DARK: u32 = 0x202020;
const LIGHT: u32 = 0xf7f7f7;

/// How far each goes from the background to the text, in thousandths.
const TEXT_MUTED: u32 = 574;
const EMPTY: u32 = 215;
const MUTED: u32 = 430;
const EDGE: u32 = 120;

/// The least contrast text can be read at, by WCAG 2.
const READABLE: f64 = 4.5;

/// Each is 0xRRGGBB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    pub back: u32,
    /// The text and the speaker.
    pub text: u32,
    /// The number while muted.
    pub text_muted: u32,
    /// The bar where it is not filled.
    pub empty: u32,
    /// The filled part of the bar while muted.
    pub muted: u32,
    /// The line around the window.
    pub edge: u32,
}

impl Colors {
    /// For a dark or a light theme, or for the background chosen in place of
    /// the theme's.
    pub fn new(dark: bool, chosen: Option<u32>) -> Self {
        let back = chosen.unwrap_or(if dark { DARK } else { LIGHT });
        // Where white cannot be read, black can: their contrasts with one
        // color multiply to 21.
        let text = if contrast(0xff_ffff, back) >= READABLE { 0xff_ffff } else { 0 };
        let muted_text = (TEXT_MUTED..=1000).map(|part| between(back, text, part));
        Self {
            back,
            text,
            text_muted: muted_text.into_iter().find(|&c| contrast(c, back) >= READABLE).unwrap_or(text),
            empty: between(back, text, EMPTY),
            muted: between(back, text, MUTED),
            edge: between(back, text, EDGE),
        }
    }
}

/// The color `part` thousandths of the way from `a` to `b`.
fn between(a: u32, b: u32, part: u32) -> u32 {
    let of = |shift: u32| {
        let (a, b) = (a >> shift & 0xff, b >> shift & 0xff);
        ((a * (1000 - part) + b * part + 500) / 1000) << shift
    };
    of(16) | of(8) | of(0)
}

/// The contrast of two colors by WCAG 2, 1 to 21.
fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn luminance(rgb: u32) -> f64 {
    let linear = |shift: u32| {
        let c = f64::from(rgb >> shift & 0xff) / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dark_theme_has_the_colors_of_old() {
        let c = Colors::new(true, None);
        assert_eq!((c.back, c.empty, c.muted), (0x202020, 0x505050, 0x808080));
        assert_eq!((c.text, c.text_muted), (0xffffff, 0xa0a0a0));
        assert_eq!(c.edge, 0x3b3b3b);
    }

    #[test]
    fn a_light_theme_is_dark_on_light() {
        let c = Colors::new(false, None);
        assert_eq!((c.back, c.text), (0xf7f7f7, 0));
        assert!(luminance(c.text_muted) < luminance(c.muted));
        assert!(luminance(c.muted) < luminance(c.empty));
        assert!(luminance(c.empty) < luminance(c.edge));
    }

    #[test]
    fn a_chosen_background_goes_before_the_theme() {
        for back in [0x202020, 0xffffff, 0x1e293b] {
            assert_eq!(Colors::new(true, Some(back)), Colors::new(false, Some(back)));
            assert_eq!(Colors::new(true, Some(back)).back, back);
        }
    }

    /// gnome/tests/test.js has the same cases for the colors made there.
    #[test]
    fn colors_of_some_backgrounds() {
        for (chosen, dark, colors) in [
            (None, true, [0x202020, 0xffffff, 0xa0a0a0, 0x505050, 0x808080, 0x3b3b3b]),
            (None, false, [0xf7f7f7, 0x000000, 0x696969, 0xc2c2c2, 0x8d8d8d, 0xd9d9d9]),
            (Some(0x000000), false, [0x000000, 0xffffff, 0x929292, 0x373737, 0x6e6e6e, 0x1f1f1f]),
            (Some(0xffffff), true, [0xffffff, 0x000000, 0x6d6d6d, 0xc8c8c8, 0x919191, 0xe0e0e0]),
            (Some(0x0000ff), true, [0x0000ff, 0xffffff, 0xb5b5ff, 0x3737ff, 0x6e6eff, 0x1f1fff]),
            (Some(0x787878), true, [0x787878, 0x000000, 0x090909, 0x5e5e5e, 0x444444, 0x6a6a6a]),
        ] {
            let c = Colors::new(dark, chosen);
            let got = [c.back, c.text, c.text_muted, c.empty, c.muted, c.edge];
            assert_eq!(got, colors, "{chosen:06x?}");
        }
    }

    #[test]
    fn contrasts() {
        assert!((contrast(0, 0xffffff) - 21.0).abs() < 1e-9);
        assert!((contrast(0x777777, 0xffffff) - 4.48).abs() < 0.01);
        assert_eq!(contrast(0x123456, 0x123456), 1.0);
    }

    #[test]
    fn text_can_be_read_on_every_background() {
        // Every gray, and the colors in steps of 15.
        let grays = (0..=0xff).map(|v| v << 16 | v << 8 | v);
        let steps = || (0..=0xff_u32).step_by(15);
        let colors = steps().flat_map(|r| steps().flat_map(move |g| steps().map(move |b| r << 16 | g << 8 | b)));
        for back in grays.chain(colors) {
            let c = Colors::new(true, Some(back));
            for text in [c.text, c.text_muted] {
                assert!(contrast(text, back) >= 4.5, "{text:06x} on {back:06x}");
            }
        }
        for dark in [true, false] {
            let c = Colors::new(dark, None);
            assert!(contrast(c.text, c.back) >= 4.5 && contrast(c.text_muted, c.back) >= 4.5);
        }
    }
}
