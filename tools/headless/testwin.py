#!/usr/bin/env python3
"""A plain GTK window for tests: testwin.py TITLE WIDTH HEIGHT [COLOR]."""
import sys

import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk

title, width, height = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
color = sys.argv[4] if len(sys.argv) > 4 else "#3584e4"
app = Gtk.Application(application_id=None)


def activate(app):
    css = Gtk.CssProvider()
    css.load_from_string("window.testwin { background: %s; }" % color)
    Gtk.StyleContext.add_provider_for_display(
        Gtk.Widget.get_display(Gtk.Label()), css, 800)
    window = Gtk.ApplicationWindow(application=app, title=title,
                                   default_width=width, default_height=height)
    window.add_css_class("testwin")
    window.set_child(Gtk.Label(label=title))
    window.present()


app.connect("activate", activate)
app.run([])
