// The default output device's volume, the microphone's mute and the list of
// output devices through GNOME's own mixer library.

import GLib from 'gi://GLib';
import Gvc from 'gi://Gvc';

import {capped, nextMute, nextPercent, percent} from './wheel.js';

/**
 * How long to wait for a request to be reported, in milliseconds. By then
 * the sound server has carried it out or dropped it.
 */
const WAIT = 1000;

/**
 * How long a device may still report older volumes, in milliseconds, after
 * the sound server has answered the last request.
 */
const LATE = 50;

/**
 * The volume or the mute of a device. PipeWire drops a request for what it
 * still has, also when it is about to carry out others. So a value it may
 * still have is asked for only once all is reported. All others are asked
 * for at once.
 */
class Value {
    /** What was set last, by us or by someone else. */
    wanted;
    /** What the server had last as far as known, then the requests not reported yet. */
    #sent;
    /** The last report. */
    #shown;
    /** Whether anything was reported since the last request. */
    #reportedSince = false;
    /** Runs while a request is not reported yet, 0 for none. */
    #timer = 0;
    #slack;
    #send;
    #isAnswered;
    #onSettled;

    /**
     * `send` asks the sound server for a value. A report up to `slack` off
     * is still that value: some devices round. `isAnswered` tells whether
     * the server has answered the last request, false when that cannot be
     * known. `onSettled` is called when nothing is left to ask for or to be
     * reported.
     */
    constructor(now, {slack, send, isAnswered, onSettled}) {
        this.wanted = this.#shown = now;
        this.#sent = [now];
        this.#slack = slack;
        this.#send = send;
        this.#isAnswered = isAnswered;
        this.#onSettled = onSettled;
    }

    get settled() {
        return this.#sent.length === 1 && this.wanted === this.#sent[0];
    }

    want(value) {
        this.wanted = value;
        if (this.#sent.includes(value))
            return;
        this.#sent.push(value);
        this.#reportedSince = false;
        this.#waitFor(WAIT);
        this.#send(value);
    }

    /** Takes in what the sound server reports. Returns whether someone else set it. */
    reported(value) {
        const same = value === this.#shown;
        this.#shown = value;
        this.#reportedSince = true;
        let own = this.#sent.find(v => v === value);
        if (this.#sent.length > 1)
            own ??= this.#sent.find(v => this.#near(v, value));
        else if (same)
            own ??= this.#sent[0];
        if (own === undefined)
            this.#set(value);
        else
            this.#reached(own);
        // All is carried out, so soon this is someone else's volume. When
        // nothing changed, the device may just not have volumes that close.
        if (this.#sent.length > 1 && !same && this.#isAnswered())
            this.#waitFor(LATE);
        return own === undefined;
    }

    /** Stops waiting for reports. */
    stop() {
        if (this.#timer)
            GLib.Source.remove(this.#timer);
        this.#timer = 0;
    }

    #waitFor(ms) {
        this.stop();
        this.#timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
            this.#timer = 0;
            const last = this.#sent.at(-1);
            // Reported, but not as asked: refused, or changed by someone else.
            if (this.#reportedSince && !this.#near(this.#shown, last) &&
                (this.wanted === last || this.#isAnswered()))
                this.#set(this.#shown);
            else
                this.#reached(last);
            return GLib.SOURCE_REMOVE;
        });
    }

    #near(a, b) {
        return Math.abs(a - b) <= this.#slack;
    }

    #set(value) {
        this.wanted = value;
        this.#sent = [value];
        this.#reached(value);
    }

    /** The server got as far as `value`, one of #sent. */
    #reached(value) {
        this.#sent.splice(0, this.#sent.indexOf(value));
        if (this.#sent.length > 1)
            return;
        this.stop();
        this.want(this.wanted);
        if (this.settled)
            this.#onSettled();
    }
}

/** A device's volume in percent and its mute. */
class Level {
    #stream;
    #norm;
    #volume;
    #muted;
    #mutedByZero;

    /** `mutedByZero` has the names of the devices that reaching 0 muted. */
    constructor(stream, norm, mutedByZero, onSettled) {
        this.#stream = stream;
        this.#norm = norm;
        this.#mutedByZero = mutedByZero;
        this.#volume = new Value(this.#percent, {
            slack: 1,
            send: to => {
                stream.volume = Math.round(to * norm / 100);
                stream.push_volume();
            },
            isAnswered: () => !stream.is_running(),
            onSettled,
        });
        this.#muted = new Value(stream.is_muted, {
            slack: 0,
            send: to => stream.change_is_muted(to),
            isAnswered: () => false,
            onSettled,
        });
    }

    get now() {
        return {percent: this.#volume.wanted, muted: this.#muted.wanted};
    }

    get settled() {
        return this.#volume.settled && this.#muted.settled;
    }

    /** Whether reaching 0 muted it rather than the user. */
    get mutedByZero() {
        return this.#mutedByZero.has(this.#stream.name);
    }

    set mutedByZero(byZero) {
        if (byZero)
            this.#mutedByZero.add(this.#stream.name);
        else
            this.#mutedByZero.delete(this.#stream.name);
    }

    set({percent: to, muted}) {
        // Muting first and unmuting last keeps a muted change silent.
        if (muted)
            this.#muted.want(true);
        this.#volume.want(to);
        if (!muted)
            this.#muted.want(false);
    }

    /** To be called when the sound server reported the stream. */
    reported() {
        this.#volume.reported(this.#percent);
        if (this.#muted.reported(this.#stream.is_muted))
            this.mutedByZero = false;
    }

    stop() {
        this.#volume.stop();
        this.#muted.stop();
    }

    get #percent() {
        return percent(this.#stream.volume / this.#norm);
    }
}

export class Audio {
    #settings;
    #control;
    /** Output devices by id, in the order they were added. */
    #outputs = new Map();
    #active = null;
    /** Levels by stream id, of the devices changed so far. */
    #levels = new Map();
    #mutedByZero;
    #closing = false;
    #onOutputs;

    /**
     * `mutedByZero` is the set to keep the names of the devices in that
     * reaching 0 muted. A device keeps its name when it is plugged in again.
     * `onOutputs` is called when the output devices or the active one change.
     */
    constructor(settings, mutedByZero, onOutputs) {
        this.#settings = settings;
        this.#mutedByZero = mutedByZero;
        this.#onOutputs = onOutputs;
        this.#control = new Gvc.MixerControl({name: 'volumemouse'});
        this.#control.connectObject(
            'output-added', (_c, id) => {
                const device = this.#control.lookup_output_id(id);
                if (!device)
                    return;
                const {description, origin} = device;
                this.#outputs.set(id, origin ? `${description} - ${origin}` : description);
                this.#onOutputs();
            },
            'output-removed', (_c, id) => {
                this.#outputs.delete(id);
                this.#onOutputs();
            },
            'active-output-update', (_c, id) => {
                this.#active = id;
                this.#onOutputs();
            },
            'stream-changed', (_c, id) => this.#levels.get(id)?.reported(),
            'stream-removed', (_c, id) => {
                this.#levels.get(id)?.stop();
                this.#levels.delete(id);
                this.#closeIfDone();
            }, this);
        this.#control.open();
    }

    /**
     * Closing drops requests on their way, and an unmute may still wait for
     * its mute to be reported. So this closes at once only when all is
     * reported, and else as soon as it is or the wait for it is over.
     */
    destroy() {
        this.#onOutputs = () => {};
        this.#closing = true;
        this.#closeIfDone();
    }

    #closeIfDone() {
        if (!this.#closing || !this.#control || [...this.#levels.values()].some(l => !l.settled))
            return;
        this.#control.disconnectObject(this);
        this.#control.close();
        this.#control = null;
    }

    /** The output devices as {id, name, active}. */
    get outputs() {
        return [...this.#outputs].map(([id, name]) => ({id, name, active: id === this.#active}));
    }

    setOutput(id) {
        const device = this.#control.lookup_output_id(id);
        if (device)
            this.#control.change_output(device);
    }

    /** Switches to the output device after the active one. Returns its name, null without any. */
    nextOutput() {
        const ids = [...this.#outputs.keys()];
        if (ids.length === 0)
            return null;
        const next = ids[(ids.indexOf(this.#active) + 1) % ids.length];
        if (next !== this.#active)
            this.setOutput(next);
        return this.#outputs.get(next);
    }

    /**
     * Moves the volume `notches` steps, up when positive. Like all below,
     * returns the new level as {percent, muted}, null without a device.
     */
    step(notches) {
        return this.#change(
            now => nextPercent(now, notches, this.#settings.get_uint('step')), notches > 0);
    }

    /** Sets the volume to `to` percent. */
    set(to) {
        return this.#change(() => to);
    }

    /** Mutes, or unmutes when muted. */
    toggleMute() {
        const level = this.#level(this.#control.get_default_sink());
        if (!level)
            return null;
        level.mutedByZero = false;
        level.set({...level.now, muted: !level.now.muted});
        return level.now;
    }

    /** Mutes or unmutes the microphone. Returns its new mute, null without one. */
    toggleMicMute() {
        const level = this.#level(this.#control.get_default_source());
        if (!level)
            return null;
        level.set({...level.now, muted: !level.now.muted});
        return level.now.muted;
    }

    /** The level of `stream`, null without one. */
    #level(stream) {
        if (!stream)
            return null;
        let level = this.#levels.get(stream.id);
        if (!level) {
            level = new Level(stream, this.#control.get_vol_max_norm(), this.#mutedByZero,
                () => this.#closeIfDone());
            this.#levels.set(stream.id, level);
        }
        return level;
    }

    #change(target, up = null) {
        const level = this.#level(this.#control.get_default_sink());
        if (!level)
            return null;
        const {now} = level;
        const wanted = target(now.percent);
        const to = capped(now.percent, wanted, this.#settings.get_uint('max-volume'));
        const mute = nextMute({on: now.muted, byZero: level.mutedByZero},
            now.percent, to, up ?? wanted > now.percent, this.#settings.get_boolean('keep-mute'));
        level.mutedByZero = mute.byZero;
        level.set({percent: to, muted: mute.on});
        return level.now;
    }
}
