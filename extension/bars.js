// Bars that move up and down like a voice, as an icon for the top bar.
import Cairo from 'cairo';
import Clutter from 'gi://Clutter';
import St from 'gi://St';

import {mayMove} from './motion.js';

// As large as the other icons of the top bar.
const SIZE = '1.091em';
// Everything below is a share of the icon's size, like the drawings of GNOME's icons.
const BARS = 4;
const BAR_WIDTH = 2 / 16;
const GAP = 2 / 16;
const MIN_HEIGHT = 3 / 16;
const MAX_HEIGHT = 14 / 16;
// Of the bars that stand still.
const RESTING = [0.35, 1, 0.6, 0.25];
// Two waves of different speed for each bar, so that the pattern doesn't seem to repeat. In turns per second.
const WAVES = [[1.1, 1.9], [1.5, 0.8], [1.2, 2.1], [1.7, 1.0]];

export class Bars {
    constructor() {
        this._area = new St.DrawingArea({style: `width: ${SIZE}; height: ${SIZE};`});
        this._area.connect('repaint', () => this._draw());
        // Has the same margins as an icon.
        this.actor = new St.Bin({
            style_class: 'system-status-icon', child: this._area,
            y_align: Clutter.ActorAlign.CENTER, visible: false,
        });
        this._clock = new Clutter.Timeline({actor: this._area, duration: 1000, repeat_count: -1});
        this._clock.connect('new-frame', () => {
            this._seconds += this._clock.get_delta() / 1000;
            this._area.queue_repaint();
        });
        this.actor.connect('destroy', () => this._clock.stop());
    }

    show() {
        if (this.actor.visible)
            return;
        this._seconds = 0;
        this.actor.show();
        if (mayMove())
            this._clock.start();
        this._area.queue_repaint();
    }

    hide() {
        this._clock.stop();
        this.actor.hide();
    }

    _height(bar) {
        if (!this._clock.is_playing())
            return RESTING[bar];
        const [slow, fast] = WAVES[bar].map(speed => Math.sin(2 * Math.PI * speed * this._seconds + bar));
        return 0.5 + 0.3 * slow + 0.2 * fast;
    }

    _draw() {
        const cr = this._area.get_context();
        const [width, height] = this._area.get_surface_size();
        const size = Math.min(width, height);
        const left = (width - size * (BARS * BAR_WIDTH + (BARS - 1) * GAP)) / 2;
        const color = this._area.get_theme_node().get_foreground_color();
        cr.setSourceRGBA(color.red / 255, color.green / 255, color.blue / 255, color.alpha / 255);
        cr.setLineCap(Cairo.LineCap.ROUND);
        cr.setLineWidth(size * BAR_WIDTH);
        for (let bar = 0; bar < BARS; bar++) {
            const x = left + size * (BAR_WIDTH / 2 + bar * (BAR_WIDTH + GAP));
            // The round ends stand out by half a width each.
            const half = size * (MIN_HEIGHT + (MAX_HEIGHT - MIN_HEIGHT) * this._height(bar) - BAR_WIDTH) / 2;
            cr.moveTo(x, height / 2 - half);
            cr.lineTo(x, height / 2 + half);
        }
        cr.stroke();
        cr.$dispose();
    }
}
