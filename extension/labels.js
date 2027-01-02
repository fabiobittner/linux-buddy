// Finds a free place for each label on the screen and on the picture board.

const STEP = 4;
// Hiding another label is worse than hiding a word or a line.
const LABEL_COST = 1000;
const LINE_WIDTH = 8;

/** How long the line is up to each of its points. */
export function lengths(path) {
  const sums = [0];
  for (let i = 1; i < path.length; i++)
    sums.push(
      sums[i - 1] +
        Math.hypot(path[i][0] - path[i - 1][0], path[i][1] - path[i - 1][1]),
    );
  return sums;
}

/** The point at this share of the way, and the direction of the line there. */
export function pointAt(path, share) {
  const sums = lengths(path);
  if (path.length < 2 || sums.at(-1) === 0)
    return { x: path[0][0], y: path[0][1], dx: 1, dy: 0 };
  const goal = sums.at(-1) * share;
  const i = Math.max(
    1,
    sums.findIndex((sum) => sum >= goal),
  );
  const [[x0, y0], [x1, y1]] = [path[i - 1], path[i]];
  const length = sums[i] - sums[i - 1] || 1;
  const part = (goal - sums[i - 1]) / length;
  return {
    x: x0 + (x1 - x0) * part,
    y: y0 + (y1 - y0) * part,
    dx: (x1 - x0) / length,
    dy: (y1 - y0) / length,
  };
}

/**
 * Places beside a line, best first: above the middle of a flat one, to the
 * right of a steep one.
 */
export function besideLine(path, width, height, gap) {
  return [0.5, 0.35, 0.65, 0.2, 0.8].flatMap((share) => {
    const { x, y, dx, dy } = pointAt(path, share);
    const sign = (Math.abs(dx) >= Math.abs(dy) ? dx : dy) < 0 ? -1 : 1;
    return [sign, -sign].map((side) => {
      const [nx, ny] = [dy * side, -dx * side];
      // Far enough that no corner of the label touches a straight line.
      const distance =
        (Math.abs(nx) * width) / 2 + (Math.abs(ny) * height) / 2 + gap;
      return [x + nx * distance - width / 2, y + ny * distance - height / 2];
    });
  });
}

/** Places around an outline, best first. `gaps` are distances from it. */
export function besideOutline(
  { left, right, top, bottom },
  width,
  height,
  gaps,
) {
  // From the middle towards both ends.
  const along = (start, end, size) =>
    [0.5, 0, 1, 0.25, 0.75].map(
      (share) => start + (end - start - size) * share,
    );
  const [xs, ys] = [along(left, right, width), along(top, bottom, height)];
  return xs.flatMap((x, i) =>
    gaps.flatMap((gap) => [
      [x, bottom + gap],
      [x, top - gap - height],
      [right + gap, ys[i]],
      [left - gap - width, ys[i]],
    ]),
  );
}

/** How much of the line runs through the rectangle. */
function lengthInside(path, [left, top, width, height]) {
  let inside = 0;
  for (let i = 1; i < path.length; i++) {
    const [[x0, y0], [x1, y1]] = [path[i - 1], path[i]];
    const length = Math.hypot(x1 - x0, y1 - y0);
    const count = Math.ceil(length / STEP);
    for (let k = 0; k < count; k++) {
      const [x, y] = [
        x0 + ((x1 - x0) * (k + 0.5)) / count,
        y0 + ((y1 - y0) * (k + 0.5)) / count,
      ];
      if (x > left && x < left + width && y > top && y < top + height)
        inside += length / count;
    }
  }
  return inside;
}

const within = (value, least, most) =>
  Math.round(Math.max(least, Math.min(value, most)));

function sharedArea([x0, y0, w0, h0], [x1, y1, w1, h1]) {
  const width = Math.min(x0 + w0, x1 + w1) - Math.max(x0, x1);
  const height = Math.min(y0 + h0, y1 + h1) - Math.max(y0, y1);
  return Math.max(0, width) * Math.max(0, height);
}

/**
 * The first place that covers nothing, or else the one that covers least.
 * `words` are rectangles like `labels`, but less important. No label comes
 * closer than `margin` to the edge of the sheet.
 */
export function freePlace(
  places,
  [width, height],
  { sheet: [left, top, across, down], margin, labels, lines, words = [] },
) {
  let best = null;
  for (const [x, y] of places) {
    const place = [
      within(x, left + margin, left + across - width - margin),
      within(y, top + margin, top + down - height - margin),
      width,
      height,
    ];
    const covered = (areas) =>
      areas.reduce((sum, area) => sum + sharedArea(place, area), 0);
    const cost =
      covered(labels) * LABEL_COST +
      covered(words) +
      lines.reduce((sum, line) => sum + lengthInside(line, place), 0) *
        LINE_WIDTH;
    if (best === null || cost < best.cost) best = { place, cost };
    if (cost === 0) break;
  }
  return best.place;
}
