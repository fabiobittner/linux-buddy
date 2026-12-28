// Lets the keys of Lucilius Jr. work while a menu of the desktop is open, such as the calendar.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

// GNOME registers the keys that apps ask for under this name.
const REGISTRAR = 'org.freedesktop.impl.portal.desktop.gnome';

let changed = new Map();

/** Call it whenever keys were registered. The lock screen and password windows stay closed to them. */
export async function allowInMenus() {
    let owner;
    try {
        const reply = await Gio.DBus.session.call('org.freedesktop.DBus', '/org/freedesktop/DBus',
            'org.freedesktop.DBus', 'GetNameOwner', new GLib.Variant('(s)', [REGISTRAR]), null,
            Gio.DBusCallFlags.NONE, -1, null);
        [owner] = reply.deepUnpack();
    } catch (error) {
        console.debug(`Lucilius Jr.: nobody registers keys: ${error.message}`);
        return;
    }
    // GNOME offers no public way. If this changes, the keys work like those of any other app.
    for (const [action, sender] of Main.shellDBusService?._grabbedAccelerators ?? []) {
        const name = Meta.external_binding_name_for_action(action);
        const modes = Main.wm._allowedKeybindings?.[name];
        if (sender !== owner || modes === undefined || changed.has(name))
            continue;
        changed.set(name, modes);
        Main.wm.allowKeybinding(name, modes | Shell.ActionMode.POPUP);
    }
}

/** Closes an open menu, because it keeps the keyboard away from the app below. */
export function closeMenu() {
    const menu = Main.panel.menuManager?.activeMenu;
    if (!menu)
        return false;
    menu.close();
    return true;
}

export function restore() {
    for (const [name, modes] of changed)
        Main.wm.allowKeybinding(name, modes);
    changed = new Map();
}
