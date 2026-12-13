# MarkShot

A Spectacle-style screenshot and annotation app for Debian-based Linux
(Ubuntu 24.04+, Debian 13+, Linux Mint 22+, Pop!_OS 24.04+), written in Rust
with GTK4 and libadwaita.

> **Status:** early development: the launcher (Super+Shift+S, optionally Print),
> region, full-screen, current-screen and window capture, markers on the
> selection, Quick Copy, delay, include-pointer, PNG / JPEG / WebP and recent
> screenshots work (phase 9 of 10). Next is hardening and the 1.0 release.
> Screen recording is not planned; use your desktop's own recorder.
> See [PLAN.md](PLAN.md) for the full roadmap.

## Install

Download or build `markshot_<version>-1_amd64.deb`, then:

```sh
sudo apt install ./markshot_<version>-1_amd64.deb
```

Use `apt` (not `dpkg -i`) so dependencies are installed automatically.

## Keyboard shortcuts

MarkShot registers these when it starts (change or turn them off in
Preferences → Shortcuts; on GNOME they also appear in Settings → Keyboard →
Custom Shortcuts):

| Shortcut | Action |
|---|---|
| Super+Shift+S | Open the launcher (region, screen or window, pointer, delay, Capture / Copy) |
| Super+Shift+Print | Select a region |
| Ctrl+Print | Select a region and copy it (nothing saved) |
| Ctrl+Shift+Print | Copy the current screen (nothing saved) |

On GNOME, **Preferences → Shortcuts → Use the Print Key** makes Print open the
launcher, Shift+Print capture all screens and Alt+Print the active window
instead of GNOME's screenshot UI.
GNOME's keys are restored when you switch it off.

An optional **Capture the Active Window** shortcut can be set in Preferences.

The same actions are available from the command line: `markshot --launcher`,
`--region`, `--screen`, `--monitor`, `--window` (under the pointer),
`--active-window`, `--copy-region`, `--copy-screen`, with `--delay N`. See
`markshot --help`.

## Markers

After selecting a region, draw on it before capturing. There is no separate
editor: markers exist only while the region is selected, so Screen, Window and
delayed captures, and files already saved, can't be annotated.

| Key | Tool |
|---|---|
| S | Select: move or resize the area, or select a marker |
| P / H | Pen / Highlighter |
| L / A | Line / Arrow |
| R / E | Rectangle / Ellipse |
| T | Text (Enter or a click elsewhere finishes it) |
| N | Numbered marker (1, 2, 3…) |
| X | Pixelate (hides details as coarse blocks) |

Pixelate hides details at a glance, but it isn't a secure redaction: small
pixelated text can sometimes be recovered. Crop sensitive parts out instead.

With **Select**, click a marker to select it (dashed outline), then drag to
move it, press Delete or Backspace to remove it, or pick a colour or width to
restyle it. Esc deselects it. Rectangles and ellipses are picked by their
outline, so the area inside still moves the selection. Ctrl+Z / Ctrl+Shift+Z
undo and redo every change. Right-click returns to Select.

## Saving

Captures are saved to `~/Pictures/Screenshots` and copied to the clipboard;
both can be changed in **Preferences → General**, along with the filename
template and the format: PNG, JPEG (with a quality setting) or lossless WebP.
The clipboard always gets PNG. The top-bar menu lists the last five saved
screenshots under **Recent Screenshots**.

## Window capture

Wayland doesn't let apps see where windows are, so how MarkShot finds them
depends on the session:

- **GNOME on Wayland:** the package installs a small, optional GNOME Shell
  extension, *MarkShot Helper*. Turn it on in **Preferences → Capture →
  Window Detection** (right after installing, log out and back in once so
  GNOME finds it). It only tells MarkShot where windows and the pointer are,
  and answers nobody else. Then the launcher's **Window** mode (Alt+W)
  highlights the window under the pointer and a click picks it.
- **X11 sessions:** windows are found directly; nothing to turn on.
- **Elsewhere** (or with the helper off): window capture opens the desktop's
  own screenshot tool to pick a window (on GNOME, choose **Window** in it).

A window is cut out of a screenshot of the screen, so whatever covers part of
it is captured too, and its shadow is left out. Rounded corners show the
desktop behind them.

## Build from source

### Build the .deb (recommended)

Needs only `podman` (or `docker`). The package is built inside an Ubuntu 24.04
container so it installs on every supported distro:

```sh
make deb          # → dist/markshot_<version>-1_amd64.deb
make install-deb  # sudo apt install ./dist/*.deb
```

### Develop on the host

One-time setup:

```sh
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev rustup
rustup default stable
cargo install cargo-deb   # only needed for `make deb-local`
```

Then:

```sh
make run     # run from the source tree
make test    # cargo test
make lint    # rustfmt + clippy
```

`make deb-local` builds the `.deb` against the host's libraries; that package
installs only on the same distro version or newer.

## Uninstall

First remove MarkShot's shortcuts and give the Print key back to GNOME (the
package can't change your personal settings itself):

```sh
markshot --reset-shortcuts
sudo apt remove markshot
```

## Licence

MIT — see [LICENSE](LICENSE).
