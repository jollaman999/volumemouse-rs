// Turning wheel deltas and slider positions into volume levels. Pure
// arithmetic with the rules of src/wheel.rs, tested without GNOME Shell.

/** One notch of a standard mouse wheel. */
export const NOTCH = 120;

/** Less than any real delta, more than the rounding of a sum of fractions. */
const EPSILON = 1e-6;

/**
 * Adds up wheel deltas until they make whole notches. Touchpads and
 * high-resolution wheels send deltas smaller than NOTCH, also fractions;
 * they count once they add up.
 */
export class Accum {
    #rest = 0;

    /**
     * Adds `delta` and returns the whole notches it completes, positive for
     * up. Turning the other way drops what was left of the old way.
     */
    feed(delta) {
        if (delta === 0)
            return 0;
        if (this.#rest !== 0 && (this.#rest > 0) !== (delta > 0))
            this.#rest = 0;
        this.#rest += delta;
        const notches = Math.trunc((this.#rest + Math.sign(delta) * EPSILON) / NOTCH);
        if (notches === 0)
            return 0;
        this.#rest -= notches * NOTCH;
        if (Math.abs(this.#rest) < 2 * EPSILON)
            this.#rest = 0;
        return notches;
    }

    /** Forgets a partial notch, as when the cursor left the top bar. */
    reset() {
        this.#rest = 0;
    }
}

/** A level (1.0 is 100 %) as the whole percent shown to the user. */
export function percent(level) {
    return Math.round(Math.max(level, 0) * 100);
}

/**
 * The percent after `notches` steps of `step` from `now`. GNOME can go
 * above 100: from there it only goes down.
 */
export function nextPercent(now, notches, step) {
    return Math.min(Math.max(now + notches * step, 0), Math.max(now, 100));
}

/**
 * `to` kept to the highest percent this program raises the volume to. A
 * volume already above `max` is not raised further, and can be lowered.
 */
export function capped(now, to, max) {
    return to > now ? Math.max(now, Math.min(to, max)) : to;
}

/**
 * The mute after the volume went from percent `from` to `to`, raised when
 * `up`. `mute` is {on, byZero}: the mute, and whether reaching 0 put it on
 * rather than the user. Reaching 0 mutes, and going up from there takes
 * that mute off again. Going up takes the user's own mute off only without
 * `keep`.
 */
export function nextMute(mute, from, to, up, keep) {
    // Raised or unmuted elsewhere since: no longer the mute of reaching 0.
    const byZero = mute.byZero && mute.on && from === 0;
    if (up)
        return {on: mute.on && keep && !byZero, byZero: false};
    if (to === 0)
        return {on: true, byZero: byZero || !mute.on};
    return {on: mute.on, byZero};
}

/** The whole percent at `x` on a slider from `left` to `right`; 0 or 100 beyond its ends. */
export function percentAt(x, left, right) {
    if (right <= left)
        return 0;
    return Math.min(percent((x - left) / (right - left)), 100);
}
