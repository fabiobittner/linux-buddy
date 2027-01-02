// Moves the mouse and presses keys inside the test's own desktop. Runs in its
// GNOME Shell.
const { Clutter, GLib, St } = imports.gi;
const seat = global.stage.context.get_backend().get_default_seat();
const keyboard = seat.create_virtual_device(
  Clutter.InputDeviceType.KEYBOARD_DEVICE,
);
const mouse = seat.create_virtual_device(
  Clutter.InputDeviceType.POINTER_DEVICE,
);
const now = () => GLib.get_monotonic_time();

globalThis.test = {
  extension: () =>
    Main.extensionManager.lookup("cresco@fabiobittner.github.io")?.stateObj,

  later(milliseconds, action) {
    GLib.timeout_add(GLib.PRIORITY_DEFAULT, milliseconds, () => {
      action();
      return GLib.SOURCE_REMOVE;
    });
  },

  move(x, y) {
    mouse.notify_absolute_motion(now(), x, y);
  },

  click(x, y) {
    this.move(x, y);
    this.later(80, () =>
      mouse.notify_button(
        now(),
        Clutter.BUTTON_PRIMARY,
        Clutter.ButtonState.PRESSED,
      ),
    );
    this.later(160, () =>
      mouse.notify_button(
        now(),
        Clutter.BUTTON_PRIMARY,
        Clutter.ButtonState.RELEASED,
      ),
    );
  },

  /** Goes there first and then once around, like a person with a mouse. */
  circle(x, y, halfWidth, halfHeight, milliseconds) {
    const steps = 60;
    for (let i = 0; i <= steps; i++) {
      const angle = (i / steps) * 2 * Math.PI;
      this.later((i / steps) * milliseconds, () =>
        this.move(
          x + halfWidth * Math.cos(angle),
          y + halfHeight * Math.sin(angle),
        ),
      );
    }
  },

  keys(values, isDown) {
    for (const value of values)
      keyboard.notify_keyval(
        now(),
        value,
        isDown ? Clutter.KeyState.PRESSED : Clutter.KeyState.RELEASED,
      );
  },

  /**
   * Clicks on an entry in the open menu of the top bar icon, or in the answer
   * that is open there.
   */
  chooseInMenu(text) {
    const { menu, _recent: recent } = this.extension()._indicator;
    const answer = recent._getMenuItems().find((entry) => entry.menu?.isOpen);
    const entries = [
      ...menu._getMenuItems(),
      ...(answer?.menu._getMenuItems() ?? []),
    ];
    const item = entries.find((entry) => entry.label?.text === text);
    const [x, y] = item.get_transformed_position();
    this.click(x + item.width / 2, y + item.height / 2);
  },

  /** The last questions in the menu of the top bar icon. */
  recent() {
    return this.extension()._recent;
  },

  /** Shows the answer of the newest question that fits, in the open menu. */
  openRecent(fits = () => true) {
    this.extension()
      ._indicator._recent._getMenuItems()
      .find((item) => item.menu && fits(item))
      ?.menu.open(false);
  },

  /** Scrolls down, or up with a negative number of steps. */
  scroll(x, y, steps) {
    this.move(x, y);
    const direction =
      steps < 0 ? Clutter.ScrollDirection.UP : Clutter.ScrollDirection.DOWN;
    for (let i = 1; i <= Math.abs(steps); i++)
      this.later(i * 15, () =>
        mouse.notify_discrete_scroll(
          now(),
          direction,
          Clutter.ScrollSource.WHEEL,
        ),
      );
  },

  /** Draws a box on the screen, as the app does. */
  drawBox(left, top, right, bottom) {
    const { width, height } = Main.layoutManager.primaryMonitor;
    // The end of the last answer would take it away.
    this.extension()._cancelReturn();
    const points = [
      [left, top],
      [right, bottom],
    ].map(([x, y]) => [x / (width - 1), y / (height - 1)]);
    this.extension()._marks.draw(Main.layoutManager.primaryMonitor, {
      shape: "box",
      color: "red",
      isFilled: false,
      points,
      label: "",
    });
  },

  /** How far the marks on the screen have moved down. */
  movedMarks() {
    return this.extension()
      ._marks._lines.get_children()
      .filter((mark) => mark.visible)
      .map((mark) => mark.y);
  },

  /** Left, top, right and bottom of the outlines and labels on the screen. */
  marks() {
    const taken = [...this.extension()._marks._taken.values()];
    return {
      outlines: taken
        .flatMap((mark) => mark.lines)
        .map((path) => {
          const [xs, ys] = [0, 1].map((i) => path.map((point) => point[i]));
          return [
            Math.min(...xs),
            Math.min(...ys),
            Math.max(...xs),
            Math.max(...ys),
          ];
        }),
      labels: taken
        .flatMap((mark) => mark.labels)
        .map(([x, y, width, height]) => [x, y, x + width, y + height]),
    };
  },

  /** Lets go of one key after the other. */
  release(values, gap) {
    for (const [i, value] of values.entries())
      this.later(i * gap, () => this.keys([value], false));
  },

  /**
   * Covers the screen with the made-up settings window. Clicks go through it.
   */
  showPicture(path) {
    this.hidePicture();
    this.picture = new St.Widget({
      reactive: false,
      width: Main.layoutManager.primaryMonitor.width,
      height: Main.layoutManager.primaryMonitor.height,
      style:
        `background-image: url("file://${path}"); ` +
        "background-size: 100% 100%;",
    });
    // Below everything that Cresco draws, and above the windows.
    Main.uiGroup.insert_child_above(this.picture, Main.layoutManager.panelBox);
  },

  hidePicture() {
    this.picture?.destroy();
    this.picture = null;
  },

  /**
   * Writes down when each drawing appears, on the same clock as Python's
   * time.monotonic().
   */
  watchDrawings() {
    const extension = this.extension();
    this.drawn = [];
    delete extension.DrawAsync;
    const draw = extension.DrawAsync;
    extension.DrawAsync = (parameters, invocation) => {
      this.drawn.push({ label: parameters.at(-1)[0], time: now() / 1e6 });
      draw.call(extension, parameters, invocation);
    };
  },

  /** Collects what the arrow does from now on, frame by frame. */
  watchArrow() {
    this.arrowClock?.stop();
    const { _figure: figure, _arrow: actor, _trail: trail } = this.extension();
    const seen = { shapes: [], loudest: 0, turned: 0, grown: 1 };
    this.arrow = seen;
    this.arrowClock = new Clutter.Timeline({
      actor: trail._area.get_parent(),
      duration: 1000,
      repeat_count: -1,
    });
    this.arrowClock.connect("new-frame", () => {
      if (seen.shapes.at(-1) !== figure.shape) seen.shapes.push(figure.shape);
      seen.loudest = Math.max(seen.loudest, figure._loudness);
      seen.turned = Math.max(seen.turned, Math.abs(actor.rotation_angle_z));
      seen.grown = Math.max(seen.grown, actor.scale_x);
    });
    this.arrowClock.start();
  },

  /** The next picture shows only what belongs to its own check. */
  clearNotifications() {
    for (const source of Main.messageTray.getSources()) source.destroy();
  },

  /** Pairs of labels on the picture board that cover each other. */
  coveredLabels() {
    const labels = this.extension()
      ._board._sheet.get_children()
      .filter((child) => child instanceof St.Label);
    return labels.flatMap((a, i) =>
      labels
        .slice(i + 1)
        .filter(
          (b) =>
            a.x < b.x + b.width &&
            b.x < a.x + a.width &&
            a.y < b.y + b.height &&
            b.y < a.y + a.height,
        )
        .map((b) => `${a.text} and ${b.text}`),
    );
  },

  readClipboard() {
    this.copied = null;
    St.Clipboard.get_default().get_text(
      St.ClipboardType.CLIPBOARD,
      (_clipboard, text) => {
        this.copied = text;
      },
    );
  },

  /** The card with the command to type, and where its buttons are. */
  card() {
    const card = this.extension()._command?._actor;
    if (!card) return null;
    const [label, ...buttons] = card.get_children();
    const find = (name) => {
      const button = buttons.find((other) => other.accessible_name === name);
      if (!button) return null;
      const [x, y] = button.get_transformed_position();
      return { x: x + button.width / 2, y: y + button.height / 2 };
    };
    return {
      text: label.text,
      isCut: label.clutter_text.get_layout().is_ellipsized(),
      copy: find("Copy the command"),
      close: find("Close"),
    };
  },

  /** Everything that the checks need to know. */
  state() {
    const extension = this.extension();
    if (!extension) return null;
    const suggestions =
      extension._subtitles?._offers?.get_children().map((button) => {
        const [x, y] = button.get_transformed_position();
        return {
          text: button.label,
          x: x + button.width / 2,
          y: y + button.height / 2,
        };
      }) ?? [];
    return {
      phase: extension._phase,
      isPointing: extension._isPointing,
      isDrawing: extension._pen.isDrawing,
      isVisible: extension._arrow.visible,
      tip: extension._tip,
      rotation: extension._arrow.rotation_angle_z,
      target: extension._target ?? null,
      label: extension._bubble.visible ? extension._bubble.text : null,
      caption: extension._subtitles?._caption?.text ?? null,
      suggestions,
      command: this.card(),
      hasBoard: extension._board !== null,
      drawings: extension._board?._sheet.get_n_children() ?? 0,
      hasTrail: extension._trail?.isVisible ?? false,
      hasIcon: extension._indicator?.visible ?? false,
      hasBars: extension._indicator?._bars.actor.visible ?? false,
      // GNOME's own style for a microphone that is on.
      isIconOrange:
        extension._indicator?._icon.has_style_class_name("privacy-indicator") ??
        false,
    };
  },
};
// GNOME switches animations off on a computer without a graphics card.
if (!St.Settings.get().enable_animations)
  St.Settings.get().uninhibit_animations();
Main.overview.hide();
// The hot corner holds a mouse that starts there. It lets go once the mouse has
// left along the edge.
test.move(960, 0);
test.later(200, () => test.move(960, 1000));
true;
