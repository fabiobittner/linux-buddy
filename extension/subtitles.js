// The spoken sentence as text at the bottom of the screen, and questions to click on.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import Pango from 'gi://Pango';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const MAX_WIDTH_SHARE = 0.6;
const MARGIN = 48;
const GAP = 8;
const BOX = 'background-color: rgba(30, 30, 36, 0.92); color: white; border-radius: 12px; padding: 8px 14px;';
// A short tap only stops an answer, and needs no words on the screen.
const STATUS_MS = 250;
// What the user wants to know while nothing else is on the screen: does it still listen?
const STATUS = {
    listening: {text: 'Listening…', icon: 'audio-input-microphone-symbolic', color: '#ff8a80'},
    thinking: {text: 'Heard you. Thinking…', icon: 'content-loading-symbolic', color: 'white'},
    dictating: {text: 'Listening to your dictation…', icon: 'audio-input-microphone-symbolic', color: '#ff8a80'},
    writing: {text: 'Heard you. Writing it down…', icon: 'document-edit-symbolic', color: 'white'},
};

export class Subtitles {
    constructor(scale, onChosen) {
        this._scale = scale;
        this._onChosen = onChosen;
        this._caption = null;
        this._offers = null;
        this._status = null;
        this._statusTimer = 0;
    }

    get isEmpty() {
        return this._caption === null && this._offers === null;
    }

    say(text, monitor) {
        this.hideStatus();
        this.clear();
        this._caption = new St.Label({text, reactive: false, style: `${BOX} font-size: 17px; text-align: center;`});
        this._caption.clutter_text.line_wrap = true;
        this._caption.clutter_text.line_wrap_mode = Pango.WrapMode.WORD_CHAR;
        this._caption.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
        Main.uiGroup.add_child(this._caption);
        this._place(this._caption, monitor, monitor.y + monitor.height - MARGIN * this._scale);
    }

    /** Says whether Linux Buddy listens or has stopped to. */
    showStatus(phase, monitor) {
        const isUpdate = this._status !== null;
        this.hideStatus();
        const show = () => {
            const {text, icon, color} = STATUS[phase];
            this._status = new St.BoxLayout({reactive: false, style: `${BOX} font-size: 17px; spacing: 9px;`});
            this._status.add_child(new St.Icon({icon_name: icon, icon_size: 18, style: `color: ${color};`}));
            this._status.add_child(new St.Label({text, y_align: Clutter.ActorAlign.CENTER}));
            Main.uiGroup.add_child(this._status);
            this._place(this._status, monitor, monitor.y + monitor.height - MARGIN * this._scale);
        };
        if (isUpdate) {
            show();
            return;
        }
        this._statusTimer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, STATUS_MS, () => {
            this._statusTimer = 0;
            show();
            return GLib.SOURCE_REMOVE;
        });
    }

    hideStatus() {
        if (this._statusTimer)
            GLib.source_remove(this._statusTimer);
        this._statusTimer = 0;
        this._status?.destroy();
        this._status = null;
    }

    /** The last sentence stays, with the questions below it. */
    offer(questions, monitor) {
        this._offers?.destroy();
        this._offers = null;
        if (questions.length === 0)
            return;
        this._offers = new St.BoxLayout({
            orientation: Clutter.Orientation.VERTICAL,
            style: `spacing: ${GAP}px;`,
        });
        for (const question of questions) {
            const button = new St.Button({
                label: question,
                accessible_name: question,
                x_align: Clutter.ActorAlign.CENTER,
                style: `${BOX} font-size: 15px; border: 1px solid rgba(255, 255, 255, 0.35);`,
            });
            button.connect('clicked', () => this._onChosen(question));
            this._offers.add_child(button);
        }
        // Chrome takes clicks, unlike the caption.
        Main.layoutManager.addTopChrome(this._offers);
        const top = this._place(this._offers, monitor, monitor.y + monitor.height - MARGIN * this._scale);
        if (this._caption)
            this._place(this._caption, monitor, top - GAP * this._scale);
    }

    /** Centres the actor above `bottom` and returns its upper edge. */
    _place(actor, monitor, bottom) {
        const width = Math.ceil(Math.min(actor.get_preferred_width(-1)[1], monitor.width * MAX_WIDTH_SHARE));
        actor.width = width;
        const height = actor.get_preferred_height(width)[1];
        const top = Math.round(Math.max(monitor.y, bottom - height));
        actor.set_position(Math.round(monitor.x + (monitor.width - width) / 2), top);
        return top;
    }

    clear() {
        this._caption?.destroy();
        this._offers?.destroy();
        this._caption = null;
        this._offers = null;
    }

    destroy() {
        this.hideStatus();
        this.clear();
    }
}
