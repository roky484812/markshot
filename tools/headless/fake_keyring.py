#!/usr/bin/env python3
"""Stand-in for gnome-keyring's GetEnvironment: gsd-media-keys asks for it
before running a custom shortcut and waits ~25 s without it. Holds no
secrets; answers with an empty environment."""
import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

XML = """<node><interface name="org.gnome.keyring.Daemon">
<method name="GetEnvironment"><arg type="a{ss}" direction="out"/></method>
</interface></node>"""
node = Gio.DBusNodeInfo.new_for_xml(XML)


def on_call(_conn, _sender, _path, _iface, _method, _params, invocation):
    invocation.return_value(GLib.Variant("(a{ss})", ({},)))


def on_acquired(conn, _name):
    conn.register_object("/org/gnome/keyring/daemon", node.interfaces[0], on_call, None, None)


Gio.bus_own_name(Gio.BusType.SESSION, "org.gnome.keyring", 0, on_acquired, None, None)
GLib.MainLoop().run()
