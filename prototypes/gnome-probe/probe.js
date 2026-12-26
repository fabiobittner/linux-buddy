// Buddy Probe: checks overlay, pointer, hotkey and screen capture on GNOME.
// Run with: gjs -m probe.js [overlay|hotkey|screenshot|screencast|xwayland]
//
// It is a real window, not a terminal script, because GNOME only shows
// permission dialogs to the app that has the focus.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Gtk from 'gi://Gtk?version=4.0';
import system from 'system';

const APP_ID = 'org.linuxbuddy.Probe';
const PORTAL = 'org.freedesktop.portal.Desktop';
const PORTAL_PATH = '/org/freedesktop/portal/desktop';
const FOLDER = GLib.path_get_dirname(Gio.File.new_for_uri(import.meta.url).get_path());
const STATE = GLib.build_filenamev([GLib.get_user_state_dir(), 'buddy-probe']);
const TOKEN_FILE = GLib.build_filenamev([STATE, 'restore-token']);

const bus = Gio.DBus.session;
const auto = ARGV.includes('--auto');
const results = [];
let counter = 0;

const sleep = ms => new Promise(resolve =>
    GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => (resolve(), GLib.SOURCE_REMOVE)));
const now = () => GLib.get_monotonic_time() / 1000;

function record(name, status, detail = '') {
    results.push(`${status.padEnd(4)}  ${name}${detail ? `: ${detail}` : ''}`);
    print(`  -> ${results.at(-1)}`);
    ui.log.label = results.join('\n');
}

function call(dest, path, iface, method, args = null, timeout = 10000) {
    return new Promise((resolve, reject) => bus.call(
        dest, path, iface, method, args, null, Gio.DBusCallFlags.NONE, timeout, null,
        (_, res) => {
            try {
                resolve(bus.call_finish(res).recursiveUnpack());
            } catch (e) {
                reject(e);
            }
        }));
}

// --- Window ---

const ui = {};

function buildWindow(app) {
    ui.window = new Gtk.ApplicationWindow({application: app, title: 'Buddy Probe', default_width: 520, default_height: 460});
    const box = new Gtk.Box({
        orientation: Gtk.Orientation.VERTICAL, spacing: 16,
        margin_top: 24, margin_bottom: 24, margin_start: 24, margin_end: 24,
    });
    ui.text = new Gtk.Label({wrap: true, xalign: 0, vexpand: false});
    ui.text.add_css_class('title-3');
    ui.buttons = new Gtk.Box({spacing: 12});
    ui.log = new Gtk.Label({wrap: true, xalign: 0, yalign: 0});
    const scroll = new Gtk.ScrolledWindow({child: ui.log, vexpand: true});
    box.append(ui.text);
    box.append(ui.buttons);
    box.append(scroll);
    ui.window.child = box;
    ui.window.present();
}

function say(text) {
    print(`\n${text}`);
    ui.text.label = text;
}

// Shows buttons and resolves with the index of the one that was pressed.
function choose(text, labels) {
    say(text);
    if (auto)
        return sleep(300).then(() => null);
    return new Promise(resolve => {
        const buttons = labels.map((label, index) => {
            const button = new Gtk.Button({label});
            if (index === 0)
                button.add_css_class('suggested-action');
            button.connect('clicked', () => {
                buttons.forEach(b => ui.buttons.remove(b));
                resolve(index);
            });
            ui.buttons.append(button);
            if (index === 0)
                button.grab_focus();
            return button;
        });
    });
}

async function ask(question) {
    const answer = await choose(question, ['Yes', 'No']);
    return answer === null ? null : answer === 0;
}

// --- Overlay (our Shell extension) ---

const buddy = (method, args = null) =>
    call('org.gnome.Shell', '/org/linuxbuddy/Probe', APP_ID, method, args);
const buddyState = async () => JSON.parse((await buddy('GetState'))[0]);

function pointAt(monitor, x, y, label) {
    return new Promise((resolve, reject) => {
        const id = bus.signal_subscribe('org.gnome.Shell', APP_ID, 'Arrived', '/org/linuxbuddy/Probe',
            null, Gio.DBusSignalFlags.NONE, () => finish());
        const timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 5000, () => {
            finish(new Error('buddy did not arrive within 5 seconds'));
            return GLib.SOURCE_REMOVE;
        });
        let done = false;
        function finish(error) {
            if (done)
                return;
            done = true;
            bus.signal_unsubscribe(id);
            if (error) {
                reject(error);
            } else {
                GLib.source_remove(timer);
                resolve();
            }
        }
        buddy('PointAt', new GLib.Variant('(udds)', [monitor, x, y, label])).catch(finish);
    });
}

const EXTENSION = 'buddy-probe@linux-buddy';
const extensions = (method, args) =>
    call('org.gnome.Shell', '/org/gnome/Shell', 'org.gnome.Shell.Extensions', method, args);

// Switches the extension on for the test. It is switched off again at the end.
async function enableExtension() {
    const [known] = await extensions('ListExtensions', null);
    if (!known[EXTENSION])
        throw new Error('GNOME has not loaded the extension yet. Log out of your GNOME session, log in again, then reopen Buddy Probe');
    const [allowed] = await call('org.gnome.Shell', '/org/gnome/Shell', 'org.freedesktop.DBus.Properties', 'Get',
        new GLib.Variant('(ss)', ['org.gnome.Shell.Extensions', 'UserExtensionsEnabled']));
    if (!allowed) {
        const answer = await choose('GNOME extensions are switched off on this computer. This test needs them. Turn them on?',
            ['Turn on', 'Not now']);
        if (answer !== 0)
            throw new Error('GNOME extensions are switched off');
        await call('org.gnome.Shell', '/org/gnome/Shell', 'org.freedesktop.DBus.Properties', 'Set',
            new GLib.Variant('(ssv)', ['org.gnome.Shell.Extensions', 'UserExtensionsEnabled', new GLib.Variant('b', true)]));
    }
    await extensions('EnableExtension', new GLib.Variant('(s)', [EXTENSION]));
    for (let i = 0; i < 20; i++) {
        if (await buddyState().catch(() => null))
            return;
        await sleep(100);
    }
    const [info] = await extensions('GetExtensionInfo', new GLib.Variant('(s)', [EXTENSION]));
    throw new Error(`the extension did not start: ${info.error || 'no reason given'}`);
}

async function testOverlay() {
    await enableExtension();
    say('Watch the blue arrow fly around your screens.');
    const state = await buddyState();
    record('Screens', 'INFO', state.monitors.map(m => `${m.width}x${m.height} at scale ${m.scale}`).join(', '));
    for (const m of state.monitors) {
        for (const [x, y, label] of [[0, 0, 'top left corner'], [1, 1, 'bottom right corner'], [0.5, 0.5, 'middle']]) {
            await pointAt(m.index, x, y, `${label}, screen ${m.index + 1}`);
            const {buddyTip} = await buddyState();
            const off = Math.hypot(buddyTip.x - (m.x + x * (m.width - 1)), buddyTip.y - (m.y + y * (m.height - 1)));
            if (off > 1)
                throw new Error(`${label} on screen ${m.index + 1} was off by ${off.toFixed(1)}`);
            await sleep(700);
        }
    }
    const seen = await ask('Did a blue arrow fly to the corners and middle of every screen?');
    record('Overlay draws and flies', seen === false ? 'FAIL' : 'OK', seen === null ? 'positions checked, not seen by a person' : '');
    await buddy('Follow');
    const follows = await ask('Move the mouse. Does the arrow follow it smoothly?');
    if (follows !== null)
        record('Buddy follows the pointer', follows ? 'OK' : 'FAIL');
    const clicks = await ask('Click and type in another window. Does everything still react normally, also under the arrow?');
    if (clicks !== null)
        record('Clicks pass through', clicks ? 'OK' : 'FAIL');
}

// --- Portals ---

const sender = () => bus.get_unique_name().slice(1).replaceAll('.', '_');

// Portal calls answer through a separate signal, which must be watched first.
function portal(iface, method, makeArgs, timeoutSeconds = 120) {
    const token = `probe${++counter}`;
    const path = `${PORTAL_PATH}/request/${sender()}/${token}`;
    return new Promise((resolve, reject) => {
        let timer = 0;
        const stop = () => {
            bus.signal_unsubscribe(id);
            if (timer)
                GLib.source_remove(timer);
            timer = 0;
        };
        const id = bus.signal_subscribe(PORTAL, 'org.freedesktop.portal.Request', 'Response', path, null,
            Gio.DBusSignalFlags.NONE, (_c, _s, _p, _i, _n, params) => {
                stop();
                const [code, data] = params.recursiveUnpack();
                if (code === 0)
                    resolve(data);
                else
                    reject(new Error(code === 1 ? 'the request was declined or cancelled' : 'the desktop ended the request'));
            });
        timer = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, timeoutSeconds, () => {
            timer = 0;
            stop();
            reject(new Error(`no answer within ${timeoutSeconds} seconds`));
            return GLib.SOURCE_REMOVE;
        });
        call(PORTAL, PORTAL_PATH, `org.freedesktop.portal.${iface}`, method, makeArgs(token))
            .catch(e => (stop(), reject(e)));
    });
}

const str = s => new GLib.Variant('s', s);
const num = n => new GLib.Variant('u', n);

async function openSession(iface) {
    const data = await portal(iface, 'CreateSession', token => new GLib.Variant('(a{sv})', [{
        handle_token: str(token),
        session_handle_token: str(`session${counter}`),
    }]));
    return data.session_handle;
}
const closeSession = handle =>
    call(PORTAL, handle, 'org.freedesktop.portal.Session', 'Close').catch(() => {});

async function testHotkey() {
    const session = await openSession('GlobalShortcuts');
    const events = [];
    const subscriptions = ['Activated', 'Deactivated'].map(name => bus.signal_subscribe(
        PORTAL, 'org.freedesktop.portal.GlobalShortcuts', name, PORTAL_PATH, null,
        Gio.DBusSignalFlags.NONE, () => events.push([name, now()])));
    try {
        say('GNOME may now ask you to confirm a shortcut. Please accept it.');
        const bound = await portal('GlobalShortcuts', 'BindShortcuts', token => new GLib.Variant('(oa(sa{sv})sa{sv})', [
            session,
            [['talk', {description: str('Hold to talk'), preferred_trigger: str('CTRL+ALT+space')}]],
            '', {handle_token: str(token)},
        ]));
        // GNOME answers with text such as "Press <Control><Alt>space".
        const trigger = bound.shortcuts?.[0]?.[1]?.trigger_description
            ?.replace(/^Press /, '').replaceAll('<', '').replaceAll('>', '+');
        record('Shortcut registered', trigger ? 'OK' : 'FAIL', trigger || 'no key was assigned');
        say(`Click another window, hold ${trigger || 'your shortcut'} for about two seconds, then let go.`);
        const deadline = now() + 45000;
        while (!events.some(([name]) => name === 'Deactivated') && now() < deadline)
            await sleep(50);
        const down = events.find(([name]) => name === 'Activated');
        const up = events.find(([name]) => name === 'Deactivated');
        if (down && up)
            record('Hold to talk', 'OK', `press and release both seen, held ${Math.round(up[1] - down[1])} ms`);
        else
            record('Hold to talk', 'FAIL', down ? 'press seen, release never arrived' : 'no key press arrived in 45 seconds');
    } finally {
        subscriptions.forEach(id => bus.signal_unsubscribe(id));
        await closeSession(session);
    }
}

async function testScreenshot() {
    say('GNOME may now ask to allow screenshots. Please allow it.');
    for (const round of ['first', 'second']) {
        const started = now();
        const {uri} = await portal('Screenshot', 'Screenshot', token => new GLib.Variant('(sa{sv})', [
            '', {handle_token: str(token), interactive: new GLib.Variant('b', false)},
        ]));
        const file = Gio.File.new_for_uri(uri);
        const size = file.query_info('standard::size', 0, null).get_size();
        file.delete(null); // The probe never looks at the picture.
        record(`Screenshot, ${round} time`, size > 0 ? 'OK' : 'FAIL', `${Math.round(now() - started)} ms`);
    }
    const again = await ask('Were you asked for permission the second time as well?');
    if (again !== null)
        record('Screenshot permission is remembered', again ? 'FAIL' : 'OK');
}

function loadToken() {
    try {
        return new TextDecoder().decode(GLib.file_get_contents(TOKEN_FILE)[1]);
    } catch {
        return null;
    }
}
function saveToken(token) {
    GLib.file_set_contents_full(TOKEN_FILE, token, GLib.FileSetContentsFlags.CONSISTENT, 0o600);
}

async function testScreencast() {
    for (const round of ['first', 'second']) {
        const session = await openSession('ScreenCast');
        try {
            const options = {types: num(1), multiple: new GLib.Variant('b', true), cursor_mode: num(4), persist_mode: num(2)};
            const token = loadToken();
            if (token)
                options.restore_token = str(token);
            await portal('ScreenCast', 'SelectSources', handle => new GLib.Variant('(oa{sv})',
                [session, {...options, handle_token: str(handle)}]));
            if (round === 'first')
                say('GNOME may now ask which screens to share. Select all of them and keep "Remember" on.');
            const started = now();
            const reply = await portal('ScreenCast', 'Start', handle => new GLib.Variant('(osa{sv})',
                [session, '', {handle_token: str(handle)}]));
            if (reply.restore_token)
                saveToken(reply.restore_token);
            record(`Screen stream, ${round} time`, reply.streams?.length ? 'OK' : 'FAIL',
                `${reply.streams?.length ?? 0} screen(s) in ${Math.round(now() - started)} ms, ` +
                `${reply.restore_token ? 'permission can be remembered' : 'no restore token'}`);
        } finally {
            await closeSession(session);
        }
    }
    const again = await ask('Were you asked which screen to share the second time as well?');
    if (again !== null)
        record('Screen permission is remembered', again ? 'FAIL' : 'OK');
}

// --- The alternative to the extension: a plain X11 window through XWayland ---

async function testXWayland() {
    const process = Gio.Subprocess.new(
        ['gjs', '-m', GLib.build_filenamev([FOLDER, 'xwayland.js'])],
        Gio.SubprocessFlags.STDOUT_PIPE);
    const out = new Gio.DataInputStream({base_stream: process.get_stdout_pipe()});
    const line = await new Promise((resolve, reject) => out.read_line_async(0, null, (o, res) => {
        try {
            resolve(o.read_line_finish_utf8(res)[0]);
        } catch (e) {
            reject(e);
        }
    }));
    if (line === null)
        throw new Error('the XWayland window could not start (GTK 3 may be missing)');
    print(line);
    const visible = await ask('Is an orange arrow visible in the middle of the screen, above your other windows?');
    if (visible !== null)
        record('XWayland arrow stays on top', visible ? 'OK' : 'FAIL');
    const through = await ask('Click exactly on the orange arrow. Does the window below react as usual?');
    if (through !== null)
        record('XWayland clicks pass through', through ? 'OK' : 'FAIL');
    if (auto)
        await sleep(2000);
    process.force_exit();
}

// --- Run ---

const TESTS = {
    overlay: testOverlay,
    hotkey: testHotkey,
    screenshot: testScreenshot,
    screencast: testScreencast,
    xwayland: testXWayland,
};

const INTRO = {
    overlay: 'Step 1 of 5: press Start and watch. A blue arrow flies around your screen by itself.',
    hotkey: 'Step 2 of 5: press Start and accept the shortcut GNOME suggests. Then click another window and hold that shortcut for two seconds.',
    screenshot: 'Step 3 of 5: take a screenshot. The picture is deleted at once and never read.',
    screencast: 'Step 4 of 5: open a screen stream, the smoother way to see the screen. Nothing is recorded.',
    xwayland: 'Step 5 of 5: try the same arrow without the extension.',
};

async function version(path, iface) {
    const [value] = await call(PORTAL, PORTAL_PATH, 'org.freedesktop.DBus.Properties', 'Get',
        new GLib.Variant('(ss)', [`org.freedesktop.portal.${iface}`, 'version']));
    return value;
}

async function main() {
    GLib.mkdir_with_parents(STATE, 0o700);
    const shell = await call('org.gnome.Shell', '/org/gnome/Shell', 'org.freedesktop.DBus.Properties', 'Get',
        new GLib.Variant('(ss)', ['org.gnome.Shell', 'ShellVersion'])).catch(() => ['not found']);
    record('Desktop', 'INFO', `GNOME Shell ${shell[0]}, ${GLib.getenv('XDG_SESSION_TYPE')}, ${GLib.get_os_info('PRETTY_NAME')}`);
    for (const iface of ['GlobalShortcuts', 'Screenshot', 'ScreenCast'])
        record(`${iface} portal`, 'INFO', await version(PORTAL, iface).then(v => `version ${v}`, () => 'missing'));

    const chosen = ARGV.filter(arg => arg in TESTS);
    for (const name of chosen.length ? chosen : Object.keys(TESTS)) {
        if (await choose(INTRO[name], ['Start', 'Skip']) === 1) {
            record(name, 'SKIP');
            continue;
        }
        for (;;) {
            try {
                await TESTS[name]();
                break;
            } catch (e) {
                record(name, 'FAIL', e.message);
                if (await choose(`This step did not work: ${e.message}.`, ['Try again', 'Next step']) === 0)
                    continue;
                break;
            }
        }
    }
    const report = `${results.join('\n')}\n`;
    const file = GLib.build_filenamev([STATE, 'results.txt']);
    GLib.file_set_contents(file, report);
    print(`\n----- Results (${file}) -----\n${report}`);
    if (await choose('All done. Please copy the results and paste them into the chat.', ['Copy results', 'Close']) === 0) {
        ui.window.get_clipboard().set(report);
        await choose('Copied. You can paste them now, then close this window.', ['Close']);
    }
}

const app = new Gtk.Application({application_id: APP_ID, flags: Gio.ApplicationFlags.NON_UNIQUE});
let exitCode = 0;
let quitting = false;
async function quit() {
    if (quitting)
        return;
    quitting = true;
    await extensions('DisableExtension', new GLib.Variant('(s)', [EXTENSION])).catch(() => {});
    app.quit();
}
app.connect('activate', () => {
    buildWindow(app);
    ui.window.connect('close-request', () => {
        quit();
        return true;
    });
    main().catch(e => {
        printerr(`Probe stopped: ${e.message}`);
        exitCode = 1;
    }).finally(quit);
});
app.run([]);
system.exit(exitCode);
