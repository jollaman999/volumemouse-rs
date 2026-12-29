//! The window's contents: a row for each setting, on a tab with those it
//! belongs to.

use eframe::egui::{
    self, Align, DragValue, FontId, Layout, RichText, ScrollArea, Sense, Ui,
    text::{LayoutJob, TextWrapping}, vec2,
};

use super::glass;
use super::keys::{Refused, Slot};
use super::look::{
    self, CARD_GAP, CLEAR, FIELD_WIDTH, Key, SLIDER_WIDTH, card, line, list, look_of, note, row,
    swatches, swatches_width, switch,
};
use super::preview::{self, Sample};
use super::update::{Ask, State};
use crate::config::{
    MAX_VOLUME_RANGE, OSD_MS_RANGE, OSD_OPACITY_RANGE, OSD_SIZE_RANGE, OsdPlace, OsdStyle,
    STEP_RANGE, Settings, Theme, UPDATE_HOURS,
};
use crate::lang::Lang;
use crate::osd_colors::Colors;
use crate::text::Text;
use crate::update::VERSION;

/// Room around everything in the window.
pub const MARGIN: f32 = 16.0;
/// The width of a hotkey's field and the button to clear it.
pub const KEYS_WIDTH: f32 = FIELD_WIDTH + 8.0 + CLEAR;
/// The speaker on the last tab.
const ICON: f32 = 64.0;
const ICON_RGB: u32 = 0x0078d4;
/// The most lines there are for why something failed.
const REASON_ROWS: usize = 3;

/// Colors for the bar, and for what is behind it.
const BAR_COLORS: [u32; 7] =
    [0x0078d4, 0x7c5cf0, 0x0d9488, 0x2fa84f, 0xf59e0b, 0xe5484d, 0xec4899];
const BACK_COLORS: [u32; 4] = [0x202020, 0x1e293b, 0x3b2a5e, 0xffffff];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    General,
    Osd,
    Hotkeys,
    Updates,
}

impl Tab {
    pub const ALL: [Self; 4] = [Self::General, Self::Osd, Self::Hotkeys, Self::Updates];

    pub fn name(self, t: &Text) -> &'static str {
        match self {
            Self::General => t.general,
            Self::Osd => t.osd_window,
            Self::Hotkeys => t.hotkeys,
            Self::Updates => t.updates,
        }
    }
}

pub struct Form {
    pub text: &'static Text,
    pub tab: Tab,
    sample: Sample,
    pub settings: Settings,
    pub start: bool,
    /// The function whose hotkey field waits for a key.
    pub waiting: Option<Slot>,
    /// Whether the wheel's field waits for a turn with keys held.
    pub wheel_waits: bool,
    pub refused: Option<Refused>,
    /// The hotkeys another program has, by place in [`Slot::ALL`].
    pub missing: [bool; Slot::ALL.len()],
    /// Whether another program has the wheel with those keys.
    pub wheel_missing: bool,
    /// Whether hotkeys can be had at all.
    pub works: bool,
    /// Whether the wheel can be had anywhere on the screen.
    pub wheel_works: bool,
    /// See [`super::Host::system_osd_dark`].
    pub system_osd_dark: Option<bool>,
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
            tab: Tab::General,
            sample: Sample::default(),
            settings,
            start,
            waiting: None,
            wheel_waits: false,
            refused: None,
            missing: Default::default(),
            wheel_missing: false,
            works: true,
            wheel_works: true,
            system_osd_dark: None,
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
            None => (self.wheel_missing || self.missing.contains(&true)).then(|| t.hotkey_taken.to_string()),
        }
    }

    /// What to know of the hotkeys though they work.
    pub fn note(&self) -> Option<&'static str> {
        let t = self.text;
        let mut s = self.settings;
        let alone = Slot::ALL.iter().any(|slot| slot.hotkey(&mut s).is_some_and(|h| h.takes_typing()));
        if alone { Some(t.key_alone) } else { (!self.wheel_works).then_some(t.no_hot_wheel) }
    }

    /// Whether a field waits for a hotkey or the wheel.
    pub fn waits(&self) -> bool {
        self.waiting.is_some() || self.wheel_waits
    }

    pub fn stop_waiting(&mut self) {
        (self.waiting, self.wheel_waits) = (None, false);
    }

    /// Everything in the window: the tabs, and below them what is on the
    /// one that is open, to scroll where it does not fit. The height that
    /// all of it needs.
    pub fn show(&mut self, ui: &mut Ui) -> f32 {
        glass::page(ui);
        let top = ui.cursor().top();
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(MARGIN - 2.0);
        ui.horizontal(|ui| {
            ui.add_space(MARGIN);
            ui.scope(|ui| {
                ui.set_width(ui.available_width() - MARGIN);
                let names = Tab::ALL.map(|tab| tab.name(self.text));
                let before = self.tab;
                let found = matches!(self.update, State::Found(_)) && self.settings.update_check;
                let dot = found.then_some((Tab::Updates, self.text.update_found));
                look::tabs(ui, &mut self.tab, &Tab::ALL, &names, dot);
                if self.tab != before {
                    self.stop_waiting();
                    self.refused = None;
                }
            });
        });
        ui.add_space(CARD_GAP - 4.0);
        let head = ui.cursor().top() - top;
        // The bar to scroll with is at the edge of the window, not over the
        // cards.
        let area = ScrollArea::vertical().id_salt(self.tab as u8).auto_shrink(false);
        let shown = area.show(ui, |ui| {
            let margin = egui::Margin { left: MARGIN as i8, right: MARGIN as i8, top: 4, bottom: MARGIN as i8 };
            egui::Frame::new().inner_margin(margin).show(ui, |ui| self.contents(ui));
        });
        head + shown.content_size.y
    }

    fn contents(&mut self, ui: &mut Ui) {
        // The list of languages is on one tab only.
        self.listed = false;
        match self.tab {
            Tab::General => self.general(ui),
            Tab::Osd => self.osd(ui),
            Tab::Hotkeys => self.hotkeys(ui),
            Tab::Updates => self.updates(ui),
        }
    }

    fn general(&mut self, ui: &mut Ui) {
        let t = self.text;
        let s = &mut self.settings;
        card(ui, |ui| {
            row(ui, t.step, Some(t.step_note), SLIDER_WIDTH, |ui| {
                look::slider(ui, &mut s.step, STEP_RANGE, 1.0, percent);
            });
            line(ui);
            row(ui, t.max_volume, Some(t.max_volume_note), SLIDER_WIDTH, |ui| {
                look::slider(ui, &mut s.max_volume, MAX_VOLUME_RANGE, 1.0, percent);
            });
            line(ui);
            switch(ui, t.keep_mute, Some(t.keep_mute_note), &mut s.keep_mute);
        });
        ui.add_space(CARD_GAP);
        card(ui, |ui| {
            let before = s.language;
            let no_font = &self.no_font;
            let name = |lang: Option<Lang>| match lang {
                None => t.system_language,
                Some(lang) if no_font.contains(&lang) => lang.code(),
                Some(lang) => lang.native_name(),
            };
            let all = std::iter::once(None).chain(Lang::ALL.map(Some));
            let open = row(ui, t.language, None, FIELD_WIDTH, |ui| {
                list(ui, "language", &mut s.language, all, name)
            });
            self.listed = open && s.language == before;
            line(ui);
            let names = Theme::ALL.map(|theme| theme_name(theme, t));
            let width = look::choice_width(ui, &names);
            row(ui, t.theme, None, width, |ui| {
                look::choice(ui, &mut s.theme, &Theme::ALL, &names);
            });
            line(ui);
            switch(ui, t.start, Some(t.start_note), &mut self.start);
        });
        ui.add_space(CARD_GAP + 2.0);
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            let changed = self.settings != Settings::default();
            let button = ui.add_enabled_ui(changed, |ui| glass::button(ui, t.defaults, false));
            if button.inner.clicked() {
                self.settings = Settings::default();
                self.restored = true;
                self.stop_waiting();
                self.refused = None;
            }
        });
    }

    fn osd(&mut self, ui: &mut Ui) {
        let t = self.text;
        let s = &mut self.settings;
        let system = self.system_osd_dark.filter(|_| s.theme == Theme::System);
        let dark = system.unwrap_or(ui.visuals().dark_mode);
        preview::show(ui, s, dark, &mut self.sample, t.style_off);
        ui.add_space(CARD_GAP);
        card(ui, |ui| {
            let mut style = s.osd_style;
            row(ui, t.osd_style, None, FIELD_WIDTH, |ui| {
                list(ui, "style", &mut style, OsdStyle::ALL, |v| style_name(v, t));
            });
            if style != s.osd_style {
                set_style(s, style);
            }
            ui.add_enabled_ui(s.osd_style != OsdStyle::Off, |ui| {
                line(ui);
                row(ui, t.osd_place, None, FIELD_WIDTH, |ui| {
                    list(ui, "place", &mut s.osd_place, OsdPlace::ALL, |v| place_name(v, t));
                });
                line(ui);
                row(ui, t.osd_size, None, SLIDER_WIDTH, |ui| {
                    look::slider(ui, &mut s.osd_size, OSD_SIZE_RANGE, 1.0, percent);
                });
                line(ui);
                row(ui, t.osd_time, None, SLIDER_WIDTH, |ui| {
                    look::slider(ui, &mut s.osd_ms, OSD_MS_RANGE, 100.0, seconds);
                });
            });
        });
        ui.add_space(CARD_GAP);
        card(ui, |ui| {
            ui.add_enabled_ui(s.osd_style != OsdStyle::Off, |ui| {
                row(ui, t.osd_color, None, swatches_width(BAR_COLORS.len()), |ui| {
                    let now = s.osd_color;
                    if let Some(rgb) = swatches(ui, "bar", Some(now), now, &BAR_COLORS, t.other_color) {
                        s.osd_color = rgb;
                    }
                });
                line(ui);
                let pill = look::pick_width(ui, t.osd_back_theme);
                let width = pill + 8.0 + swatches_width(BACK_COLORS.len());
                row(ui, t.osd_back, None, width, |ui| {
                    if look::pick(ui, s.osd_back.is_none(), t.osd_back_theme, pill).clicked() {
                        s.osd_back = None;
                    }
                    let start = Colors::new(dark, None).back;
                    let chosen = swatches(ui, "back", s.osd_back, start, &BACK_COLORS, t.other_color);
                    s.osd_back = chosen.or(s.osd_back);
                });
                line(ui);
                row(ui, t.osd_opacity, None, SLIDER_WIDTH, |ui| {
                    look::slider(ui, &mut s.osd_opacity, OSD_OPACITY_RANGE, 1.0, percent);
                });
            });
        });
    }

    fn hotkeys(&mut self, ui: &mut Ui) {
        let t = self.text;
        card(ui, |ui| {
            note(ui, t.hotkeys_note);
            for (slot, missing) in Slot::ALL.into_iter().zip(self.missing) {
                line(ui);
                ui.add_enabled_ui(self.works, |ui| {
                    row(ui, slot.name(t), None, KEYS_WIDTH, |ui| self.hotkey(ui, slot, missing));
                });
            }
            line(ui);
            ui.add_enabled_ui(self.wheel_works, |ui| {
                row(ui, t.hot_wheel, None, KEYS_WIDTH, |ui| self.hot_wheel(ui));
                // Across the card: beside the field it would take many lines.
                note(ui, t.hot_wheel_note);
            });
        });
        if let Some(text) = self.warning() {
            ui.add_space(CARD_GAP);
            look::warning(ui, &text);
        } else if let Some(text) = self.note() {
            ui.add_space(CARD_GAP / 2.0);
            note(ui, text);
        }
    }

    fn updates(&mut self, ui: &mut Ui) {
        let t = self.text;
        card(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(14.0);
                let (icon, _) = ui.allocate_exact_size(vec2(ICON, ICON), Sense::hover());
                look::speaker(ui, icon, false, look::color32(ICON_RGB));
                ui.add_space(4.0);
                ui.label(RichText::new("volumemouse-rs").size(20.0));
                ui.add_space(2.0);
                ui.label(RichText::new(format!("{} {VERSION}", t.version)).weak());
                ui.add_space(12.0);
                self.said(ui);
                ui.add_space(12.0);
                let (label, ask) = self.update.button(t);
                let main = matches!(ask, Some(Ask::Install(_)));
                let button = ui.add_enabled_ui(ask.is_some(), |ui| {
                    ui.vertical_centered(|ui| glass::button(ui, &label, main)).inner
                });
                if button.inner.clicked() {
                    self.asked = ask;
                }
                if self.update.says(t).1 {
                    ui.add_space(8.0);
                    if ui.link(t.open_downloads).clicked() {
                        self.asked = Some(Ask::OpenPage);
                    }
                }
                ui.add_space(14.0);
            });
        });
        ui.add_space(CARD_GAP);
        let s = &mut self.settings;
        card(ui, |ui| {
            switch(ui, t.update_check, None, &mut s.update_check);
            line(ui);
            ui.add_enabled_ui(s.update_check, |ui| {
                row(ui, t.update_every, None, FIELD_WIDTH, |ui| {
                    list(ui, "hours", &mut s.update_hours, UPDATE_HOURS, |hours| hours_name(hours, t));
                });
            });
        });
    }

    /// How the look for a new version went. A reason that is too long shows
    /// whole under the cursor.
    fn said(&self, ui: &mut Ui) {
        let (text, failed) = self.update.says(self.text);
        let k = look_of(ui);
        let color = match self.update {
            _ if failed => k.bad,
            State::UpToDate | State::Found(_) | State::Installed => k.good,
            _ => k.text_dim,
        };
        let mut job = LayoutJob::simple(text.clone(), FontId::proportional(14.0), color, 0.0);
        job.halign = Align::Center;
        job.wrap = TextWrapping {
            max_width: ui.available_width() - 16.0,
            max_rows: REASON_ROWS,
            break_anywhere: false,
            ..Default::default()
        };
        let galley = ui.painter().layout_job(job);
        // A line is always there, so the button stays where it is.
        let height = galley.size().y.max(ui.text_style_height(&egui::TextStyle::Body));
        let size = vec2(ui.available_width(), height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let cut = galley.elided;
        ui.painter().galley(rect.center_top(), galley, color);
        if cut {
            response.on_hover_text(text);
        }
    }

    fn hotkey(&mut self, ui: &mut Ui, slot: Slot, missing: bool) {
        let t = self.text;
        let hotkey = *slot.hotkey(&mut self.settings);
        let waits = self.waiting == Some(slot);
        let (label, key) = if waits {
            (t.press_key.to_string(), Key::Waits)
        } else if let Some(hotkey) = hotkey {
            let there = self.there.iter().zip(Slot::ALL).find(|(_, s)| *s == slot);
            let there = there.and_then(|(there, _)| there.clone());
            let key = if missing { Key::Missing } else { Key::Set };
            (there.unwrap_or_else(|| hotkey.to_string()), key)
        } else {
            (t.no_hotkey.to_string(), Key::Unset)
        };
        let field = look::key_field(ui, &label, key);
        if field.clicked() {
            self.waiting = (!waits).then_some(slot);
            self.refused = None;
        } else if waits && field.clicked_elsewhere() {
            self.waiting = None;
        }
        if look::clear_button(ui, hotkey.is_some(), t.clear) {
            *slot.hotkey(&mut self.settings) = None;
            self.waiting = None;
            self.refused = None;
        }
    }

    fn hot_wheel(&mut self, ui: &mut Ui) {
        let (t, keys, waits) = (self.text, self.settings.hot_wheel, self.wheel_waits);
        let (label, key) = if waits {
            (t.turn_wheel.to_string(), Key::Waits)
        } else if let Some(keys) = keys {
            let key = if self.wheel_missing { Key::Missing } else { Key::Set };
            (format!("{keys}+{}", t.wheel), key)
        } else {
            (t.no_hotkey.to_string(), Key::Unset)
        };
        let field = look::key_field(ui, &label, key).on_disabled_hover_text(t.no_hot_wheel);
        if field.clicked() {
            self.wheel_waits = !waits;
            self.refused = None;
        } else if waits && field.clicked_elsewhere() {
            self.wheel_waits = false;
        }
        if look::clear_button(ui, keys.is_some(), t.clear) {
            self.settings.hot_wheel = None;
            self.wheel_waits = false;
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

fn theme_name(theme: Theme, t: &Text) -> &'static str {
    match theme {
        Theme::System => t.theme_system,
        Theme::Light => t.theme_light,
        Theme::Dark => t.theme_dark,
    }
}

fn percent(value: DragValue<'_>) -> DragValue<'_> {
    value.suffix("%")
}

fn seconds(value: DragValue<'_>) -> DragValue<'_> {
    value
        .suffix(" s")
        .custom_formatter(|ms, _| seconds_text(ms))
        .custom_parser(|text| text.trim().parse::<f64>().ok().map(|s| s * 1000.0))
}

/// At least one decimal, and as many as the milliseconds need.
fn seconds_text(ms: f64) -> String {
    let s = ms / 1000.0;
    if ms % 100.0 == 0.0 { format!("{s:.1}") } else { s.to_string() }
}
