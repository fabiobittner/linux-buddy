// Whether things on the screen may move, as set in GNOME.
import St from "gi://St";

/** Fades don't count. They only stop when all animations are switched off. */
export function mayMove() {
  const settings = St.Settings.get();
  // Older versions of GNOME don't have this setting.
  const isReduced =
    St.ReducedMotion !== undefined &&
    settings.reduced_motion === St.ReducedMotion.REDUCE;
  return settings.enable_animations && !isReduced;
}
