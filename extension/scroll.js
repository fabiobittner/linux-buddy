// Notices that the user has scrolled, in any app and by any means: wheel, touchpad, keys or scroll bar.
// GNOME doesn't tell extensions about scrolling in apps, so this compares what a window showed before with
// what it shows once the user pauses. The pictures never leave the graphics memory and this file.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Shell from 'gi://Shell';

const CHECK_MS = 100;
// People scroll in several goes. This long without the mouse or a key means that they have arrived.
const PAUSE_MS = 900;
// The page may still glide on, but a video in it never stops.
const STILL_MS = 300;
const MAX_GLIDE_MS = 1500;
// Two pictures this far apart show what moves by itself, such as a video.
const MOVING_MS = 400;
// The part of a window that is compared, as shares of its size. Side bars and tool bars often stay in place.
const PART = {left: 0.25, top: 0.15, width: 0.5, height: 0.8};
// The part is made this small, so that the cursor or a colored link hardly counts.
const COLUMNS = 80;
// Steps of brightness, out of 255.
const MIN_DIFFERENCE = 12;
const MIN_MOVEMENT = 3;
// Share of what is not background. A menu or a small advertisement changes less.
const MIN_CHANGED = 0.4;

const now = () => GLib.get_monotonic_time() / 1000;

export class ScrollWatch {
    constructor(onScrolled) {
        this._onScrolled = onScrolled;
        this._before = new Map();
        this._timer = 0;
    }

    /** What the windows showed when Claude got the last picture. */
    get before() {
        return this._before;
    }

    /** Keeps what the user sees now in the window in front and in the one under the mouse. */
    remember() {
        this._before.clear();
        for (const window of usedWindows()) {
            const content = picture(window);
            if (content)
                this._before.set(window, content);
        }
    }

    /** Reports once when one of these windows has scrolled, also if that was before this call. */
    start() {
        this.stop();
        this._isDirty = true;
        this._hasInput = true;
        this._middle = null;
        this._changeTime = 0;
        this._idleTime = 0;
        for (const window of this._before.keys()) {
            window.get_compositor_private()?.connectObject('damaged', () => {
                this._isDirty = true;
                this._changeTime = now();
            }, this);
        }
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, CHECK_MS, () => {
            this._look();
            return GLib.SOURCE_CONTINUE;
        });
    }

    stop() {
        if (this._timer)
            GLib.source_remove(this._timer);
        this._timer = 0;
        this._middle = null;
        for (const window of this._before.keys())
            window.get_compositor_private()?.disconnectObject(this);
    }

    forget() {
        this.stop();
        this._before.clear();
    }

    _look() {
        const idleTime = global.backend.get_core_idle_monitor().get_idletime();
        if (idleTime < this._idleTime) {
            this._hasInput = true;
            this._middle = null;
        }
        this._idleTime = idleTime;
        // Without the user, only something like a video has changed the window.
        if (!this._isDirty || !this._hasInput || idleTime < PAUSE_MS)
            return;
        if (now() - this._changeTime < STILL_MS) {
            if (idleTime < MAX_GLIDE_MS)
                return;
            this._middle ??= {time: now(), pictures: new Map([...this._before.keys()].map(w => [w, picture(w)]))};
            if (now() - this._middle.time < MOVING_MS)
                return;
        }
        const pictures = this._middle?.pictures;
        this._middle = null;
        this._isDirty = false;
        this._hasInput = false;
        this._compare(this._timer, pictures).catch(logError);
    }

    async _compare(timer, middle) {
        for (const [window, before] of [...this._before]) {
            const after = picture(window);
            if (!after)
                continue;
            const between = middle?.get(window) ?? after;
            const [old, recent, current] = await Promise.all([before, between, after].map(content => shrink(content)));
            // The answer may have been stopped meanwhile, or another one has begun.
            if (this._timer !== timer)
                return;
            if (old.length !== current.length) {
                // The window has another size now, so everything in it moved without scrolling.
                this._before.set(window, after);
            } else if (changedShare(old, current, recent) >= MIN_CHANGED) {
                this.stop();
                this._onScrolled();
                return;
            }
        }
    }
}

/** The wheel scrolls the window under the mouse, and keys scroll the one in front. */
function usedWindows() {
    const [x, y] = global.get_pointer();
    const isUnderMouse = window => {
        const frame = window.get_frame_rect();
        return x >= frame.x && x < frame.x + frame.width && y >= frame.y && y < frame.y + frame.height;
    };
    const visible = global.get_window_actors().filter(actor => actor.visible).map(actor => actor.meta_window);
    const windows = [global.display.focus_window, visible.findLast(isUnderMouse)];
    return new Set(windows.filter(window => window));
}

/** What a window shows, without anything that lies over it. */
export function picture(window) {
    return window.get_compositor_private()?.paint_to_content(null) ?? null;
}

/** The brightness of a small version of a part of the picture. Its cells are `cellWidth` pixels wide. */
export async function shrink(content, part = PART, cellWidth = null) {
    const texture = content.get_texture();
    const [width, height] = [texture.get_width(), texture.get_height()];
    const stream = Gio.MemoryOutputStream.new_resizable();
    // The only way for an extension to get at the pixels of a texture.
    const pixbuf = await Shell.Screenshot.composite_to_stream(texture,
        Math.floor(width * part.left), Math.floor(height * part.top),
        Math.max(1, Math.floor(width * part.width)), Math.max(1, Math.floor(height * part.height)),
        1, null, 0, 0, 1, stream);
    stream.close(null);
    const columns = cellWidth ? Math.max(1, Math.round(pixbuf.width / cellWidth)) : COLUMNS;
    const rows = Math.max(1, Math.round(columns * pixbuf.height / pixbuf.width));
    const small = pixbuf.scale_simple(columns, rows, 2 /* GdkPixbuf.InterpType.BILINEAR */);
    const bytes = small.read_pixel_bytes().toArray();
    const cells = [];
    for (let row = 0; row < rows; row++) {
        for (let column = 0; column < columns; column++) {
            const start = row * small.rowstride + column * small.n_channels;
            cells.push((bytes[start] + 2 * bytes[start + 1] + bytes[start + 2]) / 4);
        }
    }
    return cells;
}

/** How much of what stands on the background has changed, from 0 to 1, without what still moves. */
export function changedShare(before, after, recent) {
    const background = [...before].sort((a, b) => a - b)[before.length >> 1];
    let used = 0;
    let changed = 0;
    before.forEach((value, i) => {
        if (Math.abs(after[i] - recent[i]) >= MIN_MOVEMENT)
            return;
        const isUsed = [value, after[i]].some(other => Math.abs(other - background) >= MIN_DIFFERENCE);
        used += isUsed;
        changed += isUsed && Math.abs(value - after[i]) >= MIN_DIFFERENCE;
    });
    return used === 0 ? 0 : changed / used;
}
