// Tests of audio.js against a stand-in for GNOME's mixer library and the
// sound server behind it, on a clock of its own. Run by `make test`.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import System from 'system';

const NORM = 65536;

/** Milliseconds, and what is to happen at which. */
let now = 0;
let events = [];

GLib.get_monotonic_time = () => now * 1000;
GLib.timeout_add = (_priority, ms, run) => {
    const timer = {at: now + ms, run, timer: true};
    events.push(timer);
    return timer;
};
GLib.Source.remove = timer => {
    if (!events.includes(timer))
        throw new Error('no such timer');
    events = events.filter(e => e !== timer);
};

function after(ms, run) {
    events.push({at: now + ms, run});
}

const timers = () => events.filter(e => e.timer).length;

/** Lets `ms` pass. */
function pass(ms) {
    const end = now + ms;
    for (;;) {
        // The first of those due first: the sort keeps their order.
        events.sort((a, b) => a.at - b.at);
        if (!events.length || events[0].at > end)
            break;
        const {at, run} = events.shift();
        now = at;
        run();
    }
    now = end;
}

/** The signals of a stream or of the library. */
class Signals {
    handlers = [];

    connectObject(...args) {
        while (args.length > 1)
            this.handlers.push(args.splice(0, 2));
    }

    disconnectObject() {
        this.handlers = [];
    }

    emit(signal, ...args) {
        this.handlers.filter(([s]) => s === signal).forEach(([, f]) => f(this, ...args));
    }
}

/**
 * A stream and its device. As PipeWire does, it drops a request for what it
 * still has, and carries out the others `carry` ms later. Another `report` ms
 * later the stream shows the volume and the mute of then, or nothing when
 * `report` is null. With `merge` it shows those of now, once for all changes
 * in between. A volume is answered when it can be reported, or `ack` ms after
 * the request, and with `ignore` nothing is shown before the last one is
 * answered, as GNOME's library does. The device has `steps` volumes when
 * given, and takes the nearest or with `floor` the one below.
 */
class Sink extends Signals {
    requests = [];
    muteChanges = [];
    #reporting = false;
    #unanswered = 0;

    constructor(percent, muted, device, id = 1) {
        super();
        this.id = id;
        this.name = `sink-${id}`;
        this.device = device;
        this.real = {volume: this.#rounded(raw(percent)), muted};
        this.shown = {...this.real};
    }

    get volume() {
        return this.shown.volume;
    }

    set volume(volume) {
        this.#show({...this.shown, volume});
    }

    get is_muted() {
        return this.shown.muted;
    }

    push_volume() {
        const {carry, report, ack = carry + (report ?? 0)} = this.device;
        this.#unanswered++;
        after(ack, () => this.#unanswered--);
        this.request({volume: this.volume});
    }

    is_running() {
        return this.#unanswered > 0;
    }

    change_is_muted(muted) {
        this.request({muted});
    }

    request(change) {
        this.requests.push(change);
        const [[key, value]] = Object.entries(change);
        if (this.real[key] !== value) {
            after(this.device.carry, () => this.set(change));
            events.at(-1).request = true;
        }
    }

    /** Carried out, also for someone else. */
    set(change) {
        if (change.muted !== undefined && change.muted !== this.real.muted)
            this.muteChanges.push(change.muted);
        Object.assign(this.real, change);
        if (change.volume !== undefined)
            this.real.volume = this.#rounded(change.volume);
        const {report, merge} = this.device;
        if (report === null || (merge && this.#reporting))
            return;
        this.#reporting = true;
        const then = {...this.real};
        after(report, () => {
            this.#reporting = false;
            if (this.device.ignore && this.is_running())
                return;
            this.#show(merge ? {...this.real} : then);
            globalThis.fakeControl.emit('stream-changed', this.id);
        });
    }

    #rounded(volume) {
        const {steps, floor} = this.device;
        if (!steps)
            return volume;
        const step = (floor ? Math.floor : Math.round)(volume * steps / NORM);
        return Math.round(step * NORM / steps);
    }

    #show(state) {
        const old = this.shown;
        this.shown = state;
        if (old.volume !== state.volume)
            this.emit('notify::volume');
        if (old.muted !== state.muted)
            this.emit('notify::is-muted');
    }

    get percent() {
        return Math.round(this.real.volume * 100 / NORM);
    }
}

globalThis.fakeGvc = {
    MixerControl: class extends Signals {
        closed = false;

        constructor() {
            super();
            globalThis.fakeControl = this;
        }

        open() {}

        /** What was not carried out yet is lost with the connection. */
        close() {
            this.closed = true;
            events = events.filter(e => !e.request);
        }

        get_vol_max_norm() {
            return NORM;
        }

        get_default_sink() {
            return globalThis.fakeSink;
        }

        get_default_source() {
            return globalThis.fakeSource;
        }
    },
};

/** audio.js with the stand-in for the library, which only GNOME Shell can load. */
async function load() {
    const here = Gio.File.new_for_uri(import.meta.url).get_parent().get_parent();
    const dir = Gio.File.new_for_path(GLib.dir_make_tmp('volumemouse-XXXXXX'));
    const read = name => new TextDecoder().decode(here.get_child(name).load_contents(null)[1]);
    const source = read('audio.js');
    const line = "import Gvc from 'gi://Gvc';";
    if (!source.includes(line))
        throw new Error(`audio.js has no ${line}`);
    const files = {
        'audio.js': source.replace(line, 'const Gvc = globalThis.fakeGvc;'),
        'wheel.js': read('wheel.js'),
    };
    try {
        for (const [name, text] of Object.entries(files))
            GLib.file_set_contents(dir.get_child(name).get_path(), text);
        return await import(dir.get_child('audio.js').get_uri());
    } finally {
        for (const name of Object.keys(files))
            dir.get_child(name).delete(null);
        dir.delete(null);
    }
}

const {Audio} = await load();

/** Longer than anything still waits for. */
const DONE = 4000;

function start(percent, muted = false, device = DEVICES['5+5'], keep = true) {
    // Also settles what the test before left.
    pass(DONE);
    events = [];
    const sink = new Sink(percent, muted, device);
    globalThis.fakeSink = sink;
    const mutedByZero = new Set();
    const make = () => new Audio({
        get_uint: key => ({step: 2, 'max-volume': 100})[key],
        get_boolean: () => keep,
    }, mutedByZero, () => {});
    return {sink, make, audio: make(), control: globalThis.fakeControl};
}

function turn(audio, notches, gap = 4) {
    for (let i = 0; i < Math.abs(notches); i++) {
        audio.step(Math.sign(notches));
        pass(gap);
    }
}

let failed = 0;

function eq(got, want, what = '') {
    const [g, w] = [JSON.stringify(got), JSON.stringify(want)];
    if (g !== w)
        throw new Error(`${what} got ${g}, want ${w}`);
}

function test(name, run) {
    try {
        run();
        print(`ok ${name}`);
    } catch (e) {
        failed++;
        print(`FAILED ${name}: ${e.message}`);
    }
}

const state = ({sink}) => [sink.percent, sink.real.muted];
const raw = percent => Math.round(percent * NORM / 100);

const DEVICES = {
    '0+0': {carry: 0, report: 0},
    '1+1': {carry: 1, report: 1},
    '1+5': {carry: 1, report: 5},
    '5+5': {carry: 5, report: 5},
    '20+10': {carry: 20, report: 10},
    '40+20': {carry: 40, report: 20},
    '5+260': {carry: 5, report: 260},
    '5+400': {carry: 5, report: 400},
    'no report': {carry: 5, report: null},
    '1+5 merged': {carry: 1, report: 5, merge: true},
    '20+10 merged': {carry: 20, report: 10, merge: true},
    '1+5 in 127': {carry: 1, report: 5, steps: 127},
    '5+5 in 127': {carry: 5, report: 5, steps: 127},
    '20+10 in 127': {carry: 20, report: 10, steps: 127},
    '20+10 merged in 127': {carry: 20, report: 10, merge: true, steps: 127},
    '1+1 ignored': {carry: 1, report: 1, ignore: true},
    '1+1 merged, ignored': {carry: 1, report: 1, merge: true, ignore: true},
    '20+10 merged, ignored': {carry: 20, report: 10, merge: true, ignore: true},
    '5+20 answered early': {carry: 5, report: 20, ack: 5},
};
const ALL = Object.entries(DEVICES);
/** Those that report what was turned before someone else changes something. */
const QUICK = ALL.filter(([, {carry, report}]) => report !== null && carry + report <= 10);
const REPORTING = ALL.filter(([, {report}]) => report !== null);
const PROMPT = REPORTING.filter(([, {report}]) => report <= 20);

test("someone else's volume stays", () => {
    const cases = [
        // From, notches, someone else's volume: past the ends, and back again.
        [90, [7], 94], [90, [5], 98], [10, [-7], 6], [10, [-5], 2], [90, [7], 42],
        [40, [1, -1], 42], [40, [1], 40], [40, [3], 42], [40, [3, -3], 44], [40, [1], 20],
    ];
    for (const [from, turns, other] of cases) {
        for (const [name, device] of REPORTING) {
            for (const wait of [20, 30, 40, 100, 200, 500]) {
                // Not carried out yet, ours is the later one. Turned back,
                // it also waits for a report first.
                const {carry, report} = device;
                if (wait < (turns.length > 1 ? 2 * carry + report : carry))
                    continue;
                const t = start(from, false, device);
                turns.forEach(n => turn(t.audio, n));
                pass(wait);
                const mute = t.sink.real.muted;
                t.sink.set({volume: raw(other)});
                pass(DONE);
                eq(state(t), [other, mute], `${from} ${turns} ${other} ${name} ${wait}`);
            }
        }
    }
});

test("the next notch starts from someone else's volume", () => {
    for (const [name, device] of QUICK) {
        for (const [from, notches, other, next, want] of [
            [40, 1, 20, 1, 22], [40, 1, 20, -1, 18], [40, 1, 70, 1, 72], [90, 7, 94, -1, 92],
        ]) {
            const t = start(from, false, device);
            turn(t.audio, notches);
            pass(40);
            t.sink.set({volume: raw(other)});
            pass(40);
            eq(t.audio.step(next).percent, want, `${from} ${other} ${name}`);
            pass(DONE);
            eq(state(t), [want, false], `${from} ${other} ${name}`);
        }
    }
});

test("someone else's volume that ours just went through counts", () => {
    for (const [carry, report] of [[1, 1], [5, 5], [20, 10]]) {
        for (const ignore of [false, true]) {
            for (const [from, turns, other, next, want] of [
                [90, 5, 94, -1, 92], [90, 5, 94, 1, 96], [90, 7, 92, -1, 90],
                [40, -3, 38, -1, 36], [40, 3, 42, 1, 44],
            ]) {
                const t = start(from, false, {carry, report, merge: true, ignore});
                for (let i = 0; i < Math.abs(turns); i++)
                    t.audio.step(Math.sign(turns));
                // Reported together with ours, which is not seen at all.
                after(carry, () => t.sink.set({volume: raw(other)}));
                pass(carry + report + 60);
                eq(t.sink.percent, other);
                eq(t.audio.step(next).percent, want,
                    `${from} ${turns} ${other} ${carry} ${ignore}`);
                pass(DONE);
                eq(t.sink.percent, want);
            }
        }
    }
});

test("someone else's volume 1 beside ours counts", () => {
    for (const [name, device] of QUICK) {
        const t = start(40, false, device);
        t.audio.set(41);
        t.audio.set(42);
        pass(100);
        t.sink.set({volume: raw(41)});
        pass(100);
        eq(t.audio.step(1).percent, 43, name);
    }
});

test("someone else's mute and unmute stay", () => {
    for (const [name, device] of REPORTING) {
        for (const wait of [0, 50, 150, 220, 240]) {
            for (const muted of [true, false]) {
                const t = start(40, !muted, device);
                turn(t.audio, 1);
                pass(wait);
                t.sink.set({muted});
                pass(100 + device.report);
                eq(t.audio.step(1), {percent: 44, muted}, `${name} ${wait}`);
                pass(DONE);
                eq(state(t), [44, muted], `${name} ${wait}`);
            }
        }
    }
});

test("only our own mute at 0 is taken off", () => {
    for (const [name, device] of REPORTING) {
        let t = start(0, true, device);
        turn(t.audio, 2);
        pass(DONE);
        eq(state(t), [4, true], `found muted, ${name}`);

        t = start(2, false, device);
        turn(t.audio, -1);
        pass(500);
        t.sink.set({muted: false});
        pass(500);
        t.sink.set({muted: true});
        pass(500);
        turn(t.audio, 1);
        pass(DONE);
        eq(state(t), [2, true], `muted again by someone else, ${name}`);
    }
});

test('the mute at 0 is remembered for each device', () => {
    for (const [name, device] of ALL) {
        const t = start(2, false, device);
        const [a, b] = [t.sink, new Sink(0, true, device, 2)];
        const on = sink => (globalThis.fakeSink = sink);
        turn(t.audio, -1);
        pass(DONE);
        on(b);
        turn(t.audio, 1);
        pass(DONE);
        eq(state({sink: b}), [2, true], `muted by the user, ${name}`);
        on(a);
        turn(t.audio, 1);
        pass(DONE);
        eq(state({sink: a}), [2, false], `muted at 0, ${name}`);

        // Plugged in again it is another stream of the same name.
        turn(t.audio, -1);
        pass(DONE);
        t.control.emit('stream-removed', a.id);
        const again = new Sink(0, true, device, 5);
        again.name = a.name;
        on(again);
        turn(t.audio, 1);
        pass(DONE);
        eq(state({sink: again}), [2, false], `plugged in again, ${name}`);

        // Turned off and on again, as when the screen is locked.
        turn(t.audio, -1);
        pass(DONE);
        t.audio.destroy();
        turn(t.make(), 1);
        pass(DONE);
        eq(state({sink: again}), [2, false], `turned on again, ${name}`);
    }
});

test('raising while muted never unmutes', () => {
    for (const [name, device] of ALL) {
        const t = start(20, true, device);
        turn(t.audio, 20);
        pass(DONE);
        eq([state(t), t.sink.muteChanges], [[60, true], []], name);
    }
});

test('raising unmutes without keep', () => {
    for (const [name, device] of ALL) {
        const t = start(20, true, device, false);
        turn(t.audio, 3);
        pass(DONE);
        eq(state(t), [26, false], name);
    }
});

test('every notch counts', () => {
    for (const [name, device] of ALL) {
        for (const gap of [0, 1, 4, 20, 45, 100]) {
            const t = start(20, false, device);
            turn(t.audio, 20, gap);
            pass(DONE);
            eq(state(t), [60, false], `${name} gap ${gap} up`);
            turn(t.audio, -20, gap);
            pass(DONE);
            eq(state(t), [20, false], `${name} gap ${gap} down`);
        }
    }
});

test('every notch counts on a device that rounds down', () => {
    for (const [carry, report] of [[1, 1], [5, 5], [20, 10], [5, 400]]) {
        const device = {carry, report, steps: 127, floor: true};
        for (const gap of [0, 4, 20, 100]) {
            const t = start(20, false, device);
            const from = t.sink.percent;
            // 58, which it reports as 57, once more with the mute.
            turn(t.audio, 19, gap);
            pass(DONE);
            t.audio.toggleMute();
            pass(DONE);
            eq(t.audio.step(1).percent, from + 40, `${carry}+${report} gap ${gap}`);
        }
    }
});

test('a device with few volumes is asked further ones until it moves', () => {
    const t = start(38, false, {carry: 1, report: 1, steps: 16});
    eq(t.sink.percent, 38);
    turn(t.audio, 3, 100);
    pass(DONE);
    eq(t.sink.percent, 44);
    eq(t.audio.step(-1).percent, 42);
    pass(DONE);
    // Still the same volume, so once that is certain the next notch starts from that again.
    eq(t.sink.percent, 44);
    eq(t.audio.step(1).percent, 46);
});

test('turning without a rest does not drift', () => {
    for (const [name, device] of ALL) {
        const t = start(40, false, device);
        for (let i = 0; i < 340; i++) {
            turn(t.audio, 1);
            turn(t.audio, -1);
        }
        pass(DONE);
        eq(t.sink.real, new Sink(40, false, device).real, name);
    }
});

test('to and fro around 0 ends as turned', () => {
    // The same turns every time.
    let seed = 1;
    const random = n => (seed = seed * 48271 % 2147483647) % n;
    for (const [name, device] of ALL) {
        for (const gap of [0, 1, 4, 7, 13, 20, 45, 300]) {
            for (let round = 0; round < 100; round++) {
                const t = start(2 * random(3), false, device);
                const turns = [];
                // A sink found at 0 is not muted by that.
                let level = state(t);
                for (let i = 0; i < 2 + random(8); i++) {
                    const notch = random(2) ? 1 : -1;
                    turns.push(notch);
                    level = [Math.max(level[0] + 2 * notch, 0), notch < 0 && level[0] <= 2];
                    turn(t.audio, notch, gap);
                }
                pass(DONE);
                eq(state(t), level, `${name} gap ${gap} turns ${turns}`);
            }
        }
    }
});

test('down to 0 and up again is heard, also a second time', () => {
    for (const [name, device] of ALL) {
        for (const rest of [0, 300, 2000]) {
            const t = start(4, false, device);
            for (let i = 0; i < 3; i++) {
                turn(t.audio, -3);
                pass(rest);
                turn(t.audio, 2);
                pass(rest);
            }
            pass(DONE);
            eq(state(t), [4, false], `${name} rest ${rest}`);
        }
    }
});

test('a volume just left is set again', () => {
    for (const [name, device] of ALL) {
        for (const [from, turns, want] of [
            [2, [-1, 1, -1], [0, true]], [40, [3, -3, 2], [44, false]],
            [98, [1, -1, 1], [100, false]], [40, [1, -1, 1, -1, 1, -1], [40, false]],
        ]) {
            const t = start(from, false, device);
            turns.forEach(n => turn(t.audio, n));
            pass(DONE);
            eq(state(t), want, `${from} ${turns} ${name}`);
        }
    }
});

test('what was turned last still reaches a device turned off or switched away from', () => {
    for (const [name, device] of ALL) {
        for (const off of [true, false]) {
            for (const wait of [0, 1, 6, 100]) {
                const t = start(4, false, device);
                turn(t.audio, -2, 1);
                turn(t.audio, 1, 0);
                pass(wait);
                const other = new Sink(30, false, device, 2);
                if (off) {
                    t.audio.destroy();
                } else {
                    globalThis.fakeSink = other;
                    turn(t.audio, 1);
                }
                pass(DONE);
                eq(state(t), [2, false], `${name} off ${off} wait ${wait}`);
                eq(other.percent, off ? 30 : 32, name);
                eq([t.control.closed, timers()], [off, 0], name);
            }
        }
    }
});

test('nothing is left once turned off', () => {
    for (const [name, device] of ALL) {
        const t = start(4, false, device);
        turn(t.audio, -3);
        pass(DONE);
        t.audio.destroy();
        eq([t.control.closed, timers(), t.control.handlers.length, t.sink.handlers.length],
            [true, 0, 0, 0], name);
        const {length} = t.sink.requests;
        t.sink.set({muted: false});
        pass(DONE);
        eq(t.sink.requests.length, length, name);
    }
});

test('a removed device is not waited for', () => {
    const t = start(4, false, DEVICES['no report']);
    turn(t.audio, -2);
    turn(t.audio, 1);
    t.control.emit('stream-removed', 1);
    eq(timers(), 0);
    t.audio.destroy();
    eq(t.control.closed, true);
});

test('muting twice in a row ends as it began', () => {
    for (const [name, device] of ALL) {
        for (const gap of [0, 1, 20]) {
            const t = start(40, false, device);
            globalThis.fakeSource = new Sink(50, false, device, 3);
            for (const want of [true, false, true, false]) {
                eq(t.audio.toggleMute(), {percent: 40, muted: want});
                eq(t.audio.toggleMicMute(), want);
                pass(gap);
            }
            pass(DONE);
            eq([state(t), globalThis.fakeSource.real.muted], [[40, false], false],
                `${name} gap ${gap}`);
        }
    }
});

test('asks no more often than turned, and not on its own', () => {
    for (const [name, device] of PROMPT) {
        // Past the end nothing changes, so nothing is asked.
        let t = start(90, false, device);
        turn(t.audio, 20);
        pass(DONE);
        eq(t.sink.requests.length, 5, name);

        t = start(2, false, device);
        for (let i = 0; i < 10; i++) {
            turn(t.audio, -1);
            turn(t.audio, 1);
        }
        pass(100);
        const {length} = t.sink.requests;
        eq(length <= 40, true, `${length} requests`);
        t.sink.set({muted: true});
        t.sink.set({volume: raw(30)});
        pass(DONE);
        eq([t.sink.requests.length, state(t)], [length, [30, true]], name);
    }
});

if (failed)
    System.exit(1);
