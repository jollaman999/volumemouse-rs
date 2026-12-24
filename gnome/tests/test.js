// Tests of the modules that need no GNOME Shell. Run by `make test`.

import GLib from 'gi://GLib';
import System from 'system';

import {ALL as KEYS, parse, print as keysText} from '../modifiers.js';
import {colors, parseColor} from '../osd_colors.js';
import {ALL, LANGUAGES, forLanguages} from '../text.js';
import {Accum, capped, nextMute, nextPercent, percent, percentAt} from '../wheel.js';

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
        print(`FAILED ${name}: ${e.message}\n${e.stack}`);
    }
}

// The cases of src/osd_colors.rs.

test('colors of some backgrounds', () => {
    for (const [chosen, dark, want] of [
        [null, true, [0x202020, 0xffffff, 0xa0a0a0, 0x505050, 0x808080, 0x3b3b3b]],
        [null, false, [0xf7f7f7, 0x000000, 0x696969, 0xc2c2c2, 0x8d8d8d, 0xd9d9d9]],
        [0x000000, false, [0x000000, 0xffffff, 0x929292, 0x373737, 0x6e6e6e, 0x1f1f1f]],
        [0xffffff, true, [0xffffff, 0x000000, 0x6d6d6d, 0xc8c8c8, 0x919191, 0xe0e0e0]],
        [0x0000ff, true, [0x0000ff, 0xffffff, 0xb5b5ff, 0x3737ff, 0x6e6eff, 0x1f1fff]],
        [0x787878, true, [0x787878, 0x000000, 0x090909, 0x5e5e5e, 0x444444, 0x6a6a6a]],
    ]) {
        const c = colors(dark, chosen);
        eq([c.back, c.text, c.textMuted, c.empty, c.muted, c.edge], want, `${chosen}`);
    }
});

test('a background is a color or none', () => {
    for (const [text, want] of [
        ['000000', 0], ['ffFFff', 0xffffff], ['#1E293B', 0x1e293b], ['', null],
        ['12345', null], ['1234567', null], ['+12345', null], ['12345g', null],
    ])
        eq(parseColor(text), want, text);
});

// The cases of src/wheel.rs.

test('whole notches', () => {
    const a = new Accum();
    eq(a.feed(120), 1);
    eq(a.feed(-240), -2);
    eq(a.feed(360), 3);
});

test('partial deltas add up', () => {
    const a = new Accum();
    eq([40, 40, 40, 100, 100].map(d => a.feed(d)), [0, 0, 1, 0, 1]);
});

test('fractions add up', () => {
    const a = new Accum();
    const third = 0.1 * 120;
    let up = 0;
    for (let i = 0; i < 1000; i++)
        up += a.feed(third);
    eq(up, 100);
    let down = 0;
    for (let i = 0; i < 30; i++)
        down += a.feed(-120 / 3);
    eq(down, -10);
    eq(a.feed(-0), 0);
});

test('reversing drops the rest', () => {
    const a = new Accum();
    eq([100, -60, -60].map(d => a.feed(d)), [0, 0, -1]);
});

test('reset drops the rest', () => {
    const a = new Accum();
    a.feed(100);
    a.reset();
    eq(a.feed(100), 0);
});

test('levels', () => {
    eq(nextPercent(percent(0.50), 1, 2), 52);
    eq(nextPercent(percent(0.50), -3, 2), 44);
    eq(nextPercent(percent(0.99), 1, 2), 100);
    eq(nextPercent(percent(0.01), -1, 2), 0);
    // A level set elsewhere between percents rounds first.
    eq(nextPercent(percent(0.4249), 1, 5), 47);
    // Amplified by GNOME.
    eq(nextPercent(percent(1.3), 1, 2), 130);
    eq(nextPercent(percent(1.3), -1, 2), 128);
});

test('no drift', () => {
    let l = 0;
    for (let i = 0; i < 50; i++)
        l = nextPercent(percent(l / 100), 1, 2);
    eq(l, 100);
    for (let i = 0; i < 25; i++)
        l = nextPercent(percent(l / 100), -1, 2);
    eq(l, 50);
});

test('highest volume', () => {
    eq(capped(48, 53, 50), 50);
    eq(capped(50, 52, 50), 50);
    eq(capped(48, 50, 50), 50);
    // Already above it.
    eq(capped(70, 72, 50), 70);
    eq(capped(70, 68, 50), 68);
    eq(capped(70, 0, 50), 0);
    eq(capped(20, 100, 100), 100);
});

test('slider positions', () => {
    eq(percentAt(46, 46, 170), 0);
    eq(percentAt(108, 46, 170), 50);
    eq(percentAt(170, 46, 170), 100);
    // Dragged past the ends, also off the window.
    eq(percentAt(-500, 46, 170), 0);
    eq(percentAt(5000, 46, 170), 100);
    eq(percentAt(10, 10, 10), 0);
    // A vertical bar, its places negated.
    eq(percentAt(-170, -170, -46), 0);
    eq(percentAt(-46, -170, -46), 100);
});

test('mute at zero', () => {
    const off = {on: false, byZero: false};
    const user = {on: true, byZero: false};
    const zero = {on: true, byZero: true};
    for (const keep of [true, false]) {
        eq(nextMute(off, 2, 0, false, keep), zero);
        eq(nextMute(zero, 0, 0, false, keep), zero);
        eq(nextMute(zero, 0, 2, true, keep), off);
        eq(nextMute(off, 4, 2, false, keep), off);
        eq(nextMute(off, 2, 4, true, keep), off);
        // Muted by the user before it reached 0.
        eq(nextMute(user, 2, 0, false, keep), user);
    }
    eq(nextMute(user, 0, 2, true, true), user);
    eq(nextMute(user, 0, 2, true, false), off);
    eq(nextMute(user, 100, 100, true, false), off);
    // Raised elsewhere while muted: from then on the user's mute.
    eq(nextMute(zero, 30, 32, true, true), user);
});

test('keys for the wheel', () => {
    for (let bits = 1; bits < 128; bits++) {
        if (bits & ~KEYS)
            continue;
        eq(parse(keysText(bits)), bits);
    }
    eq(parse('Ctrl+Alt'), 12);
    eq(keysText(12), 'Ctrl+Alt');
    eq(keysText(64 | 1), 'Shift+Win');
    // Num Lock and Caps Lock are none of them.
    eq(keysText(12 | 2 | 16), 'Ctrl+Alt');
    for (const text of ['', '?', '+', 'Ctrl+', 'Up', 'Ctrl+Up', 'Ctrl+Ctrl', 'ctrl'])
        eq(parse(text), 0, text);
    eq(keysText(0), '');
});

test('languages', () => {
    eq(forLanguages(['ko_KR.UTF-8', 'ko_KR', 'ko', 'C']).settings, ALL.KO.settings);
    eq(forLanguages(['ja_JP.UTF-8', 'ja', 'C']).settings, ALL.JA.settings);
    eq(forLanguages(['zh_CN', 'zh', 'C']).settings, ALL.ZH_CN.settings);
    for (const name of ['zh_TW.UTF-8', 'zh_HK', 'zh_MO', 'zh-Hant'])
        eq(forLanguages([name, 'zh', 'C']).settings, ALL.ZH_TW.settings, name);
    eq(forLanguages(['zh_SG', 'zh', 'C']).settings, ALL.ZH_CN.settings);
    eq(forLanguages(['en_US.UTF-8', 'en', 'C']).settings, ALL.EN.settings);
    eq(forLanguages(['de_AT.UTF-8', 'de', 'C']).settings, ALL.DE.settings);
    eq(forLanguages(['fr_FR', 'fr', 'C']).settings, ALL.FR.settings);
    eq(forLanguages(['es_MX', 'es', 'C']).settings, ALL.ES.settings);
    eq(forLanguages(['it_IT', 'it', 'C']).settings, ALL.EN.settings);
    eq(forLanguages([]).settings, ALL.EN.settings);
});

test('the languages are those of src/lang.rs and of the settings', () => {
    const [file] = GLib.filename_from_uri(import.meta.url);
    const root = GLib.build_filenamev([GLib.path_get_dirname(file), '..', '..']);
    const read = path => new TextDecoder().decode(
        GLib.file_get_contents(GLib.build_filenamev([root, path]))[1]);
    const names = Object.entries(LANGUAGES).map(([code, {name}]) => [code, name]);
    const rust = [...read('src/lang.rs').matchAll(/Self::\w+ => "(.*?)",/g)].map(m => m[1]);
    eq(names.map(([code]) => code).concat(names.map(([, name]) => name)), rust);
    const schema = read('gnome/schemas/org.gnome.shell.extensions.volumemouse.gschema.xml');
    const block = schema.split('volumemouse.language">')[1].split('</enum>')[0];
    eq([...block.matchAll(/nick="(.*?)"/g)].map(m => m[1]),
        ['system', ...names.map(([code]) => code)]);
});

test('the words are those of src/text.rs', () => {
    const [file] = GLib.filename_from_uri(import.meta.url);
    const path = GLib.build_filenamev([GLib.path_get_dirname(file), '..', '..', 'src', 'text.rs']);
    const source = new TextDecoder().decode(GLib.file_get_contents(path)[1]);
    for (const [lang, words] of Object.entries(ALL)) {
        const block = source.split(`const ${lang}: Text = Text {`)[1].split('\n};')[0];
        // Of the words that differ by OS, those after the last `else`.
        const rust = Object.fromEntries([...block.matchAll(/^ {4}(\w+): (?:.* else \{ )?"(.*?)"(?: \})?,$/gm)].map(
            ([, name, word]) => [name.replace(/_(.)/g, (_, c) => c.toUpperCase()), word]));
        for (const [name, word] of Object.entries(words)) {
            if (name === 'placeTopBar' || name === 'osdTheme')
                eq(word !== '', true, `${lang}.${name}`);
            else if (name === 'updateTo')
                eq(word.split('{}').length, 2, `${lang}.${name}`);
            else
                eq(word, rust[name], `${lang}.${name}`);
        }
    }
});

if (failed)
    System.exit(1);
