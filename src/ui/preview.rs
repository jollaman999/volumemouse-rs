//! The volume window as the settings make it, over a picture to see through
//! to. Its bar and speaker work as those of the real one, on nothing.

use eframe::egui::{
    self, Align2, Color32, FontId, Rect, Sense, Shape, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Ui, epaint::RectShape, pos2, vec2,
};

use super::look;
use crate::config::{OSD_SIZE_RANGE, OsdStyle, Settings};
use crate::osd_colors::Colors;
use crate::osd_layout::{self, Content, Hit, Layout};

const HEIGHT: f32 = 196.0;
const ROUNDING: f32 = 18.0;

/// What the volume window tells.
pub struct Sample {
    percent: u32,
    muted: bool,
}

impl Default for Sample {
    fn default() -> Self {
        Self { percent: 60, muted: false }
    }
}

/// The window's scale here in percent. All sizes have to fit, so they are
/// closer together than the real ones, the more so upright.
fn scale(style: OsdStyle, size: u32) -> f32 {
    let (least, most) = if style == OsdStyle::Vertical { (48.0, 76.0) } else { (75.0, 160.0) };
    let (min, max) = (*OSD_SIZE_RANGE.start() as f32, *OSD_SIZE_RANGE.end() as f32);
    egui::remap_clamp(size as f32, min..=max, least..=most)
}

/// `dark` is the volume window's theme, `off` what to say when no volume is
/// shown.
pub fn show(ui: &mut Ui, s: &Settings, dark: bool, sample: &mut Sample, off: &str) {
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let picture = RectShape::filled(area, ROUNDING, Color32::WHITE).with_texture(picture(ui).id(), whole);
    ui.painter().add(picture);
    let edge = Stroke::new(1.0, Color32::from_white_alpha(50));
    ui.painter().rect_stroke(area, ROUNDING, edge, StrokeKind::Inside);

    let level = Content::Level { percent: sample.percent, muted: sample.muted };
    let Some(shape) = osd_layout::Shape::of(s.osd_style, &level) else {
        let font = FontId::proportional(14.0);
        let text = ui.painter().layout_no_wrap(off.to_string(), font, Color32::WHITE);
        let pill = Rect::from_center_size(area.center(), text.size() + vec2(28.0, 12.0));
        ui.painter().rect_filled(pill, pill.height() / 2.0, Color32::from_black_alpha(130));
        ui.painter().galley(pill.center() - text.size() / 2.0, text, Color32::WHITE);
        return;
    };
    let pixels = ui.ctx().pixels_per_point();
    let layout = Layout::new(shape, (scale(s.osd_style, s.osd_size) * pixels).round() as i32);
    let size = vec2(layout.width as f32, layout.height as f32) / pixels;
    let corner = ((area.center() - size / 2.0).to_vec2() * pixels).round() / pixels;
    let place = |r: osd_layout::Rect| {
        let at = |x: i32, y: i32| pos2(x as f32, y as f32) / pixels + corner;
        Rect::from_min_max(at(r.left, r.top), at(r.right, r.bottom))
    };
    let window = Rect::from_min_size(corner.to_pos2(), size);

    let response = ui.interact(window, ui.scope_id().with("sample"), Sense::click_and_drag());
    if let Some(at) = response.interact_pointer_pos() {
        let (x, y) = (((at.x - corner.x) * pixels) as i32, ((at.y - corner.y) * pixels) as i32);
        let pressed = ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
        let from = (pressed - corner) * pixels;
        match layout.hit(from.x as i32, from.y as i32) {
            Hit::Bar => sample.percent = layout.percent_at(x, y),
            Hit::Mute if response.clicked() => sample.muted = !sample.muted,
            _ => {}
        }
    }

    let c = Colors::new(dark, s.osd_back);
    let part = s.osd_opacity as f32 / 100.0;
    let radius = layout.radius() as f32 / pixels;
    let edge = Stroke::new(1.0, look::color32(c.edge).gamma_multiply(part));
    let painter = ui.painter();
    painter.rect(window, radius, look::color32(c.back).gamma_multiply(part), edge, StrokeKind::Inside);
    if let (Some(track), Some(full)) = (layout.track, layout.filled(sample.percent)) {
        let (track, full) = (place(track), place(full));
        let round = track.width().min(track.height()) / 2.0;
        painter.rect_filled(track, round, look::color32(c.empty));
        if full.is_positive() {
            let color = if sample.muted { c.muted } else { s.osd_color };
            painter.rect_filled(full, round, look::color32(color));
        }
    }
    if let Some(at) = layout.speaker {
        look::speaker(ui, place(at), sample.muted, look::color32(c.text));
    }
    let color = look::color32(if sample.muted { c.text_muted } else { c.text });
    let font = FontId::proportional(layout.font() as f32 / pixels);
    let text = painter.layout_no_wrap(format!("{}%", sample.percent), font, color);
    let room = place(layout.text);
    let align = if s.osd_style == OsdStyle::Vertical { Align2::CENTER_CENTER } else { Align2::RIGHT_CENTER };
    // By what is seen of it, next to the speaker.
    let below = text.mesh_bounds.center().y - text.size().y / 2.0;
    let at = align.align_size_within_rect(text.size(), room).min - vec2(0.0, below);
    painter.add(Shape::galley(at, text, color));
}

/// Stripes over a few colors, light and dark ones, as a desktop may have.
fn picture(ui: &Ui) -> TextureHandle {
    const SIZE: [usize; 2] = [448, 196];
    const STRIPE: f32 = 18.0;
    let id = egui::Id::unique("picture");
    if let Some(made) = ui.data(|d| d.get_temp::<TextureHandle>(id)) {
        return made;
    }
    let colors = [[62.0, 84.0, 214.0], [158.0, 96.0, 226.0], [244.0, 150.0, 128.0_f32]];
    let mut pixels = Vec::with_capacity(SIZE[0] * SIZE[1]);
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            let along = (x as f32 / SIZE[0] as f32 * 0.75 + y as f32 / SIZE[1] as f32 * 0.25) * 2.0;
            let (from, part) = (usize::from(along >= 1.0), along.fract());
            // 0 to 1 and back, with a pixel of either edge in between.
            let at = (x + y) as f32 % (2.0 * STRIPE);
            let light = (STRIPE / 2.0 - (at - STRIPE).abs() + 0.5).clamp(0.0, 1.0) * 0.2;
            let [r, g, b] = std::array::from_fn(|i| {
                let color = colors[from][i] + (colors[from + 1][i] - colors[from][i]) * part;
                (color + (255.0 - color) * light) as u8
            });
            pixels.push(Color32::from_rgb(r, g, b));
        }
    }
    let image = egui::ColorImage::new(SIZE, pixels);
    let made = ui.ctx().load_texture("picture", image, TextureOptions::LINEAR);
    ui.data_mut(|d| d.insert_temp(id, made.clone()));
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_size_fits_and_a_larger_one_is_larger() {
        for style in [OsdStyle::Horizontal, OsdStyle::Vertical, OsdStyle::Number] {
            let shape = osd_layout::Shape::of(style, &Content::Level { percent: 1, muted: false });
            let size = |size| {
                let l = Layout::new(shape.unwrap(), scale(style, size).round() as i32);
                (l.width, l.height)
            };
            let sizes: Vec<_> = OSD_SIZE_RANGE.step_by(25).map(size).collect();
            assert!(sizes.windows(2).all(|s| s[0].0 < s[1].0 && s[0].1 < s[1].1), "{sizes:?}");
            let (width, height) = sizes[sizes.len() - 1];
            assert!(width <= 400 && height as f32 <= HEIGHT - 12.0, "{width} {height}");
        }
    }
}
