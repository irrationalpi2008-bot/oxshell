# Fake xdg-desktop-portal FileChooser for tests: python3 fake-portal.py LOG
# Owns org.freedesktop.portal.Desktop on the session bus (use the nested sandbox's
# private bus: contrib/nested.sh exports DBUS_SESSION_BUS_ADDRESS). OpenFile / SaveFile
# log their options and answer 0.3 s later on the request path derived from
# handle_token: OpenFile with two files (one with a space), SaveFile with the
# suggested name, a title containing "cancel" with response 1.
import sys
from gi.repository import Gio, GLib

log = open(sys.argv[1], "w", buffering=1)
XML = """
<node>
  <interface name="org.freedesktop.portal.FileChooser">
    <method name="OpenFile"><arg type="s" direction="in"/><arg type="s" direction="in"/>
      <arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
    <method name="SaveFile"><arg type="s" direction="in"/><arg type="s" direction="in"/>
      <arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
  </interface>
</node>"""
node = Gio.DBusNodeInfo.new_for_xml(XML)


def on_call(conn, sender, path, iface, method, params, inv):
    parent, title, opts = params.unpack()
    token = opts.get("handle_token", "t")
    req = "/org/freedesktop/portal/desktop/request/%s/%s" % (sender[1:].replace(".", "_"), token)
    log.write("%s title=%r opts=%s\n" % (method, title, params.get_child_value(2).print_(True)))
    inv.return_value(GLib.Variant("(o)", (req,)))
    if "cancel" in title:
        code, res = 1, {}
    elif method == "OpenFile":
        code, res = 0, {"uris": GLib.Variant("as", ["file:///tmp/a.png", "file:///tmp/my%20file.jpg"])}
    else:
        name = opts.get("current_name", "x")
        code, res = 0, {"uris": GLib.Variant("as", ["file:///tmp/" + name])}

    def answer():
        conn.emit_signal(None, req, "org.freedesktop.portal.Request", "Response",
                         GLib.Variant("(ua{sv})", (code, res)))
        return False
    GLib.timeout_add(300, answer)


def on_bus(conn, name):
    conn.register_object("/org/freedesktop/portal/desktop", node.interfaces[0], on_call, None, None)


Gio.bus_own_name(Gio.BusType.SESSION, "org.freedesktop.portal.Desktop", Gio.BusNameOwnerFlags.NONE,
                 on_bus, lambda *a: log.write("name acquired\n"), lambda *a: log.write("name lost\n"))
GLib.MainLoop().run()
