// Lets the user move something by dragging it.
import Clutter from "gi://Clutter";

import * as Main from "resource:///org/gnome/shell/ui/main.js";

/**
 * Dragging `handle` moves `actor`. So much of it, in pixels, stays reachable at
 * every edge.
 */
export function makeMovable(handle, actor, reach, onMoved = () => {}) {
  let start = null;
  const stop = () => {
    start?.grab.dismiss();
    start = null;
    return Clutter.EVENT_STOP;
  };
  handle.connect("button-press-event", (_handle, event) => {
    stop();
    const [x, y] = event.get_coords();
    start = {
      dx: actor.x - x,
      dy: actor.y - y,
      grab: global.stage.grab(handle),
    };
    return Clutter.EVENT_STOP;
  });
  handle.connect("motion-event", (_handle, event) => {
    if (!start) return Clutter.EVENT_PROPAGATE;
    const [x, y] = event.get_coords();
    actor.set_position(
      Math.round(
        Math.max(
          reach - actor.width,
          Math.min(x + start.dx, global.stage.width - reach),
        ),
      ),
      Math.round(
        Math.max(
          Main.layoutManager.panelBox.height,
          Math.min(y + start.dy, global.stage.height - reach),
        ),
      ),
    );
    onMoved();
    return Clutter.EVENT_STOP;
  });
  handle.connect("button-release-event", stop);
  handle.connect("destroy", stop);
}
