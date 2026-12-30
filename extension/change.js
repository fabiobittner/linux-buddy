// Notices when a window shows something new, such as a page that has loaded, and when it stands still again.
import GLib from 'gi://GLib';

import {changedShare, picture, shrink} from './scroll.js';

const CHECK_MS = 100;
// A window that isn't drawn again for this long is done. A blinking text cursor takes longer.
const QUIET_MS = 400;
// A page may take a moment to start loading. Until then, everything looks as before.
const MIN_UNCHANGED_MS = 1000;
// Something else moves in the window, such as a video. A page that loads slowly is looked at again.
const MAX_UNCHANGED_MS = 4000;
// Two pictures this far apart are compared.
const STILL_MS = 300;
// Shares of what is not background.
const MIN_CHANGED = 0.4;
const MAX_MOVING = 0.05;
// Steps of brightness, out of 255. An empty page is not worth a look yet.
const MIN_CONTRAST = 12;
// The app gives up earlier.
const MAX_WATCH_MS = 12_000;

const now = () => GLib.get_monotonic_time() / 1000;

export class ChangeWatch {
    constructor() {
        this._timer = 0;
    }

    /** Compares the window in front with what it showed when Claude got the last picture. */
    start(before) {
        this.stop();
        this._before = new Map([...before].map(([window, content]) => [window, {content, title: window.title}]));
        this._startTime = now();
        this._window = null;
        this._hasChanged = false;
        this._isStill = false;
        this._look();
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, CHECK_MS, () => {
            this._look();
            if (!this.hasChanged && now() - this._startTime < MAX_WATCH_MS)
                return GLib.SOURCE_CONTINUE;
            this._timer = 0;
            this.stop();
            return GLib.SOURCE_REMOVE;
        });
    }

    stop() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
        this._leaveWindow();
        this._before = null;
    }

    /** Whether the window shows something new and stands still. */
    get hasChanged() {
        return this._hasChanged && (this._isQuiet || this._isStill);
    }

    /** Whether it is time to look, also if nothing has changed. */
    get isSettled() {
        if (!this._timer || !this._window || this.hasChanged)
            return true;
        const age = now() - this._startTime;
        return !this._hasChanged && (age > MAX_UNCHANGED_MS || age > MIN_UNCHANGED_MS && this._isQuiet);
    }

    get _isQuiet() {
        return now() - this._damageTime > QUIET_MS;
    }

    _leaveWindow() {
        this._window?.get_compositor_private()?.disconnectObject(this);
        this._window?.disconnectObject(this);
        this._window = null;
    }

    _enterWindow(window) {
        this._leaveWindow();
        this._window = window;
        this._damageTime = now();
        this._last = null;
        this._isStill = false;
        const before = this._before.get(window);
        // Another window has come to the front.
        this._hasChanged ||= !before || before.title !== window.title;
        window.get_compositor_private()?.connectObject('damaged', () => {
            this._damageTime = now();
        }, this);
        window.connectObject('notify::title', () => {
            this._hasChanged = true;
            this._isStill = false;
            this._last = null;
        }, 'unmanaging', () => this._leaveWindow(), this);
    }

    _look() {
        const window = global.display.focus_window;
        if (window && window !== this._window)
            this._enterWindow(window);
        if (this._window && !this._isBusy && (!this._last || now() - this._last.time >= STILL_MS))
            this._compare(this._timer, this._window).catch(logError);
    }

    async _compare(timer, window) {
        const content = picture(window);
        if (!content)
            return;
        this._isBusy = true;
        try {
            const time = now();
            const last = this._last;
            const cells = await shrink(content);
            const before = this._before?.get(window);
            if (before)
                before.cells ??= await shrink(before.content);
            // Meanwhile the watch may have ended, or another window or page has come.
            if (this._window !== window || timer && this._timer !== timer || last !== this._last)
                return;
            this._last = {time, cells};
            // A window of another size has everything in another place.
            const share = other => other.length === cells.length ? changedShare(other, cells, cells) : 1;
            const isNew = !before || share(before.cells) >= MIN_CHANGED;
            this._hasChanged ||= isNew;
            const isEmpty = Math.max(...cells) - Math.min(...cells) < MIN_CONTRAST;
            // Browsers show the old page for a while when the title is already the new one.
            this._isStill = isNew && !isEmpty && last !== null && share(last.cells) <= MAX_MOVING;
        } finally {
            this._isBusy = false;
        }
    }
}
