//! The OSD as pixels, each see-through on its own: the background by the
//! opacity of the settings, what is on it not at all. Pure arithmetic,
//! tested on any OS.

use crate::icon;
use crate::osd_colors::Colors;
use crate::osd_layout::{Layout, Rect};

/// How many times larger each way text is drawn than it is seen. Its edges
/// are smooth then even where the font has the system draw it without.
pub const SAMPLES: i32 = 4;

/// Rows from the top, each pixel 0xAARRGGBB with the colors multiplied by
/// the alpha. Outside the round corners it is 0.
pub struct Image {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
}

impl Image {
    /// The background and the line around it, `opacity` in percent.
    pub fn window(l: &Layout, c: &Colors, opacity: u32) -> Self {
        let (width, height) = (l.width.max(1), l.height.max(1));
        let line = (l.radius() / 8).max(1);
        let whole = Rect::new(0, 0, width, height);
        let within = Rect::new(line, line, width - line, height - line);
        let radius = l.radius() as f32;
        let part = opacity as f32 / 100.0;
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                let all = covered(x, y, whole, radius);
                let back = covered(x, y, within, (radius - line as f32).max(0.0)).min(all);
                pixels.push(channels(|shift| {
                    let of = |rgb: u32| ((0xff00_0000 | rgb) >> shift & 0xff) as f32;
                    ((of(c.back) * back + of(c.edge) * (all - back)) * part).round() as u32
                }));
            }
        }
        Self { width, height, pixels }
    }

    /// Puts the speaker and the bar on it, where the shape has them. `color`
    /// is that of the bar, 0xRRGGBB.
    pub fn level(&mut self, l: &Layout, c: &Colors, percent: u32, muted: bool, color: u32) {
        if let Some(r) = l.speaker.filter(|r| r.width() > 0) {
            let draw = if muted { icon::speaker_muted } else { icon::speaker };
            let rgba = draw(r.width() as u32, [0xff; 3]);
            for (i, texel) in rgba.chunks_exact(4).enumerate() {
                let (x, y) = (i as i32 % r.width(), i as i32 / r.width());
                self.over(r.left + x, r.top + y, c.text, u32::from(texel[3]));
            }
        }
        let (Some(track), Some(full)) = (l.track, l.filled(percent)) else {
            return;
        };
        let round = |r: Rect| r.width().min(r.height()) as f32 / 2.0;
        let color = if muted { c.muted } else { color };
        for y in track.top..track.bottom {
            for x in track.left..track.right {
                let all = covered(x, y, track, round(track));
                if all == 0.0 {
                    continue;
                }
                // Mixed first, so the empty part does not show through at
                // the edge of the filled one.
                let filled = (covered(x, y, full, round(full)) / all).min(1.0);
                let rgb = channels(|shift| {
                    let of = |rgb: u32| (rgb >> shift & 0xff) as f32;
                    (of(color) * filled + of(c.empty) * (1.0 - filled)).round() as u32
                });
                self.over(x, y, rgb, (all * 255.0).round() as u32);
            }
        }
    }

    /// Puts text in `area` on it. `large` is the text in white on black, the
    /// area [`SAMPLES`] times as large each way, rows from the top.
    pub fn text(&mut self, area: Rect, large: &[u32], rgb: u32) {
        let (width, samples) = ((area.width() * SAMPLES) as usize, SAMPLES as usize);
        for y in 0..area.height() {
            for x in 0..area.width() {
                let (left, top) = (x as usize * samples, y as usize * samples);
                let sum: u32 = (top..top + samples)
                    .flat_map(|row| &large[row * width + left..][..samples])
                    .map(|pixel| pixel >> 8 & 0xff)
                    .sum();
                let of = (SAMPLES * SAMPLES) as u32;
                self.over(area.left + x, area.top + y, rgb, (sum + of / 2) / of);
            }
        }
    }

    /// Mixes the opaque `rgb` over the pixel at (x, y); `cover` is 0 to 255.
    fn over(&mut self, x: i32, y: i32, rgb: u32, cover: u32) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return;
        }
        let at = &mut self.pixels[(y * self.width + x) as usize];
        let old = *at;
        *at = channels(|shift| {
            let new = (0xff00_0000 | rgb) >> shift & 0xff;
            (new * cover + (old >> shift & 0xff) * (255 - cover) + 127) / 255
        });
    }
}

/// Where the line under the letters goes in an area `height` high, for
/// letters that rise `rise` over it to be in the middle. Both as large as
/// text is drawn; the line is between two of the pixels seen, which keeps
/// the letters' feet sharp.
pub fn baseline(height: i32, rise: i32) -> i32 {
    (height + rise + SAMPLES).div_euclid(2 * SAMPLES) * SAMPLES
}

/// Puts a pixel together, each channel made from its place in it.
fn channels(of: impl Fn(u32) -> u32) -> u32 {
    of(24) << 24 | of(16) << 16 | of(8) << 8 | of(0)
}

/// How much of the pixel at (x, y) is within `r` with round corners, 0.0 to
/// 1.0.
fn covered(x: i32, y: i32, r: Rect, radius: f32) -> f32 {
    // From the pixel's middle to the middle of the nearest corner's circle,
    // negative towards the middle of `r`.
    let past = |at: i32, from: i32, to: i32| {
        let at = at as f32 + 0.5;
        (from as f32 + radius - at).max(at - (to as f32 - radius))
    };
    let (dx, dy) = (past(x, r.left, r.right), past(y, r.top, r.bottom));
    let out = if dx > 0.0 && dy > 0.0 { (dx * dx + dy * dy).sqrt() } else { dx.max(dy) };
    (radius - out + 0.5).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::osd_layout::Shape;

    const BLUE: u32 = 0x0078d4;
    const SHAPES: [Shape; 4] =
        [Shape::Horizontal, Shape::Vertical, Shape::Number, Shape::Message];
    /// The sizes of the settings at 100% to 200% of the screen.
    const SCALES: [i32; 9] = [75, 93, 100, 125, 150, 175, 200, 300, 400];

    fn dark() -> Colors {
        Colors::new(true, None)
    }

    fn at(image: &Image, x: i32, y: i32) -> u32 {
        image.pixels[(y * image.width + x) as usize]
    }

    /// The bar on an opaque window.
    fn bar(shape: Shape, scale: i32, percent: u32, muted: bool) -> (Layout, Image) {
        let l = Layout::new(shape, scale);
        let mut image = Image::window(&l, &dark(), 100);
        image.level(&l, &dark(), percent, muted, BLUE);
        (l, image)
    }

    #[test]
    fn only_the_corners_let_a_click_through() {
        for scale in SCALES {
            for shape in SHAPES {
                let l = Layout::new(shape, scale);
                for (opacity, alpha) in [(20, 51), (92, 235), (100, 255)] {
                    let image = Image::window(&l, &dark(), opacity);
                    let (w, h, r) = (l.width, l.height, l.radius());
                    assert_eq!(image.pixels.len() as i32, w * h);
                    for y in 0..h {
                        for x in 0..w {
                            let corner = x.min(w - 1 - x) < r && y.min(h - 1 - y) < r;
                            let found = at(&image, x, y) >> 24;
                            assert!(found == alpha || corner && found < alpha, "{shape:?} {scale} {x} {y}");
                            // The same in all four corners.
                            assert_eq!(at(&image, x, y), at(&image, w - 1 - x, y));
                            assert_eq!(at(&image, x, y), at(&image, x, h - 1 - y));
                        }
                    }
                    assert_eq!(at(&image, 0, 0), 0);
                }
            }
        }
    }

    #[test]
    fn a_line_goes_around_the_background() {
        for (scale, line) in [(75, 1), (100, 1), (150, 1), (200, 2), (400, 4)] {
            let l = Layout::new(Shape::Message, scale);
            let image = Image::window(&l, &dark(), 100);
            for i in 0..line {
                assert_eq!(at(&image, i, l.height / 2), 0xff3b3b3b);
                assert_eq!(at(&image, l.width / 2, l.height - 1 - i), 0xff3b3b3b);
            }
            assert_eq!(at(&image, line, l.height / 2), 0xff202020);
            // Multiplied by the alpha.
            let image = Image::window(&l, &dark(), 50);
            assert_eq!(at(&image, line, l.height / 2), 0x80101010);
        }
    }

    #[test]
    fn corners_have_no_steps() {
        let l = Layout::new(Shape::Horizontal, 100);
        let image = Image::window(&l, &dark(), 100);
        // Along each row the alpha only rises, over pixels in between.
        for y in 0..l.radius() {
            let row: Vec<u32> = (0..l.radius()).map(|x| at(&image, x, y) >> 24).collect();
            assert!(row.windows(2).all(|p| p[0] <= p[1]), "{row:?}");
            assert!(row.iter().any(|a| (1..255).contains(a)), "{row:?}");
        }
    }

    #[test]
    fn the_bar_is_filled_up_to_the_percent() {
        for scale in SCALES {
            let (l, image) = bar(Shape::Horizontal, scale, 50, false);
            let (track, full) = (l.track.unwrap(), l.filled(50).unwrap());
            let (y, half) = ((track.top + track.bottom) / 2, track.height() / 2);
            assert_eq!(at(&image, track.left + half, y), 0xff000000 | BLUE);
            assert_eq!(at(&image, full.right - half - 1, y), 0xff000000 | BLUE);
            assert_eq!(at(&image, full.right, y), 0xff505050);
            assert_eq!(at(&image, track.right - half - 1, y), 0xff505050);
            assert_eq!(at(&image, track.right, y), 0xff202020);

            let (l, image) = bar(Shape::Vertical, scale, 25, true);
            let (track, full) = (l.track.unwrap(), l.filled(25).unwrap());
            let (x, half) = ((track.left + track.right) / 2, track.width() / 2);
            assert_eq!(at(&image, x, track.bottom - half - 1), 0xff808080);
            assert_eq!(at(&image, x, full.top - 1), 0xff505050);
        }
    }

    #[test]
    fn the_ends_of_the_bar_are_round() {
        for percent in [0, 1, 2, 50, 99, 100] {
            let (l, image) = bar(Shape::Horizontal, 200, percent, false);
            let track = l.track.unwrap();
            for x in [track.left, track.right - 1] {
                // Little of the bar in the corner, more in the middle.
                let far = |y: i32| {
                    let pixel = at(&image, x, y);
                    [16, 8, 0].map(|s| (pixel >> s & 0xff).abs_diff(0x20)).into_iter().max().unwrap()
                };
                assert!(far(track.top) * 4 < far(track.top + track.height() / 2), "{percent} {x}");
            }
        }
        // Full, nothing of the empty bar is left at its edge.
        let full = bar(Shape::Horizontal, 200, 100, false).1;
        assert!(full.pixels.iter().all(|&p| p & 0xff != 0x50 || p >> 16 & 0xff != 0x50));
    }

    #[test]
    fn what_is_on_the_window_is_opaque() {
        let l = Layout::new(Shape::Horizontal, 100);
        let c = Colors::new(false, None);
        let mut image = Image::window(&l, &c, 20);
        image.level(&l, &c, 50, false, BLUE);
        let (speaker, track) = (l.speaker.unwrap(), l.track.unwrap());
        assert_eq!(at(&image, speaker.left + 3, speaker.top + 10), 0xff000000);
        assert_eq!(at(&image, track.left + 10, track.top + 1), 0xff000000 | BLUE);
        let white = vec![0x00ff_ffff; (l.text.width() * l.text.height() * SAMPLES * SAMPLES) as usize];
        image.text(l.text, &white, c.text_muted);
        assert_eq!(at(&image, l.text.left, 20), 0xff00_0000 | c.text_muted);
        assert_eq!(at(&image, l.text.left - 1, 20), at(&image, 5, 20));
    }

    #[test]
    fn text_goes_from_the_background_to_its_color() {
        let l = Layout::new(Shape::Message, 100);
        let width = l.text.width() * SAMPLES;
        // Each pixel seen has one more of its samples white than the last.
        let large: Vec<u32> = (0..width * l.text.height() * SAMPLES)
            .map(|i| {
                let (x, y) = (i % width, i / width);
                let white = y % SAMPLES * SAMPLES + x % SAMPLES < x / SAMPLES;
                if white { 0x00ff_ffff } else { 0 }
            })
            .collect();
        for back in [0x202020, 0xf7f7f7, 0xff0000, 0x808080] {
            let c = Colors::new(true, Some(back));
            for opacity in [20, 60, 100] {
                let empty = Image::window(&l, &c, opacity);
                let mut image = Image::window(&l, &c, opacity);
                image.text(l.text, &large, c.text);
                let seen = |i: i32| at(&image, l.text.left + i, 20);
                assert_eq!(seen(0), at(&empty, l.text.left, 20));
                assert_eq!(seen(16), 0xff00_0000 | c.text);
                for shift in [24, 16, 8, 0] {
                    let of = |i: i32| (seen(i) >> shift & 0xff) as f32;
                    for i in 0..=16 {
                        let even = of(0) + (of(16) - of(0)) * i as f32 / 16.0;
                        assert!((of(i) - even).abs() <= 1.0, "{back:06x} {opacity} {i}");
                    }
                }
                // The colors never exceed the alpha they are multiplied by.
                for p in &image.pixels {
                    assert!([16, 8, 0].iter().all(|shift| p >> shift & 0xff <= p >> 24), "{p:08x}");
                }
            }
        }
    }

    #[test]
    fn letters_stand_on_a_pixel_in_the_middle() {
        // 15 px letters, their digits 42 of 60 high, in 44 px.
        assert_eq!(baseline(44 * SAMPLES, 42), 27 * SAMPLES);
        for height in 20..200 {
            for rise in 20..200 {
                let line = baseline(height * SAMPLES, rise);
                assert_eq!(line % SAMPLES, 0);
                let off = 2 * line - rise - height * SAMPLES;
                assert!(off.abs() <= SAMPLES, "{height} {rise}: {line}");
            }
        }
    }

    #[test]
    fn a_window_of_almost_nothing() {
        let l = Layout::new(Shape::Horizontal, 1);
        let mut image = Image::window(&l, &dark(), 92);
        image.level(&l, &dark(), 50, false, BLUE);
        assert_eq!((image.width, image.height, image.pixels.len()), (2, 1, 2));
    }
}
