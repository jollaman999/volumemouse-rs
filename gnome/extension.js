// Turns the volume with the mouse wheel over the top bar, and anywhere with
// the keys set for that held.

import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as MessageTray from 'resource:///org/gnome/shell/ui/messageTray.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

import {Audio} from './audio.js';
import {RELEASES_PAGE, latestVersion} from './github.js';
import {HotWheel} from './hotwheel.js';
import {Indicator} from './indicator.js';
import {wheelDelta} from './input.js';
import {Osd} from './osd.js';
import {text} from './text.js';
import {Updates} from './updates.js';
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
            () => this._changed(this._audio.toggleMute()), () => this._openReleases());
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

        this._hotWheel = new HotWheel(this._settings,
            notches => this._changed(this._audio.step(notches)));

        this._hotkeys = [];
        this._addHotkey('volumemouse-up', true, () => this._changed(this._audio.step(1)));
        this._addHotkey('volumemouse-down', true, () => this._changed(this._audio.step(-1)));
        this._addHotkey('volumemouse-mute', false, () => this._changed(this._audio.toggleMute()));
        this._addHotkey('volumemouse-mic-mute', false, () => this._toggleMicMute());
        this._addHotkey('volumemouse-next-output', false, () => this._nextOutput());

        const version = this.metadata['version-name'];
        // Unlocking the screen enables this again, which is no start.
        this._updates = new Updates(this._settings, version, !this._started,
            cancellable => latestVersion(version, cancellable),
            found => this._indicator.setUpdate(found), () => this._tellUpdate());
        this._started = true;
    }

    disable() {
        this._updates.destroy();
        this._updates = null;
        this._notices?.destroy();
        for (const name of this._hotkeys)
            Main.wm.removeKeybinding(name);
        this._hotkeys = null;
        this._hotWheel.destroy();
        this._hotWheel = null;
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

    _tellUpdate() {
        this._notices?.destroy();
        const t = text(this._settings);
        this._notices = new MessageTray.Source({
            title: this.metadata.name,
            icon: Gio.icon_new_for_string(`${this.path}/icons/volumemouse-symbolic.svg`),
        });
        this._notices.connect('destroy', () => (this._notices = null));
        Main.messageTray.add(this._notices);
        const notice = new MessageTray.Notification({
            source: this._notices,
            title: t.updateFound,
            body: t.openDownloads,
        });
        notice.connect('activated', () => this._openReleases());
        this._notices.addNotification(notice);
    }

    _openReleases() {
        Gio.AppInfo.launch_default_for_uri(RELEASES_PAGE, global.create_app_launch_context(0, -1));
    }

    _addHotkey(name, repeats, action) {
        Main.wm.addKeybinding(name, this._settings,
            repeats ? Meta.KeyBindingFlags.NONE : Meta.KeyBindingFlags.IGNORE_AUTOREPEAT,
            Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW | Shell.ActionMode.POPUP, action);
        this._hotkeys.push(name);
    }
}
