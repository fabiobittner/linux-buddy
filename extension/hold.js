// Notices when the user lets go of the shortcut. GNOME reports it only if the last key comes up while
// the others are still down. Whoever lifts Ctrl a little earlier would be recorded on and on.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

export const MODIFIERS = Clutter.ModifierType.CONTROL_MASK | Clutter.ModifierType.SHIFT_MASK |
    Clutter.ModifierType.MOD1_MASK | Clutter.ModifierType.SUPER_MASK | Clutter.ModifierType.MOD4_MASK;
const CHECK_MS = 30;
// The app answers a key much faster. After this time, a press belongs to something else.
const FORGET_MS = 3000;

const heldModifiers = () => global.get_pointer()[2] & MODIFIERS;
const now = () => GLib.get_monotonic_time() / 1000;

export class Hold {
    constructor(onReleased) {
        this._onReleased = onReleased;
        this._keyboard = new Gio.Settings({schema_id: 'org.gnome.desktop.a11y.keyboard'});
        global.display.connectObject('accelerator-activated', () => this._press(), this);
        this.stop();
    }

    /** Whether the user surely still holds the keys. */
    get isHeld() {
        return this._timer > 0;
    }

    /** The app has started to listen. The keys may be up again already. */
    start() {
        if (this._modifiers === 0 || now() - this._pressTime > FORGET_MS && !this.isHeld)
            return;
        this._isListening = true;
        this._report();
    }

    /** The app has stopped to listen. A press that it has not answered yet stays. */
    end() {
        if (this._isListening)
            this.stop();
    }

    stop() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
        this._modifiers = 0;
        this._isListening = false;
    }

    destroy() {
        this.stop();
        global.display.disconnectObject(this);
        this._keyboard = null;
    }

    _press() {
        // With sticky keys, nobody holds Ctrl or Alt.
        if (this._isListening || this._keyboard.get_boolean('stickykeys-enable'))
            return;
        this.stop();
        this._modifiers = heldModifiers();
        this._pressTime = now();
        if (this._modifiers === 0)
            return;
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, CHECK_MS, () => {
            if ((heldModifiers() & this._modifiers) === this._modifiers)
                return GLib.SOURCE_CONTINUE;
            this._timer = 0;
            this._report();
            return GLib.SOURCE_REMOVE;
        });
    }

    _report() {
        if (this.isHeld || !this._isListening)
            return;
        this.stop();
        this._onReleased();
    }
}
