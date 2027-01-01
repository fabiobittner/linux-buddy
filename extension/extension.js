// Draws the arrow of Linux Buddy, its marks on the screen and its picture board. They are shown only
// while the app runs, and only the app may control them.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Pango from 'gi://Pango';
import Shell from 'gi://Shell';
import St from 'gi://St';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {ChangeWatch} from './change.js';
import {BESIDE, Chase} from './chase.js';
import {CommandCard} from './command.js';
import {PictureBoard, ScreenMarks} from './drawing.js';
import {Figure} from './figure.js';
import {FinishWatch} from './finish.js';
import {Follower} from './follow.js';
import {Hold} from './hold.js';
import {Indicator, startPulse} from './indicator.js';
import {insertText, stop as stopInserting} from './insert.js';
import {allowInMenus, restore as restoreKeys} from './keys.js';
import {followAccent, getLook, setLook} from './look.js';
import {mayMove} from './motion.js';
import {Pen} from './pen.js';
import {colorOf, PHASES} from './phases.js';
import {ScrollWatch} from './scroll.js';
import {Subtitles} from './subtitles.js';
import {Trail} from './trail.js';
import {stopTyping, typeOut} from './typewriter.js';
import {TypeWatch} from './typing.js';

const CLIENT_NAME = 'org.linuxbuddy.Core';
const OBJECT_PATH = '/org/linuxbuddy/Overlay';
const INTERFACE = `
<node>
  <interface name="org.linuxbuddy.Overlay">
    <method name="GetState"><arg type="s" direction="out" name="json"/></method>
    <method name="GetTrail"><arg type="a(udd)" direction="out" name="positions"/></method>
    <method name="SetPhase"><arg type="s" direction="in" name="phase"/></method>
    <method name="Hear"><arg type="d" direction="in" name="loudness"/></method>
    <method name="PointAt">
      <arg type="u" direction="in" name="monitor"/>
      <arg type="d" direction="in" name="x"/>
      <arg type="d" direction="in" name="y"/>
      <arg type="s" direction="in" name="label"/>
    </method>
    <method name="SetLook">
      <arg type="d" direction="in" name="size"/>
      <arg type="b" direction="in" name="isAlwaysVisible"/>
      <arg type="b" direction="in" name="hasIcon"/>
    </method>
    <method name="SetRecent"><arg type="a(tssbb)" direction="in" name="entries"/></method>
    <method name="OpenBoard"><arg type="s" direction="in" name="title"/></method>
    <method name="CloseBoard"/>
    <method name="ShowCommand"><arg type="s" direction="in" name="command"/></method>
    <method name="HideCommand"/>
    <method name="Caption"><arg type="s" direction="in" name="text"/></method>
    <method name="Suggest"><arg type="as" direction="in" name="questions"/></method>
    <method name="KeysChanged"/>
    <method name="WatchTarget"/>
    <method name="RememberWindows"/>
    <method name="WatchScroll"/>
    <signal name="Scrolled"/>
    <method name="WatchKeys"><arg type="u" direction="in" name="pause"/></method>
    <signal name="Typed"/>
    <method name="WatchFinish">
      <arg type="u" direction="in" name="pause"/>
      <arg type="u" direction="in" name="patience"/>
    </method>
    <signal name="Finished"/>
    <method name="WatchChange"/>
    <method name="HasChanged"><arg type="b" direction="out" name="changed"/></method>
    <method name="IsSettled"><arg type="b" direction="out" name="settled"/></method>
    <method name="Insert"><arg type="s" direction="in" name="text"/></method>
    <method name="IsHeld"><arg type="b" direction="out" name="held"/></method>
    <signal name="KeysReleased"/>
    <signal name="TargetClicked"/>
    <signal name="MenuChosen">
      <arg type="s" name="choice"/>
      <arg type="t" name="entry"/>
    </signal>
    <signal name="SuggestionChosen"><arg type="s" name="question"/></signal>
    <method name="Draw">
      <arg type="i" direction="in" name="monitor"/>
      <arg type="s" direction="in" name="shape"/>
      <arg type="s" direction="in" name="color"/>
      <arg type="b" direction="in" name="isFilled"/>
      <arg type="a(dd)" direction="in" name="points"/>
      <arg type="s" direction="in" name="label"/>
    </method>
  </interface>
</node>`;

const BUDDY_SIZE = 20;
// Room for what reaches beyond the tip, as a share of the arrow's size.
const BUDDY_MARGIN = 0.2;
const MAX_LABEL_LENGTH = 60;
// The arrow turns completely only on longer ways. On a short one it would just twitch.
const FULL_TURN_DISTANCE = 200;
// It turns at the start and back at the end, in shares of the way.
const TURN_IN = 0.1;
const TURN_BACK = 0.2;
// Reaches its full turn at this speed on the way back to the mouse, in pixels per second.
const TURN_SPEED = 400;
// How long the arrow and the marks stay after the answer has been read.
const LINGER_SECONDS = 4;
// How long an arrow that is not needed any more stays next to the mouse.
const HIDE_MS = 1000;
const FADE_MS = 300;
// Suggestions need time to be read.
const SUGGESTIONS_SECONDS = 15;
// A click this close to the target counts. Buttons can be wide, and the arrow points at the middle.
const TARGET_RADIUS = 160;
const CLICK_CHECK_MS = 30;
// A new window needs a moment to open and to show its content.
const NEW_WINDOW_MS = 500;

// Must match OVERLAY_VERSION in src/desktop/gnome.rs. Counted up whenever the interface changes.
const VERSION = 18;
// Stands for the picture board where a monitor is expected.
const BOARD = -1;

// GNOME saves whether apps may share their text, but at-spi2-core 2.62 does not read that again at
// login. Brave and Chrome only look when they start, so this has to come before the first app.
const restoreSharing = settings => {
    if (!settings.get_boolean('toolkit-accessibility'))
        return;
    const parameters = new GLib.Variant('(ssv)', ['org.a11y.Status', 'IsEnabled', new GLib.Variant('b', true)]);
    Gio.DBus.session.call('org.a11y.Bus', '/org/a11y/bus', 'org.freedesktop.DBus.Properties', 'Set', parameters,
        null, Gio.DBusCallFlags.NONE, -1, null, (bus, result) => {
            try {
                bus.call_finish(result);
            } catch (error) {
                console.warn(`Linux Buddy could not ask apps to share their text: ${error.message}`);
            }
        });
};

/** Runs smoothly from 0 to 1 and stays there. */
const smooth = value => {
    const share = Math.min(1, Math.max(0, value));
    return share * share * (3 - 2 * share);
};

const shorten = text => [...text].slice(0, MAX_LABEL_LENGTH).join('');

export default class LinuxBuddyExtension extends Extension {
    enable() {
        this._client = null;
        this._indicator = null;
        this._recent = [];
        this._phase = 'idle';
        this._isPointing = false;
        // Whether the arrow is away from the mouse to draw.
        this._isDrawing = false;
        this._tip = {x: 0, y: 0};
        this._scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        this._interface = new Gio.Settings({schema_id: 'org.gnome.desktop.interface'});
        restoreSharing(this._interface);

        // reactive: false lets clicks fall through to the app below.
        this._buddy = new St.DrawingArea({reactive: false, visible: false});
        this._buddy.connect('repaint', area => this._draw(area));
        this._figure = new Figure(Main.uiGroup, this._buddy);
        // Whether the arrow is on a longer way back to the mouse.
        this._isReturning = false;
        // The clock comes from everything on the screen, because the arrow itself can lie outside of it.
        this._chase = new Chase(Main.uiGroup, () => this._restingPlace(),
            (x, y, speed, distance) => this._chaseTo(x, y, speed, distance));
        this._pen = new Pen(Main.uiGroup, this._scale, {
            tip: () => this._tip,
            move: (x, y) => this._moveTip(x, y),
            isBusy: () => Boolean(this._flight),
            starts: () => this._startDrawing(),
            stops: () => this._stopDrawing(),
        });
        this._bubble = new St.Label({reactive: false, visible: false});
        // While it is typed, the rest of the text lies outside without dots in its place.
        this._bubble.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
        this._applyLook();
        St.ThemeContext.get_for_stage(global.stage).connectObject('changed', () => {
            followAccent();
            this._applyLook();
        }, this);
        // Added straight to uiGroup: it stays above windows and full-screen apps.
        for (const actor of [this._bubble, this._buddy])
            Main.uiGroup.add_child(actor);

        this._follower = new Follower(() => this._scroll.before);
        this._marks = new ScreenMarks(this._scale, this._pen, this._follower);
        this._subtitles = new Subtitles(this._scale, question => this._emit('SuggestionChosen', new GLib.Variant('(s)', [question])));
        this._command = new CommandCard(this._scale);
        this._hold = new Hold(() => this._emit('KeysReleased', null));
        this._trail = new Trail(this._scale);
        this._scroll = new ScrollWatch(() => this._emit('Scrolled', null));
        this._change = new ChangeWatch();
        this._finish = new FinishWatch(() => this._emit('Finished', null));
        this._typing = new TypeWatch(() => this._emit('Typed', null));
        this._board = null;
        // Whether the current answer uses the board, and whether the user closed it meanwhile.
        this._isBoardInUse = false;
        this._isBoardUnwanted = false;

        // Fires only when the pointer moves, so an idle desktop costs nothing.
        this._cursorTracker = global.backend.get_cursor_tracker();
        // Versions that stop tracking an unwatched pointer have these methods.
        this._cursorTracker.track_position?.();
        this._cursorSignal = this._cursorTracker.connect('position-invalidated', () => {
            this._typing.mouseMoved();
            this._follow();
        });

        this._startingApps = new Set();
        this._newWindowTime = 0;
        Shell.AppSystem.get_default().connectObject('app-state-changed', (_system, app) => {
            if (app.state === Shell.AppState.STARTING)
                this._startingApps.add(app.id);
            else
                this._startingApps.delete(app.id);
        }, this);
        global.display.connectObject('window-created',
            () => { this._newWindowTime = GLib.get_monotonic_time(); }, this);

        this._dbus = Gio.DBusExportedObject.wrapJSObject(INTERFACE, this);
        this._dbus.export(Gio.DBus.session, OBJECT_PATH);
        this._watch = Gio.bus_watch_name(Gio.BusType.SESSION, CLIENT_NAME, Gio.BusNameWatcherFlags.NONE,
            (_connection, _name, owner) => this._clientAppeared(owner),
            () => this._clientVanished());
    }

    disable() {
        Gio.bus_unwatch_name(this._watch);
        Shell.AppSystem.get_default().disconnectObject(this);
        global.display.disconnectObject(this);
        St.ThemeContext.get_for_stage(global.stage).disconnectObject(this);
        this._dbus.unexport();
        this._dbus = null;
        this._stopWatching();
        this._cancelHiding();
        this._stopMoving();
        this._cursorTracker.disconnect(this._cursorSignal);
        this._cursorTracker.untrack_position?.();
        this._cursorTracker = null;
        this._pen.finish();
        this._pen = null;
        this._closeBoard();
        this._marks.destroy();
        this._marks = null;
        this._stopFollowing();
        this._follower = null;
        this._subtitles.destroy();
        this._command.destroy();
        this._command = null;
        this._hold.destroy();
        this._hold = null;
        this._trail.destroy();
        this._trail = null;
        this._scroll.forget();
        this._scroll = null;
        this._typing.stop();
        this._typing = null;
        this._change.stop();
        this._change = null;
        this._finish.stop();
        this._finish = null;
        stopInserting();
        restoreKeys();
        this._subtitles = null;
        this._removeIndicator();
        this._chase.stop();
        this._chase = null;
        this._figure.stop();
        this._figure = null;
        stopTyping(this._bubble);
        this._buddy.destroy();
        this._bubble.destroy();
        this._buddy = null;
        this._bubble = null;
        this._interface = null;
        this._client = null;
    }

    _clientAppeared(owner) {
        this._client = owner;
        this._updateIndicator();
        this._setPhase('idle');
        this._returnToPointer();
        if (getLook().isAlwaysVisible)
            this._showBuddy();
    }

    _clientVanished() {
        this._client = null;
        this._recent = [];
        this._removeIndicator();
        this._stopWatching();
        this._closeBoard();
        this._marks?.clear();
        this._subtitles?.clear();
        this._command?.hide();
        this._hold?.stop();
        this._trail?.clear();
        this._scroll?.forget();
        this._typing?.stop();
        this._change?.stop();
        this._finish?.stop();
        this._returnToPointer();
        this._cancelHiding();
        this._chase?.stop();
        this._buddy?.hide();
    }

    // --- D-Bus methods. The Async suffix hands over the caller, so that it can be checked. ---

    GetStateAsync(_params, invocation) {
        this._answer(invocation, () => new GLib.Variant('(s)', [JSON.stringify({
            version: VERSION,
            pointerMonitor: global.display.get_current_monitor(),
            window: global.display.focus_window?.title ?? null,
            monitors: Main.layoutManager.monitors.map(m => ({
                index: m.index, x: m.x, y: m.y, width: m.width, height: m.height,
            })),
        })]));
    }

    // Where the mouse went while the user was speaking, ending with where it is now.
    GetTrailAsync(_params, invocation) {
        this._answer(invocation, () => {
            const [x, y] = global.get_pointer();
            const positions = [];
            for (const [px, py] of [...this._trail.points, [x, y]]) {
                const monitor = Main.layoutManager.monitors.find(m =>
                    px >= m.x && px < m.x + m.width && py >= m.y && py < m.y + m.height);
                if (monitor)
                    positions.push([monitor.index, (px - monitor.x) / monitor.width, (py - monitor.y) / monitor.height]);
            }
            return new GLib.Variant('(a(udd))', [positions]);
        });
    }

    SetPhaseAsync([phase], invocation) {
        this._answer(invocation, () => {
            if (!Object.hasOwn(PHASES, phase))
                throw new Error('unknown phase');
            this._setPhase(phase);
            if (phase === 'listening' || phase === 'dictating') {
                // GNOME may have registered the keys again since the last time.
                allowInMenus().catch(logError);
                this._hold.start();
            } else {
                this._hold.end();
            }
            if (phase === 'listening')
                this._trail.start(getLook().rgb);
            else
                this._trail.stop();
            // While it speaks and waits, a click at the arrow counts.
            if (phase !== 'speaking' && phase !== 'waiting')
                this._stopWatching();
            if (phase !== 'speaking' && phase !== 'waitingForScroll')
                this._scroll.stop();
            if (phase !== 'thinking' && phase !== 'speaking')
                this._change.stop();
            if (phase !== 'speaking' && phase !== 'waitingForEnd')
                this._finish.stop();
            // They may type before the whole answer is there.
            if (phase === 'speaking')
                this._typing.start();
            else if (phase !== 'waitingForKeys')
                this._typing.stop();
            // The last sentence could cover the line that they type in.
            if (phase === 'waitingForKeys' && this._command.isVisible)
                this._subtitles.clear();
            if (['listening', 'thinking', 'dictating', 'writing'].includes(phase)) {
                this._isBoardInUse = false;
                this._isBoardUnwanted = false;
                this._marks.clear();
                this._subtitles.clear();
                this._returnToPointer();
            }
            if (phase === 'idle') {
                // The answer is over, so a picture from the history may open again.
                this._isBoardUnwanted = false;
                this._scroll.forget();
                if (this._isPointing || !this._marks.isEmpty || !this._subtitles.isEmpty)
                    this._returnLater();
                if (!this._pen.isDrawing)
                    this._stopDrawing();
            }
        });
    }

    // How loud the user speaks, from 0 to 1, many times a second.
    HearAsync([loudness], invocation) {
        this._answer(invocation, () => {
            if (!(loudness >= 0 && loudness <= 1))
                throw new Error('the loudness is out of range');
            this._figure.hear(loudness);
        });
    }

    SetLookAsync([size, isAlwaysVisible, hasIcon], invocation) {
        this._answer(invocation, () => {
            setLook(size, isAlwaysVisible, hasIcon);
            this._applyLook();
            this._updateIndicator();
            // Shows the new look for a moment, even if the arrow hides itself.
            this._showBuddy();
            this._hideLater();
        });
    }

    // The last questions with their answers, newest first.
    SetRecentAsync([entries], invocation) {
        this._answer(invocation, () => {
            this._recent = entries.map(([id, question, answer, hasPicture, hasCommand]) =>
                ({id, question, answer, hasPicture, hasCommand}));
            this._indicator?.showRecent(this._recent);
        });
    }

    // x and y run from 0 to 1 across one monitor, so display scaling never matters.
    PointAtAsync([index, x, y, label], invocation) {
        this._answer(invocation, () => {
            const monitor = Main.layoutManager.monitors[index];
            if (!monitor)
                throw new Error('unknown monitor');
            if (![x, y].every(value => value >= 0 && value <= 1))
                throw new Error('the spot is outside the monitor');
            const target = {
                x: monitor.x + x * (monitor.width - 1),
                y: monitor.y + y * (monitor.height - 1),
            };
            this._closeOldBoard();
            this._target = {...target, label: shorten(label), monitor};
            this._isPointing = true;
            this._updateShape();
            this._followTarget();
            this._hideBubble();
            this._cancelReturn();
            this._watchClicks();
            // What Claude drew before comes first.
            if (!this._pen.isDrawing)
                this._flyToTarget();
        });
    }

    OpenBoardAsync([title], invocation) {
        this._answer(invocation, () => {
            if (!this._isBoardUnwanted)
                this._openBoard(shorten(title));
        });
    }

    CloseBoardAsync(_params, invocation) {
        this._answer(invocation, () => this._closeBoard());
    }

    // x and y of each point run from 0 to 1 across the monitor, or across the board.
    DrawAsync([index, shape, color, isFilled, points, label], invocation) {
        this._answer(invocation, () => {
            const mark = {shape, color, isFilled, points, label: shorten(label)};
            if (index !== BOARD) {
                const monitor = Main.layoutManager.monitors[index];
                if (!monitor)
                    throw new Error('unknown monitor');
                this._closeOldBoard();
                this._marks.draw(monitor, mark);
                // The new mark lies on top, but the arrow may still draw the one before.
                this._raise();
            } else if (!this._isBoardUnwanted) {
                if (!this._board)
                    this._openBoard('');
                this._isBoardInUse = true;
                this._board.draw(mark);
            }
        });
    }

    // Stays until the app hides it or the user closes it, also during the next question.
    ShowCommandAsync([command], invocation) {
        this._answer(invocation, () => {
            this._command.show(command, this._isPointing ? this._target : null);
            this._raise();
        });
    }

    HideCommandAsync(_params, invocation) {
        this._answer(invocation, () => this._command.hide());
    }

    CaptionAsync([text], invocation) {
        this._answer(invocation, () => this._subtitles.say(text, Main.layoutManager.currentMonitor));
    }

    SuggestAsync([questions], invocation) {
        this._answer(invocation, () => {
            this._subtitles.offer(questions.slice(0, 3).map(shorten), Main.layoutManager.currentMonitor);
            this._returnLater(SUGGESTIONS_SECONDS);
        });
    }

    InsertAsync([text], invocation) {
        this._answer(invocation, () => insertText(text));
    }

    // Whether the user surely still holds the keys.
    IsHeldAsync(_params, invocation) {
        this._answer(invocation, () => new GLib.Variant('(b)', [this._hold.isHeld]));
    }

    // The app has registered its keys again.
    KeysChangedAsync(_params, invocation) {
        this._answer(invocation, () => {
            allowInMenus().catch(logError);
        });
    }

    // Reports a click near the spot that the arrow points to, also one from before this call.
    WatchTargetAsync(_params, invocation) {
        this._answer(invocation, () => {
            if (!this._target)
                throw new Error('the arrow points at nothing');
            this._isClickWanted = true;
            this._reportClick();
        });
    }

    // The app has just taken the picture that Claude gets.
    RememberWindowsAsync(_params, invocation) {
        this._answer(invocation, () => this._scroll.remember());
    }

    WatchScrollAsync(_params, invocation) {
        this._answer(invocation, () => this._scroll.start());
    }

    // Reports once the user has pressed a key and then none for this many milliseconds.
    WatchKeysAsync([pause], invocation) {
        this._answer(invocation, () => this._typing.report(pause));
    }

    // Reports once the window that was in front has shown something new and then stood still for `pause`
    // milliseconds, or after `patience` milliseconds.
    WatchFinishAsync([pause, patience], invocation) {
        this._answer(invocation, () => {
            // The first one is the window in front.
            const [[window, before] = []] = this._scroll.before;
            this._finish.start(window, before, pause, patience);
        });
    }

    // Looks out for a page that loads or anything else that appears after the last picture.
    WatchChangeAsync(_params, invocation) {
        this._answer(invocation, () => this._change.start(this._scroll.before));
    }

    HasChangedAsync(_params, invocation) {
        this._answer(invocation, () => new GLib.Variant('(b)', [this._change.hasChanged]));
    }

    // Whether nothing is opening or loading any more.
    IsSettledAsync(_params, invocation) {
        this._answer(invocation, () => {
            const age = (GLib.get_monotonic_time() - this._newWindowTime) / 1000;
            return new GLib.Variant('(b)', [this._startingApps.size === 0 && age > NEW_WINDOW_MS && this._change.isSettled]);
        });
    }

    // Looks at the mouse buttons only while the arrow points at something.
    _watchClicks() {
        this._stopWatching();
        let isPressed = (global.get_pointer()[2] & Clutter.ModifierType.BUTTON1_MASK) !== 0;
        this._watchTimer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, CLICK_CHECK_MS, () => {
            const [x, y, state] = global.get_pointer();
            const wasPressed = isPressed;
            isPressed = (state & Clutter.ModifierType.BUTTON1_MASK) !== 0;
            const distance = Math.hypot(x - this._target.x, y - this._target.y);
            if (!wasPressed || isPressed || distance > TARGET_RADIUS * this._scale)
                return GLib.SOURCE_CONTINUE;
            this._watchTimer = 0;
            this._hasClicked = true;
            this._reportClick();
            return GLib.SOURCE_REMOVE;
        });
    }

    _reportClick() {
        if (this._hasClicked && this._isClickWanted)
            this._emit('TargetClicked', null);
    }

    _stopWatching() {
        if (this._watchTimer)
            GLib.source_remove(this._watchTimer);
        this._watchTimer = 0;
        this._hasClicked = false;
        this._isClickWanted = false;
    }

    // Goes to the app only, not to everyone on the bus.
    _emit(signal, parameters) {
        if (this._client)
            Gio.DBus.session.emit_signal(this._client, OBJECT_PATH, 'org.linuxbuddy.Overlay', signal, parameters);
    }

    _openBoard(title) {
        this._closeBoard();
        this._isBoardInUse = true;
        const monitor = Main.layoutManager.currentMonitor;
        const [pointerX] = global.get_pointer();
        this._board = new PictureBoard(title, monitor, pointerX, this._scale, this._pen, () => {
            // Closed by hand, so the rest of this answer must not open it again.
            this._isBoardUnwanted = true;
            this._closeBoard();
            this._pen.finish();
            this._returnFromDrawing();
        });
    }

    // The picture of an earlier answer must not cover what this answer shows.
    _closeOldBoard() {
        if (!this._isBoardInUse)
            this._closeBoard();
    }

    _closeBoard() {
        this._board?.destroy();
        this._board = null;
    }

    _answer(invocation, action) {
        if (this._client === null || invocation.get_sender() !== this._client) {
            invocation.return_dbus_error('org.freedesktop.DBus.Error.AccessDenied',
                'Only the Linux Buddy app may use this');
            return;
        }
        try {
            invocation.return_value(action() ?? null);
        } catch (error) {
            invocation.return_dbus_error('org.freedesktop.DBus.Error.InvalidArgs', error.message);
        }
    }

    // --- Icon in the top bar ---

    _updateIndicator() {
        if (!getLook().hasIcon) {
            this._removeIndicator();
            return;
        }
        if (!this._indicator) {
            this._indicator = new Indicator(this.path,
                (choice, entry = 0) => this._emit('MenuChosen', new GLib.Variant('(st)', [choice, entry])));
            this._indicator.showRecent(this._recent);
            Main.panel.addToStatusArea(this.uuid, this._indicator);
        }
        this._indicator.showPhase(this._phase);
        this._indicator.showLook(getLook());
    }

    _removeIndicator() {
        this._indicator?.destroy();
        this._indicator = null;
    }

    // --- Drawing ---

    _showBuddy() {
        this._cancelHiding();
        this._buddy.remove_transition('opacity');
        this._buddy.opacity = 255;
        this._follow();
        this._buddy.show();
        this._showTargetOnly();
    }

    // The arrow keeps out of the way while nobody needs it, unless the user wants to see it.
    _hideLater() {
        this._cancelHiding();
        if (this._phase !== 'idle' || this._isPointing || this._isDrawing || getLook().isAlwaysVisible)
            return;
        this._hideTimer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, HIDE_MS, () => {
            this._hideTimer = 0;
            this._buddy.ease({
                opacity: 0, duration: FADE_MS, mode: Clutter.AnimationMode.EASE_OUT_QUAD,
                onComplete: () => this._buddy.hide(),
            });
            return GLib.SOURCE_REMOVE;
        });
    }

    _cancelHiding() {
        if (this._hideTimer)
            GLib.source_remove(this._hideTimer);
        this._hideTimer = 0;
    }

    _setPhase(phase) {
        this._phase = phase;
        this._indicator?.showPhase(phase);
        this._buddy.queue_repaint();
        this._buddy.remove_transition('opacity');
        this._buddy.opacity = 255;
        if (phase === 'idle')
            this._hideLater();
        else
            this._showBuddy();
        this._updateShape();
        if (PHASES[phase].pulse && this._figure.shape === 'arrow')
            startPulse(this._buddy);
    }

    /** It is an arrow whenever it shows or draws something, also while Claude still thinks about the rest. */
    _updateShape() {
        const shape = PHASES[this._phase].shape ?? 'arrow';
        this._figure.show(this._isPointing || this._isDrawing || !mayMove() ? 'arrow' : shape);
        // The ring spins instead of fading in and out.
        if (this._figure.shape !== 'arrow') {
            this._buddy.remove_transition('opacity');
            this._buddy.opacity = 255;
        }
    }

    _draw(area) {
        const cr = area.get_context();
        const [surfaceWidth] = area.get_surface_size();
        const width = surfaceWidth / (1 + 2 * BUDDY_MARGIN);
        cr.translate(width * BUDDY_MARGIN, width * BUDDY_MARGIN);
        this._figure.draw(cr, width, colorOf(this._phase, getLook()));
        cr.$dispose();
    }

    _applyLook() {
        const {color, size} = getLook();
        const pixels = Math.round(BUDDY_SIZE * size * this._scale);
        this._margin = pixels * BUDDY_MARGIN;
        this._buddy.set_size(pixels + 2 * this._margin, pixels + 2 * this._margin);
        // Turns around its tip, which stays on the way.
        const pivot = BUDDY_MARGIN / (1 + 2 * BUDDY_MARGIN);
        this._buddy.set_pivot_point(pivot, pivot);
        this._moveTip(this._tip.x, this._tip.y);
        this._buddy.queue_repaint();
        this._bubble.style = `background-color: ${color}; color: white; border-radius: 99px; padding: 6px 14px; font-weight: 600;`;
    }

    _showBubble(label, monitor) {
        if (!label)
            return;
        // While the page scrolls, it only moves along.
        const isNew = !this._bubble.visible || this._bubble.text !== label;
        if (isNew) {
            stopTyping(this._bubble);
            this._bubble.text = label;
            this._bubble.show();
            this._bubbleSize = [this._bubble.get_preferred_width(-1)[1], this._bubble.get_preferred_height(-1)[1]];
            typeOut(this._bubble, {grows: true});
        }
        const [width, height] = this._bubbleSize;
        const gap = BUDDY_SIZE * getLook().size * this._scale;
        // Keep the bubble on the same monitor as the target.
        const maxX = monitor.x + monitor.width - width;
        const maxY = monitor.y + monitor.height - height;
        this._bubble.set_position(
            Math.round(Math.max(monitor.x, Math.min(this._tip.x + gap, maxX))),
            Math.round(Math.max(monitor.y, Math.min(this._tip.y + gap, maxY))));
    }

    _hideBubble() {
        if (!this._bubble)
            return;
        stopTyping(this._bubble);
        this._bubble.hide();
    }

    // --- Movement ---

    /** On a longer way back to the mouse, the arrow turns like in any other flight. */
    _chaseTo(x, y, speed, distance) {
        this._moveTip(x, y);
        if (!this._isReturning)
            return;
        if (distance === 0 || this._figure.shape !== 'arrow') {
            this._isReturning = false;
            this._figure.straighten();
            return;
        }
        const share = smooth(distance / (FULL_TURN_DISTANCE * this._scale))
            * smooth(Math.hypot(speed.x, speed.y) / (TURN_SPEED * this._scale));
        this._figure.head(speed.x, speed.y, share);
    }

    _moveTip(x, y) {
        this._tip = {x, y};
        this._buddy.set_position(Math.round(x - this._margin), Math.round(y - this._margin));
    }

    _follow() {
        if (this._phase === 'listening')
            this._trail?.add(global.get_pointer());
        if (this._isPointing || this._isDrawing || this._client === null)
            return;
        if (this._buddy.visible && mayMove()) {
            if (!this._chase.isRunning) {
                const {x, y} = this._restingPlace();
                this._isReturning = Math.hypot(x - this._tip.x, y - this._tip.y) > FULL_TURN_DISTANCE * this._scale;
            }
            this._chase.run(this._tip);
            return;
        }
        this._stopChase();
        const {x, y} = this._restingPlace();
        this._moveTip(x, y);
    }

    _restingPlace() {
        const [x, y] = global.get_pointer();
        const pointerSize = this._interface.get_int('cursor-size') * this._scale;
        return {x: x + BESIDE.right * pointerSize, y: y + BESIDE.down * pointerSize};
    }

    _returnToPointer() {
        this._stopMoving();
        this._pen?.finish();
        this._isDrawing = false;
        this._hideBubble();
        this._isPointing = false;
        this._updateShape();
        this._stopWatching();
        this._stopFollowing();
        this._target = null;
        this._follow();
        if (this._buddy)
            this._hideLater();
    }

    _returnLater(seconds = LINGER_SECONDS) {
        this._cancelReturn();
        this._returnTimer = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, seconds, () => {
            this._returnTimer = 0;
            this._subtitles.clear();
            this._marks.fadeOut();
            this._returnToPointer();
            return GLib.SOURCE_REMOVE;
        });
    }

    _cancelReturn() {
        if (this._returnTimer)
            GLib.source_remove(this._returnTimer);
        this._returnTimer = 0;
    }

    _stopChase() {
        this._chase.stop();
        if (this._isReturning)
            this._figure.straighten();
        this._isReturning = false;
    }

    _stopMoving() {
        this._cancelReturn();
        this._flight?.stop();
        this._flight = null;
        this._figure?.straighten();
    }

    _startDrawing() {
        this._isDrawing = true;
        this._updateShape();
        this._stopChase();
        this._showBuddy();
        this._raise();
    }

    // Between two drawings of an answer, the arrow waits where it is, like a hand with a pen.
    _stopDrawing() {
        if (this._phase === 'idle' || this._isPointing)
            this._returnFromDrawing();
    }

    _returnFromDrawing() {
        if (!this._isDrawing)
            return;
        this._isDrawing = false;
        this._updateShape();
        if (this._isPointing)
            this._flyToTarget();
        else
            this._follow();
        this._hideLater();
    }

    _raise() {
        for (const actor of [this._bubble, this._buddy])
            Main.uiGroup.set_child_above_sibling(actor, null);
    }

    /** Keeps the arrow on its target while the user scrolls. */
    _followTarget() {
        this._stopFollowing();
        const target = this._target;
        const {x, y} = target;
        this._endFollowing = this._follower.add({left: x, right: x, top: y, bottom: y}, place => {
            if (place) {
                target.x = x + place.dx;
                target.y = y + place.dy;
            }
            target.isAway = place === null ||
                place.area !== null && (target.y < place.area.top || target.y >= place.area.bottom);
            // A flight goes to where the target is by then.
            if (this._isPointing && !this._flight && !this._isDrawing) {
                this._moveTip(target.x, target.y);
                this._showBubble(target.label, target.monitor);
            }
            this._showTargetOnly();
        }, () => {
            this._stopFollowing();
            // The target itself stays, because the app may still wait for a click there.
            this._isPointing = false;
            this._hideBubble();
            if (this._isDrawing)
                return;
            this._updateShape();
            this._flight?.stop();
            this._flight = null;
            this._figure.straighten();
            this._showBuddy();
            this._hideLater();
        });
    }

    _stopFollowing() {
        this._endFollowing?.();
        this._endFollowing = null;
    }

    /** Hides the arrow while it points at something that the user has scrolled out of sight. */
    _showTargetOnly() {
        if (!this._isPointing || this._isDrawing)
            return;
        this._buddy.visible = !this._target.isAway;
        if (this._target.isAway)
            this._hideBubble();
    }

    _flyToTarget() {
        const {label, monitor} = this._target;
        this._fly(this._target, () => {
            this._showBubble(label, monitor);
            this._showTargetOnly();
        });
    }

    _fly(target, onArrived) {
        this._flight?.stop();
        this._showBuddy();
        this._stopChase();
        this._raise();
        if (!mayMove()) {
            this._moveTip(target.x, target.y);
            onArrived();
            return;
        }
        const start = {...this._tip};
        const distance = Math.hypot(target.x - start.x, target.y - start.y);
        // A curve that lifts the middle of the path. Path and timing are adapted from
        // Clicky (MIT), see THIRD_PARTY_NOTICES.md.
        const control = {
            x: (start.x + target.x) / 2,
            y: (start.y + target.y) / 2 - Math.min(distance * 0.2, 80),
        };
        this._flight = new Clutter.Timeline({
            actor: Main.uiGroup,
            duration: Math.min(Math.max(distance / 0.8, 600), 1400),
            progress_mode: Clutter.AnimationMode.EASE_IN_OUT_CUBIC,
        });
        this._flight.connect('new-frame', timeline => {
            const t = timeline.get_progress();
            const u = 1 - t;
            const share = smooth(t / TURN_IN) * smooth(u / TURN_BACK) * smooth(distance / (FULL_TURN_DISTANCE * this._scale));
            this._figure.head(
                u * (control.x - start.x) + t * (target.x - control.x),
                u * (control.y - start.y) + t * (target.y - control.y), share);
            this._moveTip(
                u * u * start.x + 2 * u * t * control.x + t * t * target.x,
                u * u * start.y + 2 * u * t * control.y + t * t * target.y);
        });
        this._flight.connect('completed', () => {
            this._flight = null;
            this._figure.straighten();
            this._moveTip(target.x, target.y);
            onArrived();
        });
        this._flight.start();
    }
}
