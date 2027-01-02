// Draws hand-drawn looking shapes: marks on the screen, and diagrams on the
// picture board.
import Clutter from "gi://Clutter";
import Pango from "gi://Pango";
import Shell from "gi://Shell";
import St from "gi://St";

import * as Main from "resource:///org/gnome/shell/ui/main.js";

import { fitted } from "./fit.js";
import { besideLine, besideOutline, freePlace, lengths } from "./labels.js";
import { mayMove } from "./motion.js";
import { makeMovable } from "./movable.js";
import { typeOut } from "./typewriter.js";

// All of them have a contrast of at least 4.5 to 1 on white.
const COLORS = {
  black: [36, 31, 49],
  gray: [94, 92, 100],
  red: [192, 28, 40],
  orange: [163, 77, 0],
  green: [26, 107, 52],
  blue: [26, 95, 214],
  purple: [125, 60, 152],
};
const SHAPES = [
  "circle",
  "box",
  "arrow",
  "line",
  "curve",
  "area",
  "flow",
  "text",
];
const FILLED_OPACITY = 0.13;
// Less than on the screen, because it makes the words in the shape harder to
// read.
const FILLED_OPACITY_ON_GLASS = 0.08;
const MAX_DRAWINGS = 200;
const MAX_WORDS = 1000;

const HEADER_HEIGHT = 56;
const BOARD_RATIO = 0.7;
const MAX_BOARD_WIDTH = 900;
const CORNER = 22;
const BLUR_RADIUS = 40;
// The board follows the light or dark setting of the desktop. The glass is
// dense enough to read every color on it, also over a black or a white window.
const LIGHT_GLASS = {
  pane: "rgba(250, 250, 252, 0.82)",
  // Over a white window, nothing else shows where the board ends.
  edge: "rgba(0, 0, 0, 0.2)",
  text: "#241f31",
  button: "rgba(36, 31, 49, 0.1)",
  // Keeps words readable where they cross a line.
  backing: "rgba(250, 250, 252, 0.88)",
  colors: {
    black: [36, 31, 49],
    gray: [72, 70, 78],
    red: [158, 16, 30],
    orange: [126, 58, 0],
    green: [14, 84, 38],
    blue: [16, 68, 170],
    purple: [102, 42, 130],
  },
};
const DARK_GLASS = {
  pane: "rgba(22, 22, 28, 0.78)",
  edge: "transparent",
  text: "white",
  button: "rgba(255, 255, 255, 0.14)",
  backing: "rgba(44, 44, 50, 0.88)",
  colors: {
    black: [255, 255, 255],
    gray: [208, 208, 214],
    red: [255, 186, 180],
    orange: [255, 200, 145],
    green: [155, 226, 170],
    blue: [174, 206, 255],
    purple: [224, 196, 255],
  },
};
const DASH = [14, 10];
const LABEL_DELAY_MS = 300;

const isDark = () =>
  St.Settings.get().color_scheme === St.SystemColorScheme.PREFER_DARK;
const animationsEnabled = () => St.Settings.get().enable_animations;

// --- Paths ---
// Each one is a list of [x, y] that is close enough together to look round.

function bend(points, isClosed) {
  if (points.length < 3) return points;
  const at = (i) =>
    isClosed
      ? points[(i + points.length) % points.length]
      : points[Math.max(0, Math.min(i, points.length - 1))];
  const path = [];
  const count = isClosed ? points.length : points.length - 1;
  for (let i = 0; i < count; i++) {
    // Catmull-Rom: a smooth line that passes through every point.
    const [a, b, c, d] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
    for (let step = 0; step < 16; step++) {
      const t = step / 16;
      path.push(
        [0, 1].map(
          (k) =>
            0.5 *
            (2 * b[k] +
              (c[k] - a[k]) * t +
              (2 * a[k] - 5 * b[k] + 4 * c[k] - d[k]) * t * t +
              (3 * b[k] - a[k] - 3 * c[k] + d[k]) * t * t * t),
        ),
      );
    }
  }
  path.push(isClosed ? path[0] : points.at(-1));
  return path;
}

function ellipse([[x0, y0], [x1, y1]]) {
  const path = [];
  const [cx, cy, rx, ry] = [
    (x0 + x1) / 2,
    (y0 + y1) / 2,
    (x1 - x0) / 2,
    (y1 - y0) / 2,
  ];
  // A pen does not meet its own start exactly, so the line ends a little
  // further out.
  for (let i = 0; i <= 76; i++) {
    const angle = -2.2 + (i / 72) * 2 * Math.PI;
    const wobble = 1 + 0.012 * Math.sin(angle * 2 + 1) + 0.0005 * i;
    path.push([
      cx + rx * wobble * Math.cos(angle),
      cy + ry * wobble * Math.sin(angle),
    ]);
  }
  return path;
}

function box([[x0, y0], [x1, y1]]) {
  const radius = Math.min(10, (x1 - x0) / 4, (y1 - y0) / 4);
  const path = [];
  const corners = [
    [x1 - radius, y0 + radius, -0.5],
    [x1 - radius, y1 - radius, 0],
    [x0 + radius, y1 - radius, 0.5],
    [x0 + radius, y0 + radius, 1],
  ];
  for (const [cx, cy, turn] of corners) {
    for (let i = 0; i <= 6; i++) {
      const angle = (turn + i / 12) * Math.PI;
      path.push([cx + radius * Math.cos(angle), cy + radius * Math.sin(angle)]);
    }
  }
  path.push(path[0]);
  return path;
}

function pathOf(shape, points) {
  switch (shape) {
    case "circle":
      return ellipse(points);
    case "box":
      return box(points);
    case "line":
      return points;
    case "area":
      return points.length > 4 ? bend(points, true) : [...points, points[0]];
    default:
      return bend(points, false);
  }
}

function traceUntil(cr, path, sums, end) {
  cr.newPath();
  cr.moveTo(...path[0]);
  for (let i = 1; i < path.length; i++) {
    if (sums[i] <= end) {
      cr.lineTo(...path[i]);
      continue;
    }
    const share = (end - sums[i - 1]) / (sums[i] - sums[i - 1]);
    cr.lineTo(
      ...[0, 1].map(
        (k) => path[i - 1][k] + (path[i][k] - path[i - 1][k]) * share,
      ),
    );
    break;
  }
}

function traceHead(cr, path, size) {
  const [x, y] = path.at(-1);
  // Looks back far enough that a bend right at the tip does not turn the head.
  const from =
    path.findLast(([px, py]) => Math.hypot(px - x, py - y) > size * 0.7) ??
    path[0];
  const angle = Math.atan2(y - from[1], x - from[0]);
  cr.newPath();
  cr.moveTo(x - size * Math.cos(angle - 0.5), y - size * Math.sin(angle - 0.5));
  cr.lineTo(x, y);
  cr.lineTo(x - size * Math.cos(angle + 0.5), y - size * Math.sin(angle + 0.5));
}

/**
 * One line or outline that is drawn as if by hand, for the pen. The actor is
 * only as large as the shape. It asks for the colors each time it is painted,
 * because they can change.
 */
function sketch({ shape, color, isFilled, points, getColors, hasEdge, scale }) {
  const path = pathOf(shape, points);
  const sums = lengths(path);
  const total = sums.at(-1);
  const width = (hasEdge ? 4 : 3) * scale;
  const headSize = Math.min(16 * scale, Math.max(8 * scale, total / 3));
  const margin = headSize + width * 2;
  const [xs, ys] = [path.map((p) => p[0]), path.map((p) => p[1])];
  const [left, top] = [
    Math.floor(Math.min(...xs) - margin),
    Math.floor(Math.min(...ys) - margin),
  ];
  const area = new St.DrawingArea({
    reactive: false,
    x: left,
    y: top,
    width: Math.ceil(Math.max(...xs) + margin) - left,
    height: Math.ceil(Math.max(...ys) + margin) - top,
  });
  const hasHead = shape === "arrow" || shape === "flow";
  const isFlow = shape === "flow";
  let progress = 0;
  let shift = 0;

  area.connect("repaint", () => {
    if (progress === 0) return;
    const rgb = getColors()[color].map((value) => value / 255);
    const cr = area.get_context();
    cr.translate(-left, -top);
    cr.setLineCap(1);
    cr.setLineJoin(1);
    if (isFilled) {
      traceUntil(cr, path, sums, total);
      cr.setSourceRGBA(
        ...rgb,
        (hasEdge ? FILLED_OPACITY : FILLED_OPACITY_ON_GLASS) * progress,
      );
      cr.fill();
    }
    // On the screen, a white edge keeps the line visible on any background.
    const strokes = hasEdge
      ? [
          [width * 2, [1, 1, 1], 0.9],
          [width, rgb, 1],
        ]
      : [[width, rgb, 1]];
    for (const [size, tint, opacity] of strokes) {
      cr.setSourceRGBA(...tint, opacity);
      cr.setLineWidth(size);
      if (isFlow)
        cr.setDash(
          DASH.map((part) => part * scale),
          -shift,
        );
      traceUntil(cr, path, sums, total * progress);
      cr.stroke();
      cr.setDash([], 0);
      if (hasHead && progress === 1) {
        traceHead(cr, path, headSize);
        cr.stroke();
      }
    }
    cr.$dispose();
  });

  let moving = null;
  if (isFlow && mayMove()) {
    const pattern = (DASH[0] + DASH[1]) * scale;
    moving = new Clutter.Timeline({
      actor: area,
      duration: 700,
      repeat_count: -1,
    });
    moving.connect("new-frame", () => {
      shift = moving.get_progress() * pattern;
      area.queue_repaint();
    });
    area.connect("destroy", () => moving.stop());
  }
  const show = (share) => {
    progress = share;
    area.queue_repaint();
    if (share === 1) moving?.start();
  };
  return { actor: area, path, show };
}

/**
 * GNOME usually redraws only the part of the screen that changed. The blur
 * would then mix what lies behind the glass with the glass of the last frame,
 * which leaves a visible block. This lasts as long as the actor.
 */
function redrawFully(actor) {
  const flag = Clutter.DrawDebugFlag.DISABLE_CLIPPED_REDRAWS;
  // Another extension may need it too, and then it has to stay.
  if (Clutter.get_debug_flags()[1] & flag) return;
  Clutter.add_debug_flags(0, flag, 0);
  actor.connect("destroy", () => Clutter.remove_debug_flags(0, flag, 0));
}

function css(color, colors = COLORS) {
  return `rgb(${colors[color].join(",")})`;
}

function textLabel(text, style, maxWidth) {
  const label = new St.Label({ text, reactive: false, style });
  label.clutter_text.line_wrap = true;
  label.clutter_text.line_wrap_mode = Pango.WrapMode.WORD_CHAR;
  label.clutter_text.ellipsize = Pango.EllipsizeMode.NONE;
  // The natural size is only known once the label knows its style.
  return {
    label,
    measure(parent) {
      parent.add_child(label);
      label.ensure_style();
      const natural = label.get_preferred_width(-1)[1];
      const width = Math.ceil(Math.min(natural, maxWidth));
      label.width = width;
      return [width, label.get_preferred_height(width)[1]];
    },
  };
}

function fadeIn(actor) {
  if (animationsEnabled())
    actor.ease({
      opacity: 255,
      duration: 250,
      delay: LABEL_DELAY_MS,
      mode: Clutter.AnimationMode.EASE_OUT_QUAD,
    });
  else actor.opacity = 255;
}

/** The label itself fades in, and then its letters follow one by one. */
function typeIn(label) {
  fadeIn(label);
  typeOut(label, { delay: LABEL_DELAY_MS });
}

/**
 * The label appears while the pen draws the line. A text without a line is
 * written by the pen itself.
 */
function drawWith(pen, line, label, origin) {
  if (label) label.opacity = 0;
  if (line) {
    pen.add({ ...line, origin, begin: () => label && typeIn(label) });
    return;
  }
  const { x, y, width, height } = label;
  pen.add({
    actor: label,
    path: [
      [x, y + height],
      [x + width, y + height],
    ],
    origin,
    begin() {
      if (mayMove()) label.opacity = 255;
      else fadeIn(label);
    },
    show(share) {
      if (share < 1) label.set_clip(0, 0, width * share, height);
      else label.remove_clip();
    },
  });
}

/**
 * Checks everything that arrives over D-Bus, even though only the app may call.
 */
function check({ shape, color, points, content = [] }) {
  if (!SHAPES.includes(shape)) throw new Error("unknown shape");
  if (!Object.hasOwn(COLORS, color)) throw new Error("unknown color");
  const least = { text: 1, area: 3 }[shape] ?? 2;
  if (
    points.length < least ||
    points.length > 100 ||
    !points.flat().every((value) => value >= 0 && value <= 1)
  )
    throw new Error("the shape has invalid points");
  if (
    content.length > MAX_WORDS ||
    !content.flat().every((value) => value >= 0 && value <= 1)
  )
    throw new Error("the words around the shape are invalid");
}

function boundsOf(points) {
  const [xs, ys] = [points.map((p) => p[0]), points.map((p) => p[1])];
  return {
    left: Math.min(...xs),
    right: Math.max(...xs),
    top: Math.min(...ys),
    bottom: Math.max(...ys),
  };
}

/** Marks that lie over the apps. They never take a click. */
export class ScreenMarks {
  constructor(scale, pen, follower) {
    this._scale = scale;
    this._pen = pen;
    this._follower = follower;
    this._layer = new St.Widget({ reactive: false });
    // No line ever crosses a label, also not one that is drawn later.
    this._lines = new St.Widget({ reactive: false });
    this._labels = new St.Widget({ reactive: false });
    this._layer.add_child(this._lines);
    this._layer.add_child(this._labels);
    // What the next label should not cover, for each mark, where the page was
    // when Claude saw it.
    this._taken = new Map();
    Main.uiGroup.add_child(this._layer);
  }

  get isEmpty() {
    return this._lines.get_n_children() === 0;
  }

  draw(monitor, mark) {
    check(mark);
    if (this._lines.get_n_children() >= MAX_DRAWINGS)
      throw new Error("too many drawings");
    this._layer.remove_all_transitions();
    this._layer.opacity = 255;
    Main.uiGroup.set_child_above_sibling(this._layer, null);
    const place = ([x, y]) => [
      monitor.x + x * (monitor.width - 1),
      monitor.y + y * (monitor.height - 1),
    ];
    const words = (mark.content ?? []).map(([left, top, right, bottom]) => [
      ...place([left, top]),
      ...place([right, bottom]),
    ]);
    let points = mark.points.map(place);
    if (mark.shape === "box") points = fitted(points, words, this._scale);
    // One holds the line and one its label. Both move with the page.
    const groups = [this._lines, this._labels].map((layer) => {
      const group = new St.Widget({ reactive: false });
      layer.add_child(group);
      return group;
    });
    const [lineGroup, labelGroup] = groups;
    const taken = { lines: [], labels: [] };
    this._taken.set(lineGroup, taken);
    let line = null;
    if (mark.shape !== "text") {
      line = sketch({
        ...mark,
        points,
        getColors: () => COLORS,
        hasEdge: true,
        scale: this._scale,
      });
      lineGroup.add_child(line.actor);
      taken.lines.push(line.path);
    }
    const label = mark.label
      ? this._addLabel(labelGroup, monitor, mark, points, words)
      : null;
    if (label) taken.labels.push([label.x, label.y, label.width, label.height]);
    if (line || label)
      drawWith(this._pen, line, label, () => [lineGroup.x, lineGroup.y]);
    this._follow(groups, boundsOf(points));
  }

  _follow(groups, bounds) {
    const end = this._follower.add(
      bounds,
      (place) => {
        for (const group of groups) {
          group.visible = place !== null;
          if (!place) continue;
          const { dx, dy, area } = place;
          group.set_position(dx, dy);
          if (area)
            group.set_clip(
              -dx,
              area.top - dy,
              global.stage.width,
              Math.max(0, area.bottom - area.top),
            );
          else group.remove_clip();
        }
      },
      () => {
        for (const group of groups) group.destroy();
      },
    );
    groups[0].connect("destroy", () => {
      this._taken.delete(groups[0]);
      end();
    });
  }

  _addLabel(group, monitor, { shape, color, label: text }, points, words) {
    const { label, measure } = textLabel(
      text,
      `background-color: ${css(color)}; color: white; border-radius: 99px; ` +
        "padding: 5px 13px; font-weight: 600; text-align: center;",
      monitor.width / 3,
    );
    const [width, height] = measure(group);
    const isOutline = ["circle", "box", "area"].includes(shape);
    const gap = 12 * this._scale;
    let places;
    if (shape === "text") {
      const [[x, y]] = points;
      // Claude has chosen this place.
      places = [[x - width / 2, y - height / 2]];
    } else if (isOutline) {
      const gaps = [gap, gap / 2, 2 * gap];
      places = besideOutline(boundsOf(points), width, height, gaps);
    } else {
      places = besideLine(pathOf(shape, points), width, height, gap);
    }
    const taken = [...this._taken.values()];
    const [x, y] = freePlace(places, [width, height], {
      sheet: [monitor.x, monitor.y, monitor.width, monitor.height],
      margin: 0,
      labels: taken.flatMap((other) => other.labels),
      lines: taken.flatMap((other) => other.lines),
      words: words.map(([x0, y0, x1, y1]) => [x0, y0, x1 - x0, y1 - y0]),
    });
    label.set_position(x, y);
    return label;
  }

  fadeOut() {
    if (!animationsEnabled()) {
      this.clear();
      return;
    }
    this._layer.ease({
      opacity: 0,
      duration: 400,
      mode: Clutter.AnimationMode.EASE_OUT_QUAD,
      onComplete: () => this.clear(),
    });
  }

  clear() {
    this._layer.remove_all_transitions();
    this._lines.destroy_all_children();
    this._labels.destroy_all_children();
    this._layer.opacity = 255;
  }

  destroy() {
    this._layer.destroy();
  }
}

/**
 * A pane of glass on which a picture is built up. It can be moved and closed.
 */
export class PictureBoard {
  constructor(title, monitor, pointerX, scale, pen, onClosed) {
    this._scale = scale;
    this._pen = pen;
    this._glass = isDark() ? DARK_GLASS : LIGHT_GLASS;
    // Everything with a style that depends on the glass, and how to get that
    // style.
    this._styles = new Map();
    this._width = Math.round(
      Math.min(monitor.width * 0.46, MAX_BOARD_WIDTH * scale),
    );
    this._height = Math.round(this._width * BOARD_RATIO);
    const header = HEADER_HEIGHT * scale;
    const gap = 24 * scale;

    // On the other half of the screen, so that it does not cover what the user
    // works on.
    const isPointerLeft = pointerX < monitor.x + monitor.width / 2;
    this._actor = new St.Widget({
      reactive: true,
      accessible_name: title,
      width: this._width,
      height: this._height + header,
      x: isPointerLeft
        ? monitor.x + monitor.width - this._width - gap
        : monitor.x + gap,
      y: Math.round(monitor.y + (monitor.height - this._height - header) / 2),
    });
    this._setStyle(
      this._actor,
      (glass) => `background-color: ${glass.pane}; border-radius: ${CORNER}px;`,
    );
    this._addGlass();
    this._addHeader(title, header, onClosed);
    this._sheet = new St.Widget({
      y: header,
      width: this._width,
      height: this._height,
      clip_to_allocation: true,
    });
    this._actor.add_child(this._sheet);
    // What the next label should not cover.
    this._labels = [];
    this._lines = [];
    St.Settings.get().connectObject(
      "notify::color-scheme",
      () => this._changeGlass(),
      this._actor,
    );
    // Top chrome receives clicks, unlike everything else that Linux Buddy
    // draws.
    Main.layoutManager.addTopChrome(this._actor);
    if (animationsEnabled()) {
      this._actor.set_pivot_point(0.5, 0.5);
      const scale = mayMove() ? 0.95 : 1;
      this._actor.set({ opacity: 0, scale_x: scale, scale_y: scale });
      this._actor.ease({
        opacity: 255,
        scale_x: 1,
        scale_y: 1,
        duration: 260,
        mode: Clutter.AnimationMode.EASE_OUT_CUBIC,
      });
    }
  }

  _setStyle(actor, styleOn) {
    actor.style = styleOn(this._glass);
    this._styles.set(actor, styleOn);
  }

  // What is already drawn changes too, or it would be hard to read on the other
  // glass.
  _changeGlass() {
    this._glass = isDark() ? DARK_GLASS : LIGHT_GLASS;
    for (const [actor, styleOn] of this._styles)
      actor.style = styleOn(this._glass);
    for (const drawing of this._sheet.get_children()) {
      if (drawing instanceof St.DrawingArea) drawing.queue_repaint();
    }
  }

  _addGlass() {
    // The effect fills a plain rectangle. Three of them cover the board without
    // its round corners.
    for (const [dx, dy] of [
      [0, CORNER],
      [CORNER, 0],
      [CORNER / 3, CORNER / 3],
    ]) {
      const [x, y] = [
        Math.round(dx * this._scale),
        Math.round(dy * this._scale),
      ];
      const blur = new St.Widget({
        reactive: false,
        x,
        y,
        width: this._actor.width - 2 * x,
        height: this._actor.height - 2 * y,
      });
      blur.add_effect(
        new Shell.BlurEffect({
          mode: Shell.BlurMode.BACKGROUND,
          radius: BLUR_RADIUS * this._scale,
          brightness: 1,
        }),
      );
      this._actor.add_child(blur);
    }
    redrawFully(this._actor);
    // Above the blur, which would wash it out.
    const edge = new St.Widget({
      reactive: false,
      width: this._actor.width,
      height: this._actor.height,
    });
    this._setStyle(
      edge,
      (glass) => `border: 1px solid ${glass.edge}; border-radius: ${CORNER}px;`,
    );
    this._actor.add_child(edge);
  }

  _addHeader(title, height, onClosed) {
    const bar = new St.Widget({ reactive: true, width: this._width, height });
    const label = new St.Label({
      text: title,
      x_align: Clutter.ActorAlign.CENTER,
      y_align: Clutter.ActorAlign.CENTER,
    });
    this._setStyle(
      label,
      (glass) => `color: ${glass.text}; font-weight: 700; font-size: 18px;`,
    );
    label.clutter_text.ellipsize = Pango.EllipsizeMode.END;
    // The same room on both sides, so that the title is centred on the board.
    bar.add_child(
      new St.Bin({
        child: label,
        x: 1.5 * height,
        width: this._width - 3 * height,
        height,
      }),
    );
    const close = new St.Button({
      accessible_name: "Close",
      width: height * 0.56,
      height: height * 0.56,
      x: this._width - height * 0.8,
      y: height * 0.22,
      child: new St.Icon({ icon_name: "window-close-symbolic", icon_size: 16 }),
    });
    this._setStyle(
      close,
      (glass) =>
        `color: ${glass.text}; background-color: ${glass.button}; ` +
        "border-radius: 99px;",
    );
    close.connect("clicked", onClosed);
    this._actor.add_child(bar);
    // Not inside the bar, which would take the click to be moved.
    this._actor.add_child(close);
    makeMovable(bar, this._actor, height);
  }

  draw(mark) {
    check(mark);
    if (this._sheet.get_n_children() > MAX_DRAWINGS)
      throw new Error("too many drawings");
    const points = mark.points.map(([x, y]) => [
      x * this._width,
      y * this._height,
    ]);
    let line = null;
    if (mark.shape !== "text") {
      line = sketch({
        ...mark,
        points,
        getColors: () => this._glass.colors,
        hasEdge: false,
        scale: this._scale,
      });
      this._lines.push(line.path);
      this._sheet.add_child(line.actor);
    }
    const label = mark.label ? this._addLabel(mark, points) : null;
    // The user can move the board meanwhile.
    if (line || label)
      drawWith(this._pen, line, label, () => [
        this._actor.x,
        this._actor.y + this._sheet.y,
      ]);
  }

  _addLabel({ shape, color, label: text }, points) {
    const isOutline = ["circle", "box", "area"].includes(shape);
    const { left, right, top, bottom } = boundsOf(points);
    const gap = 8 * this._scale;
    // A circle has less room for words than the box around it.
    const room = (right - left) * (shape === "box" ? 1 : 0.8) - 2 * gap;
    // The style is in units that grow with the scale by themselves.
    const size = Math.round((this._width / this._scale) * 0.024);
    const styleOn = (glass) => {
      const style =
        `color: ${css(color, glass.colors)}; font-weight: 600; ` +
        `font-size: ${size}px; text-align: center; `;
      if (isOutline) return style;
      return (
        `${style}background-color: ${glass.backing}; ` +
        "border-radius: 99px; padding: 2px 10px;"
      );
    };
    const make = (maxWidth) => textLabel(text, styleOn(this._glass), maxWidth);

    let { label, measure } = make(
      isOutline ? Math.max(room, 1) : this._width * 0.35,
    );
    let [width, height] = measure(this._sheet);
    const longestWord = Math.max(
      ...text.split(/\s+/).map((word) => word.length),
    );
    const isInside =
      isOutline &&
      height <= bottom - top - gap &&
      room >= longestWord * size * 0.6 * this._scale;
    const centred = () => [
      (left + right - width) / 2,
      (top + bottom - height) / 2,
    ];
    const [x, y] = centred();
    let places = [
      [x, y],
      [x, y - height],
      [x, y + height],
    ];
    if (isInside) {
      places = [
        [x, y],
        [x, top + gap],
        [x, bottom - height - gap],
      ];
    } else if (isOutline) {
      label.destroy();
      ({ label, measure } = make(this._width * 0.35));
      [width, height] = measure(this._sheet);
      const [centreX, centreY] = centred();
      const [above, below] = [
        [centreX, top - gap - height],
        [centreX, bottom + gap],
      ];
      places =
        below[1] + height > this._height ? [above, below] : [below, above];
      places.push([right + gap, centreY], [left - gap - width, centreY]);
    } else if (shape !== "text") {
      places = besideLine(pathOf(shape, points), width, height, gap);
    }
    const place = freePlace(places, [width, height], {
      sheet: [0, 0, this._width, this._height],
      margin: gap,
      labels: this._labels,
      lines: this._lines,
    });
    this._labels.push(place);
    this._setStyle(label, styleOn);
    label.set_position(place[0], place[1]);
    return label;
  }

  destroy() {
    this._actor.destroy();
  }
}
