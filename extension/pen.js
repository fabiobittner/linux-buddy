// Lets the arrow draw: it goes to the start of a line, draws it, and goes on to the next one.
import Clutter from 'gi://Clutter';

import {lengths, pointAt} from './labels.js';
import {mayMove} from './motion.js';

// All times are in milliseconds. A line takes as long as it needs at this speed, within these limits.
const MS_PER_PIXEL = 1.2;
const DRAWING_MS = [300, 900];
// The way to the next line. The voice doesn't wait for it, so it is quick.
const TRAVEL_MS_PER_PIXEL = 0.4;
const TRAVEL_MS = [100, 350];
// If more than this is left to draw, everything goes faster, so that the picture keeps up with the voice.
const BACKLOG_MS = 2000;

const within = (value, [least, most]) => Math.min(Math.max(value, least), most);
const ease = share => share < 0.5 ? 2 * share ** 2 : 1 - 2 * (1 - share) ** 2;

export class Pen {
    /**
     * `arrow` tells where its `tip` is and whether it `isBusy` with something else, and can `move` there.
     * It hears when the pen `starts` to draw and when it `stops`.
     */
    constructor(actor, scale, arrow) {
        this._scale = scale;
        this._arrow = arrow;
        this._strokes = [];
        this._clock = new Clutter.Timeline({actor, duration: 1000, repeat_count: -1});
        this._clock.connect('new-frame', () => this._tick(this._clock.get_delta()));
    }

    get isDrawing() {
        return this._strokes.length > 0;
    }

    /**
     * Draws a line after the ones before. `origin` tells where its path starts to count on the screen,
     * `begin` is called first, and then `show` with the share that is drawn, up to 1.
     */
    add({actor, path, origin, begin, show}) {
        if (!mayMove()) {
            begin();
            show(1);
            return;
        }
        const length = lengths(path).at(-1) / this._scale;
        const stroke = {path, origin, begin, show, age: 0, travel: null, duration: within(length * MS_PER_PIXEL, DRAWING_MS)};
        actor.connect('destroy', () => {
            stroke.isGone = true;
        });
        const wasDrawing = this.isDrawing;
        this._strokes.push(stroke);
        if (!wasDrawing) {
            this._arrow.starts();
            this._clock.start();
        }
    }

    /** Shows at once what is not drawn yet. */
    finish() {
        this._clock.stop();
        for (const {isGone, travel, age, begin, show} of this._strokes.splice(0)) {
            if (isGone)
                continue;
            if (travel === null || age < travel)
                begin();
            show(1);
        }
    }

    _tick(milliseconds) {
        this._strokes = this._strokes.filter(stroke => !stroke.isGone);
        const [stroke] = this._strokes;
        if (stroke && this._arrow.isBusy())
            return;
        if (stroke)
            this._draw(stroke, milliseconds * Math.max(1, this._timeLeft() / BACKLOG_MS));
        if (!this.isDrawing) {
            this._clock.stop();
            this._arrow.stops();
        }
    }

    _timeLeft() {
        return this._strokes.reduce((sum, {travel, duration, age}) => sum + (travel ?? TRAVEL_MS[0]) + duration - age, 0);
    }

    _draw(stroke, milliseconds) {
        const placeAt = share => {
            const {x, y} = pointAt(stroke.path, share);
            const [left, top] = stroke.origin();
            return {x: left + x, y: top + y};
        };
        const start = placeAt(0);
        if (stroke.travel === null) {
            stroke.from = this._arrow.tip();
            const distance = Math.hypot(start.x - stroke.from.x, start.y - stroke.from.y) / this._scale;
            stroke.travel = within(distance * TRAVEL_MS_PER_PIXEL, TRAVEL_MS);
        }
        const wasTravelling = stroke.age < stroke.travel;
        stroke.age += milliseconds;
        if (stroke.age < stroke.travel) {
            const share = ease(stroke.age / stroke.travel);
            this._arrow.move(
                stroke.from.x + (start.x - stroke.from.x) * share,
                stroke.from.y + (start.y - stroke.from.y) * share);
            return;
        }
        if (wasTravelling)
            stroke.begin();
        const share = ease(Math.min(1, (stroke.age - stroke.travel) / stroke.duration));
        stroke.show(share);
        const {x, y} = placeAt(share);
        this._arrow.move(x, y);
        if (share === 1)
            this._strokes.shift();
    }
}
