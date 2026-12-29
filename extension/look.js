// The shapes of the arrow. The user picks shape, colour and size in the Linux Buddy window.
import Cairo from 'cairo';
import St from 'gi://St';

// Every shape has its tip at 0, 0.
export const SHAPES = {
    // Equilateral, and leaning 22.5 degrees to the left like GNOME's pointer.
    arrow(cr) {
        polygon(cr, [[0, 0], [0.635, 0.487], [-0.104, 0.793]]);
    },
    pointer(cr) {
        polygon(cr, [[0, 0], [0, 0.78], [0.18, 0.62], [0.31, 0.92], [0.46, 0.85], [0.33, 0.56], [0.57, 0.55]]);
    },
    drop(cr) {
        cr.moveTo(0, 0);
        cr.curveTo(0.45, 0.02, 0.82, 0.22, 0.82, 0.50);
        cr.curveTo(0.82, 0.70, 0.70, 0.82, 0.50, 0.82);
        cr.curveTo(0.22, 0.82, 0.02, 0.45, 0, 0);
        cr.closePath();
    },
    dot(cr) {
        cr.arc(0.38, 0.38, 0.34, 0, 2 * Math.PI);
    },
    star(cr) {
        polygon(cr, Array.from({length: 10}, (_, i) => {
            const radius = i % 2 === 0 ? 0.42 : 0.18;
            const angle = -Math.PI / 2 + i * Math.PI / 5;
            return [0.42 + radius * Math.cos(angle), 0.44 + radius * Math.sin(angle)];
        }));
    },
    heart(cr) {
        cr.moveTo(0.42, 0.80);
        cr.curveTo(-0.16, 0.42, 0.02, 0.04, 0.24, 0.05);
        cr.curveTo(0.34, 0.05, 0.40, 0.12, 0.42, 0.20);
        cr.curveTo(0.44, 0.12, 0.50, 0.05, 0.60, 0.05);
        cr.curveTo(0.82, 0.04, 1.00, 0.42, 0.42, 0.80);
        cr.closePath();
    },
};

const MIN_SIZE = 0.5;
const MAX_SIZE = 3;

// The tryout page changes these, see tests/tryout.
// As shares of the shape's size. Cairo has no blur, so faint outlines around a filled shape add up to a
// soft shadow.
export const SHADOW = {drop: 0.03, spread: 0.075, steps: 6, outline: 0.104, fill: 0.63};
// How far the tip is on the way to white.
export const GRADIENT = {tip: 0.6};

// Kept here because GNOME switches extensions off while the screen is locked.
let current = checkLook('', 1, 'arrow', false, true);

function polygon(cr, points) {
    points.forEach(([x, y], i) => i === 0 ? cr.moveTo(x, y) : cr.lineTo(x, y));
    cr.closePath();
}

function luminance(rgb) {
    const [r, g, b] = rgb.map(v => v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function accentColor() {
    return St.ThemeContext.get_for_stage(global.stage).get_accent_color()[0].to_string().slice(0, 7);
}

function checkLook(color, size, shape, isAlwaysVisible, hasIcon) {
    const isAccent = color === '';
    color ||= accentColor();
    if (!/^#[0-9a-f]{6}$/i.test(color))
        throw new Error('unknown color');
    if (!(size >= MIN_SIZE && size <= MAX_SIZE))
        throw new Error('the size is out of range');
    if (!Object.hasOwn(SHAPES, shape))
        throw new Error('unknown shape');
    const rgb = [1, 3, 5].map(i => parseInt(color.slice(i, i + 2), 16) / 255);
    const light = luminance(rgb);
    // Like GNOME, white on accent colours. On others, black or white, whichever is easier to read.
    const textColor = isAccent || 1.05 / (light + 0.05) >= (light + 0.05) / 0.05 ? 'white' : 'black';
    return {color, isAccent, size, shape, isAlwaysVisible, hasIcon, rgb, textColor};
}

export const getLook = () => current;

export function setLook(color, size, shape, isAlwaysVisible, hasIcon) {
    current = checkLook(color, size, shape, isAlwaysVisible, hasIcon);
}

/** Takes over a new accent colour of the desktop, unless the user picked a colour. */
export function followAccent() {
    if (current.isAccent)
        setLook('', current.size, current.shape, current.isAlwaysVisible, current.hasIcon);
}

/** Draws the chosen shape. `rgb` overrides its colour while a phase has one of its own. */
export function drawShape(cr, width, rgb) {
    cr.scale(width, width);
    cr.setLineJoin(1);
    cr.translate(0, SHADOW.drop);
    SHAPES[current.shape](cr);
    cr.setSourceRGBA(0, 0, 0, SHADOW.fill);
    cr.fillPreserve();
    cr.setSourceRGBA(0, 0, 0, SHADOW.outline);
    for (let i = 1; i <= SHADOW.steps; i++) {
        cr.setLineWidth(2 * SHADOW.spread * i / SHADOW.steps);
        cr.strokePreserve();
    }
    cr.newPath();
    cr.translate(0, -SHADOW.drop);
    SHAPES[current.shape](cr);
    // Lighter at the tip, which keeps the shape visible on a background of the same colour.
    const gradient = new Cairo.LinearGradient(0, 0, 0.35, 0.75);
    gradient.addColorStopRGBA(0, ...rgb.map(v => v + (1 - v) * GRADIENT.tip), 1);
    gradient.addColorStopRGBA(1, ...rgb, 1);
    cr.setSource(gradient);
    cr.fill();
}
