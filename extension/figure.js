// What the arrow looks like at the moment: an arrow, a sound wave or a spinning ring. It also turns in flight.
import Clutter from 'gi://Clutter';

import {drawArrow, drawRing, drawWave} from './look.js';

// All times are in milliseconds. The old shape shrinks and the new one grows, each for this long.
const CHANGE_MS = 90;
const RING_TURN_MS = 800;
// Smoothing of the loudness. A wave that rises fast and falls slowly looks like a voice.
const RISE_MS = 60;
const FALL_MS = 140;
// Where the shapes shrink to and grow from, as a share of the arrow's size.
const CENTER = 0.42;
// Of the bars of the wave: the share of the loudness that each shows, and how fast it sways, in turns per second.
const BARS = [[0.45, 2.3], [0.8, 3.1], [1, 2.6], [0.75, 3.4], [0.5, 2.0]];
// Shows that the microphone is on, also while nobody speaks.
const IDLE_HEIGHT = 0.1;
// The direction of an arrow that is not turned, to the upper left.
const UNTURNED = -135;
// How much larger the arrow is halfway.
const GROWTH = 0.3;
const STRAIGHTEN_MS = 180;

export class Figure {
    /** `actor` gets repainted and turned, and `clockActor` says when a new frame is due. */
    constructor(clockActor, actor) {
        this._actor = actor;
        this._shape = 'arrow';
        this._next = null;
        this._changeAge = 0;
        this._seconds = 0;
        this._goal = 0;
        this._loudness = 0;
        this._angle = null;
        this._clock = new Clutter.Timeline({actor: clockActor, duration: 1000, repeat_count: -1});
        this._clock.connect('new-frame', () => this._tick(this._clock.get_delta()));
    }

    get shape() {
        return this._next ?? this._shape;
    }

    /** Changes to an `arrow`, a `wave` or a `ring`. */
    show(shape) {
        if (shape === this.shape)
            return;
        if (shape === 'wave')
            this._goal = this._loudness = 0;
        // A change that is under way turns back where it is.
        this._changeAge = this._next === null ? 0 : Math.max(0, CHANGE_MS - this._changeAge);
        this._next = shape === this._shape ? null : shape;
        this._clock.start();
    }

    /** How loud the voice is, from 0 to 1. */
    hear(loudness) {
        this._goal = loudness;
    }

    stop() {
        this._clock.stop();
    }

    _tick(milliseconds) {
        this._seconds += milliseconds / 1000;
        const pace = this._goal > this._loudness ? RISE_MS : FALL_MS;
        this._loudness += (this._goal - this._loudness) * (1 - Math.exp(-milliseconds / pace));
        if (this._next !== null || this._changeAge < CHANGE_MS)
            this._changeAge += milliseconds;
        if (this._next !== null && this._changeAge >= CHANGE_MS) {
            this._shape = this._next;
            this._next = null;
            this._changeAge = 0;
        }
        if (this._shape === 'arrow' && this._next === null && this._changeAge >= CHANGE_MS)
            this._clock.stop();
        this._actor.queue_repaint();
    }

    draw(cr, width, rgb) {
        const share = Math.min(1, this._changeAge / CHANGE_MS);
        const size = this._next === null && this._clock.is_playing() ? share : 1 - share * Number(this._next !== null);
        if (size < 0.02)
            return;
        cr.translate(width * CENTER * (1 - size), width * CENTER * (1 - size));
        if (this._shape === 'wave')
            drawWave(cr, width * size, rgb, this._heights());
        else if (this._shape === 'ring')
            drawRing(cr, width * size, rgb, this._seconds * 1000 / RING_TURN_MS);
        else
            drawArrow(cr, width * size, rgb);
    }

    _heights() {
        return BARS.map(([part, speed], bar) => {
            const sway = Math.sin(2 * Math.PI * speed * this._seconds + 1.7 * bar);
            return (IDLE_HEIGHT + (1 - IDLE_HEIGHT) * this._loudness * part) * (0.82 + 0.18 * sway);
        });
    }

    /** Turns the arrow to where it flies, as far as `share` says, and lets it grow with the same share. */
    head(dx, dy, share) {
        this._actor.remove_transition('rotation-angle-z');
        this._actor.remove_transition('scale-x');
        this._actor.remove_transition('scale-y');
        if (dx !== 0 || dy !== 0) {
            const angle = Math.atan2(dy, dx) * 180 / Math.PI - UNTURNED;
            // The short way round from the last angle, so that it never spins.
            const last = this._angle ?? 0;
            this._angle = last + ((angle - last + 180) % 360 + 360) % 360 - 180;
        }
        const size = 1 + GROWTH * share;
        this._actor.set({rotation_angle_z: (this._angle ?? 0) * share, scale_x: size, scale_y: size});
    }

    /** Ends a flight, also one that was broken off. */
    straighten() {
        if (this._angle === null)
            return;
        this._angle = null;
        this._actor.ease({
            rotation_angle_z: 0, scale_x: 1, scale_y: 1,
            duration: STRAIGHTEN_MS, mode: Clutter.AnimationMode.EASE_OUT_QUAD,
        });
    }
}
