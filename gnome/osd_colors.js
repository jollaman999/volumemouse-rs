// The volume window's colors other than the bar's, made from its background.
// Pure arithmetic with the rules of src/osd_colors.rs, tested without GNOME
// Shell.

/** The backgrounds of the themes, 0xRRGGBB. */
const DARK = 0x202020;
const LIGHT = 0xf7f7f7;

/** How far each goes from the background to the text, in thousandths. */
const TEXT_MUTED = 574;
const EMPTY = 215;
const MUTED = 430;
const EDGE = 120;

/** The least contrast text can be read at, by WCAG 2. */
const READABLE = 4.5;

/** Red, green and blue of 0xRRGGBB, each 0 to 255. */
export const parts = rgb => [rgb >> 16 & 0xff, rgb >> 8 & 0xff, rgb & 0xff];

const whole = ([r, g, b]) => r * 0x10000 + g * 0x100 + b;

/** The color `part` thousandths of the way from `a` to `b`. */
function between(a, b, part) {
    const to = parts(b);
    return whole(parts(a).map(
        (from, i) => Math.floor((from * (1000 - part) + to[i] * part + 500) / 1000)));
}

function luminance(rgb) {
    const [r, g, b] = parts(rgb).map(v => {
        const c = v / 255;
        return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** The contrast of two colors by WCAG 2, 1 to 21. */
function contrast(a, b) {
    const [x, y] = [luminance(a), luminance(b)];
    return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

/**
 * Each color as 0xRRGGBB, for a dark or a light theme, or for the background
 * `chosen` in place of the theme's, null for none.
 */
export function colors(dark, chosen) {
    const back = chosen ?? (dark ? DARK : LIGHT);
    // Where white cannot be read, black can: their contrasts with one color
    // multiply to 21.
    const text = contrast(0xffffff, back) >= READABLE ? 0xffffff : 0;
    let part = TEXT_MUTED;
    while (part < 1000 && contrast(between(back, text, part), back) < READABLE)
        part++;
    return {
        back,
        text,
        textMuted: between(back, text, part),
        empty: between(back, text, EMPTY),
        muted: between(back, text, MUTED),
        edge: between(back, text, EDGE),
    };
}

/** A color as #RRGGBB, as styles and Gdk take it. */
export const hex = rgb => `#${rgb.toString(16).padStart(6, '0')}`;

/** Reads RRGGBB, also with a # before it. Null for anything else. */
export function parseColor(text) {
    const digits = /^#?([0-9a-f]{6})$/i.exec(text.trim());
    return digits && parseInt(digits[1], 16);
}
