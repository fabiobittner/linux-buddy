// Notices that something which takes long has finished, such as a command in a terminal. Often only a new line
// appears then, so this looks for small changes in the whole window, and for the end of a longer pause.
import GLib from 'gi://GLib';

import {picture, shrink} from './scroll.js';

const CHECK_MS = 500;
const WHOLE = {left: 0, top: 0, width: 1, height: 1};
// About the width of a letter.
const CELL_PIXELS = 12;
// Steps of brightness, out of 255.
const MIN_DIFFERENCE = 12;
// A blinking text cursor changes fewer cells than this.
const MIN_CELLS = 9;

const now = () => GLib.get_monotonic_time() / 1000;

export class FinishWatch {
    constructor(onFinished) {
        this._onFinished = onFinished;
        this._timer = 0;
    }

    /** Reports once when this window looks different from `before` and has then stood still for `pause`
     * milliseconds while it is in front. After `patience` milliseconds, it reports in any case. */
    start(window, before, pause, patience) {
        this.stop();
        const startTime = now();
        this._window = window;
        this._before = before ?? null;
        this._last = null;
        this._hasChanged = false;
        this._isDirty = true;
        window?.get_compositor_private()?.connectObject('damaged', () => {
            this._isDirty = true;
        }, this);
        window?.connectObject('unmanaging', () => {
            // A window that is gone has finished, too.
            this._leaveWindow();
            this._hasChanged = true;
            this._stillTime = now();
        }, this);
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, CHECK_MS, () => {
            const isInFront = !this._window || global.display.focus_window === this._window;
            const isFinished = this._hasChanged && !this._isDirty && isInFront && now() - this._stillTime >= pause;
            if (isFinished || now() - startTime >= patience) {
                this._timer = 0;
                this.stop();
                this._onFinished();
                return GLib.SOURCE_REMOVE;
            }
            if (this._isDirty && !this._isBusy && this._window)
                this._look(this._window, this._timer).catch(logError);
            return GLib.SOURCE_CONTINUE;
        });
    }

    stop() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
        this._leaveWindow();
        this._before = null;
        this._last = null;
    }

    _leaveWindow() {
        this._window?.get_compositor_private()?.disconnectObject(this);
        this._window?.disconnectObject(this);
        this._window = null;
    }

    async _look(window, timer) {
        const content = picture(window);
        if (!content)
            return;
        this._isBusy = true;
        this._isDirty = false;
        try {
            const width = CELL_PIXELS * global.display.get_monitor_scale(window.get_monitor());
            const cells = await shrink(content, WHOLE, width);
            if (this._timer === timer && this._before && !this._before.length)
                this._before = await shrink(this._before, WHOLE, width);
            if (this._timer !== timer)
                return;
            this._hasChanged = !this._before || differs(this._before, cells);
            if (!this._last || differs(this._last, cells)) {
                this._last = cells;
                this._stillTime = now();
            }
        } finally {
            this._isBusy = false;
        }
    }
}

/** Whether more has changed than a blinking text cursor. */
function differs(before, after) {
    if (before.length !== after.length)
        return true;
    return before.filter((value, i) => Math.abs(value - after[i]) >= MIN_DIFFERENCE).length >= MIN_CELLS;
}
