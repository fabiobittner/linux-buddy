// The icon in the top bar, which shows what Cresco is doing, and its menu.
import Clutter from "gi://Clutter";
import Gio from "gi://Gio";
import GLib from "gi://GLib";
import GObject from "gi://GObject";
import Pango from "gi://Pango";
import Shell from "gi://Shell";
import St from "gi://St";

import * as PanelMenu from "resource:///org/gnome/shell/ui/panelMenu.js";
import * as PopupMenu from "resource:///org/gnome/shell/ui/popupMenu.js";
import * as Volume from "resource:///org/gnome/shell/ui/status/volume.js";

import { Bars } from "./bars.js";
import { mayMove } from "./motion.js";
import { PHASES } from "./phases.js";

const APP = "io.github.fabiobittner.Cresco.desktop";
// GNOME's orange style for a microphone that is on.
const MICROPHONE_CLASS = "privacy-indicator";
// By volume, in the same steps as GNOME.
const MICROPHONE_LEVELS = ["muted", "low", "medium", "high"];
// Of a question and its answer in the menu.
const RECENT_WIDTH = "20em";
const POP_SCALE = 1.5;
const POP_MS = 150;
const SETTLE_MS = 900;

/** Lets an actor fade in and out until its transition is removed. */
export function startPulse(actor) {
  if (!St.Settings.get().enable_animations) return;
  const pulse = new Clutter.PropertyTransition({
    property_name: "opacity",
    duration: 700,
    repeat_count: -1,
    auto_reverse: true,
  });
  pulse.set_from(255);
  pulse.set_to(110);
  actor.add_transition("opacity", pulse);
}

export const Indicator = GObject.registerClass(
  class CrescoIndicator extends PanelMenu.Button {
    // The names that `onChoice` gets are those of `MenuChoice` in
    // src/desktop/gnome.rs.
    _init(path, onChoice) {
      super._init(0.5, "Cresco");
      this._ownIcon = Gio.icon_new_for_string(`${path}/cresco-symbolic.svg`);
      this._icon = new St.Icon({ style_class: "system-status-icon" });
      this._bars = new Bars();
      // Holds the icon and the bars, of which only one is visible.
      this._symbol = new St.BoxLayout();
      this._symbol.set_pivot_point(0.5, 0.5);
      this._symbol.add_child(this._icon);
      this._symbol.add_child(this._bars.actor);
      this.add_child(this._symbol);
      this._phase = "idle";
      this._mixer = Volume.getMixerControl();
      this._mixer.connectObject(
        "state-changed",
        () => this._followMicrophone(),
        "default-source-changed",
        () => this._followMicrophone(),
        this,
      );
      this._followMicrophone();

      this._onChoice = onChoice;
      this._status = new PopupMenu.PopupMenuItem("", { reactive: false });
      this.menu.addMenuItem(this._status);
      this._stop = this.menu.addAction("Stop", () => onChoice("stop"));
      this._addDialog("type", "Type a question…");
      this._recent = new PopupMenu.PopupMenuSection();
      this.menu.addMenuItem(this._recent);
      this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
      this._arrow = new PopupMenu.PopupSwitchMenuItem(
        "Always show the arrow",
        false,
      );
      this._arrow.connect("toggled", () => onChoice("arrow"));
      this.menu.addMenuItem(this._arrow);
      this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
      this._addDialog("settings", "Settings");
      this._addDialog("usage", "Usage");
      this._addDialog("about", "About Cresco");
      this.menu.addAction("Quit", () => onChoice("quit"));
    }

    /** `choice` is also a command of the app. */
    _addDialog(choice, title) {
      this.menu.addAction(title, () => {
        // GNOME lets a window come to the front only if the Shell itself starts
        // the app.
        const app = Shell.AppSystem.get_default().lookup_app(APP);
        if (app) {
          const program = GLib.shell_quote(app.app_info.get_executable());
          Gio.AppInfo.create_from_commandline(
            `${program} ${choice}`,
            app.get_name(),
            Gio.AppInfoCreateFlags.SUPPORTS_STARTUP_NOTIFICATION,
          ).launch([], global.create_app_launch_context(0, -1));
        } else {
          this._onChoice(choice);
        }
      });
    }

    /** Lists the last questions. Each one opens to show its answer. */
    showRecent(entries) {
      this._recent.removeAll();
      if (entries.length > 0)
        this._recent.addMenuItem(
          new PopupMenu.PopupSeparatorMenuItem("Last questions"),
        );
      for (const { id, question, answer, hasPicture, hasCommand } of entries) {
        const item = new PopupMenu.PopupSubMenuMenuItem(question);
        item.label.style = `max-width: ${RECENT_WIDTH};`;
        item.label.clutter_text.ellipsize = Pango.EllipsizeMode.END;
        const text = new PopupMenu.PopupMenuItem(answer, {
          reactive: false,
          can_focus: true,
        });
        // As readable as the rest, although it can't be clicked.
        text.remove_style_pseudo_class("insensitive");
        text.label.style = `width: ${RECENT_WIDTH};`;
        text.label.clutter_text.set({
          line_wrap: true,
          line_wrap_mode: Pango.WrapMode.WORD_CHAR,
          ellipsize: Pango.EllipsizeMode.NONE,
        });
        item.menu.addMenuItem(text);
        if (hasPicture)
          item.menu.addAction("Show the picture again", () =>
            this._onChoice("picture", id),
          );
        if (hasCommand)
          item.menu.addAction("Show the command again", () =>
            this._onChoice("command", id),
          );
        this._recent.addMenuItem(item);
      }
    }

    showPhase(phase) {
      const { text, pulse } = PHASES[phase];
      this._status.label.text = text;
      this.accessible_name = `Cresco: ${text}`;
      this._stop.setSensitive(phase !== "idle");
      this._icon.remove_transition("opacity");
      this._icon.opacity = 255;
      if (pulse) startPulse(this._icon);
      // Coming to rest needs no attention.
      if (phase !== this._phase && phase !== "idle") this._pop();
      this._phase = phase;
      this._showIcon();
    }

    _showIcon() {
      const { icon, isMicrophoneOn } = PHASES[this._phase];
      const level = this._microphoneLevel();
      this._icon.visible = icon !== "bars";
      if (icon === "bars") {
        this._bars.show();
        return;
      }
      this._bars.hide();
      if (icon === "microphone" || (isMicrophoneOn && level === "muted"))
        this._icon.icon_name = `microphone-sensitivity-${level}-symbolic`;
      else this._icon.gicon = icon ? Gio.ThemedIcon.new(icon) : this._ownIcon;
      // Not orange while muted, like GNOME's own symbol.
      if (isMicrophoneOn && level !== "muted")
        this._icon.add_style_class_name(MICROPHONE_CLASS);
      else this._icon.remove_style_class_name(MICROPHONE_CLASS);
    }

    _followMicrophone() {
      this._microphone?.disconnectObject(this);
      this._microphone = this._mixer.get_default_source();
      this._microphone?.connectObject(
        "notify::volume",
        () => this._showIcon(),
        "notify::is-muted",
        () => this._showIcon(),
        this,
      );
      this._showIcon();
    }

    _microphoneLevel() {
      if (!this._microphone) return "high";
      const { volume, is_muted: isMuted } = this._microphone;
      const level = isMuted
        ? 0
        : Math.ceil((3 * volume) / this._mixer.get_vol_max_norm());
      return MICROPHONE_LEVELS[Math.min(level, 3)];
    }

    /** Jumps out and swings back, to catch the eye. */
    _pop() {
      if (!mayMove()) return;
      this._symbol.ease({
        scale_x: POP_SCALE,
        scale_y: POP_SCALE,
        duration: POP_MS,
        mode: Clutter.AnimationMode.EASE_OUT_QUAD,
        onComplete: () =>
          this._symbol.ease({
            scale_x: 1,
            scale_y: 1,
            duration: SETTLE_MS,
            mode: Clutter.AnimationMode.EASE_OUT_ELASTIC,
          }),
      });
    }

    showLook({ isAlwaysVisible }) {
      this._arrow.setToggleState(isAlwaysVisible);
    }
  },
);
