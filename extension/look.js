// The look of the arrow. The user picks its size in the Linux Buddy window.
import Cairo from 'cairo';
import St from 'gi://St';

const MIN_SIZE = 0.5;
const MAX_SIZE = 3;

// The tryout page changes these, see tests/tryout.
// As shares of the arrow's size. Cairo has no blur, so faint outlines around a filled arrow add up to a
// soft shadow.
export const SHADOW = {drop: 0.03, spread: 0.075, steps: 6, outline: 0.104, fill: 0.63};
// How far the tip is on the way to white.
export const GRADIENT = {tip: 0.6};

// Kept here because GNOME switches extensions off while the screen is locked.
let current = checkLook(1, false, true);

/** Equilateral, with the tip at 0, 0, and leaning 22.5 degrees to the left like GNOME's pointer. */
function addOutline(cr) {
    cr.moveTo(0, 0);
    cr.lineTo(0.635, 0.487);
    cr.lineTo(-0.104, 0.793);
    cr.closePath();
}

function checkLook(size, isAlwaysVisible, hasIcon) {
    if (!(size >= MIN_SIZE && size <= MAX_SIZE))
        throw new Error('the size is out of range');
    const color = St.ThemeContext.get_for_stage(global.stage).get_accent_color()[0].to_string().slice(0, 7);
    const rgb = [1, 3, 5].map(i => parseInt(color.slice(i, i + 2), 16) / 255);
    return {color, size, isAlwaysVisible, hasIcon, rgb};
}

export const getLook = () => current;

export function setLook(size, isAlwaysVisible, hasIcon) {
    current = checkLook(size, isAlwaysVisible, hasIcon);
}

/** Takes over a new accent colour of the desktop. */
export function followAccent() {
    setLook(current.size, current.isAlwaysVisible, current.hasIcon);
}

/** Draws the arrow. While the microphone is on, `rgb` is not the colour of the look. */
export function drawArrow(cr, width, rgb) {
    cr.scale(width, width);
    cr.setLineJoin(1);
    cr.translate(0, SHADOW.drop);
    addOutline(cr);
    cr.setSourceRGBA(0, 0, 0, SHADOW.fill);
    cr.fillPreserve();
    cr.setSourceRGBA(0, 0, 0, SHADOW.outline);
    for (let i = 1; i <= SHADOW.steps; i++) {
        cr.setLineWidth(2 * SHADOW.spread * i / SHADOW.steps);
        cr.strokePreserve();
    }
    cr.newPath();
    cr.translate(0, -SHADOW.drop);
    addOutline(cr);
    // Lighter at the tip, which keeps the arrow visible on a background of the same colour.
    const gradient = new Cairo.LinearGradient(0, 0, 0.35, 0.75);
    gradient.addColorStopRGBA(0, ...rgb.map(v => v + (1 - v) * GRADIENT.tip), 1);
    gradient.addColorStopRGBA(1, ...rgb, 1);
    cr.setSource(gradient);
    cr.fill();
}
