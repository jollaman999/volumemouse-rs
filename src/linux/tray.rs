//! The tray icon and its menu, a StatusNotifierItem over D-Bus.

use std::sync::OnceLock;
use std::sync::mpsc::Sender;

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem, SubMenu};

use super::logic::{ScrollUnit, left_opens_menu};
use super::{Event, text};
use crate::config::{self, OsdStyle, Settings};
use crate::icon;
use crate::outputs::Outputs;

/// What a menu choice asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    OpenPage,
    /// Install the new version found.
    Update,
    /// Open the page to download it from by hand.
    OpenDownloads,
    OpenSettings,
    Step(u32),
    /// The output device of this id.
    Output(String),
    ToggleOsd,
    ToggleKeepMute,
    ToggleStart,
    Exit,
}

const NAME: &str = "volumemouse-rs";
const ICON_SIZES: [u32; 6] = [16, 22, 24, 32, 48, 64];
/// A blue that reads on light and dark panels: what color a panel has is
/// not told.
const ICON_RGB: [u8; 3] = [0x00, 0x78, 0xd4];

/// What the menu has about a new version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    None,
    Ready(String),
    /// It is being installed.
    Busy,
}

/// What the menu shows.
#[derive(Debug)]
pub struct View {
    pub settings: Settings,
    pub starts: bool,
    pub outputs: Outputs,
    pub offer: Offer,
    /// Whether the last try to install it failed.
    pub failed: bool,
}

/// `MENU` is whether the left button opens the menu too. It opens the
/// settings otherwise.
pub struct Item<const MENU: bool> {
    view: View,
    scroll_unit: ScrollUnit,
    events: Sender<Event>,
}

impl<const MENU: bool> Item<MENU> {
    fn send(&self, event: Event) {
        let _ = self.events.send(event);
    }

    /// Whether the panel may show the name at the icon. waybar does so right
    /// where the volume window comes up, and over it. It takes the title for
    /// a missing tip.
    fn has_tip(&self) -> bool {
        self.scroll_unit != ScrollUnit::Notch
    }
}

impl<const MENU: bool> ksni::Tray for Item<MENU> {
    const MENU_ON_ACTIVATE: bool = MENU;

    /// Not called with `MENU`.
    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(Event::Menu(Choice::OpenSettings));
    }

    fn id(&self) -> String {
        NAME.into()
    }

    fn title(&self) -> String {
        if self.has_tip() { NAME.into() } else { String::new() }
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::Hardware
    }

    /// The panel has not started its tray yet, or restarts. The icon shows
    /// once there is one.
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        true
    }

    fn secondary_activate(&mut self, _x: i32, _y: i32) {
        self.send(Event::TrayMiddle);
    }

    fn scroll(&mut self, delta: i32, orientation: ksni::Orientation) {
        if orientation == ksni::Orientation::Vertical {
            self.send(Event::TrayWheel(self.scroll_unit.units(delta)));
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        static ICONS: OnceLock<Vec<ksni::Icon>> = OnceLock::new();
        let edged = self.scroll_unit == ScrollUnit::Notch;
        ICONS.get_or_init(|| ICON_SIZES.map(|size| pixmap(size, edged)).to_vec()).clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: self.title(), ..Default::default() }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let View { settings, starts, outputs, offer, failed } = &self.view;
        let t = text(settings);
        let steps = config::STEPS.map(|step| check(&format!("{step}%"), step == settings.step, Choice::Step(step)));
        let devices = outputs.list.iter().map(|device| {
            let current = outputs.current.as_ref() == Some(&device.id);
            check(&device.name, current, Choice::Output(device.id.clone()))
        });
        let mut items = vec![item(&format!("{} {}", t.version, env!("CARGO_PKG_VERSION")), Choice::OpenPage)];
        match offer {
            Offer::None => {}
            Offer::Ready(version) => items.push(item(&t.update_to(version), Choice::Update)),
            Offer::Busy => items.push(grayed(t.updating)),
        }
        if *failed {
            items.push(item(t.open_downloads, Choice::OpenDownloads));
        }
        items.extend([
            item(t.settings, Choice::OpenSettings),
            MenuItem::Separator,
            menu(t.step, steps.into()),
            menu(t.output_device, devices.collect()),
            check(t.osd, settings.osd_style != OsdStyle::Off, Choice::ToggleOsd),
            check(t.keep_mute, settings.keep_mute, Choice::ToggleKeepMute),
            check(t.start, *starts, Choice::ToggleStart),
            MenuItem::Separator,
            item(t.exit, Choice::Exit),
        ]);
        items
    }
}

fn item<const MENU: bool>(label: &str, choice: Choice) -> MenuItem<Item<MENU>> {
    StandardItem {
        label: escape(label),
        activate: Box::new(move |item: &mut Item<MENU>| item.send(Event::Menu(choice.clone()))),
        ..Default::default()
    }
    .into()
}

fn grayed<const MENU: bool>(label: &str) -> MenuItem<Item<MENU>> {
    StandardItem { label: escape(label), enabled: false, ..Default::default() }.into()
}

fn check<const MENU: bool>(label: &str, checked: bool, choice: Choice) -> MenuItem<Item<MENU>> {
    CheckmarkItem {
        label: escape(label),
        checked,
        activate: Box::new(move |item: &mut Item<MENU>| item.send(Event::Menu(choice.clone()))),
        ..Default::default()
    }
    .into()
}

/// A menu in the menu, gray when empty.
fn menu<const MENU: bool>(label: &str, submenu: Vec<MenuItem<Item<MENU>>>) -> MenuItem<Item<MENU>> {
    SubMenu { label: escape(label), enabled: !submenu.is_empty(), submenu, ..Default::default() }.into()
}

/// A single underscore marks an access key.
fn escape(label: &str) -> String {
    label.replace('_', "__")
}

/// The speaker as the panel takes it: alpha, red, green and blue. `edged`
/// has a white edge around it: waybar has its icons on a blue of its own.
fn pixmap(size: u32, edged: bool) -> ksni::Icon {
    let mut data = icon::speaker(size, ICON_RGB);
    if edged {
        add_edge(&mut data, size as usize);
    }
    data.chunks_exact_mut(4).for_each(|pixel| pixel.rotate_right(1));
    ksni::Icon { width: size as i32, height: size as i32, data }
}

/// Puts a white one, larger by an edge, under an image of `size` pixels a
/// side: red, green, blue and alpha.
fn add_edge(data: &mut [u8], size: usize) {
    let alpha: Vec<u8> = data.chunks_exact(4).map(|pixel| pixel[3]).collect();
    let width = size.div_ceil(24);
    for (at, pixel) in data.chunks_exact_mut(4).enumerate() {
        let (x, y) = (at % size, at / size);
        let around = |v: usize| v.saturating_sub(width)..(v + width + 1).min(size);
        let edge = around(y).flat_map(|y| around(x).map(move |x| y * size + x)).map(|at| alpha[at]).max();
        let (over, under) = (u32::from(pixel[3]), u32::from(edge.unwrap_or_default()));
        // Both are of one shape, so the lower one shows through as far as
        // the upper one leaves it.
        let shown = under * (255 - over) / 255;
        let all = over + shown;
        for color in &mut pixel[..3] {
            *color = (u32::from(*color) * over + 255 * shown).checked_div(all).unwrap_or_default() as u8;
        }
        pixel[3] = all as u8;
    }
}

pub enum Tray {
    /// The left button opens the menu.
    Menu(Handle<Item<true>>),
    /// The left button opens the settings.
    Settings(Handle<Item<false>>),
}

impl Tray {
    /// Shows the icon, or, while there is no tray yet, as soon as there is
    /// one. Fails without a session bus.
    pub fn new(view: View, events: Sender<Event>) -> Result<Self, String> {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let scroll_unit = ScrollUnit::of(&desktop);
        if left_opens_menu(&desktop) {
            let item = Item::<true> { view, scroll_unit, events };
            item.assume_sni_available(true).spawn().map(Self::Menu)
        } else {
            let item = Item::<false> { view, scroll_unit, events };
            item.assume_sni_available(true).spawn().map(Self::Settings)
        }
        .map_err(|e| e.to_string())
    }

    pub fn update(&self, view: View) {
        match self {
            Self::Menu(handle) => _ = handle.update(|item| item.view = view),
            Self::Settings(handle) => _ = handle.update(|item| item.view = view),
        }
    }

    pub fn remove(self) {
        match self {
            Self::Menu(handle) => handle.shutdown().wait(),
            Self::Settings(handle) => handle.shutdown().wait(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_bytes() {
        let icon = pixmap(16, false);
        assert_eq!(icon.data.len(), 16 * 16 * 4);
        // Inside the speaker's box, 3 across and 8 down.
        assert_eq!(icon.data[(8 * 16 + 3) * 4..][..4], [0xff, 0x00, 0x78, 0xd4]);
    }

    #[test]
    fn an_edge_goes_around() {
        // One pixel of a color in the middle of 5 by 5.
        let mut data = vec![0; 5 * 5 * 4];
        data[12 * 4..][..4].copy_from_slice(&[1, 2, 3, 255]);
        add_edge(&mut data, 5);
        for (at, pixel) in data.chunks_exact(4).enumerate() {
            let near = (1..4).contains(&(at % 5)) && (1..4).contains(&(at / 5));
            let wanted = if at == 12 { [1, 2, 3, 255] } else if near { [255; 4] } else { [0; 4] };
            assert_eq!(pixel, wanted, "{at}");
        }
    }

    #[test]
    fn underscores_are_doubled() {
        assert_eq!(escape("alsa_output"), "alsa__output");
    }
}
