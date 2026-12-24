// The wheel turned anywhere with the keys set for it held.
//
// On Wayland Mutter gives a turn over a window to that window before anything
// here is told, unless something of the shell is there. So while just those
// keys are held, and only then, something that shows nothing lies over the
// screen. A grab would do too, but takes the keyboard from the window: with
// Ctrl set, Ctrl+C would be lost.

import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {wheelDelta} from './input.js';
import {ALL, ASKED, WIN, parse, print} from './modifiers.js';
import {Accum} from './wheel.js';

const BUTTONS = Clutter.ModifierType.BUTTON1_MASK | Clutter.ModifierType.BUTTON2_MASK |
    Clutter.ModifierType.BUTTON3_MASK;

export class HotWheel {
    /** `turned` is called with the notches, positive for up. */
    constructor(settings, turned) {
        this._settings = settings;
        this._turned = turned;
        this._accum = new Accum();
        settings.connectObject('changed::volumemouse-wheel', () => this._follow(), this);
        this._follow();
    }

    destroy() {
        this._settings.disconnectObject(this);
        this._listen(false);
    }

    _follow() {
        const text = this._settings.get_string('volumemouse-wheel');
        this._asked = text === ASKED;
        this._keys = parse(text);
        this._listen(this._asked || this._keys !== 0);
        if (this._keymap)
            this._look();
    }

    /** Hears of the keyboard only while keys are set. */
    _listen(on) {
        if (on && !this._keymap) {
            this._keymap = global.stage.context.get_backend().get_default_seat().get_keymap();
            this._keymap.connectObject('state-changed', () => this._look(), this);
        } else if (!on && this._keymap) {
            this._keymap.disconnectObject(this);
            this._keymap = null;
            this._uncover();
            this._drop();
        }
    }

    _look() {
        const [, , state] = global.get_pointer();
        if (this._asked ? !(state & WIN) : (state & ALL) !== this._keys)
            this._uncover();
        else if (!(state & BUTTONS))
            this._coverAll();
    }

    _coverAll() {
        if (this._cover)
            return;
        this._accum.reset();
        this._cover = new Clutter.Actor({reactive: true});
        this._cover.add_constraint(new Clutter.BindConstraint({
            source: global.stage,
            coordinate: Clutter.BindCoordinate.SIZE,
        }));
        this._cover.connect('event', (_a, event) => this._event(event));
        Main.uiGroup.add_child(this._cover);
    }

    _uncover() {
        this._cover?.destroy();
        this._cover = null;
    }

    _event(event) {
        switch (event.type()) {
        case Clutter.EventType.SCROLL: {
            if (this._asked) {
                this._settings.set_string('volumemouse-wheel', print(event.get_state()));
                return Clutter.EVENT_STOP;
            }
            const notches = this._accum.feed(wheelDelta(event));
            if (notches !== 0)
                this._turned(notches);
            return Clutter.EVENT_STOP;
        }
        case Clutter.EventType.BUTTON_PRESS:
        case Clutter.EventType.TOUCH_BEGIN:
            // Meant for what is below, which gets it once the cursor is found
            // to be there. The cover is back when the keys are next pressed.
            this._uncover();
            this._again(event.copy());
            return Clutter.EVENT_STOP;
        default:
            return Clutter.EVENT_PROPAGATE;
        }
    }

    _again(event) {
        this._drop();
        this._later = GLib.idle_add(GLib.PRIORITY_DEFAULT_IDLE, () => {
            this._later = 0;
            event.put();
            return GLib.SOURCE_REMOVE;
        });
    }

    _drop() {
        if (this._later)
            GLib.source_remove(this._later);
        this._later = 0;
    }
}
