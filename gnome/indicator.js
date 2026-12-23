// The extension's icon in the top bar and its menu.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GObject from 'gi://GObject';
import St from 'gi://St';

import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import {text} from './text.js';

/** The steps the menu offers, in percent. */
const STEPS = [1, 2, 5, 10];

const ornament = on => on ? PopupMenu.Ornament.CHECK : PopupMenu.Ornament.NONE;

export const Indicator = GObject.registerClass(
class VolumemouseIndicator extends PanelMenu.Button {
    /**
     * `audio` gives the output devices, `toggleMute` answers a middle click,
     * `openReleases` the item for a new version.
     */
    constructor(extension, settings, audio, toggleMute, openReleases) {
        super(0.5, extension.metadata.name);
        this._settings = settings;
        this._audio = audio;
        this._openReleases = openReleases;
        this._newVersion = null;

        this.add_child(new St.Icon({
            gicon: Gio.icon_new_for_string(`${extension.path}/icons/volumemouse-symbolic.svg`),
            style_class: 'system-status-icon',
        }));
        // Before the button's own gesture, which opens the menu.
        this.connect('captured-event', (_a, event) => {
            if (event.type() !== Clutter.EventType.BUTTON_PRESS ||
                event.get_button() !== Clutter.BUTTON_MIDDLE)
                return Clutter.EVENT_PROPAGATE;
            toggleMute();
            return Clutter.EVENT_STOP;
        });

        this._fill(extension);
        settings.connectObject(
            'changed', () => this._sync(),
            'changed::language', () => this._fill(extension), this);
    }

    /** Makes the menu, in the language of the settings. */
    _fill(extension) {
        const settings = this._settings;
        this.menu.removeAll();
        const t = text(settings);
        this.menu.addAction(`${t.version} ${extension.metadata['version-name']}`,
            () => Gio.AppInfo.launch_default_for_uri(extension.metadata.url,
                global.create_app_launch_context(0, -1)));
        this._update = this.menu.addAction('', () => this._openReleases());
        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());

        const steps = new PopupMenu.PopupSubMenuMenuItem(t.step);
        this._steps = STEPS.map(step => {
            const item = steps.menu.addAction(`${step}%`, () => settings.set_uint('step', step));
            return [step, item];
        });
        this.menu.addMenuItem(steps);

        this._outputs = new PopupMenu.PopupSubMenuMenuItem(t.outputDevice);
        this.menu.addMenuItem(this._outputs);

        this._osd = new PopupMenu.PopupSwitchMenuItem(t.osd, true);
        this._osd.connect('toggled', (_i, on) =>
            settings.set_string('osd-style', on ? settings.get_string('osd-last') : 'off'));
        this.menu.addMenuItem(this._osd);

        this._keepMute = new PopupMenu.PopupSwitchMenuItem(t.keepMute, true);
        this._keepMute.connect('toggled', (_i, on) => settings.set_boolean('keep-mute', on));
        this.menu.addMenuItem(this._keepMute);

        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this.menu.addAction(t.settings, () => extension.openPreferences());

        this._sync();
        this.syncOutputs();
        this.setUpdate(this._newVersion);
    }

    _sync() {
        const step = this._settings.get_uint('step');
        for (const [s, item] of this._steps)
            item.setOrnament(ornament(s === step));
        const style = this._settings.get_string('osd-style');
        if (style !== 'off' && style !== this._settings.get_string('osd-last'))
            this._settings.set_string('osd-last', style);
        this._osd.setToggleState(style !== 'off');
        this._keepMute.setToggleState(this._settings.get_boolean('keep-mute'));
    }

    /** Offers the new version, or none when it is null. */
    setUpdate(version) {
        this._newVersion = version;
        this._update.visible = version !== null;
        this._update.label.text = text(this._settings).updateTo.replace('{}', version ?? '');
    }

    /** Lists the output devices again. */
    syncOutputs() {
        const outputs = this._audio.outputs;
        this._outputs.menu.removeAll();
        for (const {id, name, active} of outputs) {
            this._outputs.menu.addAction(name, () => this._audio.setOutput(id))
                .setOrnament(ornament(active));
        }
        this._outputs.setSensitive(outputs.length > 0);
    }
});
