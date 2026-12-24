//! The icon in the menu bar and its menu.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBitmapImageRep, NSControlStateValueOff, NSControlStateValueOn, NSDeviceRGBColorSpace,
    NSImage, NSMenu, NSMenuItem, NSSquareStatusItemLength, NSStatusBar, NSStatusItem, NSWorkspace,
};
use objc2_foundation::{NSSize, NSString, NSURL};

use super::logic::Update;
use super::settings;
use crate::config::{self, OsdStyle, Settings};
use crate::icon;
use crate::outputs::Outputs;
use crate::update::Release;

/// What a menu choice asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    OpenPage,
    Update,
    OpenSettings,
    Step(u32),
    /// The device at this place in the list.
    Output(usize),
    ToggleOsd,
    ToggleKeepMute,
    ToggleStart,
    Exit,
}

const ID_VERSION: isize = 1;
const ID_SETTINGS: isize = 2;
const ID_UPDATE: isize = 3;
const ID_STEP: isize = 100;
const ID_OSD: isize = 200;
const ID_START: isize = 201;
const ID_KEEP_MUTE: isize = 202;
const ID_EXIT: isize = 299;
/// Added to a device's place in the list.
const ID_OUTPUT: isize = 1000;

/// The size of the icon in the menu bar, in points.
const ICON_POINTS: u32 = 18;

pub fn choice(tag: isize) -> Option<Choice> {
    match tag {
        ID_VERSION => Some(Choice::OpenPage),
        ID_UPDATE => Some(Choice::Update),
        ID_SETTINGS => Some(Choice::OpenSettings),
        ID_OSD => Some(Choice::ToggleOsd),
        ID_KEEP_MUTE => Some(Choice::ToggleKeepMute),
        ID_START => Some(Choice::ToggleStart),
        ID_EXIT => Some(Choice::Exit),
        tag if tag >= ID_OUTPUT => Some(Choice::Output((tag - ID_OUTPUT) as usize)),
        tag => {
            let step = u32::try_from(tag - ID_STEP).ok()?;
            config::STEPS.contains(&step).then_some(Choice::Step(step))
        }
    }
}

/// Puts the icon in the menu bar. `menu` opens on a click.
pub fn add_icon(mtm: MainThreadMarker, menu: &NSMenu) -> Retained<NSStatusItem> {
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
    if let Some(button) = item.button(mtm) {
        let image = image(ICON_POINTS, [0xff; 3], icon::speaker);
        // Drawn black or white, as the menu bar needs.
        image.iter().for_each(|image| image.setTemplate(true));
        button.setImage(image.as_deref());
        button.setToolTip(Some(&NSString::from_str("volumemouse-rs")));
    }
    item.setMenu(Some(menu));
    item
}

/// Fills `menu` anew. Its choices send `chosen` to `target`, with the item,
/// whose tag [`choice`] reads.
pub fn fill(
    mtm: MainThreadMarker,
    menu: &NSMenu,
    now: &Settings,
    outputs: &Outputs,
    update: &Update<Release>,
    target: &AnyObject,
    chosen: Sel,
) {
    let t = settings::text(now);
    let add = |menu: &NSMenu, title: &str, id: isize, on: bool| {
        let item = item(mtm, title, Some(chosen));
        unsafe { item.setTarget(Some(target)) };
        item.setTag(id);
        item.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
        menu.addItem(&item);
    };
    menu.removeAllItems();
    add(menu, &format!("{} {}", t.version, env!("CARGO_PKG_VERSION")), ID_VERSION, false);
    match update {
        Update::None => {}
        Update::Ready(release) => add(menu, &t.update_to(&release.version), ID_UPDATE, false),
        // Without an action, it cannot be chosen.
        Update::Installing(_) => menu.addItem(&item(mtm, t.updating, None)),
    }
    add(menu, t.settings, ID_SETTINGS, false);
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let steps = submenu(mtm, menu, t.step);
    for s in config::STEPS {
        add(&steps, &format!("{s}%"), ID_STEP + s as isize, s == now.step);
    }
    if !outputs.list.is_empty() {
        let sub = submenu(mtm, menu, t.output_device);
        for (id, output) in (ID_OUTPUT..).zip(&outputs.list) {
            add(&sub, &output.name, id, Some(&output.id) == outputs.current.as_ref());
        }
    }
    add(menu, t.osd, ID_OSD, now.osd_style != OsdStyle::Off);
    add(menu, t.keep_mute, ID_KEEP_MUTE, now.keep_mute);
    add(menu, t.start, ID_START, settings::starts_at_sign_in());
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    add(menu, t.exit, ID_EXIT, false);
}

fn submenu(mtm: MainThreadMarker, menu: &NSMenu, title: &str) -> Retained<NSMenu> {
    let sub = NSMenu::new(mtm);
    let item = item(mtm, title, None);
    item.setSubmenu(Some(&sub));
    menu.addItem(&item);
    sub
}

fn item(mtm: MainThreadMarker, title: &str, action: Option<Sel>) -> Retained<NSMenuItem> {
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            action,
            &NSString::new(),
        )
    }
}

/// Opens a page in the default browser.
pub fn open_page(url: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

/// What `draw`, of [`crate::icon`], gives in `rgb`, `points` wide and high
/// with two pixels a point.
pub fn image(
    points: u32,
    rgb: [u8; 3],
    draw: fn(u32, [u8; 3]) -> Vec<u8>,
) -> Option<Retained<NSImage>> {
    let size = points.max(1) * 2;
    let mut rgba = draw(size, rgb);
    for pixel in rgba.chunks_exact_mut(4) {
        // Colors are taken as multiplied by alpha already.
        let alpha = u16::from(pixel[3]);
        for c in &mut pixel[..3] {
            *c = (u16::from(*c) * alpha / 255) as u8;
        }
    }
    let side = size as isize;
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            side,
            side,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            side * 4,
            32,
        )
    }?;
    let data = rep.bitmapData();
    if data.is_null() {
        return None;
    }
    // The size asked for above.
    unsafe { std::ptr::copy_nonoverlapping(rgba.as_ptr(), data, rgba.len()) };
    let points = f64::from(points);
    let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(points, points));
    image.addRepresentation(&rep);
    Some(image)
}
