// The settings window.

import Adw from 'gi://Adw';
import Gdk from 'gi://Gdk';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Gtk from 'gi://Gtk';

import {ExtensionPreferences} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

import {RELEASES_PAGE, latestVersion} from './github.js';
import {ASKED, WIN, print} from './modifiers.js';
import {colors, hex, parseColor} from './osd_colors.js';
import {LANGUAGES, text} from './text.js';
import {Check, HOURS} from './updates.js';

/** Where the wheel's keys are kept. */
const KEY = 'volumemouse-wheel';

const SUPER = [Gdk.KEY_Super_L, Gdk.KEY_Super_R];

const isFunctionKey = keyval => keyval >= Gdk.KEY_F1 && keyval <= Gdk.KEY_F35;

const ARROWS = [Gdk.KEY_Up, Gdk.KEY_Down, Gdk.KEY_Left, Gdk.KEY_Right];

/** Without these no window could be used any more. */
const NOT_ALONE = [Gdk.KEY_Return, Gdk.KEY_KP_Enter, Gdk.KEY_ISO_Enter, Gdk.KEY_Tab,
    Gdk.KEY_ISO_Left_Tab, Gdk.KEY_BackSpace];

const isAlone = mods => !(mods & ~Gdk.ModifierType.SHIFT_MASK);

/** GTK takes no arrow key alone. */
const isValid = (keyval, mods) => ARROWS.includes(keyval) ||
    Gtk.accelerator_valid(keyval, mods) && !(isAlone(mods) && NOT_ALONE.includes(keyval));

/** Whether the hotkey takes typing or selecting from every other program. */
const takesTyping = (keyval, mods) =>
    isAlone(mods) && !isFunctionKey(keyval);

/** Where GNOME keeps its own hotkeys. */
const GNOME_KEYS = [
    'org.gnome.desktop.wm.keybindings',
    'org.gnome.shell.keybindings',
    'org.gnome.mutter.keybindings',
    'org.gnome.mutter.wayland.keybindings',
    'org.gnome.settings-daemon.plugins.media-keys',
];

/** Whether GNOME uses the hotkey, which then may do nothing here. */
function usedByGnome(accel) {
    const wanted = Gtk.accelerator_parse(accel).join();
    const source = Gio.SettingsSchemaSource.get_default();
    return GNOME_KEYS.some(id => {
        const schema = source.lookup(id, true);
        if (!schema)
            return false;
        const settings = new Gio.Settings({settings_schema: schema});
        return schema.list_keys().some(key =>
            schema.get_key(key).get_value_type().dup_string() === 'as' &&
            settings.get_strv(key).some(a => a && Gtk.accelerator_parse(a).join() === wanted));
    });
}

/** A hotkey's row: a click waits for a key, Escape gives up, the button clears it. */
const HotkeyRow = GObject.registerClass(
class VolumemouseHotkeyRow extends Adw.ActionRow {
    /** `others` are the keys of the other hotkeys. */
    constructor(settings, key, title, others) {
        super({title, activatable: true});
        this._settings = settings;
        this._key = key;
        this._others = others;

        this._label = new Gtk.Label({valign: Gtk.Align.CENTER, css_classes: ['dim-label']});
        this.add_suffix(this._label);
        this._clear = new Gtk.Button({
            icon_name: 'edit-clear-symbolic',
            tooltip_text: text(settings).clear,
            valign: Gtk.Align.CENTER,
            css_classes: ['flat'],
        });
        this._clear.connect('clicked', () => {
            this._wait(false);
            settings.set_strv(key, []);
        });
        this.add_suffix(this._clear);

        const keys = new Gtk.EventControllerKey({propagation_phase: Gtk.PropagationPhase.CAPTURE});
        keys.connect('key-pressed', (_c, _keyval, keycode, state) => this._pressed(keycode, state));
        this.add_controller(keys);
        const focus = new Gtk.EventControllerFocus();
        focus.connect('leave', () => {
            // GNOME asks in a dialog of its own whether the window may get
            // every key: the wait goes on after it.
            if (this.get_root()?.is_active)
                this._wait(false);
        });
        this.add_controller(focus);

        this.connect('activated', () => {
            this.grab_focus();
            this._wait(true);
        });
        settings.connect(`changed::${key}`, () => this._sync());
        this._sync();
    }

    _sync() {
        const [accel] = this._settings.get_strv(this._key);
        const [ok, keyval, mods] = accel ? Gtk.accelerator_parse(accel) : [false];
        this._label.label = this._waiting
            ? text(this._settings).pressKey : ok ? Gtk.accelerator_get_label(keyval, mods) : '';
        this._clear.sensitive = Boolean(accel);
        const t = text(this._settings);
        this.subtitle = !ok ? '' : usedByGnome(accel) ? t.hotkeyTaken
            : takesTyping(keyval, mods) ? t.keyAlone : '';
    }

    _wait(on) {
        if (Boolean(this._waiting) === on)
            return;
        this._waiting = on;
        // So a key GNOME itself uses arrives here.
        const surface = this.get_native()?.get_surface();
        if (on)
            surface?.inhibit_system_shortcuts(null);
        else
            surface?.restore_system_shortcuts();
        this._sync();
    }

    _pressed(keycode, state) {
        if (!this._waiting)
            return Gdk.EVENT_PROPAGATE;
        // The key without Shift and in the first layout, as Mutter matches it.
        const [found, key] = this.get_display().translate_key(keycode, 0, 0);
        const keyval = Gdk.keyval_to_lower(key);
        const mods = state & Gtk.accelerator_get_default_mod_mask();
        if (!found || !isValid(keyval, mods))
            return Gdk.EVENT_STOP;
        if (keyval === Gdk.KEY_Escape && !mods) {
            this._wait(false);
            return Gdk.EVENT_STOP;
        }
        const accel = Gtk.accelerator_name(keyval, mods);
        for (const other of this._others) {
            if (this._settings.get_strv(other).includes(accel))
                this._settings.set_strv(other, []);
        }
        this._wait(false);
        this._settings.set_strv(this._key, [accel]);
        return Gdk.EVENT_STOP;
    }
});

/** The wheel's row: a click waits for a turn with keys held. */
const WheelRow = GObject.registerClass(
class VolumemouseWheelRow extends Adw.ActionRow {
    constructor(settings) {
        const t = text(settings);
        super({title: t.hotWheel, subtitle: t.hotWheelNote, activatable: true});
        this._settings = settings;
        this._label = new Gtk.Label({valign: Gtk.Align.CENTER, css_classes: ['dim-label']});
        this.add_suffix(this._label);
        this._clear = new Gtk.Button({
            icon_name: 'edit-clear-symbolic',
            tooltip_text: t.clear,
            valign: Gtk.Align.CENTER,
            css_classes: ['flat'],
        });
        this._clear.connect('clicked', () => {
            this._wait(false);
            settings.set_string(KEY, '');
        });
        this.add_suffix(this._clear);

        const keys = new Gtk.EventControllerKey({propagation_phase: Gtk.PropagationPhase.CAPTURE});
        keys.connect('key-pressed', (_c, keyval) => {
            if (!this._waiting)
                return Gdk.EVENT_PROPAGATE;
            if (keyval === Gdk.KEY_Escape)
                this._wait(false);
            else if (SUPER.includes(keyval))
                settings.set_string(KEY, ASKED);
            return Gdk.EVENT_STOP;
        });
        keys.connect('key-released', (_c, keyval) => {
            if (this._waiting && SUPER.includes(keyval))
                settings.set_string(KEY, '');
        });
        this.add_controller(keys);
        const wheel = new Gtk.EventControllerScroll({
            flags: Gtk.EventControllerScrollFlags.BOTH_AXES,
            propagation_phase: Gtk.PropagationPhase.CAPTURE,
        });
        wheel.connect('scroll', () => this._turned(wheel.get_current_event_state()));
        this.add_controller(wheel);
        const focus = new Gtk.EventControllerFocus();
        focus.connect('leave', () => this._wait(false));
        this.add_controller(focus);
        this.connect('unmap', () => this._wait(false));

        this.connect('activated', () => {
            this.grab_focus();
            this._wait(true);
        });
        settings.connect(`changed::${KEY}`, () => {
            const now = settings.get_string(KEY);
            if (this._waiting && now && now !== ASKED) {
                this._before = now;
                this._wait(false);
            }
            this._sync();
        });
        this._sync();
    }

    _sync() {
        const t = text(this._settings);
        const keys = this._settings.get_string(KEY);
        this._label.label = this._waiting ? t.turnWheel : keys ? `${keys}+${t.wheel}` : '';
        this._clear.sensitive = Boolean(keys);
    }

    /** The extension lets go of the wheel meanwhile, or it would not come here. */
    _wait(on) {
        if (Boolean(this._waiting) === on)
            return;
        this._waiting = on;
        if (on) {
            const before = this._settings.get_string(KEY);
            this._before = before === ASKED ? '' : before;
            this._settings.set_string(KEY, '');
        } else {
            this._settings.set_string(KEY, this._before);
        }
        this._sync();
    }

    _turned(state) {
        if (!this._waiting)
            return Gdk.EVENT_PROPAGATE;
        // GTK has another bit for Super than GNOME Shell.
        const keys = print(state & Gdk.ModifierType.SUPER_MASK ? state | WIN : state & ~WIN);
        if (keys) {
            this._before = keys;
            this._wait(false);
        }
        return Gdk.EVENT_STOP;
    }
});

export default class VolumemousePreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        window.title = `volumemouse ${this.metadata['version-name']}`;

        this._addPage(window);
        window.connect('close-request', () => {
            window._check.destroy();
            return Gdk.EVENT_PROPAGATE;
        });
    }

    /** Adds the page, and again in another language once that is chosen. */
    _addPage(window) {
        // Its own for each page: the rows of one taken away hear nothing.
        const settings = this.getSettings();
        const t = text(settings);
        const page = new Adw.PreferencesPage();
        window.add(page);
        const chosen = settings.connect('changed::language', () => {
            settings.disconnect(chosen);
            // After the list that is in use.
            GLib.idle_add(GLib.PRIORITY_DEFAULT_IDLE, () => {
                window._check.destroy();
                window.remove(page);
                this._addPage(window);
                return GLib.SOURCE_REMOVE;
            });
        });
        // Kept as long as the window that uses them.
        window._settings = settings;

        const group = title => {
            const g = new Adw.PreferencesGroup({title});
            page.add(g);
            return g;
        };

        const spin = (key, title, step) => {
            const [min, max] = settings.settings_schema.get_key(key).get_range().recursiveUnpack()[1];
            const row = new Adw.SpinRow({
                title,
                adjustment: new Gtk.Adjustment({
                    lower: min, upper: max, step_increment: step, page_increment: step,
                }),
            });
            settings.bind(key, row, 'value', Gio.SettingsBindFlags.DEFAULT);
            return row;
        };
        const combo = (key, title, names) => {
            const row = new Adw.ComboRow({title, model: Gtk.StringList.new(names)});
            const sync = () => (row.selected = settings.get_enum(key));
            sync();
            settings.connect(`changed::${key}`, sync);
            row.connect('notify::selected', () => {
                if (row.selected !== settings.get_enum(key))
                    settings.set_enum(key, row.selected);
            });
            return row;
        };

        const general = group(t.general);
        general.add(spin('step', `${t.step} (%)`, 1));
        const keepMute = new Adw.SwitchRow({title: t.keepMute});
        settings.bind('keep-mute', keepMute, 'active', Gio.SettingsBindFlags.DEFAULT);
        general.add(keepMute);
        general.add(spin('max-volume', `${t.maxVolume} (%)`, 5));
        general.add(combo('language', t.language,
            [t.systemLanguage, ...Object.values(LANGUAGES).map(({name}) => name)]));

        const osd = group(t.osdWindow);
        osd.add(combo('osd-style', t.osdStyle,
            [t.styleOff, t.styleHorizontal, t.styleVertical, t.styleNumber]));
        osd.add(combo('osd-place', t.osdPlace,
            [t.placeTopBar, t.placeBottom, t.placeTop, t.placeCenter]));
        osd.add(spin('osd-size', `${t.osdSize} (%)`, 5));
        osd.add(spin('osd-ms', `${t.osdTime} (ms)`, 100));
        osd.add(this._colorRow(settings, t.osdColor));
        osd.add(combo('theme', t.osdTheme, [t.themeSystem, t.themeLight, t.themeDark]));
        osd.add(this._backRow(settings, t));
        osd.add(spin('osd-opacity', `${t.osdOpacity} (%)`, 5));

        const hotkeys = group(t.hotkeys);
        const names = {
            'volumemouse-up': t.hotUp,
            'volumemouse-down': t.hotDown,
            'volumemouse-mute': t.hotMute,
            'volumemouse-mic-mute': t.hotMicMute,
            'volumemouse-next-output': t.hotOutput,
        };
        for (const [key, title] of Object.entries(names)) {
            hotkeys.add(new HotkeyRow(settings, key, title,
                Object.keys(names).filter(k => k !== key)));
        }
        hotkeys.add(new WheelRow(settings));

        const updates = group(t.updates);
        updates.add(this._versionRow(window, settings, t));
        const check = new Adw.SwitchRow({title: t.updateCheck});
        settings.bind('update-check', check, 'active', Gio.SettingsBindFlags.DEFAULT);
        updates.add(check);
        const every = this._hoursRow(settings, t);
        settings.bind('update-check', every, 'sensitive', Gio.SettingsBindFlags.GET);
        updates.add(every);

        const reset = new Adw.ButtonRow({title: t.defaults});
        reset.connect('activated', () => {
            for (const key of settings.settings_schema.list_keys()) {
                // Not settings: the version would be told again.
                if (key !== 'update-looked' && key !== 'update-told')
                    settings.reset(key);
            }
        });
        group('').add(reset);
    }

    /** This version, what is known of a newer one, and a button to look for it. */
    _versionRow(window, settings, t) {
        const version = this.metadata['version-name'];
        const row = new Adw.ActionRow({title: `${t.version} ${version}`});
        const button = label => {
            const b = new Gtk.Button({label, valign: Gtk.Align.CENTER});
            row.add_suffix(b);
            return b;
        };
        const open = button(t.openDownloads);
        open.connect('clicked', () => Gio.AppInfo.launch_default_for_uri(RELEASES_PAGE,
            window.get_display().get_app_launch_context()));
        const now = button(t.checkNow);
        now.connect('clicked', () => window._check.look());
        window._check = new Check(settings, version,
            cancellable => latestVersion(version, cancellable),
            (state, found) => {
                row.subtitle = {
                    idle: '',
                    checking: t.checking,
                    failed: t.checkFailed,
                    latest: t.upToDate,
                    new: t.updateTo.replace('{}', found),
                }[state];
                open.visible = state === 'new';
                now.sensitive = state !== 'checking';
            });
        return row;
    }

    _hoursRow(settings, t) {
        const row = new Adw.ComboRow({
            title: t.updateEvery,
            model: Gtk.StringList.new([
                t.everyHour, t.every6Hours, t.every12Hours, t.everyDay, t.everyWeek,
            ]),
        });
        // Of a number not in the list, the next one that is.
        const chosen = () => HOURS.findIndex(hours => hours >= settings.get_uint('update-hours'));
        const sync = () => (row.selected = chosen());
        sync();
        settings.connect('changed::update-hours', sync);
        row.connect('notify::selected', () => {
            if (row.selected !== chosen())
                settings.set_uint('update-hours', HOURS[row.selected]);
        });
        return row;
    }

    /** A button with a color; `chosen` gets the one the user picks. */
    _colorButton(title, chosen) {
        const button = new Gtk.ColorDialogButton({
            dialog: new Gtk.ColorDialog({title, with_alpha: false}),
            valign: Gtk.Align.CENTER,
        });
        const shown = () => {
            const {red, green, blue} = button.rgba;
            return [red, green, blue].reduce((rgb, c) => rgb * 256 + Math.round(c * 255), 0);
        };
        const show = rgb => {
            if (rgb === shown())
                return;
            const rgba = new Gdk.RGBA();
            rgba.parse(hex(rgb));
            button.rgba = rgba;
        };
        button.connect('notify::rgba', () => chosen(shown()));
        return [button, show];
    }

    _colorRow(settings, title) {
        const [button, show] = this._colorButton(title, rgb => {
            if (rgb !== settings.get_uint('osd-color'))
                settings.set_uint('osd-color', rgb);
        });
        const sync = () => show(settings.get_uint('osd-color'));
        sync();
        settings.connect('changed::osd-color', sync);
        const row = new Adw.ActionRow({title, activatable_widget: button});
        row.add_suffix(button);
        return row;
    }

    /** The background: that of the theme, or a color of its own. */
    _backRow(settings, t) {
        const row = new Adw.ComboRow({
            title: t.osdBack,
            model: Gtk.StringList.new([t.osdBackTheme, t.otherColor]),
        });
        const stored = () => parseColor(settings.get_string('osd-back'));
        const store = rgb => settings.set_string('osd-back', hex(rgb).slice(1).toUpperCase());
        const [button, show] = this._colorButton(t.osdBack, rgb => {
            if (stored() !== null && rgb !== stored())
                store(rgb);
        });
        row.add_suffix(button);
        const sync = () => {
            const rgb = stored();
            button.visible = rgb !== null;
            if (rgb !== null)
                show(rgb);
            row.selected = rgb === null ? 0 : 1;
        };
        sync();
        settings.connect('changed::osd-back', sync);
        row.connect('notify::selected', () => {
            if (row.selected === (stored() === null ? 0 : 1))
                return;
            if (row.selected === 0) {
                settings.set_string('osd-back', '');
                return;
            }
            // Starts from what the window has now.
            const theme = settings.get_string('theme');
            const dark = theme === 'system' ? Adw.StyleManager.get_default().dark : theme === 'dark';
            store(colors(dark, null).back);
        });
        return row;
    }
}
