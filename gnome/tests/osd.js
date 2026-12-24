// Tests of osd.js against stand-ins for GNOME Shell and its toolkit. Run by
// `make test`.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import System from 'system';

import {ALL} from '../text.js';

/** The one timer the window has, and whether the cursor is on the window. */
let timer = null;
let pointer = [0, 0];

GLib.timeout_add = (_priority, ms, run) => {
    timer = {ms, run};
    return 1;
};
GLib.source_remove = () => {
    timer = null;
};

/** Lets the window's time run out. */
function runOut() {
    if (timer.run() === GLib.SOURCE_REMOVE)
        timer = null;
}

class Actor {
    x = 0;
    y = 0;
    handlers = {};
    children = [];

    constructor(props = {}) {
        Object.assign(this, props);
    }

    set_position(x, y) {
        Object.assign(this, {x, y});
    }

    set_size(width, height) {
        Object.assign(this, {width, height});
    }

    set_style(style) {
        this.style = style;
    }

    add_child(child) {
        this.children.push(child);
    }

    set_child() {}

    connect(signal, run) {
        this.handlers[signal] = run;
    }

    destroy() {
        if (shown === this)
            shown = null;
    }
}

/** What the session has. */
const system = {color_scheme: 1, connectObject() {}, disconnectObject() {}};

/** The window on the screen, and the last label and icon made for one. */
let shown = null;
let label = null;
let icon = null;

globalThis.fakeShell = {
    Clutter: {
        ActorAlign: {START: 1, CENTER: 2, END: 3},
        BUTTON_PRIMARY: 1,
        EVENT_STOP: true,
        EVENT_PROPAGATE: false,
    },
    St: {
        ThemeContext: {get_for_stage: () => ({scale_factor: 1})},
        SystemColorScheme: {DEFAULT: 0, PREFER_DARK: 1, PREFER_LIGHT: 2},
        Settings: {get: () => system},
        Widget: Actor,
        Bin: Actor,
        Icon: class extends Actor {
            constructor(props) {
                super(props);
                icon = this;
            }
        },
        Label: class extends Actor {
            constructor(props) {
                super(props);
                label = this;
            }
        },
    },
    Main: {
        osdWindowManager: {hideAll() {}},
        layoutManager: {
            primaryMonitor: {x: 0, y: 0, width: 1920, height: 1080},
            primaryIndex: 0,
            panelBox: {y: 0, height: 32},
            getWorkAreaForMonitor: () => ({x: 0, y: 32, width: 1920, height: 1048}),
            addTopChrome(actor) {
                shown = actor;
            },
        },
    },
};
globalThis.global = {
    stage: null,
    compositor: {enable_unredirect() {}, disable_unredirect() {}},
    get_pointer: () => pointer,
};

/** osd.js with the stand-ins for what only GNOME Shell can load. */
async function load() {
    const here = Gio.File.new_for_uri(import.meta.url).get_parent().get_parent();
    const dir = Gio.File.new_for_path(GLib.dir_make_tmp('volumemouse-XXXXXX'));
    const names = ['osd.js', 'input.js', 'osd_colors.js', 'text.js', 'wheel.js'];
    const made = [];
    try {
        for (const name of names) {
            const source = new TextDecoder().decode(here.get_child(name).load_contents(null)[1])
                .replace(/^import (?:\* as )?(Clutter|St|Main) from '.*';$/gm,
                    'const $1 = globalThis.fakeShell.$1;');
            const file = dir.get_child(name);
            GLib.file_set_contents(file.get_path(), source);
            made.push(file);
        }
        return await import(dir.get_child('osd.js').get_uri());
    } finally {
        made.forEach(file => file.delete(null));
        dir.delete(null);
    }
}

const {Osd} = await load();

function make(language, actions = {}, changed = {}) {
    const values = {
        'osd-style': 'horizontal', 'osd-place': 'taskbar', 'osd-size': 100, 'osd-ms': 1500,
        'osd-color': 0x0078d4, 'osd-back': '', 'osd-opacity': 92, 'theme': 'system', language,
        ...changed,
    };
    const get = key => values[key];
    return new Osd({
        get_string: get, get_uint: get, connectObject() {}, disconnectObject() {},
    }, '/nowhere', actions);
}

let failed = 0;

function eq(got, want, what = '') {
    const [g, w] = [JSON.stringify(got), JSON.stringify(want)];
    if (g !== w)
        throw new Error(`${what} got ${g}, want ${w}`);
}

function test(name, run) {
    pointer = [0, 0];
    try {
        run();
        print(`ok ${name}`);
    } catch (e) {
        failed++;
        print(`FAILED ${name}: ${e.message}\n${e.stack}`);
    }
}

test('the microphone is shown and goes away', () => {
    for (const [language, words] of [['en', ALL.EN], ['ko', ALL.KO], ['fr', ALL.FR]]) {
        const osd = make(language);
        osd.showMicrophone(true);
        eq([shown !== null, label.text], [true, words.microphone], language);
        const muted = [icon.gicon.names[0], label.style];
        osd.showMicrophone(false);
        eq(muted, ['microphone-sensitivity-muted-symbolic', 'color: #a0a0a0;']);
        eq([icon.gicon.names[0], label.style],
            ['audio-input-microphone-symbolic', 'color: #ffffff;']);
        eq(timer.ms, 1500);
        // It stays while the cursor is on it.
        pointer = [shown.x + 1, shown.y + 1];
        runOut();
        eq(shown !== null, true);
        pointer = [0, 0];
        runOut();
        eq([shown, timer], [null, null]);
    }
});

test('a click on the microphone mutes it', () => {
    let clicks = 0;
    const osd = make('en', {toggleMicMute: () => clicks++});
    osd.showMicrophone(false);
    shown.handlers['button-press-event'](shown, {get_button: () => 1});
    eq(clicks, 1);
    osd.destroy();
    eq([shown, timer], [null, null]);
});

test('the volume and a message take turns with the microphone', () => {
    const osd = make('en');
    osd.show({percent: 40, muted: false});
    eq(label.text, '40%');
    osd.showMicrophone(true);
    eq(label.text, 'Microphone');
    // A volume changed on the window does not go into the microphone's.
    osd.update({percent: 42, muted: false});
    eq(label.text, 'Microphone');
    osd.showMessage('Speakers');
    eq(label.text, 'Speakers');
    osd.destroy();
});

test('the theme, the background and its opacity', () => {
    const style = changed => {
        const osd = make('en', {}, changed);
        osd.show({percent: 40, muted: false});
        const styles = [shown.style.split(';').slice(0, 2).join(';'), label.style];
        osd.destroy();
        return styles;
    };
    const dark = ['background-color: rgba(32, 32, 32, 0.92);' +
        'border: 1px solid rgba(59, 59, 59, 0.92)', 'color: #ffffff;'];
    const light = ['background-color: rgba(247, 247, 247, 0.92);' +
        'border: 1px solid rgba(217, 217, 217, 0.92)', 'color: #000000;'];
    for (const [scheme, want] of [[0, light], [1, dark], [2, light]]) {
        system.color_scheme = scheme;
        eq(style({}), want, `${scheme}`);
        eq([style({theme: 'light'}), style({theme: 'dark'})], [light, dark]);
    }
    system.color_scheme = 1;
    eq(style({'osd-back': '0000FF', 'osd-opacity': 20}),
        ['background-color: rgba(0, 0, 255, 0.2);border: 1px solid rgba(31, 31, 255, 0.2)',
            'color: #ffffff;']);
});

test('the filled part of the bar', () => {
    for (const [style, percent, want] of [
        ['horizontal', 0, null], ['horizontal', 1, [46, 20, 4, 4]],
        ['horizontal', 50, [46, 20, 62, 4]], ['horizontal', 100, [46, 20, 124, 4]],
        ['vertical', 0, null], ['vertical', 1, [26, 190, 4, 4]],
        ['vertical', 50, [26, 120, 4, 74]], ['vertical', 100, [26, 46, 4, 148]],
    ]) {
        const osd = make('en', {}, {'osd-style': style});
        osd.show({percent, muted: false});
        const {visible, x, y, width, height} = shown.children[2];
        eq(visible ? [x, y, width, height] : null, want, `${style} ${percent}`);
        osd.destroy();
    }
});

if (failed)
    System.exit(1);
