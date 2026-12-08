import os, sys
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
loop = GLib.MainLoop()
token = "ferry%d" % os.getpid()
path = "/org/freedesktop/portal/desktop/request/%s/%s" % (bus.get_unique_name()[1:].replace(".", "_"), token)
def done(conn, sender, obj, iface, sig, params):
    code, results = params.unpack()
    for u in results.get("uris", []):
        print(u, flush=True)
    loop.quit()
bus.signal_subscribe("org.freedesktop.portal.Desktop", "org.freedesktop.portal.Request", "Response", path, None, Gio.DBusSignalFlags.NONE, done)
opts = {"handle_token": GLib.Variant("s", token), "multiple": GLib.Variant("b", True)}
bus.call_sync("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.FileChooser", "OpenFile", GLib.Variant("(ssa{sv})", ("", "Send files to the phone", opts)), None, Gio.DBusCallFlags.NONE, -1)
loop.run()
