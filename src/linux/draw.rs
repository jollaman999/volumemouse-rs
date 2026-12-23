//! Draws the OSD into pixels, for X11 and Wayland alike.

use std::sync::Arc;

use eframe::egui::epaint::text::{
    FontData, FontDefinitions, Fonts, LayoutJob, TextFormat, TextOptions, TextWrapping,
    VariationCoords, ViewportKey,
};
use eframe::egui::{Color32, FontFamily, FontId};

use crate::icon;
use crate::osd_layout::{Content, Layout, Rect, Shape};
use crate::ui::{self, FontFile};

/// 0xRRGGBB.
const BACKGROUND: u32 = 0x202020;
const TRACK_EMPTY: u32 = 0x505050;
const TRACK_MUTED: u32 = 0x808080;
const TEXT_COLOR: u32 = 0xffffff;
const TEXT_MUTED: u32 = 0xa0a0a0;
/// Of the whole window.
const ALPHA: u32 = 235;
/// Semibold, in fonts that hold more than one weight.
const WEIGHT: f32 = 600.0;

/// Rows from the top, each pixel 0xAARRGGBB with the colors multiplied by
/// the alpha. Outside the round corners it is 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

impl Image {
    /// Mixes `rgb` over the pixel at (x, y); `cover` is 0 to 255.
    fn mix(&mut self, x: i32, y: i32, rgb: u32, cover: u32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let at = &mut self.pixels[(y * self.width as i32 + x) as usize];
        *at = channels(|shift| {
            ((rgb >> shift & 0xff) * cover + (*at >> shift & 0xff) * (255 - cover) + 127) / 255
        });
    }

    fn fill(&mut self, r: Rect, rgb: u32) {
        for y in r.top..r.bottom {
            for x in r.left..r.right {
                self.mix(x, y, rgb, 255);
            }
        }
    }

    /// Makes the window see-through by [`ALPHA`], and fully so outside
    /// corners of `radius`.
    fn cut(&mut self, radius: i32) {
        let (w, h) = (self.width as i32, self.height as i32);
        for (i, at) in self.pixels.iter_mut().enumerate() {
            let (x, y) = (i as i32 % w, i as i32 / w);
            let alpha = (ALPHA * corner(x, y, w, h, radius) + 127) / 255;
            let rgb = *at;
            *at = alpha << 24 | channels(|shift| ((rgb >> shift & 0xff) * alpha + 127) / 255);
        }
    }
}

/// Puts red, green and blue together, each made from its place in a pixel.
fn channels(of: impl Fn(u32) -> u32) -> u32 {
    [16, 8, 0].into_iter().map(|shift| of(shift) << shift).sum()
}

/// How much of the pixel at (x, y) is within the round corners, 0 to 255.
fn corner(x: i32, y: i32, w: i32, h: i32, radius: i32) -> u32 {
    // From the pixel's middle to the middle of the corner's circle.
    let past = |at: i32, size: i32| {
        let at = at as f32 + 0.5;
        (radius as f32 - at).max(at - (size - radius) as f32).max(0.0)
    };
    let (dx, dy) = (past(x, w), past(y, h));
    if dx == 0.0 || dy == 0.0 {
        return 255;
    }
    ((radius as f32 - dx.hypot(dy) + 0.5).clamp(0.0, 1.0) * 255.0).round() as u32
}

/// Draws the window in each of its shapes. Keeps the fonts read.
pub struct Painter {
    definitions: FontDefinitions,
    fonts: Fonts,
    /// Font files not read yet, the next one last.
    unread: Vec<FontFile>,
}

impl Painter {
    /// `fonts` are files, best first. The first that can be read draws the
    /// text; the others are only read for letters it lacks. Without any,
    /// egui's own font is left.
    pub fn new(fonts: &[FontFile]) -> Self {
        let definitions = FontDefinitions::default();
        let mut painter = Self {
            fonts: Fonts::new(TextOptions::default(), definitions.clone()),
            definitions,
            unread: fonts.iter().rev().cloned().collect(),
        };
        painter.read_next(0);
        painter
    }

    /// Reads the next font file that can be, to try after the first
    /// `place` fonts. False when none is left.
    fn read_next(&mut self, place: usize) -> bool {
        while let Some(FontFile { path, index }) = self.unread.pop() {
            let Some(bytes) = std::fs::read(&path).ok().filter(|b| ui::readable(b, index)) else {
                continue;
            };
            let name = path.to_string_lossy().into_owned();
            let data = Arc::new(FontData { index, ..FontData::from_owned(bytes) });
            self.definitions.font_data.insert(name.clone(), data);
            let family = self.definitions.families.entry(FontFamily::Proportional).or_default();
            family.insert(place.min(family.len()), name);
            self.fonts = Fonts::new(TextOptions::default(), self.definitions.clone());
            return true;
        }
        false
    }

    /// The window as `layout` has it. `color` is that of the bar, 0xRRGGBB.
    pub fn image(&mut self, layout: &Layout, content: &Content, color: u32) -> Image {
        let (width, height) = (layout.width.max(1) as u32, layout.height.max(1) as u32);
        let pixels = vec![BACKGROUND; (width * height) as usize];
        let mut image = Image { width, height, pixels };
        match content {
            Content::Level { percent, muted } => {
                draw_level(&mut image, layout, *percent, *muted, color);
                let color = if *muted { TEXT_MUTED } else { TEXT_COLOR };
                self.draw_text(&mut image, layout, &format!("{percent}%"), color);
            }
            Content::Message(text) => {
                let mut read = 1;
                let font = FontId::proportional(layout.font() as f32);
                while !self.fonts.has_glyphs(&font, text) && self.read_next(read) {
                    read += 1;
                }
                self.draw_text(&mut image, layout, text, TEXT_COLOR);
            }
        }
        image.cut(layout.radius());
        image
    }

    /// One line in the layout's area for it, cut short with an ellipsis
    /// where it is too long.
    fn draw_text(&mut self, image: &mut Image, l: &Layout, text: &str, rgb: u32) {
        let format = TextFormat {
            font_id: FontId::proportional(l.font().max(1) as f32),
            color: Color32::WHITE,
            coords: VariationCoords::new([(b"wght", WEIGHT)]),
            ..Default::default()
        };
        let mut job = LayoutJob::single_section(text.replace(['\n', '\r'], " "), format);
        if l.shape == Shape::Message {
            job.wrap = TextWrapping {
                max_width: l.text.width() as f32,
                max_rows: 1,
                break_anywhere: true,
                ..Default::default()
            };
        }
        self.fonts.begin_pass(TextOptions::default(), ViewportKey::default());
        let galley = self.fonts.with_pixels_per_point(1.0).layout_job(job);
        let Some(row) = galley.rows.first() else {
            return;
        };
        let ink = row.visuals.mesh_bounds;
        let left = match l.shape {
            Shape::Horizontal | Shape::Number => l.text.right as f32 - row.size.x,
            Shape::Vertical | Shape::Message => {
                l.text.left as f32 + (l.text.width() as f32 - row.size.x) / 2.0
            }
        };
        // A number is centred by what is seen of it, next to the speaker.
        // Other text is not: its line would jump with its letters.
        let middle = if l.shape == Shape::Message { row.size.y / 2.0 } else { ink.center().y };
        let top = (l.text.top + l.text.bottom) as f32 / 2.0 - middle;
        let (left, top) = (left.round() as i32, top.round() as i32);

        let atlas = self.fonts.texture_atlas().image();
        for glyph in row.glyphs.iter().filter(|g| !g.uv_rect.is_nothing()) {
            let uv = glyph.uv_rect;
            let at = glyph.pos + uv.offset;
            let (x0, y0) = (left + at.x.round() as i32, top + at.y.round() as i32);
            for v in uv.min[1]..uv.max[1] {
                for u in uv.min[0]..uv.max[0] {
                    let texel = atlas.pixels()[usize::from(v) * atlas.width() + usize::from(u)];
                    let (x, y) = (x0 + i32::from(u - uv.min[0]), y0 + i32::from(v - uv.min[1]));
                    let rgb = if glyph.is_color {
                        let [r, g, b, _] = texel.to_srgba_unmultiplied();
                        u32::from_be_bytes([0, r, g, b])
                    } else {
                        rgb
                    };
                    image.mix(x, y, rgb, u32::from(texel.a()));
                }
            }
        }
    }
}

/// The speaker and the bar, where the shape has them.
fn draw_level(image: &mut Image, l: &Layout, percent: u32, muted: bool, color: u32) {
    if let Some(r) = l.speaker.filter(|r| r.width() > 0) {
        let size = r.width() as u32;
        let white = [0xff; 3];
        let rgba =
            if muted { icon::speaker_muted(size, white) } else { icon::speaker(size, white) };
        for (i, texel) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = (i as i32 % r.width(), i as i32 / r.width());
            image.mix(r.left + x, r.top + y, TEXT_COLOR, u32::from(texel[3]));
        }
    }
    if let (Some(track), Some(full)) = (l.track, l.filled(percent)) {
        image.fill(track, TRACK_EMPTY);
        image.fill(full, if muted { TRACK_MUTED } else { color });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLUE: u32 = 0x0078d4;

    fn level(shape: Shape, scale: i32, percent: u32, muted: bool) -> (Layout, Image) {
        let l = Layout::new(shape, scale);
        let image = Painter::new(&[]).image(&l, &Content::Level { percent, muted }, BLUE);
        (l, image)
    }

    fn at(image: &Image, x: i32, y: i32) -> u32 {
        image.pixels[(y * image.width as i32 + x) as usize]
    }

    /// An opaque color as it is in the see-through window.
    fn seen(rgb: u32) -> u32 {
        ALPHA << 24 | channels(|shift| ((rgb >> shift & 0xff) * ALPHA + 127) / 255)
    }

    /// The box around what differs from the background within `r`.
    fn ink(image: &Image, r: Rect) -> Option<Rect> {
        let mut found: Option<Rect> = None;
        for y in r.top..r.bottom {
            for x in r.left..r.right {
                if at(image, x, y) != seen(BACKGROUND) {
                    let f = found.get_or_insert(Rect::new(x, y, x + 1, y + 1));
                    *f = Rect::new(f.left.min(x), f.top, f.right.max(x + 1), y + 1);
                }
            }
        }
        found
    }

    #[test]
    fn corners_are_cut_and_colors_multiplied() {
        for scale in [75, 100, 150, 200, 400] {
            for shape in [Shape::Horizontal, Shape::Vertical, Shape::Number] {
                let (l, image) = level(shape, scale, 40, false);
                assert_eq!(image.pixels.len() as i32, l.width * l.height);
                for (x, y) in [(0, 0), (l.width - 1, 0), (0, l.height - 1), (l.width - 1, l.height - 1)] {
                    assert_eq!(at(&image, x, y), 0);
                }
                assert_eq!(at(&image, l.width / 2, 0), seen(BACKGROUND));
                assert_eq!(at(&image, 0, l.height / 2), seen(BACKGROUND));
                for p in &image.pixels {
                    let alpha = p >> 24;
                    assert!([16, 8, 0].iter().all(|shift| p >> shift & 0xff <= alpha), "{p:08x}");
                }
            }
        }
    }

    #[test]
    fn the_bar_is_filled_up_to_the_percent() {
        let (l, image) = level(Shape::Horizontal, 100, 50, false);
        let (track, full) = (l.track.unwrap(), l.filled(50).unwrap());
        assert_eq!(at(&image, track.left, track.top), seen(BLUE));
        assert_eq!(at(&image, full.right - 1, track.top), seen(BLUE));
        assert_eq!(at(&image, full.right, track.top), seen(TRACK_EMPTY));
        let (l, image) = level(Shape::Vertical, 100, 25, true);
        let (track, full) = (l.track.unwrap(), l.filled(25).unwrap());
        assert_eq!(at(&image, track.left, track.bottom - 1), seen(TRACK_MUTED));
        assert_eq!(at(&image, track.left, full.top - 1), seen(TRACK_EMPTY));
    }

    #[test]
    fn numbers_fit_and_are_centred() {
        for scale in [75, 100, 125, 150, 175, 200, 300, 400] {
            for shape in [Shape::Horizontal, Shape::Vertical, Shape::Number] {
                for percent in [0, 7, 42, 100] {
                    let (l, image) = level(shape, scale, percent, false);
                    let beyond = l.track.map_or(l.speaker.unwrap().right, |t| t.right);
                    let around = match shape {
                        Shape::Vertical => {
                            Rect::new(1, l.radius(), l.width - 1, l.track.unwrap().top)
                        }
                        _ => Rect::new(beyond, 1, l.width - l.radius(), l.height - 1),
                    };
                    let ink = ink(&image, around).unwrap();
                    assert!(ink.left >= l.text.left && ink.right <= l.text.right, "{ink:?} {l:?}");
                    let off = ink.top + ink.bottom - l.text.top - l.text.bottom;
                    assert!(off.abs() <= 2, "{shape:?} {scale} {percent}: {ink:?} {l:?}");
                }
            }
        }
    }

    #[test]
    fn a_broken_font_file_is_passed_over() {
        let (folder, files) = ui::font_files("osd");
        let painter = Painter::new(&files);
        let without = Painter::new(&files[..files.len() - 1]);
        std::fs::remove_dir_all(folder).unwrap();
        let first = |p: &Painter| p.definitions.families[&FontFamily::Proportional][0].clone();
        assert_eq!(first(&painter), files.last().unwrap().path.to_string_lossy());
        assert_eq!(painter.definitions.font_data[&first(&painter)].index, 0);
        assert_eq!(without.definitions, FontDefinitions::default());
    }

    #[test]
    fn a_long_message_is_cut_short() {
        let l = Layout::new(Shape::Message, 100);
        let mut painter = Painter::new(&[FontFile { path: "/nonexistent".into(), index: 0 }]);
        for text in ["Speakers", &"Built-in Audio Analog Stereo ".repeat(5), "two\nlines"] {
            let image = painter.image(&l, &Content::Message(text.to_string()), BLUE);
            let ink = ink(&image, Rect::new(1, 8, l.width - 1, l.height - 8)).unwrap();
            assert!(ink.left >= l.text.left - 1 && ink.right <= l.text.right + 1, "{ink:?}");
        }
        let image = painter.image(&l, &Content::Message(String::new()), BLUE);
        assert_eq!(ink(&image, Rect::new(8, 8, l.width - 8, l.height - 8)), None);
    }
}
