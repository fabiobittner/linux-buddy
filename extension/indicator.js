// The icon in the top bar: it shows what Linux Buddy is doing, and has a small menu.
import Gio from 'gi://Gio';
import GObject from 'gi://GObject';
import Shell from 'gi://Shell';
import St from 'gi://St';

import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

const APP = 'org.linuxbuddy.App.desktop';

// `icon: null` stands for the icon of Linux Buddy itself.
const PHASES = {
    idle: {text: 'Ready', icon: null},
    listening: {text: 'Listening', icon: 'audio-input-microphone-symbolic'},
    thinking: {text: 'Thinking', icon: 'content-loading-symbolic'},
    speaking: {text: 'Speaking', icon: 'audio-volume-high-symbolic'},
    waiting: {text: 'Waiting for your click', icon: 'input-mouse-symbolic'},
    dictating: {text: 'Listening to your dictation', icon: 'audio-input-microphone-symbolic'},
    writing: {text: 'Writing it down', icon: 'document-edit-symbolic'},
};

export const Indicator = GObject.registerClass(class LinuxBuddyIndicator extends PanelMenu.Button {
    // The names that `onChoice` gets are those of `MenuChoice` in src/desktop/gnome.rs.
    _init(path, onChoice) {
        super._init(0.5, 'Linux Buddy');
        this._ownIcon = Gio.icon_new_for_string(`${path}/linux-buddy-symbolic.svg`);
        this._icon = new St.Icon({style_class: 'system-status-icon'});
        this.add_child(this._icon);

        this._status = new PopupMenu.PopupMenuItem('', {reactive: false});
        this.menu.addMenuItem(this._status);
        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this.menu.addAction('Open Linux Buddy', () => {
            // GNOME lets a window come to the front only if the Shell itself starts the app.
            const app = Shell.AppSystem.get_default().lookup_app(APP);
            if (app)
                app.activate();
            else
                onChoice('open');
        });
        this._stop = this.menu.addAction('Stop', () => onChoice('stop'));
        this._arrow = new PopupMenu.PopupSwitchMenuItem('Always show the arrow', false);
        this._arrow.connect('toggled', () => onChoice('arrow'));
        this.menu.addMenuItem(this._arrow);
        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this.menu.addAction('Quit', () => onChoice('quit'));
    }

    showPhase(phase) {
        const {text, icon} = PHASES[phase];
        this._icon.gicon = icon ? Gio.ThemedIcon.new(icon) : this._ownIcon;
        this._status.label.text = text;
        this.accessible_name = `Linux Buddy: ${text}`;
        this._stop.setSensitive(phase !== 'idle');
    }

    showLook({isAlwaysVisible}) {
        this._arrow.setToggleState(isAlwaysVisible);
    }
});
