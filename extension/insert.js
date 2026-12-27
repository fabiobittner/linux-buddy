// Writes dictated text into the app that has the keyboard focus.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {MODIFIERS} from './hold.js';
import {closeMenu} from './keys.js';

const MAX_LENGTH = 20_000;
const KEY_CHECK_MS = 30;
const KEY_CHECKS = 100;
// The app below a menu gets the keyboard back a moment after the menu has closed.
const MENU_MS = 400;
// Apps fetch the clipboard only after they have seen the key.
const RESTORE_MS = 700;

let keyboard = null;

export function insertText(text) {
    // Text can never press Enter or any other key, so dictation can't start a command by itself.
    const plain = text.replace(/\p{Cc}/gu, ' ').slice(0, MAX_LENGTH);
    if (closeMenu()) {
        GLib.timeout_add(GLib.PRIORITY_DEFAULT, MENU_MS, () => {
            write(plain);
            return GLib.SOURCE_REMOVE;
        });
        return;
    }
    write(plain);
}

function write(plain) {
    if (Main.inputMethod.currentFocus) {
        Main.inputMethod.commit(plain);
        return;
    }
    // Older apps, and those that run through XWayland, have no text input that GNOME can reach.
    whenKeysAreReleased(() => paste(plain));
}

/** The user may still hold a part of the shortcut, which would change what the pasting key does. */
function whenKeysAreReleased(action) {
    let checks = 0;
    GLib.timeout_add(GLib.PRIORITY_DEFAULT, KEY_CHECK_MS, () => {
        const isHeld = (global.get_pointer()[2] & MODIFIERS) !== 0;
        if (isHeld && ++checks < KEY_CHECKS)
            return GLib.SOURCE_CONTINUE;
        action();
        return GLib.SOURCE_REMOVE;
    });
}

function paste(text) {
    const clipboard = St.Clipboard.get_default();
    const types = [St.ClipboardType.CLIPBOARD, St.ClipboardType.PRIMARY];
    const restores = [];
    let waiting = types.length;
    for (const type of types) {
        save(clipboard, type, restore => {
            restores.push(restore);
            if (--waiting > 0)
                return;
            // Terminals paste one of the two, all other apps the other.
            for (const target of types)
                clipboard.set_text(target, text);
            pressPaste();
            GLib.timeout_add(GLib.PRIORITY_DEFAULT, RESTORE_MS, () => {
                restores.forEach(action => action());
                return GLib.SOURCE_REMOVE;
            });
        });
    }
}

/** Reads what the user has copied, text or not, and hands over a function that puts it back. */
function save(clipboard, type, onSaved) {
    const formats = clipboard.get_mimetypes(type);
    const format = formats.find(name => name.startsWith('text/plain;charset=utf-8')) ??
        formats.find(name => name.startsWith('image/')) ?? formats[0];
    if (!format) {
        onSaved(() => clipboard.set_text(type, ''));
        return;
    }
    clipboard.get_content(type, format, (_clipboard, bytes) => {
        // The bytes are only lent until this function returns.
        const copy = new GLib.Bytes(bytes?.toArray() ?? []);
        onSaved(() => clipboard.set_content(type, format, copy));
    });
}

function pressPaste() {
    // Newer versions of GNOME keep the backend on the stage.
    const backend = global.stage.context?.get_backend?.() ?? Clutter.get_default_backend();
    keyboard ??= backend.get_default_seat().create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);
    const now = GLib.get_monotonic_time();
    for (const [key, state] of [
        [Clutter.KEY_Shift_L, Clutter.KeyState.PRESSED], [Clutter.KEY_Insert, Clutter.KeyState.PRESSED],
        [Clutter.KEY_Insert, Clutter.KeyState.RELEASED], [Clutter.KEY_Shift_L, Clutter.KeyState.RELEASED],
    ])
        keyboard.notify_keyval(now, key, state);
}

export function stop() {
    keyboard = null;
}
