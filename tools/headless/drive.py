#!/usr/bin/env python3
"""Input and screenshots for the headless shell, via Mutter's RemoteDesktop
API and the screenshot portal. Commands on stdin (';' separates commands):
  home [X Y]         walk the pointer to the bottom-right corner (X, Y)
  goto X Y           move to global logical X Y in small relative steps
  down / up          left button;  rdown / rup  right button
  key NAME [NAME..]  press keys together (e.g. key Control_L c)
  scroll STEPS       wheel steps (positive scrolls down)
  wait SECONDS       keep D-Bus running for a while
  shot PATH          portal screenshot (the portal's own copy is deleted)
  run CMD [ARGS..]   start a program (shares the RemoteDesktop session)
Positions are tracked within one drive.py process only.
"""
import subprocess
import sys
import time

import gi
gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

bus = Gio.bus_get_sync(Gio.BusType.SESSION)
RD = "org.gnome.Mutter.RemoteDesktop"
KEYSYMS = {"Escape": 0xff1b, "Return": 0xff0d, "Control_L": 0xffe3, "Shift_L": 0xffe1,
           "Alt_L": 0xffe9, "Super_L": 0xffeb, "Print": 0xff61, "BackSpace": 0xff08, "Delete": 0xffff,
           "Left": 0xff51, "Up": 0xff52, "Right": 0xff53, "Down": 0xff54, "space": 0x20}
BTN_LEFT, BTN_RIGHT = 0x110, 0x111


def call(dest, path, iface, method, args=None, reply=None):
    return bus.call_sync(dest, path, iface, method, args,
                         GLib.VariantType(reply) if reply else None,
                         Gio.DBusCallFlags.NONE, 10000, None)


session = None


def rd(method, sig, *args):
    global session
    if session is None:
        session = call(RD, "/org/gnome/Mutter/RemoteDesktop", RD, "CreateSession",
                       None, "(o)").unpack()[0]
        call(RD, session, RD + ".Session", "Start")
        time.sleep(0.3)
    call(RD, session, RD + ".Session", method, GLib.Variant(sig, args))


def pump(seconds):
    ctx = GLib.MainContext.default()
    end = time.time() + seconds
    while time.time() < end:
        ctx.iteration(False)
        time.sleep(0.01)


pos = [0.0, 0.0]


def rel(dx, dy):
    rd("NotifyPointerMotionRelative", "(dd)", float(dx), float(dy))


def home(x=1919.0, y=1079.0):
    # Walking from the top-left hot corner can open the overview: send
    # Escape afterwards (the 'home' recipe in README.md does).
    for _ in range(2):
        for _ in range(30):
            rel(300, 300)
            time.sleep(0.01)
        time.sleep(0.1)
    pos[0], pos[1] = x, y


def goto(x, y):
    dx, dy = x - pos[0], y - pos[1]
    n = max(1, int(max(abs(dx), abs(dy)) // 40) + 1)
    for _ in range(n):
        rel(dx / n, dy / n)
        time.sleep(0.005)
    pos[0], pos[1] = x, y


def portal_shot(path):
    token = "drive%d" % int(time.time() * 1000)
    sender = bus.get_unique_name()[1:].replace(".", "_")
    handle = "/org/freedesktop/portal/desktop/request/%s/%s" % (sender, token)
    result = {}

    def on_response(_c, _s, _p, _i, _sig, params):
        result["r"] = params.unpack()

    sub = bus.signal_subscribe("org.freedesktop.portal.Desktop", "org.freedesktop.portal.Request",
                               "Response", handle, None, 0, on_response)
    call("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
         "org.freedesktop.portal.Screenshot", "Screenshot",
         GLib.Variant("(sa{sv})", ("", {"handle_token": GLib.Variant("s", token),
                                        "interactive": GLib.Variant("b", False)})), "(o)")
    end = time.time() + 10
    while "r" not in result and time.time() < end:
        pump(0.05)
    bus.signal_unsubscribe(sub)
    code, res = result.get("r", (2, {}))
    if code != 0:
        print("shot failed", code)
        return
    f = Gio.File.new_for_uri(res["uri"])
    _ok, data, _ = f.load_contents(None)
    with open(path, "wb") as out:
        out.write(data)
    f.delete(None)  # the portal also saves its own copy
    print("shot", path)


for line in sys.stdin:
    for part in line.split(";"):
        parts = part.split()
        if not parts or parts[0].startswith("#"):
            continue
        cmd, args = parts[0], parts[1:]
        if cmd == "home":
            home(*map(float, args))
        elif cmd == "goto":
            goto(float(args[0]), float(args[1]))
        elif cmd in ("down", "up", "rdown", "rup"):
            rd("NotifyPointerButton", "(ib)", BTN_RIGHT if cmd.startswith("r") else BTN_LEFT,
               cmd.endswith("down"))
        elif cmd == "key":
            keysyms = [KEYSYMS[n] if n in KEYSYMS else ord(n) for n in args]
            for k in keysyms:
                rd("NotifyKeyboardKeysym", "(ub)", k, True)
            time.sleep(0.05)
            for k in reversed(keysyms):
                rd("NotifyKeyboardKeysym", "(ub)", k, False)
        elif cmd == "scroll":
            rd("NotifyPointerAxisDiscrete", "(ui)", 0, int(args[0]))
        elif cmd == "run":
            subprocess.Popen(args)
        elif cmd == "wait":
            pump(float(args[0]))
        elif cmd == "shot":
            portal_shot(args[0])
        time.sleep(0.004)

if session is not None:
    call(RD, session, RD + ".Session", "Stop")
