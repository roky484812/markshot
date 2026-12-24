// MarkShot Helper: tells MarkShot where windows and the pointer are, so it
// can capture a window on Wayland (apps can't find that out themselves), and
// takes screenshots for it without the flash and shutter sound GNOME's
// screenshot portal always adds. It also keeps MarkShot's pinned screenshots
// above other windows. It has no UI. Only the running MarkShot app
// (the owner of its bus name) may ask: window titles and the screen can be
// private.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const APP_ID = 'io.github.roky.MarkShot';
const BUS_NAME = 'io.github.roky.MarkShot.Helper';
const OBJECT_PATH = '/io/github/roky/MarkShot/Helper';
const VERSION = 3;

Gio._promisify(Shell.Screenshot.prototype, 'screenshot');

const IFACE = `<node>
  <interface name="io.github.roky.MarkShot.Helper">
    <!-- Visible windows on the current workspace, topmost first:
         (title, focused, x, y, width, height) in logical desktop pixels,
         frame rectangles (without client-side shadows). -->
    <method name="GetWindows">
      <arg type="a(sbiiii)" name="windows" direction="out"/>
    </method>
    <!-- The pointer position in logical desktop pixels. -->
    <method name="GetPointer">
      <arg type="i" name="x" direction="out"/>
      <arg type="i" name="y" direction="out"/>
    </method>
    <!-- Since version 2. A PNG of the whole desktop, without the pointer,
         the flash or the shutter sound; returns the path of the file, in
         MarkShot's runtime folder. The caller deletes it. -->
    <method name="Screenshot">
      <arg type="s" name="path" direction="out"/>
    </method>
    <!-- Since version 3. Keeps MarkShot's windows with this title above
         others, once per window: switching off "Always on Top" in a window's
         menu lasts. -->
    <method name="KeepAbove">
      <arg type="s" name="title" direction="in"/>
    </method>
    <property name="Version" type="u" access="read"/>
  </interface>
</node>`;

const WINDOW_TYPES = [
    Meta.WindowType.NORMAL,
    Meta.WindowType.DIALOG,
    Meta.WindowType.MODAL_DIALOG,
    Meta.WindowType.UTILITY,
];

class Helper {
    constructor() {
        this._client = null;
        this._raised = new WeakSet();
        this._watch = Gio.bus_watch_name_on_connection(
            Gio.DBus.session, APP_ID, Gio.BusNameWatcherFlags.NONE,
            (_connection, _name, owner) => {
                this._client = owner;
            },
            () => {
                this._client = null;
            });
        this._object = Gio.DBusExportedObject.wrapJSObject(IFACE, this);
        this._object.export(Gio.DBus.session, OBJECT_PATH);
        this._name = Gio.bus_own_name_on_connection(
            Gio.DBus.session, BUS_NAME, Gio.BusNameOwnerFlags.NONE, null, null);
    }

    destroy() {
        Gio.bus_unown_name(this._name);
        Gio.bus_unwatch_name(this._watch);
        this._object.unexport();
    }

    get Version() {
        return VERSION;
    }

    GetWindowsAsync(_params, invocation) {
        if (!this._allowed(invocation))
            return;
        invocation.return_value(new GLib.Variant('(a(sbiiii))', [this._windows()]));
    }

    GetPointerAsync(_params, invocation) {
        if (!this._allowed(invocation))
            return;
        const [x, y] = global.get_pointer();
        invocation.return_value(new GLib.Variant('(ii)', [x, y]));
    }

    async ScreenshotAsync(_params, invocation) {
        if (!this._allowed(invocation))
            return;
        // Same rule as GNOME's own screenshot service.
        const lockdown = new Gio.Settings({schema_id: 'org.gnome.desktop.lockdown'});
        if (lockdown.get_boolean('disable-save-to-disk')) {
            invocation.return_error_literal(Gio.DBusError, Gio.DBusError.ACCESS_DENIED,
                'Saving to disk is disabled');
            return;
        }
        try {
            const dir = GLib.build_filenamev([GLib.get_user_runtime_dir(), 'markshot']);
            GLib.mkdir_with_parents(dir, 0o700);
            const path = GLib.build_filenamev([dir, 'screen.png']);
            const stream = Gio.File.new_for_path(path).replace(null, false,
                Gio.FileCreateFlags.PRIVATE | Gio.FileCreateFlags.REPLACE_DESTINATION, null);
            try {
                await new Shell.Screenshot().screenshot(false, stream);
            } finally {
                stream.close(null);
            }
            invocation.return_value(new GLib.Variant('(s)', [path]));
        } catch (e) {
            invocation.return_error_literal(Gio.DBusError, Gio.DBusError.FAILED, e.message);
        }
    }

    KeepAboveAsync([title], invocation) {
        if (!this._allowed(invocation))
            return;
        for (const actor of global.get_window_actors()) {
            const window = actor.get_meta_window();
            if (window?.get_wm_class() !== APP_ID || window.get_title() !== title ||
                this._raised.has(window))
                continue;
            this._raised.add(window);
            window.make_above();
        }
        invocation.return_value(null);
    }

    _allowed(invocation) {
        if (this._client !== null && invocation.get_sender() === this._client)
            return true;
        invocation.return_error_literal(Gio.DBusError, Gio.DBusError.ACCESS_DENIED,
            'Only MarkShot may ask');
        return false;
    }

    _windows() {
        const workspace = global.workspace_manager.get_active_workspace();
        const focused = global.display.get_focus_window();
        const windows = [];
        // Window actors are in stacking order, bottom first.
        for (const actor of global.get_window_actors().slice().reverse()) {
            const window = actor.get_meta_window();
            if (!window || window.minimized || !window.showing_on_its_workspace())
                continue;
            if (!window.located_on_workspace(workspace))
                continue;
            if (!WINDOW_TYPES.includes(window.get_window_type()))
                continue;
            const rect = window.get_frame_rect();
            windows.push([
                window.get_title() ?? '',
                window === focused,
                rect.x, rect.y, rect.width, rect.height,
            ]);
        }
        return windows;
    }
}

export default class MarkShotHelperExtension extends Extension {
    enable() {
        this._helper = new Helper();
    }

    disable() {
        this._helper?.destroy();
        this._helper = null;
    }
}
