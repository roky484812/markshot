# MarkShot

A Spectacle-style screenshot and annotation app for Debian-based Linux
(Ubuntu 24.04+, Debian 13+, Linux Mint 22+, Pop!_OS 24.04+), written in Rust
with GTK4 and libadwaita.

![MarkShot demo: press Super+Shift+Print, drag to select a chart, add a box, an arrow and a note, capture it, then paste it into a ticket](docs/markshot-demo.gif)

## Features

**Capture**
- **Region:** the screen freezes, you drag a selection, then copy, save or
  mark it up. The last region can be remembered.
- **Screen:** the whole desktop or one monitor.
- **Window:** the window under the pointer, or the focused window (on GNOME
  Wayland through a small helper extension that ships with MarkShot).
- **Launcher:** one shortcut (Super+Shift+S, or Print if you choose) opens
  a bar to pick Region, Screen or Window and what happens next.
- **Delay** with a cancellable countdown, and an optional mouse pointer.

**Markers** drawn right on the selection
- Pen, highlighter, line, arrow, rectangle, ellipse, text, numbered steps and
  pixelate.
- The Select tool moves, restyles or deletes a marker; every change can be
  undone and redone.

**After capturing**
- Copy to the clipboard, save automatically, or both. Files are PNG, JPEG or
  WebP, with your own folder and file-name pattern.
- A notification with Open and Show in Folder.
- **Copy Text** reads the text in a selection and copies it. English works out
  of the box.
- **Pin** keeps a capture on screen as a small, zoomable window.
- **Run After Saving** runs your own command on each file, such as an upload
  script; a link it prints shows up in the notification.

**Everyday use**
- A small top-bar menu: open MarkShot, capture a region, open the screenshots
  folder. Middle-click the icon to capture a region straight away.
- Global shortcuts you can change, with conflict warnings; MarkShot can take
  over the Print key and gives GNOME's keys back when you switch it off.
- A command line for scripts (`--region`, `--screen`, `--window`,
  `--active-window`, `--delay N`, `--extract-text`, …) and a man page.
- Error notifications explain the problem and offer **Try Again**.
- Ready for translation (no translations ship yet).

**Left out on purpose:** a separate annotation editor (markers cover it),
blur (pixelate does the same job) and screen recording. For recording, use
your desktop's own recorder (GNOME: Ctrl+Shift+Alt+R). See
[PLAN.md](PLAN.md) for how MarkShot was built.

## Install

Download `markshot_<version>-1_amd64.deb` (or `_arm64.deb`) from the
[Releases page](https://github.com/roky484812/markshot/releases), or build it
(below), then:

```sh
sudo apt install ./markshot_<version>-1_amd64.deb
markshot --background &    # or log out and back in
```

Use `apt` (not `dpkg -i`) so dependencies are installed automatically. After
upgrading, restart the background service (`markshot --quit; markshot
--background &`) or log in again, so the new version is the one running.

On GNOME, the top-bar icon needs the AppIndicator extension
(`gnome-shell-extension-appindicator`, already on Ubuntu).

### Tested distros

| Distro | Install, dependencies, files, uninstall | Desktop tested |
|---|---|---|
| Ubuntu 24.04 LTS | ✅ | — |
| Ubuntu 26.04 LTS | ✅ | ✅ GNOME 50 (Wayland, headless test session) |
| Debian 13 | ✅ | — |
| Linux Mint 22, Pop!_OS 24.04, Kubuntu, Xubuntu | built for them (Ubuntu 24.04 base) | not tested |

"Install" is checked by `tools/distro-test.sh` in clean containers; the
desktop column means the app itself was driven there. Reports from other
desktops are welcome.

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
`--active-window`, `--copy-region`, `--copy-screen`, `--extract-text`, with
`--delay N`. See `markshot --help` or `man markshot`.

## Markers

After selecting a region, draw on it before capturing. There is no separate
editor: markers exist only while the region is selected, so Screen and Window
captures, and files already saved, can't be annotated. With a delay set in the
launcher, draw your markers first, then press Capture or Copy: after the
countdown the area is captured again and your markers are drawn onto it.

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

## Copy Text and Pin

The selection's bar (and the launcher) has two more buttons:

- **Copy Text** (Ctrl+T) reads the text in the selection and copies it, using
  [tesseract](https://github.com/tesseract-ocr/tesseract), which is installed
  with MarkShot and reads English. To read Bangla (Bengali) too, install its
  language data:

  ```sh
  sudo apt install tesseract-ocr-ben
  ```

  then set **Preferences → Capture → Text Recognition** to `eng+ben`. Other
  languages work the same way (`tesseract-ocr-deu` and `eng+deu` for German).
  If you built MarkShot yourself without tesseract, the button is hidden.
  `markshot --extract-text` selects a region and copies its text directly.
- **Pin** (Ctrl+P) keeps the selection on screen in a small borderless
  window: drag to move it, scroll or +/- to zoom (0 resets), Ctrl+C to copy,
  right-click for a menu, Esc or a double-click to close. On GNOME (Wayland)
  it stays above other windows when the *MarkShot Helper* is on (see
  [Window capture](#window-capture)). Without it, and on other desktops, use
  the window menu's **Always on Top** (Alt+Space on GNOME).

Both use what is on screen when you press them, so the delay doesn't apply.

## Saving

Captures are saved to `~/Pictures/Screenshots` and copied to the clipboard;
both can be changed in **Preferences → General**, along with the filename
template and the format: PNG, JPEG (with a quality setting) or lossless WebP.
The clipboard always gets PNG.

**Run After Saving** (same page) runs a command with every saved screenshot,
for example an upload script: `~/bin/upload %f`. `%f` becomes the file's path
as one argument (it's added at the end if missing); no shell is involved, so
use `sh -c '…'` for pipes. The first line the command prints is shown in a
notification, with an **Open** button when it's a link. Failures are
reported with the command's last error line.

## Window capture

Wayland doesn't let apps see where windows are, so how MarkShot finds them
depends on the session:

- **GNOME on Wayland:** the package installs a small, optional GNOME Shell
  extension, *MarkShot Helper*. Turn it on in **Preferences → Capture →
  Window Detection** (right after installing, log out and back in once so
  GNOME finds it). It tells MarkShot where windows and the pointer are, and
  takes screenshots without GNOME's flash and shutter sound (the screenshot
  portal always plays them), and keeps pinned screenshots on top; it answers
  nobody else. Then the launcher's **Window** mode (Alt+W)
  highlights the window under the pointer and a click picks it.
- **X11 sessions:** windows are found directly; nothing to turn on.
- **Elsewhere** (or with the helper off): window capture opens the desktop's
  own screenshot tool to pick a window (on GNOME, choose **Window** in it).

A window is cut out of a screenshot of the screen, so whatever covers part of
it is captured too, and its shadow is left out. Rounded corners show the
desktop behind them.

## Limitations

Wayland keeps apps from seeing the screen and each other, so some things
work differently than on X11:

- **Permission:** screenshots go through the desktop's screenshot service
  (portal). The first capture may ask for permission; if it's refused,
  allow MarkShot in Settings → Apps and use **Try Again** in the notification.
- **Clipboard:** an app must have focus to set the clipboard, so Quick Copy
  briefly shows a small "Copied to clipboard" message that takes focus.
- **Pointer:** apps can't read the pointer position. MarkShot learns it when
  its own overlay opens under the pointer; if that fails, the shot is saved
  without a cursor.
- **Shortcuts:** GNOME gets custom keybindings and KDE the GlobalShortcuts
  portal. On other desktops, bind `markshot --launcher` (and the other
  commands) to keys in the desktop's own keyboard settings.
- **Windows:** see [Window capture](#window-capture).

## Troubleshooting

- **"No screenshot service was found":** install `xdg-desktop-portal` and the
  backend for your desktop (`xdg-desktop-portal-gnome`, `-kde`, `-xapp` or
  `-gtk`), then log out and back in.
- **No icon in the top bar:** install and enable the AppIndicator extension,
  or turn the icon off in Preferences; shortcuts and `markshot --launcher` work
  without it.
- **Changes don't show after upgrading:** the old version is still running in
  the background: `markshot --quit; markshot --background &`.
- **"Could not save the screenshot":** the message says why (disk full, no
  permission, …); choose another folder in **Preferences → General**.
- Run `markshot --background` in a terminal to see its log.

## Translations

MarkShot uses gettext (text domain `markshot`). `make pot` updates
`po/markshot.pot`; add a translation as `po/<lang>.po` (for example with
`msginit -i po/markshot.pot -l de -o po/de.po`) and list `<lang>` in
`po/LINGUAS`. `make deb` compiles and installs it. To try one from the source
tree, compile it to `<dir>/<lang>/LC_MESSAGES/markshot.mo` and start MarkShot
with `MARKSHOT_LOCALE_DIR=<dir>`.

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
make check-data  # validate desktop, AppStream, schema, man page
```

`tools/headless/` runs MarkShot in a private, invisible GNOME session for
testing (see its README), and `tools/distro-test.sh` installs the built
package in clean Ubuntu and Debian containers.

### Releases

Pushing a tag `vX.Y.Z` (matching the version in `Cargo.toml`) makes GitHub
Actions build the amd64 and arm64 packages and attach them to a GitHub
Release.

### APT repository (optional)

After each release, `.github/workflows/apt-repo.yml` can publish every
released package as a signed APT repository on GitHub Pages, so users get
updates with `apt upgrade`. It stays off until the repository owner:

1. creates a signing key and stores it as the secret `APT_SIGNING_KEY`:

   ```sh
   export GNUPGHOME=$(mktemp -d)
   gpg --batch --passphrase '' --quick-gen-key "MarkShot APT <you@example.com>" ed25519 sign 3y
   gpg --armor --export-secret-keys | gh secret set APT_SIGNING_KEY
   ```

   (keep a backup of that key; a new key means users must re-import it);
2. sets **Settings → Pages → Source** to **GitHub Actions**.

Users then follow the instructions on the Pages site
(`https://<owner>.github.io/markshot/`). `packaging/apt-repo.sh` builds the
same repository locally (`GPG_KEY_ID=… packaging/apt-repo.sh out dist/*.deb`).

`make deb-local` builds the `.deb` against the host's libraries; that package
installs only on the same distro version or newer.

## Uninstall

First remove MarkShot's shortcuts and give the Print key back to GNOME (the
package can't change your personal settings itself):

```sh
markshot --reset-shortcuts
markshot --quit
sudo apt remove markshot
```

If you turned on the MarkShot Helper extension, it's removed with the package;
GNOME forgets it at the next login.

## Licence

MIT — see [LICENSE](LICENSE).
