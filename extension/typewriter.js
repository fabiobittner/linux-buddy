// Lets a label appear letter by letter.
import Clutter from 'gi://Clutter';
import Pango from 'gi://Pango';

import {mayMove} from './motion.js';

// About as fast as people read. A long label must not fall behind the voice.
const MS_PER_LETTER = 32;
const LONGEST_MS = 900;
// Pango takes 0 as "not set".
const INVISIBLE = 1;

const encoder = new TextEncoder();
const bytesOf = text => encoder.encode(text).length;

const running = new Map();

/** Hides everything after this many letters. The label keeps the room for all of them. */
function showLetters(label, look, letters, count) {
    const attributes = look?.copy() ?? new Pango.AttrList();
    const hidden = Pango.attr_foreground_alpha_new(INVISIBLE);
    hidden.start_index = bytesOf(letters.slice(0, count).join(''));
    attributes.change(hidden);
    label.clutter_text.set_attributes(attributes);
}

/**
 * Types the text that the label already has. With `grows`, a label with one line is only as wide as what
 * is typed so far. Then its full width comes back at the end.
 */
export function typeOut(label, {delay = 0, grows = false} = {}) {
    stopTyping(label);
    const letters = [...label.text];
    if (!mayMove() || letters.length < 2)
        return;
    // GNOME keeps the colour and the like here.
    const look = label.clutter_text.get_attributes();
    const fullWidth = label.get_preferred_width(-1)[1];
    const textWidth = label.clutter_text.get_preferred_width(-1)[1];
    const clock = new Clutter.Timeline({
        actor: label, delay, duration: Math.min(letters.length * MS_PER_LETTER, LONGEST_MS),
    });
    const show = count => {
        showLetters(label, look, letters, count);
        if (grows) {
            const typed = label.clutter_text.position_to_coords(count)[1];
            label.width = Math.ceil(Math.min(fullWidth, fullWidth - textWidth + typed));
        }
    };
    let shown = delay > 0 ? 0 : 1;
    show(shown);
    clock.connect('new-frame', () => {
        const count = Math.min(letters.length, 1 + Math.floor(clock.get_progress() * letters.length));
        if (count !== shown)
            show(count);
        shown = count;
    });
    clock.connect('completed', () => stopTyping(label));
    const signal = label.connect('destroy', () => {
        clock.stop();
        running.delete(label);
    });
    running.set(label, {clock, signal, look, grows});
    clock.start();
}

/** Shows the whole text at once. */
export function stopTyping(label) {
    const typing = running.get(label);
    if (!typing)
        return;
    running.delete(label);
    typing.clock.stop();
    label.disconnect(typing.signal);
    label.clutter_text.set_attributes(typing.look);
    if (typing.grows)
        label.width = -1;
}
