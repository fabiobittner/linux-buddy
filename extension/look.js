// The shapes of the arrow. The user picks shape, colour and size in the Linux Buddy window.

// Every shape has its tip at 0, 0.
const SHAPES = {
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

// Kept here because GNOME switches extensions off while the screen is locked.
let current = checkLook('#1a5fd6', 1, 'arrow', false, true);

function polygon(cr, points) {
    points.forEach(([x, y], i) => i === 0 ? cr.moveTo(x, y) : cr.lineTo(x, y));
    cr.closePath();
}

function luminance(rgb) {
    const [r, g, b] = rgb.map(v => v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function checkLook(color, size, shape, isAlwaysVisible, hasIcon) {
    if (!/^#[0-9a-f]{6}$/i.test(color))
        throw new Error('unknown color');
    if (!(size >= MIN_SIZE && size <= MAX_SIZE))
        throw new Error('the size is out of range');
    if (!Object.hasOwn(SHAPES, shape))
        throw new Error('unknown shape');
    const rgb = [1, 3, 5].map(i => parseInt(color.slice(i, i + 2), 16) / 255);
    const light = luminance(rgb);
    // Black or white, whichever is easier to read on this colour. Always at least 4.5 to 1.
    const textColor = 1.05 / (light + 0.05) >= (light + 0.05) / 0.05 ? 'white' : 'black';
    return {color, size, shape, isAlwaysVisible, hasIcon, rgb, textColor};
}

export const getLook = () => current;

export function setLook(color, size, shape, isAlwaysVisible, hasIcon) {
    current = checkLook(color, size, shape, isAlwaysVisible, hasIcon);
}

/** Draws the chosen shape. `rgb` overrides its colour while a phase has one of its own. */
export function drawShape(cr, width, rgb) {
    cr.save();
    cr.scale(width, width);
    SHAPES[current.shape](cr);
    cr.restore();
    paint(cr, width, rgb);
}

export function drawRing(cr, width, rgb) {
    cr.arc(width * 0.76, width * 0.76, width * 0.17, 0, 2 * Math.PI);
    paint(cr, width, rgb);
}

function paint(cr, width, rgb) {
    cr.setSourceRGBA(...rgb, 1);
    cr.fillPreserve();
    // A white edge keeps the shape visible on a background of the same colour.
    cr.setSourceRGBA(1, 1, 1, 0.9);
    cr.setLineWidth(width * 0.05);
    cr.stroke();
}
