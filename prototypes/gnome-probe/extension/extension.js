// Prototype overlay for GNOME Shell. It does three things only:
// draw the buddy, report where the pointer is, and fly the buddy to a spot.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const OBJECT_PATH = '/org/linuxbuddy/Probe';
const INTERFACE = `
<node>
  <interface name="org.linuxbuddy.Probe">
    <method name="GetState"><arg type="s" direction="out" name="json"/></method>
    <method name="PointAt">
      <arg type="u" direction="in" name="monitor"/>
      <arg type="d" direction="in" name="x"/>
      <arg type="d" direction="in" name="y"/>
      <arg type="s" direction="in" name="label"/>
    </method>
    <method name="Follow"/>
    <signal name="Arrived"><arg type="d" name="x"/><arg type="d" name="y"/></signal>
  </interface>
</node>`;

const BUDDY_SIZE = 28;
// Resting place, below and right of the pointer.
const FOLLOW_OFFSET = 18;

export default class BuddyProbeExtension extends Extension {
    enable() {
        this._mode = 'following';
        this._tip = {x: 0, y: 0};
        this._scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;

        // reactive: false is what lets clicks fall through to the app below.
        this._buddy = new St.DrawingArea({
            reactive: false,
            width: BUDDY_SIZE * this._scale,
            height: BUDDY_SIZE * this._scale,
        });
        this._buddy.connect('repaint', area => this._drawBuddy(area));
        this._bubble = new St.Label({
            reactive: false,
            visible: false,
            style: 'background-color: #2f7bff; color: white; border-radius: 10px; padding: 6px 10px; font-weight: bold;',
        });
        // Added straight to uiGroup: it stays above windows and full-screen apps.
        for (const actor of [this._bubble, this._buddy])
            Main.uiGroup.add_child(actor);

        // Fires only when the pointer moves, so an idle desktop costs nothing.
        this._cursorTracker = global.backend.get_cursor_tracker();
        // Versions that stop tracking an unwatched pointer have these methods.
        this._cursorTracker.track_position?.();
        this._cursorSignal = this._cursorTracker.connect('position-invalidated', () => {
            if (this._mode === 'following')
                this._followPointer(...global.get_pointer());
        });
        this._followPointer(...global.get_pointer());

        this._dbus = Gio.DBusExportedObject.wrapJSObject(INTERFACE, this);
        this._dbus.export(Gio.DBus.session, OBJECT_PATH);
    }

    disable() {
        this._dbus?.unexport();
        this._dbus = null;
        this._stopFlight();
        this._cursorTracker.disconnect(this._cursorSignal);
        this._cursorTracker.untrack_position?.();
        this._cursorTracker = null;
        this._buddy.destroy();
        this._bubble.destroy();
        this._buddy = null;
        this._bubble = null;
    }

    // --- D-Bus methods ---

    GetState() {
        const [x, y] = global.get_pointer();
        return JSON.stringify({
            pointer: {x, y},
            pointerMonitor: global.display.get_current_monitor(),
            buddyTip: this._tip,
            mode: this._mode,
            monitors: Main.layoutManager.monitors.map(m => ({
                index: m.index, x: m.x, y: m.y,
                width: m.width, height: m.height,
                scale: global.display.get_monitor_scale(m.index),
            })),
        });
    }

    // x and y run from 0 to 1 across one monitor, so display scaling and
    // screenshot size never enter into the calculation.
    PointAt(monitorIndex, x, y, label) {
        const monitor = Main.layoutManager.monitors[monitorIndex];
        if (!monitor)
            throw new Error(`No monitor ${monitorIndex}`);
        const clamp = v => Math.min(Math.max(v, 0), 1);
        const target = {
            x: monitor.x + clamp(x) * (monitor.width - 1),
            y: monitor.y + clamp(y) * (monitor.height - 1),
        };
        this._fly(target, () => {
            this._showBubble(label, monitor);
            this._dbus?.emit_signal('Arrived', new GLib.Variant('(dd)', [target.x, target.y]));
        });
    }

    Follow() {
        this._stopFlight();
        this._bubble.hide();
        this._mode = 'following';
        this._followPointer(...global.get_pointer());
    }

    // --- Drawing and movement ---

    _drawBuddy(area) {
        const cr = area.get_context();
        const [w, h] = area.get_surface_size();
        // The tip sits exactly at the top left corner of the actor.
        cr.moveTo(0, 0);
        cr.lineTo(w * 0.92, h * 0.42);
        cr.lineTo(w * 0.42, h * 0.92);
        cr.closePath();
        cr.setSourceRGBA(0.18, 0.48, 1, 1);
        cr.fill();
        cr.$dispose();
    }

    _moveTip(x, y) {
        this._tip = {x, y};
        this._buddy.set_position(Math.round(x), Math.round(y));
    }

    _followPointer(x, y) {
        const offset = FOLLOW_OFFSET * this._scale;
        this._moveTip(x + offset, y + offset);
    }

    _fly(target, onArrived) {
        this._stopFlight();
        this._bubble.hide();
        this._mode = 'flying';
        for (const actor of [this._bubble, this._buddy])
            Main.uiGroup.set_child_above_sibling(actor, null);
        const start = {...this._tip};
        const distance = Math.hypot(target.x - start.x, target.y - start.y);
        // A curve that lifts the middle of the path. Path and timing are adapted from
        // Clicky (MIT), see THIRD_PARTY_NOTICES.md.
        const control = {
            x: (start.x + target.x) / 2,
            y: (start.y + target.y) / 2 - Math.min(distance * 0.2, 80),
        };
        this._flight = new Clutter.Timeline({
            actor: this._buddy,
            duration: Math.min(Math.max(distance / 0.8, 600), 1400),
            progress_mode: Clutter.AnimationMode.EASE_IN_OUT_CUBIC,
        });
        this._flight.connect('new-frame', timeline => {
            const t = timeline.get_progress();
            const u = 1 - t;
            this._moveTip(
                u * u * start.x + 2 * u * t * control.x + t * t * target.x,
                u * u * start.y + 2 * u * t * control.y + t * t * target.y);
        });
        this._flight.connect('completed', () => {
            this._flight = null;
            this._mode = 'pointing';
            this._moveTip(target.x, target.y);
            onArrived();
        });
        this._flight.start();
    }

    _stopFlight() {
        this._flight?.stop();
        this._flight = null;
    }

    _showBubble(label, monitor) {
        if (!label)
            return;
        this._bubble.text = label;
        this._bubble.show();
        const [, width] = this._bubble.get_preferred_width(-1);
        const [, height] = this._bubble.get_preferred_height(-1);
        const gap = BUDDY_SIZE * this._scale;
        // Keep the bubble on the same monitor as the target.
        const maxX = monitor.x + monitor.width - width;
        const maxY = monitor.y + monitor.height - height;
        this._bubble.set_position(
            Math.round(Math.max(monitor.x, Math.min(this._tip.x + gap, maxX))),
            Math.round(Math.max(monitor.y, Math.min(this._tip.y + gap, maxY))));
    }
}
