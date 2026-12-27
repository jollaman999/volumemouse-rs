// When to look for a new version, and what to do with one. Nothing is
// downloaded or installed here.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

/** The choices of hours between two looks. */
export const HOURS = [1, 6, 12, 24, 168];

const HOUR = 3600;

/**
 * Seconds from a look that failed to the next. Twice as long after each
 * further one, up to an hour.
 */
const RETRY = 900;

/**
 * Seconds before any look: the network may not be there yet when the user
 * has just signed in or woken the computer.
 */
const QUIET = 30;

const unixNow = () => Math.floor(GLib.get_real_time() / 1e6);

/** `v1.2.3` or `1.2.3` as numbers, or null. */
function numbers(version) {
    const found = /^v?(\d+)\.(\d+)\.(\d+)$/.exec(version);
    return found && found.slice(1).map(Number);
}

/** Whether the version `a` is newer than `b`. */
export function newer(a, b) {
    const [x, y] = [numbers(a), numbers(b)];
    if (!x || !y)
        return false;
    const i = x.findIndex((n, at) => n !== y[at]);
    return i >= 0 && x[i] > y[i];
}

/** The version in what GitHub says of a release, without the `v`. */
export function releaseVersion(json) {
    const tag = JSON.parse(json)?.tag_name;
    if (typeof tag !== 'string' || !numbers(tag))
        throw new Error('no version in the latest release');
    return tag.replace(/^v/, '');
}

/**
 * Seconds until the next look, `last` being the time of the last one or 0.
 * After GNOME's start it is due once the last is an hour ago.
 */
export function untilNext(now, last, hours, starting) {
    const ago = now - last;
    // Also when the clock was set back.
    if (last <= 0 || ago < 0)
        return 0;
    return Math.max(0, (starting ? HOUR : hours * HOUR) - ago);
}

/** The new version already known of, or null. */
function known(settings, version) {
    const told = settings.get_string('update-told');
    return newer(told, version) ? told : null;
}

/** Keeps what a look at `now` found: `latest`, or nothing newer. */
function keep(settings, version, latest, now) {
    const told = newer(latest, version) ? latest : '';
    if (told !== settings.get_string('update-told'))
        settings.set_string('update-told', told);
    settings.set_int64('update-looked', now);
}

/** Looks for a new version from time to time, until destroyed. */
export class Updates {
    /**
     * `ask` gives a promise of the latest version. `offer` gets the new
     * version or null, `tell` is for one the user has not heard of.
     */
    constructor(settings, version, starting, ask, offer, tell) {
        this._settings = settings;
        this._version = version;
        this._ask = ask;
        this._tell = tell;
        this._starting = starting;
        this._tried = 0;
        this._failed = 0;
        this._timer = 0;
        this._asking = null;

        offer(known(settings, version));
        settings.connectObject(
            // The settings window looks too.
            'changed::update-told', () => offer(known(settings, version)),
            'changed::update-looked', () => {
                this._starting = false;
                this._failed = 0;
                this._plan();
            },
            'changed::update-check', () => this._plan(),
            'changed::update-hours', () => this._plan(), this);
        this._plan();
    }

    destroy() {
        this._settings.disconnectObject(this);
        this._stop();
    }

    _stop() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
        if (this._asking) {
            this._asking.cancel();
            this._asking = null;
            this._tried = 0;
        }
    }

    /** Seconds until the next look. */
    _wait() {
        const now = unixNow();
        // Not when the clock was set back since.
        if (this._failed && now >= this._tried) {
            const gap = Math.min(RETRY * 2 ** (this._failed - 1), HOUR);
            return Math.max(0, gap - (now - this._tried));
        }
        const looked = this._settings.get_int64('update-looked');
        const last = looked > now ? this._tried : Math.max(looked, this._tried);
        return untilNext(now, last, this._settings.get_uint('update-hours'), this._starting);
    }

    _plan() {
        if (!this._settings.get_boolean('update-check')) {
            this._stop();
            return;
        }
        if (this._asking)
            return;
        this._stop();
        // No longer than an hour: the timer stands still while the computer
        // sleeps.
        const seconds = Math.min(Math.max(this._wait(), QUIET), HOUR);
        this._timer = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, seconds, () => {
            this._timer = 0;
            if (this._wait() === 0)
                this._look();
            else
                this._plan();
            return GLib.SOURCE_REMOVE;
        });
    }

    async _look() {
        const now = unixNow();
        const asking = new Gio.Cancellable();
        this._asking = asking;
        this._tried = now;
        let latest = null;
        try {
            latest = await this._ask(asking);
        } catch (e) {
            if (!asking.is_cancelled())
                console.debug(`volumemouse: looking for a new version: ${e.message}`);
        }
        if (asking.is_cancelled())
            return;
        this._starting = false;
        this._failed = latest === null ? this._failed + 1 : 0;
        if (latest !== null) {
            const before = known(this._settings, this._version);
            keep(this._settings, this._version, latest, now);
            const found = known(this._settings, this._version);
            if (found !== null && found !== before)
                this._tell();
        }
        this._asking = null;
        this._plan();
    }
}

/** A look the user asks for in the settings window. */
export class Check {
    /**
     * `ask` is as for Updates. `show` gets 'idle', 'checking', 'failed',
     * 'latest' or 'new', and the new version with the last.
     */
    constructor(settings, version, ask, show) {
        this._settings = settings;
        this._version = version;
        this._ask = ask;
        this._show = show;
        this._asking = null;
        this._showKnown('idle');
    }

    destroy() {
        this._asking?.cancel();
    }

    _showKnown(otherwise) {
        const version = known(this._settings, this._version);
        this._show(version === null ? otherwise : 'new', version);
    }

    async look() {
        if (this._asking)
            return;
        const asking = new Gio.Cancellable();
        this._asking = asking;
        this._show('checking', null);
        let latest = null;
        try {
            latest = await this._ask(asking);
        } catch (e) {
            if (!asking.is_cancelled())
                console.debug(`volumemouse: looking for a new version: ${e.message}`);
        }
        if (asking.is_cancelled())
            return;
        this._asking = null;
        if (latest === null) {
            this._show('failed', null);
            return;
        }
        keep(this._settings, this._version, latest, unixNow());
        this._showKnown('latest');
    }
}
