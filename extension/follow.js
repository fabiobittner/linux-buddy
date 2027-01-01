// Keeps marks on their target while the user scrolls. GNOME doesn't tell extensions how far an app has
// scrolled, so this compares a strip of the window around each mark with what it showed before.
// The pictures never leave the memory of GNOME Shell.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import {picture} from './scroll.js';
import {CELLS, Comparison, edgesOf} from './shift.js';

// Wide enough to hold some words, and narrow enough to be read for each frame.
const STRIP_WIDTH = [160, 240];
// What lies this close to a mark belongs to its target.
const AROUND = 12;
// Shares of what is still in its place. A button may change when the user clicks on it.
const MIN_STILL = 0.7;
const MIN_STILL_IN_STRIP = 0.5;
// Pages sometimes stay blank for a moment when the user scrolls fast.
const LOST_MS = 800;
// The page is compared with the nearest view that is known. This far away from it, a new one is kept.
const MAX_SHIFT = 0.25;
const MAX_VIEWS = 40;
// So many of them are compared if the nearest one doesn't fit, and the first one, after a jump to the top.
const MAX_TRIES = 5;

// Strips of the same window share a picture until the window changes.
const pictures = new WeakMap();

function pictureOf(window) {
    if (!pictures.has(window))
        pictures.set(window, picture(window));
    return pictures.get(window);
}

// While the page moves, the strips have to agree about the same picture.
const MAX_WAITS = 10;

const within = (value, [least, most]) => Math.min(Math.max(value, least), most);

/**
 * The brightness of a part of the picture that is as high as the window. `left` and `width` are shares.
 * `pixels` is the height of the window on the screen.
 */
async function readStrip(content, left, width, pixels) {
    const texture = content.get_texture();
    const [fullWidth, fullHeight] = [texture.get_width(), texture.get_height()];
    const stream = Gio.MemoryOutputStream.new_resizable();
    const x = Math.floor(fullWidth * left);
    // On a screen scaled to 125%, for example, GNOME enlarges the picture to 200%. Pages move by whole pixels
    // of the screen, so only in those do they look the same everywhere.
    const height = Math.min(fullHeight, Math.round(pixels));
    const pixbuf = await Shell.Screenshot.composite_to_stream(texture, x, 0,
        Math.max(1, Math.min(fullWidth - x, Math.floor(fullWidth * width))), fullHeight, 1, null, 0, 0, 1, stream);
    stream.close(null);
    const small = pixbuf.scale_simple(CELLS, height, 2 /* GdkPixbuf.InterpType.BILINEAR */);
    const bytes = small.read_pixel_bytes().toArray();
    const cells = new Uint8Array(CELLS * height);
    for (let row = 0; row < height; row++) {
        for (let cell = 0; cell < CELLS; cell++) {
            const start = row * small.rowstride + cell * small.n_channels;
            cells[row * CELLS + cell] = (bytes[start] + 2 * bytes[start + 1] + bytes[start + 2]) / 4;
        }
    }
    return cells;
}

function windowAt(x, y) {
    return global.get_window_actors().filter(actor => actor.visible).map(actor => actor.meta_window).findLast(window => {
        const frame = window.get_frame_rect();
        return x >= frame.x && x < frame.x + frame.width && y >= frame.y && y < frame.y + frame.height;
    });
}

/** A strip of a window, and the marks on it. */
class Strip {
    constructor(window, before, left, right, guide) {
        this.window = window;
        this.marks = new Set();
        this._before = before;
        const frame = window.get_buffer_rect();
        this._start = {x: frame.x, y: frame.y};
        this._left = Math.max(0, (left - frame.x) / frame.width);
        this._width = Math.min(1, (right - frame.x) / frame.width) - this._left;
        this._top = Infinity;
        this._bottom = 0;
        /** How far the page has moved since Claude saw it, as a share of the window. */
        this.total = guide?.total ?? 0;
        // Another strip that already knows how far that is.
        this._guide = guide;
        // What the strip has shown so far, and how far the page and each mark were moved then.
        this._views = [];
        this._waits = 0;
        this._later = 0;
        this._isDirty = false;
        this._isBusy = false;
        this._lostTimer = 0;
        window.get_compositor_private().connectObject('damaged', () => {
            pictures.delete(window);
            this.look();
        }, this);
        window.connectObject('position-changed', () => this._place(),
            'unmanaging', () => this._lose(), this);
        this.look();
    }

    includes(left, right) {
        const {x, width} = this.window.get_buffer_rect();
        return left >= x + this._left * width && right <= x + (this._left + this._width) * width;
    }

    add(mark) {
        const {y, height} = this.window.get_buffer_rect();
        // All heights are shares of the window, because the picture can have more pixels than the screen.
        mark.top = (mark.top - AROUND - y) / height;
        mark.bottom = (mark.bottom + AROUND - y) / height;
        mark.shift = 0;
        this.marks.add(mark);
        this.look();
    }

    /** Once per frame is enough. */
    look() {
        this._isDirty = true;
        if (this._later || this._isBusy || !this.window)
            return;
        this._later = global.compositor.get_laters().add(Meta.LaterType.BEFORE_REDRAW, () => {
            this._later = 0;
            this._isBusy = true;
            this._compare().catch(logError).finally(() => {
                this._isBusy = false;
                if (this._isDirty)
                    this.look();
            });
            return GLib.SOURCE_REMOVE;
        });
    }

    async _compare() {
        this._isDirty = false;
        const content = pictureOf(this.window);
        if (!content)
            return;
        const pixels = this.window.get_buffer_rect().height * global.display.get_monitor_scale(this.window.get_monitor());
        const read = other => readStrip(other, this._left, this._width, pixels);
        const [cells, old] = await Promise.all([read(content), this._before ? read(this._before) : null]);
        if (!this.window)
            return;
        if (this._guide?.window && this._guide.seen !== content && this._waits++ < MAX_WAITS) {
            this._isDirty = true;
            return;
        }
        if (this._guide)
            ({total: this.total, _top: this._top, _bottom: this._bottom} = this._guide);
        this._before = null;
        /** The picture that `total` belongs to. */
        this.seen = content;
        const edges = edgesOf(cells);
        if (old)
            this._keep(old, edgesOf(old), 0);
        let lost = this._follow(cells, edges);
        if (lost === null) {
            // Nothing of what Claude saw is left here. Only the guide may know how far it is away.
            for (const mark of this.marks)
                mark.shift = this.total;
            this._views = [];
            this._keep(cells, edges, this.total);
            lost = [];
        }
        this._guide = null;
        this._place(lost);
        if (lost.length === 0 && this._lostTimer) {
            GLib.source_remove(this._lostTimer);
            this._lostTimer = 0;
        } else if (lost.length > 0) {
            this._lostTimer ||= GLib.timeout_add(GLib.PRIORITY_DEFAULT, LOST_MS, () => {
                this._lostTimer = 0;
                this._lose();
                return GLib.SOURCE_REMOVE;
            });
        }
    }

    /** Whether new marks can join, because what Claude saw is still known. */
    get isFresh() {
        return this._before !== null || this._views[0]?.total === 0;
    }

    _keep(cells, edges, total) {
        if (this._views.length < MAX_VIEWS)
            this._views.push({cells, edges, total, shifts: new Map([...this.marks].map(mark => [mark, mark.shift]))});
    }

    /** Returns the marks that it can't place, or null if it knows nothing of what the strip shows from the start. */
    _follow(cells, edges) {
        const isFirst = !this._hasStarted;
        this._hasStarted = true;
        const views = this._views.filter(view => view.cells.length === cells.length)
            .sort((a, b) => Math.abs(a.total - this.total) - Math.abs(b.total - this.total));
        let lost = null;
        const tried = new Set([...views.slice(0, MAX_TRIES), this._views[0]].filter(view => views.includes(view)));
        for (const view of tried) {
            // With a guide, whatever looks alike elsewhere is something else.
            const unclear = this._compareWith(view, cells, edges, this._guide !== null);
            if (unclear.length === 0)
                return unclear;
            lost ??= unclear;
        }
        return isFirst ? null : lost ?? [...this.marks];
    }

    /** Places all marks if the page shows enough of this view. Returns those whose place is unclear. */
    _compareWith(view, cells, edges, isNear) {
        const comparison = new Comparison(view, {cells, edges});
        const rows = cells.length / CELLS;
        const isStill = (comparison.stillShare() ?? 1) >= MIN_STILL_IN_STRIP;
        const isPageStill = this._top < this._bottom
            ? (comparison.stillShare(this._top * rows, this._bottom * rows) ?? 1) >= MIN_STILL_IN_STRIP
            : isStill;
        const shiftThen = mark => view.shifts.get(mark) ?? 0;
        // Some marks may lie on the page, and others on a tool bar that stays.
        const moving = [...this.marks].filter(mark => {
            const [top, bottom] = [mark.top + shiftThen(mark), mark.bottom + shiftThen(mark)];
            // A mark that has left the page would otherwise stick to the tool bar there.
            if (shiftThen(mark) !== 0 && (top < this._top || bottom > this._bottom))
                return !isPageStill;
            const share = comparison.stillShare(top * rows, bottom * rows);
            return share === null ? !isStill : share < MIN_STILL;
        });
        const guess = Math.round((this.total - view.total) * rows);
        const shift = moving.length || !isStill ? comparison.findShift(guess, isNear) : 0;
        if (shift === null && moving.length && !isStill)
            return moving;
        if (shift) {
            this._top = Math.min(this._top, comparison.top / rows);
            this._bottom = Math.max(this._bottom, comparison.bottom / rows);
        }
        const share = (shift ?? 0) / rows;
        this.total = view.total + share;
        for (const mark of this.marks)
            mark.shift = shiftThen(mark) + (moving.includes(mark) ? share : 0);
        if (this._views.every(other => Math.abs(other.total - this.total) > MAX_SHIFT))
            this._keep(cells, edges, this.total);
        return [];
    }

    _place(lost = []) {
        const {x, y, height} = this.window.get_buffer_rect();
        for (const mark of this.marks) {
            if (lost.includes(mark)) {
                mark.onMoved(null);
                continue;
            }
            const top = Math.min(this._top, mark.top);
            const bottom = Math.max(this._bottom, mark.bottom);
            mark.onMoved({
                dx: x - this._start.x,
                dy: y - this._start.y + Math.round(mark.shift * height),
                // Where the page is visible. A mark must not cover the tool bar above it.
                area: mark.shift === 0 ? null : {top: y + top * height, bottom: y + bottom * height},
            });
        }
    }

    _lose() {
        for (const mark of [...this.marks])
            mark.onLost();
    }

    stop() {
        if (this._later)
            global.compositor.get_laters().remove(this._later);
        this._later = 0;
        if (this._lostTimer)
            GLib.source_remove(this._lostTimer);
        this._lostTimer = 0;
        pictures.delete(this.window);
        this.window.get_compositor_private()?.disconnectObject(this);
        this.window.disconnectObject(this);
        this.window = null;
        this.marks.clear();
        this._views = [];
    }
}

export class Follower {
    /** `before` returns what the windows showed when Claude got the last picture. */
    constructor(before) {
        this._before = before;
        this._strips = new Set();
    }

    /**
     * Follows the page below this part of the screen. Calls `onMoved` with how far it is from its first place
     * and with the `area` that shows the page, or with null while that is unclear. Calls `onLost` if it stays
     * unclear. Returns what ends it.
     */
    add({left, right, top, bottom}, onMoved, onLost) {
        const middle = (left + right) / 2;
        const window = windowAt(middle, (top + bottom) / 2);
        if (!window)
            return () => {};
        const half = within(right - left, STRIP_WIDTH) / 2;
        const others = [...this._strips].filter(strip => strip.window === window);
        let strip = others.find(other => other.isFresh && other.includes(left, right));
        if (!strip) {
            strip = new Strip(window, this._before().get(window) ?? null, middle - half, middle + half,
                others.find(other => other.total) ?? null);
            this._strips.add(strip);
        }
        const mark = {top, bottom, onMoved, onLost};
        strip.add(mark);
        return () => {
            strip.marks.delete(mark);
            if (strip.marks.size === 0 && this._strips.delete(strip))
                strip.stop();
        };
    }
}
