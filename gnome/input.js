// Reading the wheel from Clutter's events.

import Clutter from 'gi://Clutter';

import {NOTCH} from './wheel.js';

/** The vertical turn in a scroll event in units of NOTCH, positive for up. */
export function wheelDelta(event) {
    // A copy of a turn that also comes as an event of its own.
    if (event.get_flags() & Clutter.EventFlags.FLAG_POINTER_EMULATED)
        return 0;
    let dy = 0;
    switch (event.get_scroll_direction()) {
    case Clutter.ScrollDirection.UP:
        dy = -1;
        break;
    case Clutter.ScrollDirection.DOWN:
        dy = 1;
        break;
    case Clutter.ScrollDirection.SMOOTH:
        [, dy] = event.get_scroll_delta();
        break;
    }
    // Up is up, also with natural scrolling.
    if (event.get_scroll_flags() & Clutter.ScrollFlags.INVERTED)
        dy = -dy;
    return -dy * NOTCH;
}
