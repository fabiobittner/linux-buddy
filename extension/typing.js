// Notices that the user has pressed a key and then paused, in any app. It never learns which key: GNOME only
// says how long ago the last input was, and what doesn't come from the mouse counts as a key.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';

const CHECK_MS = 30;
// The times of an input and of the mouse movement that it caused differ a little.
const SAME_MS = 60;
const BUTTONS = Clutter.ModifierType.BUTTON1_MASK | Clutter.ModifierType.BUTTON2_MASK | Clutter.ModifierType.BUTTON3_MASK;

const now = () => GLib.get_monotonic_time() / 1000;
const inputTime = () => now() - global.backend.get_core_idle_monitor().get_idletime();
const buttons = () => global.get_pointer()[2] & BUTTONS;

export class TypeWatch {
    constructor(onTyped) {
        this._onTyped = onTyped;
        this._mouseTime = 0;
        this._timer = 0;
    }

    mouseMoved() {
        this._mouseTime = now();
    }

    /** Looks for keys from now on, but keeps to itself what it finds. */
    start() {
        this.stop();
        this._pause = null;
        this._keyTime = null;
        this._inputTime = inputTime();
        this._buttons = buttons();
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, CHECK_MS, () => this._look());
    }

    /** Reports once when no key was pressed for this many milliseconds after the last one. */
    report(pause) {
        if (!this._timer)
            this.start();
        this._pause = pause;
    }

    stop() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
    }

    _look() {
        const input = inputTime();
        const held = buttons();
        if (held !== this._buttons)
            this._mouseTime = now();
        this._buttons = held;
        if (input > this._inputTime + SAME_MS / 2) {
            this._inputTime = input;
            if (Math.abs(input - this._mouseTime) > SAME_MS)
                this._keyTime = input;
        }
        if (this._pause === null || this._keyTime === null || now() - this._keyTime < this._pause)
            return GLib.SOURCE_CONTINUE;
        this._timer = 0;
        this._onTyped();
        return GLib.SOURCE_REMOVE;
    }
}
