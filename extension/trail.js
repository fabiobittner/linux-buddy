// The line that follows the mouse while the user speaks, so that they can circle what they mean.
import Clutter from 'gi://Clutter';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const WIDTH = 5;
const EDGE_WIDTH = 9;
// A hand is never quite still.
const MIN_STEP = 3;
const MIN_LENGTH = 40;
// The line consists of pieces, so that only the newest one is drawn again when the mouse moves.
const PIECE_POINTS = 24;
const MAX_POINTS = 4000;
const FADE_MS = 500;

export class Trail {
    constructor(scale) {
        this._scale = scale;
        this.points = [];
        this._isRunning = false;
        this._length = 0;
        // All white edges lie below all of the colour.
        this._layer = new St.Widget({reactive: false});
        this._edges = new St.Widget({reactive: false});
        this._colors = new St.Widget({reactive: false});
        this._layer.add_child(this._edges);
        this._layer.add_child(this._colors);
        Main.uiGroup.add_child(this._layer);
    }

    start(rgb) {
        this.clear();
        this._rgb = rgb;
        this._isRunning = true;
        Main.uiGroup.set_child_above_sibling(this._layer, null);
    }

    add([x, y]) {
        const last = this.points.at(-1);
        const step = last ? Math.hypot(x - last[0], y - last[1]) : Infinity;
        if (!this._isRunning || step < MIN_STEP * this._scale || this.points.length >= MAX_POINTS)
            return;
        this.points.push([x, y]);
        if (last)
            this._length += step;
        if (this._length >= MIN_LENGTH * this._scale)
            this._drawNewest();
    }

    _drawNewest() {
        const index = Math.floor((this.points.length - 1) / PIECE_POINTS);
        while (this._colors.get_n_children() <= index) {
            const number = this._colors.get_n_children();
            // A finished piece reaches to the first point of the next one.
            if (number > 0)
                this._place(number - 1);
            this._edges.add_child(this._piece(number, EDGE_WIDTH, [1, 1, 1]));
            this._colors.add_child(this._piece(number, WIDTH, this._rgb));
        }
        this._place(index);
    }

    _pointsOf(number) {
        return this.points.slice(number * PIECE_POINTS, (number + 1) * PIECE_POINTS + 1);
    }

    _piece(number, width, rgb) {
        const area = new St.DrawingArea({reactive: false});
        area.connect('repaint', () => {
            const cr = area.get_context();
            cr.translate(-area.x, -area.y);
            cr.setLineCap(1);
            cr.setLineJoin(1);
            cr.setLineWidth(width * this._scale);
            cr.setSourceRGBA(...rgb, 1);
            this._pointsOf(number).forEach(([x, y], i) => i === 0 ? cr.moveTo(x, y) : cr.lineTo(x, y));
            cr.stroke();
            cr.$dispose();
        });
        return area;
    }

    _place(number) {
        const points = this._pointsOf(number);
        const margin = EDGE_WIDTH * this._scale;
        const [xs, ys] = [points.map(p => p[0]), points.map(p => p[1])];
        const [left, top] = [Math.floor(Math.min(...xs) - margin), Math.floor(Math.min(...ys) - margin)];
        for (const layer of [this._edges, this._colors]) {
            const area = layer.get_child_at_index(number);
            area.set_position(left, top);
            area.set_size(Math.ceil(Math.max(...xs) + margin) - left, Math.ceil(Math.max(...ys) + margin) - top);
            area.queue_repaint();
        }
    }

    /** The line fades, but the app can still ask for the points. */
    stop() {
        if (!this._isRunning)
            return;
        this._isRunning = false;
        if (!St.Settings.get().enable_animations) {
            this._removePieces();
            return;
        }
        this._layer.ease({
            opacity: 0, duration: FADE_MS, delay: FADE_MS, mode: Clutter.AnimationMode.EASE_OUT_QUAD,
            onComplete: () => this._removePieces(),
        });
    }

    _removePieces() {
        this._layer.remove_all_transitions();
        this._edges.destroy_all_children();
        this._colors.destroy_all_children();
        this._layer.opacity = 255;
    }

    clear() {
        this._isRunning = false;
        this.points = [];
        this._length = 0;
        this._removePieces();
    }

    destroy() {
        this._layer.destroy();
    }
}
