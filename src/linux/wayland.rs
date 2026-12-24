//! The OSD on Wayland, through the layer shell of wlroots and KWin. A
//! click or drag on the bar sets the volume, a click on the speaker mutes
//! or unmutes, the wheel works on it too. It never takes the keyboard and
//! stays while the pointer is in use on it.

use std::sync::mpsc::Sender;
use std::time::Duration;

use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::globals::GlobalData;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::calloop::channel::{self, Channel};
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay_client_toolkit::reexports::calloop::{EventLoop, LoopHandle, RegistrationToken};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_output, wl_pointer, wl_seat, wl_shm, wl_surface,
};
use smithay_client_toolkit::reexports::client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
use smithay_client_toolkit::reexports::protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::{
    wp_viewport::WpViewport, wp_viewporter::WpViewporter,
};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::pointer::{
    AxisScroll, BTN_LEFT, CursorIcon, PointerEvent, PointerEventKind, PointerHandler, ThemeSpec,
    ThemedPointer,
};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shm::slot::SlotPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm, registry_handlers,
};

use super::draw::{Paint, Painter};
use super::{Event, OsdEvent};
use crate::config::{OsdPlace, OsdStyle, Settings};
use crate::osd_layout::{Content, Hit, Layout, Rect, Shape, Spot};
use crate::ui::FontFile;
use crate::wheel::NOTCH;

/// Wayland counts scales in this many parts.
const SCALE_ONE: u32 = 120;
/// How far a surface scrolls for one notch of a wheel, by custom.
const NOTCH_LENGTH: f64 = 15.0;

enum Command {
    Show(Settings, Content),
    Update(Content),
    Follow(Settings),
    UseFonts(Vec<FontFile>),
    SetDark(bool),
}

/// The window, which lives in a thread of its own.
pub struct Osd {
    commands: channel::Sender<Command>,
}

impl Osd {
    /// None without a Wayland session or where its compositor has no layer
    /// shell, as in GNOME.
    pub fn new(events: Sender<Event>, fonts: Vec<FontFile>) -> Option<Self> {
        let connection = Connection::connect_to_env().ok()?;
        let (globals, queue) = registry_queue_init(&connection).ok()?;
        let qh = queue.handle();
        let layer_shell = LayerShell::bind(&globals, &qh).ok()?;
        let compositor = CompositorState::bind(&globals, &qh).ok()?;
        let shm = Shm::bind(&globals, &qh).ok()?;
        let pool = SlotPool::new(4096, &shm).ok()?;
        let fractional = globals
            .bind::<WpFractionalScaleManagerV1, _, _>(&qh, 1..=1, GlobalData)
            .ok()
            .zip(globals.bind::<WpViewporter, _, _>(&qh, 1..=1, GlobalData).ok());
        let registry = RegistryState::new(&globals);
        let seats = SeatState::new(&globals, &qh);
        let outputs = OutputState::new(&globals, &qh);
        let ended = events.clone();
        let (commands, received) = channel::channel();
        std::thread::Builder::new()
            .name("osd".into())
            .spawn(move || {
                let done = EventLoop::try_new().map_err(|e| e.to_string()).and_then(|mut l| {
                    let mut state = State {
                        registry,
                        seats,
                        outputs,
                        compositor,
                        layer_shell,
                        shm,
                        pool,
                        fractional,
                        connection: connection.clone(),
                        qh,
                        timers: l.handle(),
                        pointer: None,
                        painter: Painter::new(&fonts),
                        dark: false,
                        events,
                        shown: None,
                        timer: None,
                    };
                    run(&mut l, &mut state, connection, queue, received)
                });
                if let Err(e) = done {
                    eprintln!("volumemouse-rs: the Wayland session ended: {e}");
                    let _ = ended.send(Event::Quit);
                }
            })
            .ok()?;
        Some(Self { commands })
    }

    /// Shows `content` for the time in `settings`. While the window is up
    /// it stays where it is and only the number changes; new settings wait
    /// for the end of a drag.
    pub fn show(&self, settings: &Settings, content: Content) {
        let _ = self.commands.send(Command::Show(*settings, content));
    }

    /// Changes what the window shows and restarts its time, if it is up.
    pub fn update(&self, content: Content) {
        let _ = self.commands.send(Command::Update(content));
    }

    /// Draws with other fonts from the next time on.
    pub fn use_fonts(&self, fonts: Vec<FontFile>) {
        let _ = self.commands.send(Command::UseFonts(fonts));
    }

    /// Draws for a dark or a light desktop, at once if the window is up.
    pub fn set_dark(&self, dark: bool) {
        let _ = self.commands.send(Command::SetDark(dark));
    }

    /// Takes on changed settings if the window is up, after a drag if there
    /// is one. Hides the volume when they turn it off.
    pub fn follow(&self, settings: &Settings) {
        let _ = self.commands.send(Command::Follow(*settings));
    }
}

/// Until the program ends or the compositor goes away.
fn run(
    event_loop: &mut EventLoop<'static, State>,
    state: &mut State,
    connection: Connection,
    queue: EventQueue<State>,
    received: Channel<Command>,
) -> Result<(), String> {
    let handle = event_loop.handle();
    WaylandSource::new(connection, queue)
        .insert(handle.clone())
        .map_err(|e| e.to_string())?;
    let stop = event_loop.get_signal();
    handle
        .insert_source(received, move |event, (), state| match event {
            channel::Event::Msg(command) => state.obey(command),
            channel::Event::Closed => stop.stop(),
        })
        .map_err(|e| e.to_string())?;
    event_loop.run(None, state, |_| {}).map_err(|e| e.to_string())
}

/// Where the pointer is on the window.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pointer {
    Off,
    /// Where it was when the window came up under it: not in use.
    Resting(f64, f64),
    InUse,
}

/// The window as it is up. Dropping it takes it down.
struct Shown {
    layer: LayerSurface,
    fraction: Option<(WpFractionalScaleV1, WpViewport)>,
    /// In [`SCALE_ONE`] parts.
    scale: u32,
    /// Whether the compositor agreed to the size, before which nothing
    /// may be drawn.
    configured: bool,
    content: Content,
    /// In the compositor's units, at which the pointer counts, and the
    /// percent it was made at.
    layout: Layout,
    size: i32,
    settings: Settings,
    /// The settings to take on when the drag ends.
    next: Option<Settings>,
    dragging: bool,
    pointer: Pointer,
    /// What of a notch a touchpad has scrolled so far.
    scrolled: f64,
}

impl Drop for Shown {
    fn drop(&mut self) {
        if let Some((fraction, viewport)) = self.fraction.take() {
            fraction.destroy();
            viewport.destroy();
        }
    }
}

struct State {
    registry: RegistryState,
    seats: SeatState,
    outputs: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    pool: SlotPool,
    fractional: Option<(WpFractionalScaleManagerV1, WpViewporter)>,
    connection: Connection,
    qh: QueueHandle<State>,
    timers: LoopHandle<'static, State>,
    pointer: Option<ThemedPointer>,
    painter: Painter,
    /// Whether the desktop is dark.
    dark: bool,
    events: Sender<Event>,
    shown: Option<Shown>,
    timer: Option<RegistrationToken>,
}

impl State {
    fn obey(&mut self, command: Command) {
        match command {
            Command::Show(settings, content) => self.put(settings, content),
            Command::Update(content) => {
                if let Some(s) = &self.shown {
                    self.put(s.next.unwrap_or(s.settings), content);
                }
            }
            Command::Follow(settings) => self.follow(settings),
            Command::UseFonts(fonts) => self.painter = Painter::new(&fonts),
            Command::SetDark(dark) => {
                if std::mem::replace(&mut self.dark, dark) != dark {
                    self.draw();
                }
            }
        }
    }

    fn follow(&mut self, settings: Settings) {
        let Some(s) = &mut self.shown else {
            return;
        };
        if s.dragging {
            s.next = Some(settings);
        } else if settings.osd_style == OsdStyle::Off && matches!(s.content, Content::Level { .. }) {
            self.hide();
        } else {
            let content = s.content.clone();
            self.put(settings, content);
        }
    }

    fn put(&mut self, settings: Settings, content: Content) {
        let shape = Shape::of(settings.osd_style, &content);
        match (&mut self.shown, shape) {
            (Some(s), _) if s.dragging && matches!(content, Content::Level { .. }) => {
                s.content = content;
                s.next = Some(settings);
                self.draw();
            }
            // A message stays up when the style shows no volume.
            (Some(_), None) => {}
            (None, None) => return,
            (Some(s), Some(shape)) if shape == s.layout.shape && same_place(&s.settings, &settings) => {
                s.content = content;
                s.settings = settings;
                s.next = None;
                self.draw();
            }
            (_, Some(shape)) => {
                let size = self.fit(shape, settings.osd_size as i32);
                self.open(shape, size, settings, content);
            }
        }
        self.restart_timer();
    }

    /// `scale`, or less where the window would not fit on every monitor:
    /// which one it comes up on is not known before.
    fn fit(&self, shape: Shape, scale: i32) -> i32 {
        let sizes = self.outputs.outputs().filter_map(|o| self.outputs.info(&o)?.logical_size);
        let Some((w, h)) = sizes.reduce(|a, b| (a.0.min(b.0), a.1.min(b.1))) else {
            return scale;
        };
        let work = Rect::new(0, 0, w, h);
        let spot = Spot { bar: Rect::default(), bar_monitor: work, cursor: (0, 0), work };
        spot.fit(OsdPlace::Bottom, shape, scale)
    }

    /// Brings up the window, or changes the one that is up. A new size shows
    /// once the compositor agrees to it.
    fn open(&mut self, shape: Shape, size: i32, settings: Settings, content: Content) {
        let layout = Layout::new(shape, size);
        let mut s = match self.shown.take() {
            Some(s) => s,
            None => {
                let surface = self.compositor.create_surface(&self.qh);
                let fraction = self.fractional.as_ref().map(|(manager, viewporter)| {
                    (
                        manager.get_fractional_scale(&surface, &self.qh, surface.downgrade()),
                        viewporter.get_viewport(&surface, &self.qh, GlobalData),
                    )
                });
                let layer = self.layer_shell.create_layer_surface(
                    &self.qh,
                    surface,
                    Layer::Overlay,
                    Some("volumemouse-rs"),
                    None,
                );
                layer.set_keyboard_interactivity(KeyboardInteractivity::None);
                Shown {
                    layer,
                    fraction,
                    scale: SCALE_ONE,
                    configured: false,
                    content: content.clone(),
                    layout,
                    size,
                    settings,
                    next: None,
                    dragging: false,
                    pointer: Pointer::Off,
                    scrolled: 0.0,
                }
            }
        };
        (s.content, s.settings, s.next) = (content, settings, None);
        // The compositor may have nothing to say to another place alone.
        s.configured &= same_size(&s.layout, &layout);
        (s.layout, s.size, s.dragging) = (layout, size, false);
        let margin = layout.margin();
        s.layer.set_anchor(anchor(settings.osd_place));
        s.layer.set_margin(margin, margin, margin, margin);
        s.layer.set_size(layout.width as u32, layout.height as u32);
        s.layer.commit();
        self.shown = Some(s);
        self.draw();
    }

    fn hide(&mut self) {
        self.shown = None;
        if let Some(timer) = self.timer.take() {
            self.timers.remove(timer);
        }
    }

    /// Hides the window once its time passes from now. In use then, it
    /// stays for that time again.
    fn restart_timer(&mut self) {
        if let Some(timer) = self.timer.take() {
            self.timers.remove(timer);
        }
        let Some(s) = &self.shown else {
            return;
        };
        let time = Duration::from_millis(s.settings.osd_ms.into());
        let passed = move |_, _: &mut (), state: &mut State| match &state.shown {
            Some(s) if s.dragging || s.pointer == Pointer::InUse => TimeoutAction::ToDuration(time),
            _ => {
                state.timer = None;
                state.shown = None;
                TimeoutAction::Drop
            }
        };
        self.timer = self.timers.insert_source(Timer::from_duration(time), passed).ok();
    }

    fn draw(&mut self) {
        let Some(s) = self.shown.as_ref().filter(|s| s.configured) else {
            return;
        };
        let layout = scaled(&s.layout, s.size, s.scale);
        let image = self.painter.image(&layout, &s.content, &Paint::new(&s.settings, self.dark));
        let (w, h) = (image.width as i32, image.height as i32);
        let format = wl_shm::Format::Argb8888;
        let (buffer, canvas) = match self.pool.create_buffer(w, h, w * 4, format) {
            Ok(made) => made,
            Err(e) => {
                eprintln!("volumemouse-rs: no memory for the volume window: {e}");
                return;
            }
        };
        for (to, pixel) in canvas.chunks_exact_mut(4).zip(&image.pixels) {
            to.copy_from_slice(&pixel.to_le_bytes());
        }
        let surface = s.layer.wl_surface();
        match &s.fraction {
            Some((_, viewport)) => viewport.set_destination(s.layout.width, s.layout.height),
            None => surface.set_buffer_scale((s.scale / SCALE_ONE) as i32),
        }
        surface.damage_buffer(0, 0, w, h);
        if buffer.attach_to(surface).is_ok() {
            s.layer.commit();
        }
    }

    fn rescale(&mut self, surface: &wl_surface::WlSurface, scale: u32) {
        if let Some(s) = self.shown.as_mut().filter(|s| s.layer.wl_surface() == surface)
            && s.scale != scale
        {
            s.scale = scale;
            self.draw();
        }
    }

    fn send(&self, event: OsdEvent) {
        let _ = self.events.send(Event::Osd(event));
    }

    fn pointer_event(&mut self, event: &PointerEvent) {
        let Some(s) = self.shown.as_mut().filter(|s| *s.layer.wl_surface() == event.surface) else {
            return;
        };
        let (px, py) = event.position;
        let (x, y) = (px.floor() as i32, py.floor() as i32);
        match event.kind {
            PointerEventKind::Enter { .. } => s.pointer = Pointer::Resting(px, py),
            PointerEventKind::Leave { .. } => {
                s.pointer = Pointer::Off;
                self.restart_timer();
            }
            PointerEventKind::Motion { .. } => {
                if s.pointer != Pointer::Resting(px, py) {
                    s.pointer = Pointer::InUse;
                }
                let to = s.layout.percent_at(x, y);
                let there = matches!(s.content, Content::Level { percent, .. } if percent == to);
                if s.dragging && !there {
                    self.send(OsdEvent::Set(to));
                }
            }
            PointerEventKind::Press { button: BTN_LEFT, .. } => {
                s.pointer = Pointer::InUse;
                match s.layout.hit(x, y) {
                    Hit::Mute => self.send(OsdEvent::ToggleMute),
                    Hit::Bar => {
                        s.dragging = true;
                        let to = s.layout.percent_at(x, y);
                        self.send(OsdEvent::Set(to));
                    }
                    Hit::Nothing => {}
                }
            }
            PointerEventKind::Release { button: BTN_LEFT, .. } if s.dragging => {
                s.dragging = false;
                match s.next.take() {
                    Some(next) => self.follow(next),
                    None => self.restart_timer(),
                }
            }
            PointerEventKind::Axis { vertical, .. } => {
                let turned = turned(&vertical, &mut s.scrolled);
                if turned != 0 {
                    self.send(OsdEvent::Wheel(turned));
                }
            }
            _ => {}
        }
    }
}

/// Whether both put a window of one shape at one place in one size.
fn same_place(a: &Settings, b: &Settings) -> bool {
    (a.osd_place, a.osd_size) == (b.osd_place, b.osd_size)
}

/// Whether the compositor, having agreed to the size of one, need not be
/// asked for the other.
fn same_size(a: &Layout, b: &Layout) -> bool {
    (a.width, a.height) == (b.width, b.height)
}

/// The edges the window keeps to; none is the middle. Wayland tells no
/// program where the panel or the pointer is. The compositor keeps the
/// window off the panels, so in the corner where the tray is by default it
/// comes up next to the panel, near the icon the wheel turns over.
fn anchor(place: OsdPlace) -> Anchor {
    match place {
        OsdPlace::Taskbar => {
            let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
            // Plasma's panel is at the bottom, those of the others at the top.
            let bottom = desktop.split(':').any(|d| d.eq_ignore_ascii_case("KDE"));
            Anchor::RIGHT | if bottom { Anchor::BOTTOM } else { Anchor::TOP }
        }
        OsdPlace::Bottom => Anchor::BOTTOM,
        OsdPlace::Top => Anchor::TOP,
        OsdPlace::Center => Anchor::empty(),
    }
}

/// `layout`, made at `size` percent, in the pixels of a monitor of `scale`.
/// Its size is the one the compositor expects, to the pixel.
fn scaled(layout: &Layout, size: i32, scale: u32) -> Layout {
    let px = |v: i32| (v * scale as i32 + SCALE_ONE as i32 / 2) / SCALE_ONE as i32;
    let mut l = Layout::new(layout.shape, px(size));
    (l.width, l.height) = (px(layout.width), px(layout.height));
    if l.text.top == 0 {
        l.text.bottom = l.height;
    }
    if l.text.left == 0 {
        l.text.right = l.width;
    }
    l
}

/// How far the wheel turned, up being positive, in [`NOTCH`] parts of a
/// notch. `scrolled` keeps what is left of a touchpad's way.
fn turned(axis: &AxisScroll, scrolled: &mut f64) -> i32 {
    if axis.discrete != 0 {
        *scrolled = 0.0;
        return -axis.discrete * NOTCH;
    }
    if axis.stop {
        *scrolled = 0.0;
        return 0;
    }
    *scrolled -= axis.absolute * f64::from(NOTCH) / NOTCH_LENGTH;
    let whole = scrolled.trunc();
    *scrolled -= whole;
    whole as i32
}

impl LayerShellHandler for State {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if self.shown.as_ref().is_some_and(|s| s.layer == *layer) {
            self.hide();
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        _: LayerSurfaceConfigure,
        _: u32,
    ) {
        if let Some(s) = self.shown.as_mut().filter(|s| s.layer == *layer) {
            s.configured = true;
            self.draw();
        }
    }
}

impl CompositorHandler for State {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        scale: i32,
    ) {
        if self.fractional.is_none() {
            self.rescale(surface, scale.max(1) as u32 * SCALE_ONE);
        }
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

type SurfaceRef = smithay_client_toolkit::reexports::client::Weak<wl_surface::WlSurface>;

impl Dispatch<WpFractionalScaleV1, SurfaceRef> for State {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        surface: &SurfaceRef,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let (wp_fractional_scale_v1::Event::PreferredScale { scale }, Ok(surface)) =
            (event, surface.upgrade())
        {
            state.rescale(&surface, scale);
        }
    }
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl SeatHandler for State {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            let cursor = self.compositor.create_surface(qh);
            let theme = ThemeSpec::default();
            let shm = self.shm.wl_shm();
            self.pointer =
                self.seats.get_pointer_with_theme(qh, &seat, shm, cursor, theme).ok();
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            // Dropped, it lets go of the pointer.
            self.pointer = None;
            if let Some(s) = &mut self.shown {
                (s.dragging, s.pointer) = (false, Pointer::Off);
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for State {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            if let (PointerEventKind::Enter { .. }, Some(pointer)) = (&event.kind, &self.pointer) {
                let _ = pointer.set_cursor(&self.connection, CursorIcon::Default);
            }
            self.pointer_event(event);
        }
    }
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(State);
delegate_layer!(State);
delegate_output!(State);
delegate_pointer!(State);
delegate_registry!(State);
delegate_seat!(State);
delegate_shm!(State);

impl Dispatch<WpFractionalScaleManagerV1, GlobalData> for State {
    fn event(
        _: &mut Self,
        _: &WpFractionalScaleManagerV1,
        _: <WpFractionalScaleManagerV1 as Proxy>::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewporter, GlobalData> for State {
    fn event(
        _: &mut Self,
        _: &WpViewporter,
        _: <WpViewporter as Proxy>::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewport, GlobalData> for State {
    fn event(
        _: &mut Self,
        _: &WpViewport,
        _: <WpViewport as Proxy>::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_to_the_pixel() {
        for shape in [Shape::Horizontal, Shape::Vertical, Shape::Number, Shape::Message] {
            for size in 75..=200 {
                let l = Layout::new(shape, size);
                assert_eq!(scaled(&l, size, SCALE_ONE), l);
                for scale in [150, 180, 210, 240, 360] {
                    let s = scaled(&l, size, scale);
                    assert_eq!(s.width, (f64::from(l.width * scale as i32) / 120.0).round() as i32);
                    assert_eq!(s.height, (f64::from(l.height * scale as i32) / 120.0).round() as i32);
                    // The parts may be a pixel off, being made at a whole percent.
                    assert!(s.text.right <= s.width && s.text.bottom <= s.height + 1, "{s:?}");
                }
            }
        }
    }

    #[test]
    fn only_another_size_is_agreed_anew() {
        let of = |shape, size| Layout::new(shape, size);
        assert!(same_size(&of(Shape::Horizontal, 100), &of(Shape::Horizontal, 100)));
        assert!(!same_size(&of(Shape::Horizontal, 100), &of(Shape::Horizontal, 150)));
        assert!(!same_size(&of(Shape::Horizontal, 100), &of(Shape::Vertical, 100)));
    }

    #[test]
    fn wheels_and_touchpads() {
        let (mut rest, scroll) = (0.0, |absolute, discrete| AxisScroll { absolute, discrete, stop: false });
        assert_eq!(turned(&scroll(15.0, 1), &mut rest), -120);
        assert_eq!(turned(&scroll(-30.0, -2), &mut rest), 240);
        let sum: i32 = (0..30).map(|_| turned(&scroll(-0.55, 0), &mut rest)).sum();
        assert_eq!(sum, 132);
        assert_eq!(turned(&AxisScroll { stop: true, ..Default::default() }, &mut rest), 0);
        assert_eq!(rest, 0.0);
    }
}
