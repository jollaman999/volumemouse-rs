// Tests of updates.js on a clock of its own, without the network. Run by
// `make test`.

import GLib from 'gi://GLib';
import System from 'system';

import {Check, Updates, newer, releaseVersion, untilNext} from '../updates.js';

const HOUR = 3600;
const START = 1800000000;

let now = START;
let timer = null;

GLib.get_real_time = () => now * 1e6;
GLib.timeout_add_seconds = (_priority, seconds, run) => {
    if (timer)
        throw new Error('a second timer');
    timer = {at: now + seconds, run};
    return 1;
};
GLib.source_remove = () => {
    if (!timer)
        throw new Error('no such timer');
    timer = null;
};

/** Lets the promises that are ready go on. */
async function settle() {
    for (let i = 0; i < 10; i++)
        await null;
}

/** Lets `seconds` pass. */
async function pass(seconds) {
    const end = now + seconds;
    while (timer && timer.at <= end) {
        const {at, run} = timer;
        now = at;
        timer = null;
        run();
        await settle();
    }
    now = end;
}

class Settings {
    values = {'update-check': true, 'update-hours': 6, 'update-looked': 0, 'update-told': ''};
    handlers = [];

    constructor(values) {
        Object.assign(this.values, values);
        for (const type of ['boolean', 'uint', 'int64', 'string']) {
            this[`get_${type}`] = key => this.values[key];
            this[`set_${type}`] = (key, value) => {
                this.values[key] = value;
                this.handlers.filter(([s]) => s === `changed::${key}`).forEach(([, f]) => f());
            };
        }
    }

    connectObject(...args) {
        while (args.length > 1)
            this.handlers.push(args.splice(0, 2));
    }

    disconnectObject() {
        this.handlers = [];
    }
}

/** What a run asked, offered and told. `t.answer` is the latest version, or an error. */
function start(settings, starting = true, answer = '0.3.0') {
    timer = null;
    const t = {settings, answer, asked: 0, found: [], told: 0, cancellable: null};
    t.updates = new Updates(settings, '0.3.0', starting, cancellable => {
        t.asked++;
        t.cancellable = cancellable;
        return t.answer instanceof Error ? Promise.reject(t.answer) : Promise.resolve(t.answer);
    }, version => t.found.push(version), () => t.told++);
    return t;
}

/** The settings window's look. `t.shown` is all it showed. */
function open(settings, answer) {
    const t = {settings, answer, asked: 0, shown: [], cancellable: null};
    t.check = new Check(settings, '0.3.0', cancellable => {
        t.asked++;
        t.cancellable = cancellable;
        return t.answer instanceof Error ? Promise.reject(t.answer) : Promise.resolve(t.answer);
    }, (state, version) => t.shown.push(version === null ? state : `${state} ${version}`));
    return t;
}

let failed = 0;

function eq(got, want, what = '') {
    const [g, w] = [JSON.stringify(got), JSON.stringify(want)];
    if (g !== w)
        throw new Error(`${what} got ${g}, want ${w}`);
}

async function test(name, run) {
    now = START;
    try {
        await run();
        print(`ok ${name}`);
    } catch (e) {
        failed++;
        print(`FAILED ${name}: ${e.message}\n${e.stack}`);
    }
}

await test('versions', () => {
    for (const [a, b] of [['0.3.1', '0.3.0'], ['0.10.0', '0.9.9'], ['1.0.0', '0.99.99'],
        ['v0.3.1', '0.3.0'], ['0.3.10', '0.3.9']])
        eq([newer(a, b), newer(b, a)], [true, false], `${a} ${b}`);
    eq(newer('0.3.0', 'v0.3.0'), false);
    for (const bad of ['', 'nightly', '1.0', '1.0.0-rc1', '127.0.0.1', '1.0.0\n<b>'])
        eq([newer(bad, '0.3.0'), newer('9.0.0', bad)], [false, false], bad);
});

await test('the release GitHub gives', () => {
    eq(releaseVersion('{"id": 1, "tag_name": "v0.3.1", "body": "\\"tag_name\\": \\"v9.9.9\\""}'),
        '0.3.1');
    eq(releaseVersion('{"tag_name": "0.4.0"}'), '0.4.0');
    for (const bad of ['', 'null', '[]', '{}', '{"message": "rate limit"}', '{"tag_name": 3}',
        '{"tag_name": "latest"}', '<html>']) {
        let threw = false;
        try {
            releaseVersion(bad);
        } catch {
            threw = true;
        }
        eq(threw, true, bad);
    }
});

await test('when to look next', () => {
    eq(untilNext(START, 0, 6, false), 0);
    eq(untilNext(START, START, 6, false), 6 * HOUR);
    eq(untilNext(START, START - 2 * HOUR, 6, false), 4 * HOUR);
    eq(untilNext(START, START - 6 * HOUR, 6, false), 0);
    eq(untilNext(START, START - 200 * HOUR, 168, false), 0);
    // Just started.
    eq(untilNext(START, START - HOUR, 168, true), 0);
    eq(untilNext(START, START - HOUR + 1, 168, true), 1);
    // The clock was set back.
    eq(untilNext(START, START + 10, 6, false), 0);
});

await test('looks after the start and every so many hours', async () => {
    const t = start(new Settings());
    await pass(29);
    eq(t.asked, 0);
    await pass(1);
    eq([t.asked, t.settings.values['update-looked'], t.found], [1, START + 30, [null]]);
    await pass(6 * HOUR - 1);
    eq(t.asked, 1);
    await pass(1);
    eq([t.asked, t.settings.values['update-looked']], [2, START + 30 + 6 * HOUR]);
    t.settings.set_uint('update-hours', 1);
    await pass(3 * HOUR);
    eq(t.asked, 5);
    t.settings.set_uint('update-hours', 168);
    await pass(168 * HOUR - 1);
    eq(t.asked, 5);
    await pass(1);
    eq(t.asked, 6);
});

await test('unlocking the screen is no start', async () => {
    const looked = {'update-looked': START - 2 * HOUR};
    let t = start(new Settings(looked), false);
    await pass(4 * HOUR - 1);
    eq(t.asked, 0);
    await pass(1);
    eq(t.asked, 1);
    now = START;
    t = start(new Settings(looked), true);
    await pass(30);
    eq(t.asked, 1);
});

await test('sleeping does not put a look off by more than an hour', async () => {
    const t = start(new Settings({'update-looked': START}), false);
    now += 20 * HOUR;
    timer.at += 20 * HOUR;
    await pass(HOUR);
    eq(t.asked, 1);
});

await test('a version is told once', async () => {
    const settings = new Settings();
    let t = start(settings, true, '0.3.1');
    await pass(7 * HOUR);
    eq([t.asked, t.found, t.told], [2, [null, '0.3.1'], 1]);
    t.updates.destroy();
    // Offered at once, before it looks.
    t = start(settings, true, '0.4.0');
    eq([t.found, t.told], [['0.3.1'], 0]);
    await pass(HOUR);
    eq([t.found, t.told], [['0.3.1', '0.4.0'], 1]);
    // Taken back.
    t.answer = '0.3.0';
    await pass(6 * HOUR);
    eq([t.found, t.told], [['0.3.1', '0.4.0', null], 1]);
    t.updates.destroy();
    // The update is installed.
    settings.values['update-told'] = '0.3.0';
    eq(start(settings, true).found, [null]);
});

await test('a failure is tried again soon', async () => {
    const t = start(new Settings(), true, new Error('no network'));
    await pass(30);
    eq([t.asked, t.found, t.settings.values['update-looked']], [1, [null], 0]);
    for (const [i, gap] of [900, 1800, HOUR, HOUR].entries()) {
        await pass(gap - 1);
        eq(t.asked, i + 1);
        await pass(1);
        eq(t.asked, i + 2);
    }
    // The settings window got an answer meanwhile.
    t.settings.set_int64('update-looked', now);
    await pass(6 * HOUR - 1);
    eq(t.asked, 5);
    await pass(1);
    eq(t.asked, 6);
    t.answer = '0.3.1';
    await pass(900);
    eq([t.asked, t.found, t.told], [7, [null, '0.3.1'], 1]);
    // Then as often as set again.
    await pass(6 * HOUR - 1);
    eq(t.asked, 7);
    await pass(1);
    eq(t.asked, 8);
});

await test('turned off, it does not look', async () => {
    const t = start(new Settings({'update-check': false}));
    await pass(200 * HOUR);
    eq([t.asked, timer], [0, null]);
    t.settings.set_boolean('update-check', true);
    await pass(30);
    eq([t.asked, timer !== null], [1, true]);
    t.settings.set_boolean('update-check', false);
    eq(timer, null);
});

await test('destroyed, nothing goes on', async () => {
    let t = start(new Settings(), true, '0.3.1');
    const ask = () => {
        const {run} = timer;
        now += 30;
        timer = null;
        run();
    };
    ask();
    eq([t.asked, t.cancellable.is_cancelled()], [1, false]);
    t.updates.destroy();
    await settle();
    eq([t.cancellable.is_cancelled(), t.found, t.told, timer], [true, [null], 0, null]);
    eq(t.settings.values['update-told'], '');

    t = start(new Settings());
    eq(timer !== null, true);
    t.updates.destroy();
    eq([timer, t.settings.handlers], [null, []]);

    // Turned off and on while it asks.
    t = start(new Settings(), true, '0.3.1');
    ask();
    t.settings.set_boolean('update-check', false);
    t.settings.set_boolean('update-check', true);
    await pass(30);
    eq([t.asked, t.found, t.told], [2, [null, '0.3.1'], 1]);
});

await test('the settings window finds a new version', async () => {
    const settings = new Settings({'update-check': false});
    const t = open(settings, '0.3.1');
    eq([t.asked, t.shown], [0, ['idle']]);
    t.check.look();
    await settle();
    eq(t.shown, ['idle', 'checking', 'new 0.3.1']);
    eq([settings.values['update-looked'], settings.values['update-told']], [START, '0.3.1']);
    // Opened again.
    eq(open(settings, '0.3.1').shown, ['new 0.3.1']);
    // It was taken back.
    t.answer = '0.3.0';
    t.check.look();
    await settle();
    eq([t.shown.at(-1), settings.values['update-told']], ['latest', '']);
});

await test('the settings window finds nothing newer, or fails', async () => {
    const settings = new Settings();
    const t = open(settings, new Error('no network'));
    t.check.look();
    await settle();
    eq([t.shown, settings.values['update-looked']], [['idle', 'checking', 'failed'], 0]);
    t.answer = '0.3.0';
    t.check.look();
    await settle();
    eq([t.asked, t.shown.slice(3)], [2, ['checking', 'latest']]);
    eq([settings.values['update-looked'], settings.values['update-told']], [START, '']);
});

await test('pressing twice asks once', async () => {
    const t = open(new Settings(), '0.3.0');
    t.check.look();
    t.check.look();
    await settle();
    eq([t.asked, t.shown], [1, ['idle', 'checking', 'latest']]);
});

await test('closing the settings window ends its look', async () => {
    const settings = new Settings();
    const t = open(settings, '0.3.1');
    t.check.destroy();
    t.check.look();
    t.check.destroy();
    await settle();
    eq([t.cancellable.is_cancelled(), t.shown], [true, ['idle', 'checking']]);
    eq([settings.values['update-looked'], settings.values['update-told']], [0, '']);
});

await test('what the settings window finds is offered, not told', async () => {
    const settings = new Settings({'update-looked': START - 5 * HOUR});
    const t = start(settings, false, '0.3.1');
    open(settings, '0.3.1').check.look();
    await settle();
    eq([t.found, t.told], [[null, '0.3.1'], 0]);
    // The next look is so many hours after that one.
    await pass(6 * HOUR - 1);
    eq(t.asked, 0);
    await pass(1);
    eq([t.asked, t.found, t.told], [1, [null, '0.3.1'], 0]);
});

if (failed)
    System.exit(1);
