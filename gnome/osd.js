// A small window that shows the volume for a moment after a change, by
// default just under the top bar near the cursor. A click or drag on the
// bar sets the volume, a click on the speaker mutes or unmutes, and the
// wheel works as over the top bar. It never takes focus and stays while the
// cursor is on it.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {wheelDelta} from './input.js';
import {colors, hex, parseColor, parts} from './osd_colors.js';
import {text} from './text.js';
import {Accum, percentAt} from './wheel.js';

/** Sizes at 100 %. */
const PAD = 14;
const ICON = 20;
const GAP = 12;
const TEXT = 44;
const BAR = 124;
const TRACK = 4;
const RADIUS = 8;
const FONT = 15;
/** Room between the window and the top bar or the edge of the work area. */
const MARGIN = 8;

/** Rows along a horizontal window, and columns along a vertical one. */
const HEIGHT = 44;
const COLUMN = 56;
const LINE = 20;
const COLUMN_BAR = 148;

/**
 * Where things are in each kind of window, as [x, y, width, height]. What a
 * kind does not list it does not show.
 */
const LAYOUTS = {
    horizontal: {
        size: [PAD + ICON + GAP + BAR + GAP + TEXT + PAD, HEIGHT],
        icon: [PAD, (HEIGHT - ICON) / 2, ICON, ICON],
        track: [PAD + ICON + GAP, (HEIGHT - TRACK) / 2, BAR, TRACK],
        label: [PAD + ICON + GAP + BAR + GAP, 0, TEXT, HEIGHT],
        align: Clutter.ActorAlign.END,
    },
    vertical: {
        size: [COLUMN, PAD + LINE + GAP + COLUMN_BAR + GAP + ICON + PAD],
        label: [0, PAD, COLUMN, LINE],
        track: [(COLUMN - TRACK) / 2, PAD + LINE + GAP, TRACK, COLUMN_BAR],
        icon: [(COLUMN - ICON) / 2, PAD + LINE + GAP + COLUMN_BAR + GAP, ICON, ICON],
        align: Clutter.ActorAlign.CENTER,
    },
    number: {
        size: [PAD + ICON + GAP + TEXT + PAD, HEIGHT],
        icon: [PAD, (HEIGHT - ICON) / 2, ICON, ICON],
        label: [PAD + ICON + GAP, 0, TEXT, HEIGHT],
        align: Clutter.ActorAlign.END,
    },
    message: {
        size: [PAD + ICON + GAP + BAR + GAP + TEXT + PAD, HEIGHT],
        label: [PAD, 0, ICON + GAP + BAR + GAP + TEXT, HEIGHT],
        align: Clutter.ActorAlign.CENTER,
    },
    microphone: {
        size: [PAD + ICON + GAP + BAR + GAP + TEXT + PAD, HEIGHT],
        icon: [PAD, (HEIGHT - ICON) / 2, ICON, ICON],
        label: [PAD + ICON + GAP, 0, BAR + GAP + TEXT, HEIGHT],
        align: Clutter.ActorAlign.START,
    },
};

export class Osd {
    #settings;
    #actions;
    #icons;
    #actor = null;
    #parts = null;
    #layout = null;
    #colors = null;
    #kind = null;
    #scale = 1;
    #dragging = false;
    #percent = 0;
    #timer = 0;
    #accum = new Accum();

    /**
     * `actions` is what the user can do on the window: {set(percent),
     * toggleMute(), toggleMicMute(), wheel(notches)}. `path` is the
     * extension's directory.
     */
    constructor(settings, path, actions) {
        this.#settings = settings;
        this.#actions = actions;
        const icon = name => Gio.icon_new_for_string(`${path}/icons/${name}-symbolic.svg`);
        this.#icons = {
            speaker: icon('volumemouse'),
            speakerMuted: icon('volumemouse-muted'),
            microphone: new Gio.ThemedIcon({name: 'audio-input-microphone-symbolic'}),
            microphoneMuted: new Gio.ThemedIcon({name: 'microphone-sensitivity-muted-symbolic'}),
        };
        // Built anew with the new look at the next change.
        for (const key of ['osd-style', 'osd-place', 'osd-size', 'osd-color', 'osd-back',
            'osd-opacity', 'theme'])
            settings.connectObject(`changed::${key}`, () => this.hide(), this);
        St.Settings.get().connectObject('notify::color-scheme', () => this.hide(), this);
    }

    destroy() {
        this.#settings.disconnectObject(this);
        St.Settings.get().disconnectObject(this);
        this.hide();
    }

    /**
     * Shows `level`. While the window is up it stays where it is and only
     * the number changes; it finds a new place when it shows again after
     * hiding.
     */
    show(level) {
        const style = this.#settings.get_string('osd-style');
        if (style === 'off')
            return;
        this.#open(style);
        this.update(level);
    }

    /** Changes what the window shows and restarts its time, if it shows the volume. */
    update({percent, muted}) {
        if (!this.#showsVolume)
            return;
        this.#percent = percent;
        const {icon, fill, label} = this.#parts;
        if (icon)
            icon.gicon = muted ? this.#icons.speakerMuted : this.#icons.speaker;
        if (fill) {
            const part = Math.min(percent, 100) / 100;
            const [x, y, width, height] = this.#layout.track;
            // Not shorter than its two round ends.
            const long = length => part && Math.max(Math.round(length * part), Math.min(width, height));
            fill.visible = part > 0;
            if (this.#kind === 'vertical') {
                const full = long(height);
                fill.set_position(x, y + height - full);
                fill.set_size(width, full);
            } else {
                fill.set_position(x, y);
                fill.set_size(long(width), height);
            }
            const full = muted ? this.#colors.muted : this.#settings.get_uint('osd-color');
            fill.set_style(this.#bar(full));
        }
        label.text = `${percent}%`;
        label.set_style(this.#ink(muted));
        this.#restart();
    }

    /** Shows a short text, such as the name of an output device, in any style. */
    showMessage(message) {
        this.#open('message');
        this.#parts.label.text = message;
        this.#restart();
    }

    /** Shows the microphone's mute, in any style. */
    showMicrophone(muted) {
        this.#open('microphone');
        const {icon, label} = this.#parts;
        icon.gicon = muted ? this.#icons.microphoneMuted : this.#icons.microphone;
        label.text = text(this.#settings).microphone;
        for (const part of [icon, label])
            part.set_style(this.#ink(muted));
        this.#restart();
    }

    /** The style of the text, and of an icon that goes with it. */
    #ink(muted) {
        return `color: ${hex(muted ? this.#colors.textMuted : this.#colors.text)};`;
    }

    /** The style of the bar, or of the filled part of it, with round ends. */
    #bar(rgb) {
        const [, , width, height] = this.#layout.track;
        const {scale_factor: themeScale} = St.ThemeContext.get_for_stage(global.stage);
        return `background-color: ${hex(rgb)};` +
            `border-radius: ${Math.min(width, height) / 2 / themeScale}px;`;
    }

    #lookUpColors() {
        const theme = this.#settings.get_string('theme');
        const dark = theme === 'system'
            ? St.Settings.get().color_scheme === St.SystemColorScheme.PREFER_DARK
            : theme === 'dark';
        return colors(dark, parseColor(this.#settings.get_string('osd-back')));
    }

    get #showsVolume() {
        return ['horizontal', 'vertical', 'number'].includes(this.#kind);
    }

    hide() {
        if (this.#timer)
            GLib.source_remove(this.#timer);
        this.#timer = 0;
        if (!this.#actor)
            return;
        const actor = this.#actor;
        this.#actor = null;
        this.#parts = null;
        this.#kind = null;
        this.#dragging = false;
        this.#accum.reset();
        actor.destroy();
        global.compositor.enable_unredirect();
    }

    #open(kind) {
        if (this.#kind === kind)
            return;
        this.hide();
        this.#kind = kind;
        const themeScale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        const size = this.#settings.get_uint('osd-size') / 100;
        this.#scale = size * themeScale;
        const {align, ...boxes} = LAYOUTS[kind];
        this.#layout = Object.fromEntries(Object.entries(boxes).map(
            ([name, box]) => [name, box.map(v => Math.max(Math.round(v * this.#scale), v && 1))]));

        this.#colors = this.#lookUpColors();
        // Of the background alone: what is on it stays easy to read.
        const opacity = this.#settings.get_uint('osd-opacity') / 100;
        const see = rgb => `rgba(${parts(rgb).join(', ')}, ${opacity})`;

        const {size: [width, height], icon, track, label} = this.#layout;
        const actor = new St.Widget({
            reactive: true,
            width,
            height,
            // St applies the theme's scale to lengths in a style.
            style: `background-color: ${see(this.#colors.back)};` +
                `border: 1px solid ${see(this.#colors.edge)}; border-radius: ${RADIUS * size}px;` +
                `font-size: ${FONT * size}px; font-weight: 600; ${this.#ink(false)}`,
        });
        this.#actor = actor;
        this.#parts = {};
        const add = (name, part, [x, y, w, h]) => {
            part.set_position(x, y);
            part.set_size(w, h);
            actor.add_child(part);
            this.#parts[name] = part;
        };
        if (icon)
            add('icon', new St.Icon({icon_size: icon[2]}), icon);
        if (track) {
            add('track', new St.Widget({style: this.#bar(this.#colors.empty)}), track);
            add('fill', new St.Widget(), track);
        }
        const bin = new St.Bin();
        add('bin', bin, label);
        this.#parts.label = new St.Label({
            x_expand: true,
            y_expand: true,
            x_align: align,
            y_align: Clutter.ActorAlign.CENTER,
        });
        bin.set_child(this.#parts.label);

        actor.connect('button-press-event', (_a, event) => this.#press(event));
        actor.connect('motion-event', (_a, event) => this.#motion(event));
        actor.connect('button-release-event', (_a, event) => this.#release(event));
        actor.connect('leave-event', () => {
            // Also comes while hide() destroys the window.
            if (this.#actor === actor) {
                this.#accum.reset();
                this.#restart();
            }
            return Clutter.EVENT_PROPAGATE;
        });
        actor.connect('scroll-event', (_a, event) => {
            const notches = this.#accum.feed(wheelDelta(event));
            if (notches !== 0)
                this.#actions.wheel(notches);
            return Clutter.EVENT_STOP;
        });

        actor.set_position(...this.#place(width, height));
        // Keeps the window visible over a fullscreen program.
        global.compositor.disable_unredirect();
        Main.osdWindowManager.hideAll();
        Main.layoutManager.addTopChrome(actor);
    }

    /** The top left of a window of that size on the top bar's monitor. */
    #place(width, height) {
        const {primaryMonitor: monitor, primaryIndex, panelBox} = Main.layoutManager;
        const area = Main.layoutManager.getWorkAreaForMonitor(primaryIndex);
        const margin = Math.round(MARGIN * this.#scale);
        const [cursorX] = global.get_pointer();
        let x = area.x + (area.width - width) / 2;
        let y;
        switch (this.#settings.get_string('osd-place')) {
        case 'bottom':
            y = area.y + area.height - margin - height;
            break;
        case 'top':
            y = area.y + margin;
            break;
        case 'center':
            y = area.y + (area.height - height) / 2;
            break;
        default:
            x = cursorX - width / 2;
            // Other extensions can move the top bar to the bottom.
            y = panelBox.y < monitor.y + monitor.height / 2
                ? panelBox.y + panelBox.height + margin
                : panelBox.y - margin - height;
        }
        const clamp = (v, min, max) => Math.round(Math.max(Math.min(v, max), min));
        return [
            clamp(x, monitor.x, monitor.x + monitor.width - width),
            clamp(y, monitor.y, monitor.y + monitor.height - height),
        ];
    }

    /**
     * On the bar (at any height, the bar itself being thin) sets the
     * volume, on the speaker mutes, on the number does nothing. The gaps
     * beside the bar are shared with it. The number alone mutes anywhere, and
     * so does the microphone's window for the microphone.
     */
    #press(event) {
        if (event.get_button() !== Clutter.BUTTON_PRIMARY)
            return Clutter.EVENT_STOP;
        if (this.#kind === 'microphone') {
            this.#actions.toggleMicMute();
        } else if (this.#kind === 'number') {
            this.#actions.toggleMute();
        } else if (this.#layout.track) {
            const [at, low, high] = this.#along(event);
            const gap = GAP * this.#scale / 2;
            if (at < low - gap) {
                this.#actions.toggleMute();
            } else if (at <= high + gap) {
                this.#dragging = true;
                this.#actions.set(percentAt(at, low, high));
            }
        }
        return Clutter.EVENT_STOP;
    }

    #motion(event) {
        if (!this.#dragging)
            return Clutter.EVENT_PROPAGATE;
        const percent = percentAt(...this.#along(event));
        if (percent !== this.#percent)
            this.#actions.set(percent);
        return Clutter.EVENT_STOP;
    }

    #release(event) {
        if (this.#dragging && event.get_button() === Clutter.BUTTON_PRIMARY) {
            this.#dragging = false;
            this.#restart();
        }
        return Clutter.EVENT_STOP;
    }

    /** [the event's place, 0 %, 100 %] along the bar, growing towards 100 %. */
    #along(event) {
        const [x, y] = event.get_coords();
        const [left, top, width, height] = this.#layout.track;
        if (this.#kind === 'vertical') {
            const bottom = this.#actor.y + top + height;
            return [-y, -bottom, height - bottom];
        }
        return [x, this.#actor.x + left, this.#actor.x + left + width];
    }

    #underCursor() {
        const [x, y] = global.get_pointer();
        const {x: left, y: top, width, height} = this.#actor;
        return x >= left && x < left + width && y >= top && y < top + height;
    }

    #restart() {
        if (this.#timer)
            GLib.source_remove(this.#timer);
        this.#timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, this.#settings.get_uint('osd-ms'), () => {
            // In use: looks again later.
            if (this.#dragging || this.#underCursor())
                return GLib.SOURCE_CONTINUE;
            this.#timer = 0;
            this.hide();
            return GLib.SOURCE_REMOVE;
        });
    }
}
