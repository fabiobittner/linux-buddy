// Shows an orange arrow as an ordinary X11 window, without any extension.
import GLib from 'gi://GLib';
GLib.setenv('GDK_BACKEND', 'x11', true);
const {default: Gdk} = await import('gi://Gdk?version=3.0');
const {default: Gtk} = await import('gi://Gtk?version=3.0');
const {default: Cairo} = await import('cairo');

if (!Gtk.init_check(null)[0])
    throw new Error('No X11 display');
const SIZE = 48;
// A popup window is placed by the app itself, not by the window manager.
const window = new Gtk.Window({type: Gtk.WindowType.POPUP, app_paintable: true, accept_focus: false});
window.set_visual(window.get_screen().get_rgba_visual());
window.set_default_size(SIZE, SIZE);
window.connect('draw', (_, cr) => {
    cr.setOperator(Cairo.Operator.SOURCE);
    cr.setSourceRGBA(0, 0, 0, 0);
    cr.paint();
    cr.setSourceRGBA(1, 0.55, 0, 1);
    cr.moveTo(0, 0);
    cr.lineTo(SIZE * 0.92, SIZE * 0.42);
    cr.lineTo(SIZE * 0.42, SIZE * 0.92);
    cr.closePath();
    cr.fill();
    cr.$dispose();
    return true;
});
window.show_all();
window.input_shape_combine_region(new Cairo.Region());
const area = window.get_display().get_primary_monitor()?.get_geometry()
    ?? window.get_display().get_monitor(0).get_geometry();
window.move(area.x + area.width / 2, area.y + area.height / 2);
print(`XWayland arrow shown at ${area.x + area.width / 2}, ${area.y + area.height / 2}.`);
Gtk.main();
