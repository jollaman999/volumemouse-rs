//! The tray icon and its menu, a StatusNotifierItem over D-Bus.

use std::sync::OnceLock;
use std::sync::mpsc::Sender;

use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem, SubMenu};

use super::logic::ScrollUnit;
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
}

struct Item {
    view: View,
    scroll_unit: ScrollUnit,
    events: Sender<Event>,
}

impl Item {
    fn send(&self, event: Event) {
        let _ = self.events.send(event);
    }
}

impl ksni::Tray for Item {
    /// The left button opens the menu too.
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        NAME.into()
    }

    fn title(&self) -> String {
        NAME.into()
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
        ICONS.get_or_init(|| ICON_SIZES.map(pixmap).to_vec()).clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: NAME.into(), ..Default::default() }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let View { settings, starts, outputs, offer } = &self.view;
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

fn item(label: &str, choice: Choice) -> MenuItem<Item> {
    StandardItem {
        label: escape(label),
        activate: Box::new(move |item: &mut Item| item.send(Event::Menu(choice.clone()))),
        ..Default::default()
    }
    .into()
}

fn grayed(label: &str) -> MenuItem<Item> {
    StandardItem { label: escape(label), enabled: false, ..Default::default() }.into()
}

fn check(label: &str, checked: bool, choice: Choice) -> MenuItem<Item> {
    CheckmarkItem {
        label: escape(label),
        checked,
        activate: Box::new(move |item: &mut Item| item.send(Event::Menu(choice.clone()))),
        ..Default::default()
    }
    .into()
}

/// A menu in the menu, gray when empty.
fn menu(label: &str, submenu: Vec<MenuItem<Item>>) -> MenuItem<Item> {
    SubMenu { label: escape(label), enabled: !submenu.is_empty(), submenu, ..Default::default() }.into()
}

/// A single underscore marks an access key.
fn escape(label: &str) -> String {
    label.replace('_', "__")
}

/// The speaker as the panel takes it: alpha, red, green and blue.
fn pixmap(size: u32) -> ksni::Icon {
    let mut data = icon::speaker(size, ICON_RGB);
    data.chunks_exact_mut(4).for_each(|pixel| pixel.rotate_right(1));
    ksni::Icon { width: size as i32, height: size as i32, data }
}

pub struct Tray(ksni::blocking::Handle<Item>);

impl Tray {
    /// Shows the icon, or, while there is no tray yet, as soon as there is
    /// one. Fails without a session bus.
    pub fn new(view: View, events: Sender<Event>) -> Result<Self, String> {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let item = Item { view, scroll_unit: ScrollUnit::of(&desktop), events }.assume_sni_available(true);
        item.spawn().map(Self).map_err(|e| e.to_string())
    }

    pub fn update(&self, view: View) {
        self.0.update(|item| item.view = view);
    }

    pub fn remove(self) {
        self.0.shutdown().wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_bytes() {
        let icon = pixmap(16);
        assert_eq!(icon.data.len(), 16 * 16 * 4);
        // Inside the speaker's box, 3 across and 8 down.
        assert_eq!(icon.data[(8 * 16 + 3) * 4..][..4], [0xff, 0x00, 0x78, 0xd4]);
    }

    #[test]
    fn underscores_are_doubled() {
        assert_eq!(escape("alsa_output"), "alsa__output");
    }
}
