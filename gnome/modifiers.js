// The keys held for the wheel to change the volume anywhere, as text such as
// "Ctrl+Alt" with the rules of src/hotkey.rs. Tested without GNOME Shell.

export const WIN = 1 << 6;

/** The keys by name with their bits in the state GNOME Shell tells of. */
const KEYS = [['Ctrl', 1 << 2], ['Alt', 1 << 3], ['Shift', 1 << 0], ['Win', WIN]];

/**
 * Set by the settings window while it waits for the wheel with Win held. GNOME
 * gives no window that turn, so the extension puts the keys in its place.
 */
export const ASKED = '?';

export const ALL = KEYS.reduce((all, [, bit]) => all | bit, 0);

/** The bits of the keys in `text`, 0 for none and for any other text. */
export function parse(text) {
    let all = 0;
    for (const name of text.split('+')) {
        const [, bit] = KEYS.find(([n]) => n === name) ?? [];
        if (!bit || all & bit)
            return 0;
        all |= bit;
    }
    return all;
}

/** The text of these keys, '' for none. */
export function print(bits) {
    return KEYS.filter(([, bit]) => bits & bit).map(([name]) => name).join('+');
}
