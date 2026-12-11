// MarkShot Helper: tells MarkShot where windows and the pointer are, so it
// can capture a window on Wayland (apps can't find that out themselves).
// It captures nothing and has no UI. Only the running MarkShot app (the owner
// of its bus name) may ask: window titles can be private.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const APP_ID = 'io.github.roky.MarkShot';
const BUS_NAME = 'io.github.roky.MarkShot.Helper';
const OBJECT_PATH = '/io/github/roky/MarkShot/Helper';
const VERSION = 1;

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
