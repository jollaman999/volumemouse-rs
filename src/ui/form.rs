//! The window's contents: one row for each setting, in four sections.

use std::ops::RangeInclusive;

use eframe::egui::{
    self, Align, Button, Color32, Label, Layout, Popup, PopupCloseBehavior, RichText, Slider,
    SliderClamping, Ui, vec2,
};
use eframe::emath::Numeric;

use super::keys::{Refused, Slot};
use super::update::{Ask, State};
use crate::config::{
    MAX_VOLUME_RANGE, OSD_MS_RANGE, OSD_SIZE_RANGE, OsdPlace, OsdStyle, STEP_RANGE, Settings,
    UPDATE_HOURS,
};
use crate::lang::Lang;
use crate::text::Text;
use crate::update::VERSION;

pub const ROW_HEIGHT: f32 = 26.0;
/// The width of the sliders, lists and hotkey fields.
pub const FIELD_WIDTH: f32 = 170.0;
/// The width of what follows a field: a slider's value or a button.
pub const SIDE_WIDTH: f32 = 74.0;
pub const LABEL_WIDTH: f32 = 152.0;
const SECTION_GAP: f32 = 12.0;
/// Shows every language at once.
const LIST_HEIGHT: f32 = 300.0;

pub struct Form {
    pub text: &'static Text,
    pub settings: Settings,
    pub start: bool,
    /// The function whose hotkey field waits for a key.
    pub waiting: Option<Slot>,
    pub refused: Option<Refused>,
    /// The hotkeys another program has, by place in [`Slot::ALL`].
    pub missing: [bool; Slot::ALL.len()],
    /// Whether hotkeys can be had at all.
    pub works: bool,
    /// The hotkeys as the desktop has them, where those may be others.
    pub there: [Option<String>; Slot::ALL.len()],
    /// The defaults were asked for: all of them are to be stored.
    pub restored: bool,
    /// Whether the list of languages is open.
    pub listed: bool,
    /// Languages whose own names no font draws.
    pub no_font: Vec<Lang>,
    pub update: State,
    /// What the user wants done about updates.
    pub asked: Option<Ask>,
}

impl Form {
    pub fn new(text: &'static Text, settings: Settings, start: bool) -> Self {
        Self {
            text,
            settings,
            start,
            waiting: None,
            refused: None,
            missing: Default::default(),
            works: true,
            there: Default::default(),
            restored: false,
            listed: false,
            no_font: Vec::new(),
            update: State::Unknown,
            asked: None,
        }
    }

    /// Why a hotkey does not work, the one just refused first.
    pub fn warning(&self) -> Option<String> {
        let t = self.text;
        match self.refused {
            Some(Refused::UsedBy(slot, hotkey)) => Some(t.pair(slot.name(t), hotkey)),
            Some(Refused::Taken) => Some(t.hotkey_taken.to_string()),
            None if !self.works => Some(t.no_hotkeys.to_string()),
            None => self.missing.contains(&true).then(|| t.hotkey_taken.to_string()),
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let t = self.text;
        let s = &mut self.settings;

        section(ui, t.general);
        row(ui, t.step, |ui| percent(ui, &mut s.step, STEP_RANGE));
        row(ui, t.max_volume, |ui| percent(ui, &mut s.max_volume, MAX_VOLUME_RANGE));
        row(ui, t.keep_mute, |ui| {
            ui.checkbox(&mut s.keep_mute, "");
        });
        row(ui, t.start, |ui| {
            ui.checkbox(&mut self.start, "");
        });
        let before = s.language;
        let no_font = &self.no_font;
        let name = |lang: Option<Lang>| match lang {
            None => t.system_language,
            Some(lang) if no_font.contains(&lang) => lang.code(),
            Some(lang) => lang.native_name(),
        };
        let all = std::iter::once(None).chain(Lang::ALL.map(Some));
        let mut open = false;
        row(ui, t.language, |ui| open = list(ui, "language", &mut s.language, all, name));
        self.listed = open && s.language == before;

        ui.add_space(SECTION_GAP);
        section(ui, t.osd_window);
        let mut style = s.osd_style;
        row(ui, t.osd_style, |ui| {
            list(ui, "style", &mut style, OsdStyle::ALL, |v| style_name(v, t));
        });
        if style != s.osd_style {
            set_style(s, style);
        }
        ui.add_enabled_ui(s.osd_style != OsdStyle::Off, |ui| {
            row(ui, t.osd_place, |ui| {
                list(ui, "place", &mut s.osd_place, OsdPlace::ALL, |v| place_name(v, t));
            });
            row(ui, t.osd_size, |ui| percent(ui, &mut s.osd_size, OSD_SIZE_RANGE));
            row(ui, t.osd_time, |ui| seconds(ui, &mut s.osd_ms));
            row(ui, t.osd_color, |ui| color(ui, &mut s.osd_color));
        });

        ui.add_space(SECTION_GAP);
        section(ui, t.hotkeys);
        for (slot, missing) in Slot::ALL.into_iter().zip(self.missing) {
            ui.add_enabled_ui(self.works, |ui| {
                row(ui, slot.name(t), |ui| self.hotkey(ui, slot, missing));
            });
        }
        // Always there, so the window keeps its height. It is the gap to the
        // next section too.
        let warning = self.warning().unwrap_or_else(|| " ".to_string());
        ui.colored_label(ui.visuals().error_fg_color, warning);

        self.updates(ui);

        ui.add_space(SECTION_GAP);
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            let changed = self.settings != Settings::default();
            if ui.add_enabled(changed, Button::new(t.defaults)).clicked() {
                self.settings = Settings::default();
                self.restored = true;
                self.waiting = None;
                self.refused = None;
            }
        });
    }

    fn updates(&mut self, ui: &mut Ui) {
        let t = self.text;
        section(ui, t.updates);
        let (label, ask) = self.update.button(t);
        row(ui, t.version, |ui| {
            ui.label(VERSION);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(ask.is_some(), Button::new(label)).clicked() {
                    self.asked = ask;
                }
            });
        });
        // Always there too. Text too long for it shows whole under the
        // cursor.
        let (text, failed) = self.update.says(t);
        ui.horizontal(|ui| {
            ui.set_min_height(ROW_HEIGHT);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if failed && ui.link(t.open_downloads).clicked() {
                    self.asked = Some(Ask::OpenPage);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let mut text = RichText::new(text);
                    if failed {
                        text = text.color(ui.visuals().error_fg_color);
                    }
                    ui.add(Label::new(text).truncate());
                });
            });
        });
        let s = &mut self.settings;
        row(ui, t.update_check, |ui| {
            ui.checkbox(&mut s.update_check, "");
        });
        ui.add_enabled_ui(s.update_check, |ui| {
            row(ui, t.update_every, |ui| {
                list(ui, "hours", &mut s.update_hours, UPDATE_HOURS, |hours| hours_name(hours, t));
            });
        });
    }

    fn hotkey(&mut self, ui: &mut Ui, slot: Slot, missing: bool) {
        let hotkey = *slot.hotkey(&mut self.settings);
        let waits = self.waiting == Some(slot);
        let mut label = RichText::new(if waits {
            self.text.press_key.to_string()
        } else {
            let there = self.there.iter().zip(Slot::ALL).find(|(_, s)| *s == slot);
            let there = there.and_then(|(there, _)| there.clone());
            hotkey.map(|h| there.unwrap_or_else(|| h.to_string())).unwrap_or_default()
        });
        if missing && !waits {
            label = label.color(ui.visuals().error_fg_color);
        }
        let height = ui.spacing().interact_size.y;
        let field = Button::new(label).selected(waits).truncate();
        let field = ui.add_sized([FIELD_WIDTH, height], field);
        if field.clicked() {
            self.waiting = (!waits).then_some(slot);
            self.refused = None;
        } else if waits && field.clicked_elsewhere() {
            self.waiting = None;
        }
        let clear = Button::new(self.text.clear).min_size(vec2(SIDE_WIDTH, height));
        if ui.add_enabled(hotkey.is_some(), clear).clicked() {
            *slot.hotkey(&mut self.settings) = None;
            self.waiting = None;
            self.refused = None;
        }
    }
}

/// The one place that changes the OSD's style.
fn set_style(s: &mut Settings, style: OsdStyle) {
    s.set_osd_style(style);
}

fn style_name(style: OsdStyle, t: &Text) -> &'static str {
    match style {
        OsdStyle::Off => t.style_off,
        OsdStyle::Horizontal => t.style_horizontal,
        OsdStyle::Vertical => t.style_vertical,
        OsdStyle::Number => t.style_number,
    }
}

fn place_name(place: OsdPlace, t: &Text) -> &'static str {
    match place {
        OsdPlace::Taskbar => t.place_taskbar,
        OsdPlace::Bottom => t.place_bottom,
        OsdPlace::Top => t.place_top,
        OsdPlace::Center => t.place_center,
    }
}

/// The name of one of [`UPDATE_HOURS`].
fn hours_name(hours: u32, t: &Text) -> &'static str {
    match hours {
        1 => t.every_hour,
        12 => t.every_12_hours,
        24 => t.every_day,
        168 => t.every_week,
        _ => t.every_6_hours,
    }
}

fn section(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).size(17.0).strong());
    ui.add_space(4.0);
}

fn row(ui: &mut Ui, label: &str, field: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(ROW_HEIGHT);
        let size = vec2(LABEL_WIDTH, ROW_HEIGHT);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_size(size);
            ui.label(label);
        });
        field(ui);
    });
}

/// A slider that leaves the value alone until it is moved or typed in.
fn slider<T: Numeric>(value: &mut T, range: RangeInclusive<T>) -> Slider<'_> {
    Slider::new(value, range).clamping(SliderClamping::Edits).update_while_editing(false)
}

fn percent(ui: &mut Ui, value: &mut u32, range: RangeInclusive<u32>) {
    ui.add(slider(value, range).suffix("%"));
}

fn seconds(ui: &mut Ui, ms: &mut u32) {
    let slider = slider(ms, OSD_MS_RANGE)
        .step_by(100.0)
        .suffix(" s")
        .custom_formatter(|ms, _| seconds_text(ms))
        .custom_parser(|text| text.trim().parse::<f64>().ok().map(|s| s * 1000.0));
    ui.add(slider);
}

/// At least one decimal, and as many as the milliseconds need.
fn seconds_text(ms: f64) -> String {
    let s = ms / 1000.0;
    if ms % 100.0 == 0.0 { format!("{s:.1}") } else { s.to_string() }
}

/// Whether the list is open.
fn list<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    value: &mut T,
    all: impl IntoIterator<Item = T>,
    name: impl Fn(T) -> &'static str,
) -> bool {
    let list = egui::ComboBox::from_id_salt(id).selected_text(name(*value)).height(LIST_HEIGHT);
    let shown = list.show_ui(ui, |ui| {
        for v in all {
            ui.selectable_value(value, v, name(v));
        }
    });
    shown.inner.is_some()
}

/// A button in the color, which opens a slider for each of its parts.
fn color(ui: &mut Ui, rgb: &mut u32) {
    let [_, mut r, mut g, mut b] = rgb.to_be_bytes();
    let button = ui.add(
        Button::new("").fill(Color32::from_rgb(r, g, b)).min_size(ui.spacing().interact_size),
    );
    Popup::menu(&button).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        for (name, part) in [("R", &mut r), ("G", &mut g), ("B", &mut b)] {
            ui.horizontal(|ui| {
                ui.add_sized([12.0, ROW_HEIGHT], Label::new(name));
                ui.add(slider(part, 0..=255));
            });
        }
    });
    *rgb = u32::from_be_bytes([0, r, g, b]);
}
