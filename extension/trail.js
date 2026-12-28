// The tail that follows the mouse while the user speaks. It fades, but the app can ask for the whole path.
import Cairo from 'cairo';
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const TAIL_MS = 800;
// A hand is never quite still.
const MIN_STEP = 3;
// A shorter tail is weaker, so that a trembling mouse draws nothing.
const FULL_LENGTH = 90;
const MAX_POINTS = 4000;
const PIECE_LENGTH = 8;
const HEAD_WIDTH = 9;
const END_WIDTH = 4;
const OPACITY = 0.7;
// Keeps the tail visible on its own colour.
const EDGE = {width: 1.5, opacity: 0.6};
const MARGIN = HEAD_WIDTH / 2 + EDGE.width + 2;
// How often neighbours are averaged, because the mouse only knows whole pixels.
const SMOOTHING = 3;
const WHITE = [1, 1, 1];

export class Trail {
    constructor(scale) {
        this._scale = scale;
        this.points = [];
        this._isRunning = false;
        // The newest part of the path, with the time of each point.
        this._tail = [];
        this._area = new St.DrawingArea({reactive: false, visible: false});
        this._area.connect('repaint', () => this._draw());
        Main.uiGroup.add_child(this._area);
        this._clock = new Clutter.Timeline({actor: this._area, duration: 1000, repeat_count: -1});
        this._clock.connect('new-frame', () => this._tick());
    }

    get isVisible() {
        return this._area.visible;
    }

    start(rgb) {
        this.clear();
        this._rgb = rgb;
        this._isRunning = true;
        Main.uiGroup.set_child_above_sibling(this._area, null);
    }

    add([x, y]) {
        const last = this.points.at(-1);
        if (!this._isRunning || this.points.length >= MAX_POINTS
            || last && Math.hypot(x - last[0], y - last[1]) < MIN_STEP * this._scale)
            return;
        this.points.push([x, y]);
        this._tail.push({x, y, time: GLib.get_monotonic_time() / 1000});
        // The clock of an invisible actor stands still.
        this._area.show();
        if (!this._clock.is_playing())
            this._clock.start();
    }

    _tick() {
        this.add(global.get_pointer());
        const now = GLib.get_monotonic_time() / 1000;
        // One older point stays, so that the end doesn't jump.
        while (this._tail.length > 1 && now - this._tail[1].time > TAIL_MS)
            this._tail.shift();
        if (now - this._tail.at(-1).time > TAIL_MS) {
            this._hide();
            return;
        }
        this._curve = this._findCurve(now);
        const xs = this._curve.map(point => point.x);
        const ys = this._curve.map(point => point.y);
        const margin = MARGIN * this._scale;
        const [left, top] = [Math.floor(Math.min(...xs) - margin), Math.floor(Math.min(...ys) - margin)];
        this._area.set_position(left, top);
        this._area.set_size(Math.ceil(Math.max(...xs) + margin) - left, Math.ceil(Math.max(...ys) + margin) - top);
        this._area.queue_repaint();
    }

    /** A smooth curve through the tail. `life` runs from 0 at the end to 1 for what is new. */
    _findCurve(now) {
        const points = smooth(this._tail);
        const curve = [];
        const add = (x, y, time) => {
            const life = 1 - (now - time) / TAIL_MS;
            if (life >= 0)
                curve.push({x, y, life});
        };
        for (let i = 0; i < points.length - 1; i++) {
            const [b, c] = [points[i], points[i + 1]];
            const [a, d] = [points[i - 1] ?? b, points[i + 2] ?? c];
            const steps = Math.ceil(Math.hypot(c.x - b.x, c.y - b.y) / (PIECE_LENGTH * this._scale));
            for (let step = 0; step < steps; step++) {
                const t = step / steps;
                add(between(a.x, b.x, c.x, d.x, t), between(a.y, b.y, c.y, d.y, t), b.time + (c.time - b.time) * t);
            }
        }
        const head = points.at(-1);
        add(head.x, head.y, head.time);
        return curve;
    }

    _draw() {
        const cr = this._area.get_context();
        const curve = this._curve;
        let length = 0;
        for (let i = 1; i < curve.length; i++)
            length += Math.hypot(curve[i].x - curve[i - 1].x, curve[i].y - curve[i - 1].y);
        const strength = Math.min(1, length / (FULL_LENGTH * this._scale));
        if (strength > 0.1) {
            cr.translate(-this._area.x, -this._area.y);
            cr.setLineCap(Cairo.LineCap.ROUND);
            const width = life => (END_WIDTH + (HEAD_WIDTH - END_WIDTH) * life) * strength;
            // Each piece replaces what lies below it, so that the joints don't shine through.
            cr.pushGroup();
            cr.setOperator(Cairo.Operator.SOURCE);
            this._stroke(cr, WHITE, EDGE.opacity * strength, life => width(life) + 2 * EDGE.width);
            this._stroke(cr, this._rgb, OPACITY * strength, width);
            cr.popGroupToSource();
            cr.paint();
        }
        cr.$dispose();
    }

    _stroke(cr, rgb, opacity, width) {
        this._curve.forEach(({x, y, life}, i) => {
            if (i > 0) {
                cr.setLineWidth(width(life) * this._scale);
                cr.setSourceRGBA(...rgb, opacity * life);
                cr.lineTo(x, y);
                cr.stroke();
            }
            cr.moveTo(x, y);
        });
        cr.newPath();
    }

    stop() {
        this._isRunning = false;
        this._hide();
    }

    _hide() {
        this._clock.stop();
        this._area.hide();
        this._tail = [];
    }

    clear() {
        this._isRunning = false;
        this.points = [];
        this._hide();
    }

    destroy() {
        this._clock.stop();
        this._area.destroy();
    }
}

/** Leaves both ends in place, so that the head sticks to the mouse. */
function smooth(points) {
    for (let round = 0; round < SMOOTHING; round++) {
        points = points.map((point, i) => {
            const [before, after] = [points[i - 1], points[i + 1]];
            if (!before || !after)
                return point;
            return {...point, x: (before.x + 2 * point.x + after.x) / 4, y: (before.y + 2 * point.y + after.y) / 4};
        });
    }
    return points;
}

/** A curve that passes through `b` and `c` (Catmull-Rom). */
function between(a, b, c, d, t) {
    return b + t * (c - a + t * (2 * a - 5 * b + 4 * c - d + t * (3 * (b - c) + d - a))) / 2;
}
