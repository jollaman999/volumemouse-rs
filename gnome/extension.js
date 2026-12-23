// Turns the volume with the mouse wheel over the top bar.

import Clutter from 'gi://Clutter';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

import {Audio} from './audio.js';
import {Indicator} from './indicator.js';
import {wheelDelta} from './input.js';
import {Osd} from './osd.js';
import {Accum} from './wheel.js';

export default class Volumemouse extends Extension {
    enable() {
        this._settings = this.getSettings();
        // Kept while disabled: locking the screen disables this, and the
        // volume can be at 0 then.
        this._mutedByZero ??= new Set();
        this._audio = new Audio(this._settings, this._mutedByZero,
            () => this._indicator?.syncOutputs());
        this._osd = new Osd(this._settings, this.path, {
            set: percent => this._changed(this._audio.set(percent), false),
            toggleMute: () => this._changed(this._audio.toggleMute(), false),
            toggleMicMute: () => this._toggleMicMute(),
            wheel: notches => this._changed(this._audio.step(notches)),
        });
        this._indicator = new Indicator(this, this._settings, this._audio,
            () => this._changed(this._audio.toggleMute()));
        Main.panel.addToStatusArea(this.uuid, this._indicator);

        // Captured on the way down to what the cursor is on, and stopped
        // there: GNOME's own volume icon does not answer the same turn.
        const accum = new Accum();
        Main.panel.connectObject(
            'captured-event::scroll', (_p, event) => {
                const notches = accum.feed(wheelDelta(event));
                if (notches !== 0)
                    this._changed(this._audio.step(notches));
                return Clutter.EVENT_STOP;
            },
            'leave-event', () => {
                accum.reset();
                return Clutter.EVENT_PROPAGATE;
            }, this);

        this._hotkeys = [];
        this._addHotkey('volumemouse-up', true, () => this._changed(this._audio.step(1)));
        this._addHotkey('volumemouse-down', true, () => this._changed(this._audio.step(-1)));
        this._addHotkey('volumemouse-mute', false, () => this._changed(this._audio.toggleMute()));
        this._addHotkey('volumemouse-mic-mute', false, () => this._toggleMicMute());
        this._addHotkey('volumemouse-next-output', false, () => this._nextOutput());
    }

    disable() {
        for (const name of this._hotkeys)
            Main.wm.removeKeybinding(name);
        this._hotkeys = null;
        Main.panel.disconnectObject(this);
        this._indicator.destroy();
        this._indicator = null;
        this._osd.destroy();
        this._osd = null;
        this._audio.destroy();
        this._audio = null;
        this._settings = null;
    }

    /** Shows `level`, or only updates the window when it is up. */
    _changed(level, show = true) {
        if (!level)
            return;
        if (show)
            this._osd.show(level);
        else
            this._osd.update(level);
    }

    _toggleMicMute() {
        const muted = this._audio.toggleMicMute();
        if (muted !== null)
            this._osd.showMicrophone(muted);
    }

    _nextOutput() {
        const name = this._audio.nextOutput();
        if (name !== null)
            this._osd.showMessage(name);
    }

    _addHotkey(name, repeats, action) {
        Main.wm.addKeybinding(name, this._settings,
            repeats ? Meta.KeyBindingFlags.NONE : Meta.KeyBindingFlags.IGNORE_AUTOREPEAT,
            Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW | Shell.ActionMode.POPUP, action);
        this._hotkeys.push(name);
    }
}
