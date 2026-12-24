//! Draws the OSD into pixels, for X11 and Wayland alike.

use std::sync::Arc;

use eframe::egui::epaint::FontColorTransferFunction;
use eframe::egui::epaint::text::{
    FontData, FontDefinitions, Fonts, LayoutJob, TextFormat, TextOptions, TextWrapping,
    VariationCoords, ViewportKey,
};
use eframe::egui::{Color32, FontFamily, FontId};

use crate::config::{Settings, Theme};
use crate::icon;
use crate::osd_colors::Colors;
use crate::osd_layout::{Content, Layout, Rect, Shape};
use crate::ui::{self, FontFile};

/// Semibold, in fonts that hold more than one weight.
const WEIGHT: f32 = 600.0;

/// What the window is painted with.
#[derive(Clone, Copy)]
pub struct Paint {
    colors: Colors,
    /// The filled part of the bar, 0xRRGGBB.
    bar: u32,
    /// How much of the background shows, 0 to 255. The rest is solid.
    back: u32,
}

impl Paint {
    /// `dark` is what the desktop is, for settings that go by it.
    pub fn new(settings: &Settings, dark: bool) -> Self {
        let dark = match settings.theme {
            Theme::System => dark,
            Theme::Light => false,
            Theme::Dark => true,
        };
        Self {
            colors: Colors::new(dark, settings.osd_back),
            bar: settings.osd_color,
            back: (settings.osd_opacity.min(100) * 255 + 50) / 100,
        }
    }

    /// The same for where nothing can be seen through the window.
    pub fn solid(self) -> Self {
        Self { back: 255, ..self }
    }
}

/// Rows from the top, each pixel 0xAARRGGBB with the colors multiplied by
/// the alpha. Outside the round corners it is 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

impl Image {
    /// Lays `rgb` over the pixel at (x, y); `cover` is 0 to 255.
    fn mix(&mut self, x: i32, y: i32, rgb: u32, cover: u32) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let at = &mut self.pixels[(y * self.width as i32 + x) as usize];
        *at = blend(0xff00_0000 | rgb, *at, cover);
    }

    /// The background, see-through by the paint, with the line around it.
    fn draw_back(&mut self, radius: i32, paint: &Paint) {
        let whole = Rect::new(0, 0, self.width as i32, self.height as i32);
        // A pixel at the radius at 100%, which is 8.
        let line = (radius / 8).max(1);
        let within = Rect::new(line, line, whole.right - line, whole.bottom - line);
        for y in 0..whole.bottom {
            for x in 0..whole.right {
                let inner = part(255.0, cover(x, y, within, (radius - line) as f32));
                let rgb = blend(paint.colors.back, paint.colors.edge, inner);
                self.mix(x, y, rgb, part(paint.back as f32, cover(x, y, whole, radius as f32)));
            }
        }
    }

    /// The bar with round ends, `full` of it in `color`.
    fn draw_bar(&mut self, track: Rect, full: Rect, empty: u32, color: u32) {
        let thick = track.width().min(track.height());
        let radius = thick as f32 / 2.0;
        // As long as it is thick at least, to have its round end; what is
        // then before the start of the bar is left out.
        let end = if track.width() >= track.height() {
            Rect { left: full.left.min(full.right - thick), ..full }
        } else {
            Rect { bottom: full.bottom.max(full.top + thick), ..full }
        };
        let any = full.width() > 0 && full.height() > 0;
        for y in track.top..track.bottom {
            for x in track.left..track.right {
                let whole = cover(x, y, track, radius);
                self.mix(x, y, empty, part(255.0, whole));
                if any {
                    self.mix(x, y, color, part(255.0, whole.min(cover(x, y, end, radius))));
                }
            }
        }
    }

    /// Leaves no pixel see-through in part, for a screen where such ones
    /// come out darker: each is whole or not there.
    pub fn harden(&mut self) {
        for at in &mut self.pixels {
            let alpha = *at >> 24;
            *at = if alpha < 0x80 {
                0
            } else {
                0xff00_0000 | channels([16, 8, 0], |shift| ((*at >> shift & 0xff) * 255 + alpha / 2) / alpha)
            };
        }
    }
}

/// `cover` of 255 parts of `over`, the rest of `under`.
fn blend(over: u32, under: u32, cover: u32) -> u32 {
    channels([24, 16, 8, 0], |shift| {
        ((over >> shift & 0xff) * cover + (under >> shift & 0xff) * (255 - cover) + 127) / 255
    })
}

/// Puts the parts of a pixel together, each made from its place in it.
fn channels<const N: usize>(shifts: [u32; N], of: impl Fn(u32) -> u32) -> u32 {
    shifts.into_iter().map(|shift| of(shift) << shift).sum()
}

fn part(of: f32, cover: f32) -> u32 {
    (of * cover).round() as u32
}

/// How much of the pixel at (x, y) is within `r` with round corners, 0 to 1.
fn cover(x: i32, y: i32, r: Rect, radius: f32) -> f32 {
    // From the pixel's middle to the middle of the corner's circle.
    let past = |at: i32, from: i32, to: i32| {
        let at = at as f32 + 0.5;
        (from as f32 + radius - at).max(at - (to as f32 - radius))
    };
    let (dx, dy) = (past(x, r.left, r.right), past(y, r.top, r.bottom));
    let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
    (0.5 - outside).clamp(0.0, 1.0)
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

    /// The window as `layout` has it.
    pub fn image(&mut self, layout: &Layout, content: &Content, paint: &Paint) -> Image {
        let (width, height) = (layout.width.max(1) as u32, layout.height.max(1) as u32);
        let mut image = Image { width, height, pixels: vec![0; (width * height) as usize] };
        image.draw_back(layout.radius(), paint);
        let colors = &paint.colors;
        match content {
            Content::Level { percent, muted } => {
                draw_level(&mut image, layout, *percent, *muted, paint);
                let color = if *muted { colors.text_muted } else { colors.text };
                self.draw_text(&mut image, layout, &format!("{percent}%"), color, colors);
            }
            Content::Message(text) => {
                let mut read = 1;
                let font = FontId::proportional(layout.font() as f32);
                while !self.fonts.has_glyphs(&font, text) && self.read_next(read) {
                    read += 1;
                }
                self.draw_text(&mut image, layout, text, colors.text, colors);
            }
        }
        image
    }

    /// One line in the layout's area for it, cut short with an ellipsis
    /// where it is too long.
    fn draw_text(&mut self, image: &mut Image, l: &Layout, text: &str, rgb: u32, colors: &Colors) {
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
        // Dark letters come out too bold with what suits light ones.
        let color_transfer_function = if colors.text == 0 {
            FontColorTransferFunction::LIGHT_MODE_DEFAULT
        } else {
            FontColorTransferFunction::DARK_MODE_DEFAULT
        };
        let options = TextOptions { color_transfer_function, ..Default::default() };
        self.fonts.begin_pass(options, ViewportKey::default());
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
fn draw_level(image: &mut Image, l: &Layout, percent: u32, muted: bool, paint: &Paint) {
    let colors = &paint.colors;
    if let Some(r) = l.speaker.filter(|r| r.width() > 0) {
        let size = r.width() as u32;
        let white = [0xff; 3];
        let rgba =
            if muted { icon::speaker_muted(size, white) } else { icon::speaker(size, white) };
        for (i, texel) in rgba.chunks_exact(4).enumerate() {
            let (x, y) = (i as i32 % r.width(), i as i32 / r.width());
            image.mix(r.left + x, r.top + y, colors.text, u32::from(texel[3]));
        }
    }
    if let (Some(track), Some(full)) = (l.track, l.filled(percent)) {
        image.draw_bar(track, full, colors.empty, if muted { colors.muted } else { paint.bar });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLUE: u32 = 0x0078d4;

    /// The default, in a dark theme.
    fn paint() -> Paint {
        Paint::new(&Settings::default(), true)
    }

    fn level(shape: Shape, scale: i32, percent: u32, muted: bool) -> (Layout, Image) {
        painted(shape, scale, percent, muted, &paint())
    }

    fn painted(shape: Shape, scale: i32, percent: u32, muted: bool, paint: &Paint) -> (Layout, Image) {
        let l = Layout::new(shape, scale);
        let image = Painter::new(&[]).image(&l, &Content::Level { percent, muted }, paint);
        (l, image)
    }

    fn at(image: &Image, x: i32, y: i32) -> u32 {
        image.pixels[(y * image.width as i32 + x) as usize]
    }

    /// A color of the background as it is in the see-through window.
    fn seen(rgb: u32, paint: &Paint) -> u32 {
        blend(0xff00_0000 | rgb, 0, paint.back)
    }

    const fn solid(rgb: u32) -> u32 {
        0xff00_0000 | rgb
    }

    /// The box around what differs from the background within `r`.
    fn ink(image: &Image, r: Rect) -> Option<Rect> {
        let mut found: Option<Rect> = None;
        for y in r.top..r.bottom {
            for x in r.left..r.right {
                if at(image, x, y) != seen(paint().colors.back, &paint()) {
                    let f = found.get_or_insert(Rect::new(x, y, x + 1, y + 1));
                    *f = Rect::new(f.left.min(x), f.top, f.right.max(x + 1), y + 1);
                }
            }
        }
        found
    }

    #[test]
    fn corners_are_cut_and_colors_multiplied() {
        let paint = paint();
        for scale in [75, 100, 150, 200, 400] {
            for shape in [Shape::Horizontal, Shape::Vertical, Shape::Number] {
                let (l, image) = level(shape, scale, 40, false);
                assert_eq!(image.pixels.len() as i32, l.width * l.height);
                for (x, y) in [(0, 0), (l.width - 1, 0), (0, l.height - 1), (l.width - 1, l.height - 1)] {
                    assert_eq!(at(&image, x, y), 0);
                }
                // The line around it, as thick on every side.
                let line = (scale / 100).max(1);
                let (right, bottom) = (l.width - 1, l.height - 1);
                for i in 0..=line {
                    let rgb = if i < line { paint.colors.edge } else { paint.colors.back };
                    let (x, y) = (l.width / 2, l.height / 2);
                    for (x, y) in [(x, i), (x, bottom - i), (i, y), (right - i, y)] {
                        assert_eq!(at(&image, x, y), seen(rgb, &paint), "{shape:?} {scale} {x} {y}");
                    }
                }
                for p in &image.pixels {
                    let alpha = p >> 24;
                    assert!([16, 8, 0].iter().all(|shift| p >> shift & 0xff <= alpha), "{p:08x}");
                }
            }
        }
    }

    #[test]
    fn the_background_alone_is_see_through() {
        for (osd_opacity, alpha) in [(20, 51), (60, 153), (92, 235), (100, 255)] {
            for (theme, osd_back) in [(Theme::Light, None), (Theme::Dark, None), (Theme::Dark, Some(0xffe08a))] {
                let settings = Settings { osd_opacity, theme, osd_back, ..Settings::default() };
                let paint = Paint::new(&settings, false);
                let (l, image) = painted(Shape::Horizontal, 200, 50, false, &paint);
                let (track, full) = (l.track.unwrap(), l.filled(50).unwrap());
                let middle = l.height / 2;
                assert_eq!(at(&image, track.left - 4, middle) >> 24, alpha);
                assert_eq!(at(&image, track.left - 4, middle), seen(paint.colors.back, &paint));
                assert_eq!(at(&image, full.left + 20, middle), solid(BLUE));
                assert_eq!(at(&image, full.right + 20, middle), solid(paint.colors.empty));
                // The speaker's box and the thickest of the number.
                let speaker = l.speaker.unwrap();
                assert_eq!(at(&image, speaker.left + speaker.width() / 5, middle), solid(paint.colors.text));
                let rows = l.text.top..l.text.bottom;
                let mut text = rows.flat_map(|y| (l.text.left..l.text.right).map(move |x| (x, y)));
                assert!(text.any(|(x, y)| at(&image, x, y) == solid(paint.colors.text)));
            }
        }
    }

    #[test]
    fn the_theme_chosen_goes_before_the_desktops() {
        for (theme, dark, back) in [
            (Theme::System, true, 0x202020),
            (Theme::System, false, 0xf7f7f7),
            (Theme::Light, true, 0xf7f7f7),
            (Theme::Dark, false, 0x202020),
        ] {
            let settings = Settings { theme, ..Settings::default() };
            assert_eq!(Paint::new(&settings, dark).colors.back, back, "{theme:?} {dark}");
        }
    }

    #[test]
    fn hardened_is_whole_or_not_there() {
        for osd_back in [None, Some(0xffffff)] {
            let settings = Settings { osd_back, osd_opacity: 20, ..Settings::default() };
            let paint = Paint::new(&settings, true).solid();
            let (l, mut image) = painted(Shape::Number, 100, 50, false, &paint);
            image.harden();
            assert!(image.pixels.iter().all(|p| *p == 0 || p >> 24 == 0xff));
            assert_eq!(at(&image, 0, 0), 0);
            // Of the edge's own color along the corner too.
            let first = (0..l.width).find(|&x| at(&image, x, 0) != 0).unwrap();
            assert!((1..l.radius()).contains(&first));
            let (found, edge) = (at(&image, first, 0), paint.colors.edge);
            assert!([16, 8, 0].iter().all(|s| (found >> s & 0xff).abs_diff(edge >> s & 0xff) <= 1), "{found:08x}");
        }
    }

    #[test]
    fn the_bar_is_filled_up_to_the_percent() {
        let colors = paint().colors;
        let (l, image) = level(Shape::Horizontal, 100, 50, false);
        let (track, full) = (l.track.unwrap(), l.filled(50).unwrap());
        assert_eq!(at(&image, track.left + 2, track.top), solid(BLUE));
        assert_eq!(at(&image, full.right - 3, track.top), solid(BLUE));
        assert_eq!(at(&image, full.right, track.top), solid(colors.empty));
        let (l, image) = level(Shape::Vertical, 100, 25, true);
        let (track, full) = (l.track.unwrap(), l.filled(25).unwrap());
        assert_eq!(at(&image, track.left, track.bottom - 3), solid(colors.muted));
        assert_eq!(at(&image, track.left, full.top - 1), solid(colors.empty));
    }

    #[test]
    fn the_ends_of_the_bar_are_round() {
        let paint = paint();
        for shape in [Shape::Horizontal, Shape::Vertical] {
            for scale in [75, 100, 200, 400] {
                let back = seen(paint.colors.back, &paint);
                let bar = |percent| {
                    let (l, image) = level(shape, scale, percent, false);
                    (l.track.unwrap(), l.filled(percent).unwrap(), image)
                };
                let (t, _, image) = bar(0);
                let blue = |p: u32| (p & 0xff) > (p >> 16 & 0xff) + 8;
                assert!(!image.pixels.iter().any(|&p| blue(p)));
                // Less at a corner than between the corners.
                let green = |p: u32| p >> 8 & 0xff;
                let corners = [(t.left, t.top), (t.right - 1, t.top), (t.left, t.bottom - 1), (t.right - 1, t.bottom - 1)];
                for (x, y) in corners {
                    let p = at(&image, x, y);
                    assert!(green(p) < green(solid(paint.colors.empty)), "{shape:?} {scale}: {p:08x}");
                }
                // Nothing of a bar with little in it is beyond its ends.
                for percent in [1, 2, 5, 100] {
                    let (t, full, image) = bar(percent);
                    for y in 0..image.height as i32 {
                        for x in 0..image.width as i32 {
                            let inside = (full.left..full.right).contains(&x) && (full.top..full.bottom).contains(&y);
                            assert!(inside || !blue(at(&image, x, y)), "{shape:?} {scale} {percent}: {x} {y}");
                        }
                    }
                    let before = if shape == Shape::Vertical { (t.left, t.bottom) } else { (t.left - 1, t.top) };
                    assert_eq!(at(&image, before.0, before.1), back);
                }
            }
        }
    }

    #[test]
    fn numbers_fit_and_are_centred() {
        for scale in [75, 100, 125, 150, 175, 200, 300, 400] {
            for shape in [Shape::Horizontal, Shape::Vertical, Shape::Number] {
                for percent in [0, 7, 42, 100] {
                    let (l, image) = level(shape, scale, percent, false);
                    let beyond = l.track.map_or(l.speaker.unwrap().right, |t| t.right);
                    let line = (scale / 100).max(1);
                    let around = match shape {
                        Shape::Vertical => {
                            Rect::new(line, l.radius(), l.width - line, l.track.unwrap().top)
                        }
                        _ => Rect::new(beyond, line, l.width - l.radius(), l.height - line),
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
            let image = painter.image(&l, &Content::Message(text.to_string()), &paint());
            let ink = ink(&image, Rect::new(1, 8, l.width - 1, l.height - 8)).unwrap();
            assert!(ink.left >= l.text.left - 1 && ink.right <= l.text.right + 1, "{ink:?}");
        }
        let image = painter.image(&l, &Content::Message(String::new()), &paint());
        assert_eq!(ink(&image, Rect::new(8, 8, l.width - 8, l.height - 8)), None);
    }
}
