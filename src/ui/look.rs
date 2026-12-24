//! What the settings window looks like: its colors in a light and a dark
//! theme, and the parts it is drawn from, which egui does not have so.

use std::ops::RangeInclusive;

use eframe::egui::{
    self, Align, Align2, Button, Color32, ComboBox, CornerRadius, CursorIcon, DragValue, FontId,
    Id, Label, Layout, Margin, Mesh, Popup, PopupCloseBehavior, Pos2, Rect, Response, RichText,
    Role, Sense, Shadow, Shape, Slider, SliderClamping, Stroke, StrokeKind, TextEdit, TextureHandle,
    TextureOptions, Ui, UiBuilder, WidgetInfo, lerp, pos2, vec2,
};
use eframe::egui::ecolor::Hsva;

use crate::config::{color_text, parse_color};
use crate::icon;

/// The size of the text, and of the notes under it.
const TEXT: f32 = 14.0;
const NOTE: f32 = 12.0;

/// The least height of a row and of what is in it.
pub const ROW_HEIGHT: f32 = 36.0;
const CONTROL_HEIGHT: f32 = 26.0;
/// Room above and below the text of a row that has a note.
const NOTE_PAD: f32 = 8.0;
/// Room between a row's text and its field.
const FIELD_GAP: f32 = 12.0;

/// The width of the lists and hotkey fields, that of a slider with its box.
pub const FIELD_WIDTH: f32 = 216.0;
/// A slider without the box for its value, and that box.
const RAIL_WIDTH: f32 = 150.0;
const VALUE_WIDTH: f32 = 58.0;
const SPACE: f32 = 8.0;
pub const SLIDER_WIDTH: f32 = RAIL_WIDTH + SPACE + VALUE_WIDTH;
const SWITCH: egui::Vec2 = vec2(36.0, 20.0);
/// Around a color to choose.
const SWATCH: f32 = 22.0;
const SWATCH_GAP: f32 = 7.0;

/// Shows every language at once.
const LIST_HEIGHT: f32 = 300.0;

const CARD_ROUNDING: u8 = 18;
const CARD_MARGIN: Margin = Margin::symmetric(16, 6);
pub const CARD_GAP: f32 = 12.0;
/// As round as what is pressed is high.
const PILL: u8 = 13;
const LIST_ROUNDING: u8 = 13;

/// The colors of the window, named by what they are for.
#[derive(Clone, Copy)]
pub struct Look {
    /// The background, from its top to its bottom.
    page: (Color32, Color32),
    card: (Color32, Color32),
    card_edge: Color32,
    card_cast: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    text_on_accent: Color32,
    /// Between two rows, and around an open list.
    line: Color32,
    popup_edge: Color32,
    /// The inside of a field.
    sunken: Color32,
    accent: Color32,
    /// Around what has the focus.
    ring: Color32,
    /// The tab that is open and the main button.
    accent_fill: (Color32, Color32),
    accent_hover: (Color32, Color32),
    accent_cast: Color32,
    /// Every other button and list.
    control: Color32,
    control_hover: Color32,
    control_active: Color32,
    control_edge: Color32,
    /// A switch that is on, and the filled part of a slider.
    on: Color32,
    off: Color32,
    /// The choice that is made among a few.
    raised: Color32,
    popup: Color32,
    popup_cast: Color32,
    pub good: Color32,
    pub bad: Color32,
    bad_fill: Color32,
    bad_edge: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn see_through(r: u8, g: u8, b: u8, part: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (part * 255.0).round() as u8)
}

pub fn look(dark: bool) -> Look {
    if dark {
        Look {
            page: (rgb(25, 23, 34), rgb(16, 22, 32)),
            card: (see_through(46, 50, 66, 0.78), see_through(34, 38, 51, 0.62)),
            card_edge: see_through(255, 255, 255, 0.11),
            card_cast: see_through(0, 0, 0, 0.45),
            text: rgb(232, 234, 237),
            text_dim: rgb(155, 161, 172),
            text_on_accent: rgb(17, 21, 26),
            line: see_through(255, 255, 255, 0.07),
            popup_edge: rgb(52, 58, 67),
            sunken: see_through(14, 16, 23, 0.55),
            accent: rgb(182, 160, 251),
            ring: rgb(111, 82, 224),
            accent_fill: (rgb(195, 173, 253), rgb(144, 119, 244)),
            accent_hover: (rgb(207, 189, 254), rgb(161, 137, 247)),
            accent_cast: see_through(144, 119, 244, 0.34),
            control: see_through(182, 160, 251, 0.12),
            control_hover: see_through(182, 160, 251, 0.2),
            control_active: see_through(182, 160, 251, 0.3),
            control_edge: see_through(182, 160, 251, 0.3),
            on: rgb(141, 114, 242),
            off: rgb(70, 77, 88),
            raised: rgb(74, 68, 104),
            popup: rgb(34, 38, 44),
            popup_cast: see_through(0, 0, 0, 0.5),
            good: rgb(94, 234, 212),
            bad: rgb(255, 154, 169),
            bad_fill: see_through(255, 95, 120, 0.15),
            bad_edge: see_through(255, 95, 120, 0.32),
        }
    } else {
        Look {
            page: (rgb(238, 240, 246), rgb(232, 232, 242)),
            card: (see_through(255, 255, 255, 0.92), see_through(255, 255, 255, 0.66)),
            card_edge: see_through(255, 255, 255, 0.9),
            card_cast: see_through(86, 74, 130, 0.16),
            text: rgb(28, 28, 28),
            text_dim: rgb(100, 105, 113),
            text_on_accent: Color32::WHITE,
            line: see_through(28, 28, 60, 0.08),
            popup_edge: rgb(220, 223, 228),
            sunken: rgb(243, 244, 248),
            accent: rgb(111, 82, 224),
            ring: rgb(205, 189, 251),
            accent_fill: (rgb(128, 88, 230), rgb(97, 65, 214)),
            accent_hover: (rgb(116, 74, 224), rgb(85, 54, 201)),
            accent_cast: see_through(111, 82, 224, 0.32),
            control: see_through(111, 82, 224, 0.09),
            control_hover: see_through(111, 82, 224, 0.16),
            control_active: see_through(111, 82, 224, 0.24),
            control_edge: see_through(111, 82, 224, 0.26),
            on: rgb(97, 65, 214),
            off: rgb(198, 203, 210),
            raised: Color32::WHITE,
            popup: Color32::WHITE,
            popup_cast: see_through(28, 28, 28, 0.2),
            good: rgb(13, 111, 102),
            bad: rgb(163, 43, 61),
            bad_fill: see_through(196, 59, 80, 0.1),
            bad_edge: see_through(196, 59, 80, 0.3),
        }
    }
}

/// [`look`] for the theme `ui` is drawn in.
pub fn look_of(ui: &Ui) -> Look {
    look(ui.visuals().dark_mode)
}

/// The spacing, text sizes and colors of egui's own parts in both themes.
pub fn style(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| {
        let k = look(s.visuals.dark_mode);
        s.spacing.item_spacing = vec2(SPACE, 4.0);
        s.spacing.button_padding = vec2(11.0, 3.0);
        s.spacing.interact_size = vec2(40.0, CONTROL_HEIGHT);
        s.spacing.menu_margin = Margin::same(5);
        s.spacing.icon_width = 14.0;
        s.spacing.slider_width = RAIL_WIDTH;
        s.spacing.combo_width = FIELD_WIDTH;
        for font in s.text_styles.values_mut() {
            font.size = TEXT;
        }
        let v = &mut s.visuals;
        v.weak_text_color = Some(k.text_dim);
        v.hyperlink_color = k.accent;
        v.error_fg_color = k.bad;
        v.text_edit_bg_color = Some(k.sunken);
        v.extreme_bg_color = k.sunken;
        v.faint_bg_color = k.control;
        v.panel_fill = k.page.0;
        v.window_fill = k.popup;
        v.window_stroke = Stroke::new(1.0, k.popup_edge);
        v.window_corner_radius = CornerRadius::same(LIST_ROUNDING);
        v.menu_corner_radius = CornerRadius::same(LIST_ROUNDING);
        let cast = Shadow { offset: [0, 8], blur: 24, spread: 0, color: k.popup_cast };
        v.popup_shadow = cast;
        v.window_shadow = cast;
        v.selection.bg_fill = k.control_active;
        v.selection.stroke = Stroke::new(1.0, k.text);
        v.text_cursor.stroke = Stroke::new(2.0, k.accent);
        let w = &mut v.widgets;
        w.noninteractive.fg_stroke = Stroke::new(1.0, k.text);
        w.noninteractive.bg_stroke = Stroke::new(1.0, k.popup_edge);
        for (state, fill, edge) in [
            (&mut w.inactive, k.control, k.control_edge),
            (&mut w.hovered, k.control_hover, k.control_edge),
            (&mut w.active, k.control_active, k.accent),
            (&mut w.open, k.control_active, k.accent),
        ] {
            state.weak_bg_fill = fill;
            state.bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, edge);
            state.fg_stroke = Stroke::new(1.5, k.text);
            state.corner_radius = CornerRadius::same(PILL);
            state.expansion = 0.0;
        }
    });
}

/// `a` turned `part` (0 to 1) of the way to `b`.
fn mix(a: Color32, b: Color32, part: f32) -> Color32 {
    let part = part.clamp(0.0, 1.0);
    let of = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * part).round() as u8;
    Color32::from_rgba_premultiplied(
        of(a.r(), b.r()),
        of(a.g(), b.g()),
        of(a.b(), b.b()),
        of(a.a(), b.a()),
    )
}

/// `rect` with round corners, in `top` at its top fading to `bottom`. egui
/// fills a shape with one color only; a mesh has one at each corner.
fn gradient(rect: Rect, radius: f32, (top, bottom): (Color32, Color32)) -> Shape {
    if !rect.is_finite() || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return Shape::Noop;
    }
    let color = |p: Pos2| mix(top, bottom, (p.y - rect.top()) / rect.height());
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.center(), color(rect.center()));
    for p in outline(rect, radius) {
        mesh.colored_vertex(p, color(p));
    }
    let last = mesh.vertices.len() as u32 - 1;
    for i in 1..=last {
        mesh.add_triangle(0, i, if i == last { 1 } else { i + 1 });
    }
    Shape::mesh(mesh)
}

/// The edge of `rect` with round corners, clockwise from the top right one.
fn outline(rect: Rect, radius: f32) -> Vec<Pos2> {
    const STEPS: usize = 8;
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let inner = rect.shrink(r);
    let corners = [inner.right_top(), inner.right_bottom(), inner.left_bottom(), inner.left_top()];
    let point = |corner: usize, step: usize| {
        let turn = corner as f32 - 1.0 + step as f32 / STEPS as f32;
        corners[corner] + r * egui::Vec2::angled(turn * std::f32::consts::FRAC_PI_2)
    };
    (0..4).flat_map(|corner| (0..=STEPS).map(move |step| point(corner, step))).collect()
}

/// [`gradient`] with the soft edge a mesh does not get by itself.
fn gradient_pill(rect: Rect, radius: f32, colors: (Color32, Color32)) -> Shape {
    let edge = Stroke::new(1.0, mix(colors.0, colors.1, 0.5));
    Shape::Vec(vec![
        gradient(rect.shrink(0.5), radius - 0.5, colors),
        Shape::rect_stroke(rect, radius, edge, StrokeKind::Inside),
    ])
}

/// The window's background.
pub fn paint_page(ui: &Ui) {
    ui.painter().add(gradient(ui.max_rect(), 0.0, look_of(ui).page));
}

/// A card as wide as `ui` around what `add` draws.
pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let k = look_of(ui);
    // Its size is known only once its contents are drawn.
    let under = ui.painter().add(Shape::Noop);
    let shown = egui::Frame::new().inner_margin(CARD_MARGIN).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui);
    });
    let rect = shown.response.rect;
    let shadow = Shadow { offset: [0, 5], blur: 16, spread: 0, color: k.card_cast };
    let edge = Stroke::new(1.0, k.card_edge);
    let shapes = vec![
        shadow.as_shape(rect, CARD_ROUNDING).into(),
        gradient(rect, CARD_ROUNDING.into(), k.card),
        Shape::rect_stroke(rect, CARD_ROUNDING, edge, StrokeKind::Inside),
    ];
    ui.painter().set(under, Shape::Vec(shapes));
}

/// The line between two rows of a card.
pub fn line(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, look_of(ui).line);
}

/// A row of a card: its name on the left with a note under it, and `add` in
/// `width` at the right.
pub fn row<R>(
    ui: &mut Ui,
    name: &str,
    note: Option<&str>,
    width: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let rect = row_text(ui, name, note, width);
    let field = rect.with_min_x(rect.right() - width);
    let layout = Layout::left_to_right(Align::Center);
    // Not a scope: that would end the row where the field does.
    add(&mut ui.new_child(UiBuilder::new().id_salt(name).max_rect(field).layout(layout)))
}

/// The text of a row, and room for a field of `width` next to it.
fn row_text(ui: &mut Ui, name: &str, note: Option<&str>, width: f32) -> Rect {
    let k = look_of(ui);
    let room = ui.available_width() - width - FIELD_GAP;
    let text = |text: &str, size: f32, color: Color32| {
        ui.painter().layout(text.to_string(), FontId::proportional(size), color, room)
    };
    let name = text(name, TEXT, k.text);
    let note = note.map(|note| text(note, NOTE, k.text_dim));
    let high = name.size().y + note.as_ref().map_or(0.0, |n| n.size().y + 1.0);
    let pad = if note.is_some() { 2.0 * NOTE_PAD } else { 0.0 };
    let height = (high + pad).max(ROW_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let at = pos2(rect.left(), rect.center().y - high / 2.0);
    let below = at + vec2(0.0, name.size().y + 1.0);
    ui.painter().galley(at, name, k.text);
    if let Some(note) = note {
        ui.painter().galley(below, note, k.text_dim);
    }
    rect
}

/// A line about the rows below it.
pub fn note(ui: &mut Ui, text: &str) {
    ui.add_space(NOTE_PAD);
    let text = RichText::new(text).size(NOTE).color(look_of(ui).text_dim);
    ui.add(Label::new(text).wrap().selectable(false));
    ui.add_space(NOTE_PAD);
}

fn focus_ring(ui: &Ui, response: &Response, rect: Rect, radius: f32) {
    if response.has_focus() {
        let ring = Stroke::new(2.0, look_of(ui).ring);
        ui.painter().rect_stroke(rect.expand(1.0), radius + 1.0, ring, StrokeKind::Outside);
    }
}

/// A row with a switch, turned over by a click anywhere on the row.
pub fn switch(ui: &mut Ui, name: &str, note: Option<&str>, on: &mut bool) {
    let id = ui.next_auto_id().with("switch");
    let row = row_text(ui, name, note, SWITCH.x);
    let response = ui.interact(row, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    if response.clicked() {
        *on = !*on;
    }
    let (enabled, value) = (ui.is_enabled(), *on);
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, value, name));
    let k = look_of(ui);
    let how_on = ui.ctx().animate_bool_responsive(id, *on);
    let track = Rect::from_center_size(row.right_center() - vec2(SWITCH.x / 2.0, 0.0), SWITCH);
    let radius = SWITCH.y / 2.0;
    let knob = pos2(lerp(track.left() + radius..=track.right() - radius, how_on), track.center().y);
    let painter = ui.painter();
    painter.rect_filled(track, radius, mix(k.off, k.on, how_on));
    painter.circle_filled(knob + vec2(0.0, 0.5), radius - 2.0, Color32::from_black_alpha(40));
    painter.circle_filled(knob, radius - 2.5, Color32::WHITE);
    focus_ring(ui, &response, track, radius);
}

/// A slider and a box to type its value into, [`SLIDER_WIDTH`] wide. The
/// value is left alone until it is moved or typed.
pub fn slider(
    ui: &mut Ui,
    value: &mut u32,
    range: RangeInclusive<u32>,
    step: f64,
    typed: impl FnOnce(DragValue<'_>) -> DragValue<'_>,
) {
    let k = look_of(ui);
    let response = ui.scope(|ui| {
        // Only what the slider does; how it looks follows.
        let v = ui.visuals_mut();
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.bg_fill = Color32::TRANSPARENT;
            w.fg_stroke = Stroke::NONE;
        }
        let slider = Slider::new(value, range.clone())
            .clamping(SliderClamping::Edits)
            .step_by(step)
            .show_value(false);
        ui.add(slider)
    });
    let response = response.inner;
    // As egui has it, for the knob to be under the pointer.
    let end = response.rect.height() / 2.5;
    let (min, max) = (*range.start() as f32, *range.end() as f32);
    let part = ((*value as f32 - min) / (max - min)).clamp(0.0, 1.0);
    let rail = Rect::from_center_size(response.rect.center(), vec2(response.rect.width() - 6.0, 4.0));
    let x = lerp(response.rect.left() + end..=response.rect.right() - end, part);
    let knob = pos2(x, rail.center().y);
    let held = response.hovered() || response.dragged() || response.has_focus();
    let how_held = ui.ctx().animate_bool_responsive(response.id.with("held"), held);
    let painter = ui.painter();
    painter.rect_filled(rail, 2.0, k.off);
    painter.rect_filled(rail.with_max_x(x), 2.0, k.on);
    if how_held > 0.0 {
        painter.circle_filled(knob, 7.5 + 4.0 * how_held, k.control_hover);
    }
    painter.circle_filled(knob + vec2(0.0, 0.5), 8.0, Color32::from_black_alpha(50));
    painter.circle_filled(knob, 7.5, Color32::WHITE);
    painter.circle_filled(knob, 4.0, k.on);

    let size = vec2(VALUE_WIDTH, CONTROL_HEIGHT);
    sunken(ui);
    ui.spacing_mut().button_padding.x = 4.0;
    let drag = DragValue::new(value)
        .range(range)
        .clamp_existing_to_range(false)
        .update_while_editing(false)
        .speed(step.max(1.0) / 4.0);
    ui.add_sized(size, typed(drag));
}

/// Has the buttons of `ui` look like fields to fill in.
fn sunken(ui: &mut Ui) {
    let k = look_of(ui);
    let w = &mut ui.visuals_mut().widgets;
    for (state, edge) in [
        (&mut w.inactive, k.line),
        (&mut w.hovered, k.control_edge),
        (&mut w.active, k.accent),
    ] {
        state.weak_bg_fill = k.sunken;
        state.bg_fill = k.sunken;
        state.bg_stroke = Stroke::new(1.0, edge);
        state.corner_radius = CornerRadius::same(8);
    }
}

/// A list to choose from, [`FIELD_WIDTH`] wide. Whether it is open.
pub fn list<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    value: &mut T,
    all: impl IntoIterator<Item = T>,
    name: impl Fn(T) -> &'static str,
) -> bool {
    let list = ComboBox::from_id_salt(id)
        .selected_text(name(*value))
        .width(FIELD_WIDTH)
        .height(LIST_HEIGHT)
        .truncate()
        .icon(|ui, rect, _, open| {
            let k = look_of(ui);
            chevron(ui, rect.center(), if open { k.accent } else { k.text_dim });
        })
        .popup_style(
            (|s: &mut egui::Style| {
                let k = look(s.visuals.dark_mode);
                // Low, for all languages to fit below their list.
                s.spacing.button_padding = vec2(10.0, 2.0);
                s.spacing.interact_size.y = 24.0;
                s.spacing.item_spacing.y = 1.0;
                let w = &mut s.visuals.widgets;
                for v in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
                    v.corner_radius = CornerRadius::same(LIST_ROUNDING - 5);
                    v.bg_stroke = Stroke::NONE;
                }
                w.inactive.weak_bg_fill = Color32::TRANSPARENT;
                w.hovered.weak_bg_fill = k.control;
                w.active.weak_bg_fill = k.control_active;
            })
            .into(),
        );
    let shown = list.show_ui(ui, |ui| {
        ui.with_layout(Layout::top_down_justified(Align::Min), |ui| {
            for v in all {
                ui.selectable_value(value, v, name(v));
            }
        });
    });
    shown.inner.is_some()
}

fn chevron(ui: &Ui, center: Pos2, color: Color32) {
    let points = [vec2(-4.0, -1.8), vec2(0.0, 2.2), vec2(4.0, -1.8)].map(|to| center + to);
    ui.painter().add(Shape::line(points.into(), Stroke::new(1.6, color)));
}

/// How [`choice`] is drawn.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The tabs of the window, over all of its width.
    Tabs,
    /// One of a few values, as wide as they need.
    Values,
}

/// Room around the names in [`choice`].
const CHOICE_PAD: f32 = 12.0;
const CHOICE_RIM: f32 = 3.0;
/// The least of it where the names are long.
#[cfg(test)]
pub const TAB_PAD: f32 = 7.0;

/// The width [`choice`] takes for `names`.
pub fn choice_width(ui: &Ui, names: &[&str]) -> f32 {
    names.iter().map(|name| text_width(ui, name) + 2.0 * CHOICE_PAD).sum::<f32>() + 2.0 * CHOICE_RIM
}

fn text_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(TEXT), Color32::WHITE).size().x
}

/// A pill of names side by side, one of them chosen.
pub fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    kind: Kind,
    value: &mut T,
    all: &[T],
    names: &[&str],
) {
    let k = look_of(ui);
    let tabs = kind == Kind::Tabs;
    let (width, height) =
        if tabs { (ui.available_width(), 36.0) } else { (choice_width(ui, names), 28.0) };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let id = ui.scope_id().with(("choice", tabs));
    ui.painter().rect(
        rect,
        height / 2.0,
        if tabs { k.card.0 } else { k.sunken },
        Stroke::new(1.0, if tabs { k.card_edge } else { k.line }),
        StrokeKind::Inside,
    );
    let widths: Vec<f32> = names.iter().map(|name| text_width(ui, name)).collect();
    let inner = rect.shrink(CHOICE_RIM);
    let pad = (inner.width() - widths.iter().sum::<f32>()) / names.len() as f32;
    let mut left = inner.left();
    let mut parts = Vec::new();
    for (i, (&v, text)) in all.iter().zip(&widths).enumerate() {
        let part = Rect::from_min_size(pos2(left, inner.top()), vec2(text + pad, inner.height()));
        left = part.right();
        let response = ui.interact(part, id.with(i), Sense::click());
        if response.clicked() {
            *value = v;
        }
        parts.push((part, response));
    }
    let Some(chosen) = all.iter().position(|v| v == value) else {
        return;
    };
    let to = parts[chosen].0;
    let slide = |salt: &str, to: f32| ui.ctx().animate_value_with_time(id.with(salt), to, 0.12);
    let pill = Rect::from_x_y_ranges(slide("left", to.left())..=slide("right", to.right()), to.y_range());
    let radius = pill.height() / 2.0;
    if tabs {
        let shadow = Shadow { offset: [0, 3], blur: 10, spread: 0, color: k.accent_cast };
        ui.painter().add(shadow.as_shape(pill, radius));
        ui.painter().add(gradient_pill(pill, radius, k.accent_fill));
    } else {
        let shadow = Shadow { offset: [0, 1], blur: 4, spread: 0, color: k.card_cast };
        ui.painter().add(shadow.as_shape(pill, radius));
        ui.painter().rect(pill, radius, k.raised, Stroke::new(1.0, k.control_edge), StrokeKind::Inside);
    }
    let enabled = ui.is_enabled();
    for (i, ((part, response), &name)) in parts.into_iter().zip(names).enumerate() {
        let on = i == chosen;
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, on, name));
        let color = match (on, tabs) {
            (true, true) => k.text_on_accent,
            (true, false) => k.text,
            _ if response.hovered() => k.accent,
            _ => k.text_dim,
        };
        let font = FontId::proportional(TEXT);
        ui.painter().text(part.center(), Align2::CENTER_CENTER, name, font, color);
        focus_ring(ui, &response, part, radius);
    }
}

/// The one button that matters most.
pub fn main_button(ui: &mut Ui, label: &str) -> Response {
    let k = look_of(ui);
    let under = ui.painter().add(Shape::Noop);
    let text = RichText::new(label).color(k.text_on_accent);
    let response = ui.add(Button::new(text).fill(Color32::TRANSPARENT).stroke(Stroke::NONE));
    let (rect, radius) = (response.rect, response.rect.height() / 2.0);
    let fill = if response.hovered() { k.accent_hover } else { k.accent_fill };
    let shadow = Shadow { offset: [0, 3], blur: 10, spread: 0, color: k.accent_cast };
    let shapes = vec![shadow.as_shape(rect, radius).into(), gradient_pill(rect, radius, fill)];
    ui.painter().set(under, Shape::Vec(shapes));
    focus_ring(ui, &response, rect, radius);
    response
}

/// Something that does not work, as wide as `ui`.
pub fn warning(ui: &mut Ui, text: &str) {
    let k = look_of(ui);
    egui::Frame::new()
        .fill(k.bad_fill)
        .stroke(Stroke::new(1.0, k.bad_edge))
        .corner_radius(PILL)
        .inner_margin(Margin::symmetric(14, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(Label::new(RichText::new(text).color(k.bad)).wrap().selectable(false));
        });
}

/// The field of a hotkey, `width` wide.
pub fn key_field(ui: &mut Ui, text: RichText, waits: bool, width: f32) -> Response {
    ui.scope(|ui| {
        sunken(ui);
        let k = look_of(ui);
        let mut field = Button::new(text).truncate();
        if waits {
            field = field.fill(k.control_active).stroke(Stroke::new(1.0, k.accent));
        }
        ui.add_sized([width, CONTROL_HEIGHT], field)
    })
    .inner
}

/// A round button with a cross, to empty the field next to it.
pub fn clear_button(ui: &mut Ui, enabled: bool, name: &str) -> bool {
    ui.add_enabled_ui(enabled, |ui| {
        let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(CONTROL_HEIGHT), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
        let k = look_of(ui);
        let (fill, color) =
            if response.hovered() { (k.bad_fill, k.bad) } else { (Color32::TRANSPARENT, k.text_dim) };
        let c = rect.center();
        ui.painter().circle_filled(c, rect.height() / 2.0 - 1.0, fill);
        for turn in [1.0, -1.0] {
            let to = vec2(4.0, 4.0 * turn);
            ui.painter().line_segment([c - to, c + to], Stroke::new(1.6, color));
        }
        focus_ring(ui, &response, rect.shrink(2.0), rect.height() / 2.0);
        response.on_hover_text(name).clicked()
    })
    .inner
}

/// A choice next to [`swatches`], with the ring they have when it is made.
pub fn pick(ui: &mut Ui, chosen: bool, name: &str, width: f32) -> Response {
    let k = look_of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(width, CONTROL_HEIGHT), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, chosen, name));
    let fill = if response.hovered() { k.control_hover } else { k.control };
    let edge = if chosen { Stroke::new(2.0, k.accent) } else { Stroke::new(1.0, k.control_edge) };
    // egui draws a line into its own fully round rectangles.
    let shape = rect.shrink(edge.width / 2.0);
    ui.painter().add(Shape::convex_polygon(outline(shape, shape.height()), fill, edge));
    let font = FontId::proportional(TEXT);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, name, font, k.text);
    focus_ring(ui, &response, rect, rect.height() / 2.0);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn color32(rgb: u32) -> Color32 {
    let [_, r, g, b] = rgb.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

/// The width of [`swatches`] for so many colors, and the board's button.
pub fn swatches_width(colors: usize) -> f32 {
    (colors + 1) as f32 * (SWATCH + SWATCH_GAP) - SWATCH_GAP
}

/// Colors to choose from, and a button that opens a board with all others.
/// `value` is what is chosen, None for none of them; `start` is what the
/// board starts at then. What was chosen now.
pub fn swatches(
    ui: &mut Ui,
    id: &str,
    value: Option<u32>,
    start: u32,
    colors: &[u32],
    other: &str,
) -> Option<u32> {
    ui.spacing_mut().item_spacing.x = SWATCH_GAP;
    let mut chosen = None;
    for &rgb in colors {
        let (rect, response) = swatch(ui, value == Some(rgb), &format!("#{}", color_text(rgb)));
        let radius = rect.width() / 2.0;
        let edge = Stroke::new(1.0, Color32::from_gray(128).gamma_multiply(0.45));
        ui.painter().circle(rect.center(), radius, color32(rgb), edge);
        if response.clicked() {
            chosen = Some(rgb);
        }
    }
    let own = value.filter(|v| !colors.contains(v));
    let (rect, button) = swatch(ui, own.is_some(), other);
    ui.painter().add(wheel(rect.center(), rect.width() / 2.0));
    if let Some(own) = own {
        ui.painter().circle(rect.center(), 6.5, color32(own), Stroke::new(1.5, Color32::WHITE));
    }
    let popup = Popup::menu(&button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::BOTTOM_END);
    let board = ui.scope_id().with((id, "board"));
    let mixed = popup.show(|ui| {
        egui::Frame::new().inner_margin(6.0).show(ui, |ui| color_board(ui, board, value.unwrap_or(start))).inner
    });
    mixed.and_then(|shown| shown.inner).or(chosen)
}

/// Room for a color to choose, with a ring around the one that is.
fn swatch(ui: &mut Ui, chosen: bool, name: &str) -> (Rect, Response) {
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(SWATCH), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, chosen, name));
    let k = look_of(ui);
    let inner = if response.hovered() || chosen { rect.shrink(3.0) } else { rect.shrink(2.0) };
    if chosen || response.has_focus() {
        let color = if chosen { k.accent } else { k.ring };
        ui.painter().circle_stroke(rect.center(), rect.width() / 2.0, Stroke::new(2.0, color));
    }
    let response = response.on_hover_text(name).on_hover_cursor(CursorIcon::PointingHand);
    (inner, response)
}

/// A circle of all hues, white in its middle.
fn wheel(center: Pos2, radius: f32) -> Shape {
    const STEPS: u32 = 36;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, Color32::WHITE);
    for i in 0..=STEPS {
        let turn = i as f32 / STEPS as f32;
        let to = radius * egui::Vec2::angled(turn * std::f32::consts::TAU);
        // The last ring fades out, for a soft edge.
        let color: Color32 = Hsva::new(turn, 0.85, 0.95, 1.0).into();
        mesh.colored_vertex(center + to * (1.0 - 0.5 / radius), color);
        mesh.colored_vertex(center + to * (1.0 + 0.5 / radius), Color32::TRANSPARENT);
        if i > 0 {
            let at = 2 * i + 1;
            mesh.add_triangle(0, at - 2, at);
            mesh.add_triangle(at - 2, at - 1, at);
            mesh.add_triangle(at - 1, at, at + 1);
        }
    }
    Shape::mesh(mesh)
}

const BOARD: egui::Vec2 = vec2(224.0, 130.0);
const HUES: f32 = 14.0;

/// Every color: a board for how strong and how bright, a strip for the hue
/// and a field for the number. The color once it was changed.
fn color_board(ui: &mut Ui, id: Id, rgb: u32) -> Option<u32> {
    ui.spacing_mut().item_spacing.y = 10.0;
    ui.set_max_width(BOARD.x);
    let [_, r, g, b] = rgb.to_be_bytes();
    // A gray has no hue and black nothing at all, so they are kept while the
    // color is the one they made.
    let mut hsv = ui
        .data(|d| d.get_temp::<Hsva>(id))
        .filter(|hsv| hsv.to_srgb() == [r, g, b])
        .unwrap_or_else(|| Hsva::from_srgb([r, g, b]));
    let before = hsv;
    let color = |h: f32, s: f32, v: f32| Color32::from(Hsva::new(h, s, v, 1.0));
    let edge = Stroke::new(1.0, look_of(ui).popup_edge);

    let (rect, response) = ui.allocate_exact_size(BOARD, Sense::click_and_drag());
    if let Some(at) = response.interact_pointer_pos() {
        let part = ((at - rect.min) / rect.size()).clamp(egui::Vec2::ZERO, egui::Vec2::splat(1.0));
        (hsv.s, hsv.v) = (part.x, 1.0 - part.y);
    }
    ui.painter().add(field(rect, 24, |x, y| color(hsv.h, x, 1.0 - y)));
    ui.painter().rect_stroke(rect, 0.0, edge, StrokeKind::Outside);
    let at = rect.min + vec2(hsv.s, 1.0 - hsv.v) * rect.size();
    let clip = ui.painter().with_clip_rect(rect.expand(8.0));
    handle(&clip, at, color(hsv.h, hsv.s, hsv.v));

    let (rect, response) = ui.allocate_exact_size(vec2(BOARD.x, HUES), Sense::click_and_drag());
    if let Some(at) = response.interact_pointer_pos() {
        // The two ends are the same red, which would send the handle back.
        hsv.h = ((at.x - rect.left()) / rect.width()).clamp(0.0, 0.999);
    }
    ui.painter().add(field(rect, 48, |x, _| color(x, 1.0, 1.0)));
    ui.painter().rect_stroke(rect, 0.0, edge, StrokeKind::Outside);
    handle(ui.painter(), pos2(lerp(rect.x_range(), hsv.h), rect.center().y), color(hsv.h, 1.0, 1.0));

    let mut now = if hsv == before { rgb } else { from_bytes(hsv.to_srgb()) };
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(CONTROL_HEIGHT, CONTROL_HEIGHT), Sense::hover());
        ui.painter().rect(rect, 8.0, color32(now), edge, StrokeKind::Inside);
        let id = id.with("number");
        // What is typed stays as typed while it is no color yet.
        let typed = ui.data(|d| d.get_temp::<String>(id)).filter(|_| ui.memory(|m| m.has_focus(id)));
        // Around the field while it is typed in.
        ui.visuals_mut().selection.stroke.color = look_of(ui).accent;
        let mut text = typed.unwrap_or_else(|| format!("#{}", color_text(now)));
        let edit = TextEdit::singleline(&mut text)
            .id(id)
            .char_limit(7)
            .desired_width(ui.available_width())
            .margin(Margin::symmetric(8, 4));
        if ui.add(edit).changed()
            && let Some(rgb) = parse_color(&text)
        {
            now = rgb;
            hsv = Hsva::from_srgb([rgb >> 16, rgb >> 8, rgb].map(|c| c as u8));
        }
        ui.data_mut(|d| d.insert_temp(id, text));
    });
    ui.data_mut(|d| d.insert_temp(id, hsv));
    (now != rgb).then_some(now)
}

fn from_bytes([r, g, b]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

/// `rect` in the colors `of` its places, each 0 to 1.
fn field(rect: Rect, steps: u32, of: impl Fn(f32, f32) -> Color32) -> Shape {
    let rows = if rect.height() < 20.0 { 1 } else { steps };
    let mut mesh = Mesh::default();
    for y in 0..=rows {
        for x in 0..=steps {
            let (u, v) = (x as f32 / steps as f32, y as f32 / rows as f32);
            mesh.colored_vertex(rect.min + vec2(u, v) * rect.size(), of(u, v));
            if x < steps && y < rows {
                let at = y * (steps + 1) + x;
                mesh.add_triangle(at, at + 1, at + steps + 1);
                mesh.add_triangle(at + 1, at + steps + 1, at + steps + 2);
            }
        }
    }
    Shape::mesh(mesh)
}

fn handle(painter: &egui::Painter, at: Pos2, color: Color32) {
    painter.circle_filled(at, 8.5, Color32::from_black_alpha(70));
    painter.circle(at, 6.5, color, Stroke::new(2.0, Color32::WHITE));
}

/// The speaker, drawn for the pixels it covers. Kept until it has another
/// size.
pub fn speaker(ui: &Ui, rect: Rect, muted: bool, color: Color32) {
    let size = (rect.width() * ui.ctx().pixels_per_point()).round().max(1.0) as u32;
    let id = Id::unique(("speaker", muted, ui.scope_id()));
    let kept = ui.data(|d| d.get_temp::<(u32, TextureHandle)>(id)).filter(|(of, _)| *of == size);
    let (_, texture) = kept.unwrap_or_else(|| {
        let white = [0xff; 3];
        let rgba = if muted { icon::speaker_muted(size, white) } else { icon::speaker(size, white) };
        let image = egui::ColorImage::from_rgba_unmultiplied([size as usize; 2], &rgba);
        let made = (size, ui.ctx().load_texture("speaker", image, TextureOptions::LINEAR));
        ui.data_mut(|d| d.insert_temp(id, made.clone()));
        made
    });
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, whole, color);
}
