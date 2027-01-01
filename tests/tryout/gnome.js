// Stands in for the parts of GNOME that look.js, figure.js and chase.js use, so that they run in a browser.

/** Cairo's drawing commands on a canvas. */
export class Cairo {
    constructor(canvas) {
        this._cr = canvas.getContext('2d');
        for (const name of ['scale', 'translate', 'moveTo', 'lineTo', 'arc', 'closePath'])
            this[name] = (...values) => this._cr[name](...values);
        this.newPath = () => this._cr.beginPath();
        this.fillPreserve = () => this._cr.fill();
        this.strokePreserve = () => this._cr.stroke();
    }

    fill() {
        this._cr.fill();
        this._cr.beginPath();
    }

    stroke() {
        this._cr.stroke();
        this._cr.beginPath();
    }

    setLineCap(cap) {
        this._cr.lineCap = ['butt', 'round', 'square'][cap];
    }

    setLineWidth(width) {
        this._cr.lineWidth = width;
    }

    setLineJoin(join) {
        this._cr.lineJoin = ['miter', 'round', 'bevel'][join];
    }

    setSourceRGBA(...rgba) {
        this._cr.fillStyle = this._cr.strokeStyle = css(...rgba);
    }

    setSource({ends, stops}) {
        const gradient = this._cr.createLinearGradient(...ends);
        for (const [place, ...rgba] of stops)
            gradient.addColorStop(place, css(...rgba));
        this._cr.fillStyle = gradient;
    }
}

class LinearGradient {
    constructor(...ends) {
        this.ends = ends;
        this.stops = [];
    }

    addColorStopRGBA(...stop) {
        this.stops.push(stop);
    }
}

/** Calls back for each frame that the browser draws. */
class Timeline {
    connect(_signal, action) {
        this._action = action;
    }

    is_playing() {
        return Boolean(this._frame);
    }

    get_delta() {
        return this._delta;
    }

    start() {
        this.stop();
        let last = performance.now();
        const next = now => {
            this._delta = Math.max(0, now - last);
            last = now;
            this._frame = requestAnimationFrame(next);
            this._action();
        };
        this._frame = requestAnimationFrame(next);
    }

    stop() {
        cancelAnimationFrame(this._frame);
        this._frame = 0;
    }
}

export const desktop = {accent: '#3584e4'};
const css = (r, g, b, opacity) => `rgb(${r * 255} ${g * 255} ${b * 255} / ${opacity})`;
const ThemeContext = {get_for_stage: () => ({get_accent_color: () => [{to_string: () => `${desktop.accent}ff`}]})};
globalThis.global = {stage: null};

// Cairo, Clutter and St in one, see the import map in index.html.
export default {LinearGradient, Timeline, ThemeContext};
