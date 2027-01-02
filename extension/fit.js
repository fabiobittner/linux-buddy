// Gives a box on the screen some room around the words in it.

// In pixels at a scale of 1. The line with its white edge is twice as wide as
// HALF_LINE.
const ROOM = 8;
const HALF_LINE = 4;

/**
 * How far the line stays away from the words when the next ones are this far
 * away. Where there is space for it, two boxes next to each other don't touch.
 */
function roomFor(space, scale) {
  const half = HALF_LINE * scale;
  if (space < 4 * half) return Math.max(0, space / 2);
  return Math.min(ROOM * scale, space / 2 - half);
}

/** Where an edge goes. All values grow to the outside. */
function edge(estimate, word, next, scale) {
  const room = roomFor(next - word, scale);
  return Math.min(Math.max(estimate, word + room), next - room);
}

/**
 * Moves the edges of the box away from the words in it, but not into those
 * around it. Each word is [left, top, right, bottom].
 */
export function fitted([[left, top], [right, bottom]], words, scale) {
  const isInside = ([x0, y0, x1, y1]) =>
    x0 >= left - 1 && y0 >= top - 1 && x1 <= right + 1 && y1 <= bottom + 1;
  const own = words.filter(isInside);
  if (own.length === 0)
    return [
      [left, top],
      [right, bottom],
    ];
  const least = (values) => Math.min(Infinity, ...values);
  const most = (values) => Math.max(-Infinity, ...values);
  const inner = {
    left: least(own.map((word) => word[0])),
    top: least(own.map((word) => word[1])),
    right: most(own.map((word) => word[2])),
    bottom: most(own.map((word) => word[3])),
  };
  const others = words.filter((word) => !isInside(word));
  const beside = others.filter(([, y0, , y1]) => y1 > top && y0 < bottom);
  const above = others.filter(([x0, , x1]) => x1 > left && x0 < right);
  const next = {
    left: most(beside.map((word) => word[2]).filter((x) => x <= inner.left)),
    right: least(beside.map((word) => word[0]).filter((x) => x >= inner.right)),
    top: most(above.map((word) => word[3]).filter((y) => y <= inner.top)),
    bottom: least(
      above.map((word) => word[1]).filter((y) => y >= inner.bottom),
    ),
  };
  return [
    [
      -edge(-left, -inner.left, -next.left, scale),
      -edge(-top, -inner.top, -next.top, scale),
    ],
    [
      edge(right, inner.right, next.right, scale),
      edge(bottom, inner.bottom, next.bottom, scale),
    ],
  ];
}
