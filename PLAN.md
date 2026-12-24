# MarkShot — a Spectacle-style screenshot app for Debian-based Linux

A standalone desktop app (**not** a GNOME Shell extension), written in **Rust**,
that recreates the KDE Spectacle workflow: a tray icon in the top bar, a
launcher opened by a shortcut (like GNOME's native `Print` screenshot UI),
region / screen / window capture, Quick Copy straight to the clipboard,
markers drawn right on the selection and save / copy / share actions.

**Deliverable:** `make deb` produces **one file** —
`dist/markshot_<version>-1_amd64.deb` — installed with
`sudo apt install ./dist/markshot_<version>-1_amd64.deb`.

| | |
|---|---|
| Primary target | Ubuntu 26.04 (GNOME 50, Wayland) — the dev machine |
| Also supported | Ubuntu 24.04+, Debian 13+, Linux Mint 22+, Pop!_OS 24.04+, Zorin 18+ (GNOME, KDE Plasma, Cinnamon, Xfce; Wayland and X11) |
| Not supported | Debian 12 / Ubuntu 22.04 (libadwaita too old, < 1.5) |
| Language | **Rust** (stable, edition 2024, MSRV 1.92) |
| UI | **gtk4-rs + libadwaita-rs** (native GNOME look) |
| Build / package | `cargo` + **`cargo-deb`** → single `.deb` |
| App ID | `io.github.roky.MarkShot` · package name `markshot` · binary `/usr/bin/markshot` · licence MIT |

### Why this Rust stack
- **One native binary** (`/usr/bin/markshot`) with a cold start of about
  100 ms. The tray runs in the same process (pure-Rust `ksni`), so there's no
  helper process and no GTK3.
- **`cargo-deb`** turns `Cargo.toml` metadata into a single `.deb`.
  `dpkg-shlibdeps` works out the library dependencies automatically.
- Mature crates for every hard part: `ashpd` (desktop portals), `zbus` (D-Bus),
  `image` (PNG/JPEG/WebP encoding with no extra system loaders), `x11rb`
  (X11 fallback).
- Trade-off: a Rust `.deb` is **architecture-specific**. `make deb` on this
  machine builds the amd64 file; CI also builds arm64 for releases. You still
  download and install just one file.

### Crates

| Purpose | Crate |
|---|---|
| UI | `gtk4` 0.11 (feature `v4_14`), `libadwaita` 0.9 (feature `v1_5`), `gdk4`, `gio`, `glib`, `cairo-rs` |
| Resources | `glib-build-tools` (in `build.rs`, bundles CSS and icons into a GResource) |
| Portals (Screenshot, GlobalShortcuts, host registry) | `ashpd` (feature `gtk4`) |
| D-Bus (GNOME helper, Shell.Extensions, FileManager1, keybindings) | `zbus` |
| Tray icon (StatusNotifierItem) | `ksni` |
| CLI | `clap` (derive) |
| Image encode / crop / pixelate | `image` |
| X11 fallback (cargo feature `x11`) | `x11rb` |
| Filename templates | `chrono` |
| i18n | `gettext-rs` |
| Errors / logging | `anyhow`, `thiserror`, `tracing`, `tracing-subscriber` |
| Thread → GTK messaging | `async-channel` |

---

## 1. Feature parity checklist (Spectacle → MarkShot)

| Feature | MarkShot | Phase |
|---|---|---|
| Tray icon in the top bar (toggle in settings) | ✅ | 1 |
| Rectangular region (frozen screen, resize handles, magnifier) | ✅ | 3 |
| All screens / Current screen | ✅ | 2 |
| Active window / Window under cursor | ✅ (GNOME: optional helper, see §2.4) | 6 |
| **Quick Copy**: clipboard only, no file | ✅ | 2, 3 & 5 |
| **Copy button beside Capture** on the selection's action bar | ✅ | 3 |
| **Launcher opened by one shortcut** (like native `Print`) | ✅ | 5 |
| Global shortcuts (Print takeover, Ctrl+Print, …) | ✅ | 5 |
| Capture delay + countdown | ✅ | 4 |
| Include mouse pointer | ⚠️ limited on Wayland (see §2.5) | 4 |
| Remember last region | ✅ | 3 |
| Markers on the selection: arrow, line, rect, ellipse, pen, highlighter, text, number stamps, pixelate, undo/redo; select, move, delete and restyle a marker | ✅ (no separate editor window) | 4 & 8 |
| Auto-save / filename template / PNG·JPG·WebP | ✅ | 2 & 9 |
| Open / Show in Folder / copy file path | ✅ | 2 & 9 |
| Notification with Open / Show in Folder | ✅ | 2 |
| Screen recording | ❌ dropped (out of scope; use GNOME's or KDE's own recorder) | — |
| OCR, pin to screen | optional | 11 |

---

## 2. Architecture

```
                        ┌───────────────────────────────┐
  GNOME custom keys ───▶│ markshot --launcher / --region│  (same binary; forwards the
  tray menu clicks  ───▶│  --copy-region / --screen …   │   request to the running
                        └──────────────┬────────────────┘   instance via GApplication D-Bus)
                                       ▼
┌──────────── markshot (resident background service, adw::Application) ──────────┐
│  main thread (GLib main loop)                                                   │
│   CaptureService ── backends: PortalBackend (ashpd, default) ·                  │
│                               GnomeHelperBackend (zbus) · X11Backend (x11rb)    │
│   Overlay (fullscreen frozen window per monitor)                                │
│     ├─ RegionSelector + ActionBar  [Capture][Copy][✕] + marker toolbar         │
│     ├─ LauncherBar  [Region][Screen][Window] … (Capture)(Copy)                   │
│     └─ Countdown                                                                │
│   Output: encode (image) · save · clipboard (gdk4) · gio::Notification          │
│   PreferencesDialog (adw)                                                       │
│   ShortcutManager (GNOME custom keybindings · GlobalShortcuts portal)           │
│                                                                                 │
│  tray thread (ksni) ──async-channel──▶ main thread actions                      │
└─────────────────────────────────────────────────────────────────────────────────┘
```

Async model: portal/D-Bus futures (`ashpd`, `zbus`) are awaited on the GTK
main context with `glib::spawn_future_local`. The `ksni` tray runs on its own
thread and sends `Action` enums back over an `async_channel`. Heavy image work
(encoding) runs in `gio::spawn_blocking`, so the UI never stalls.

### 2.1 Why a resident background service
- **Wayland clipboard:** clipboard data belongs to the process that set it. If
  MarkShot exited after a Quick Copy, the image would vanish from the clipboard
  (unless a clipboard manager grabs it). The resident service keeps it alive.
- **Instant shortcuts:** a shortcut runs `markshot --launcher`, which hands the
  request to the running instance. The frozen overlay appears as soon as the
  portal returns the image.
- Starts on login via `/etc/xdg/autostart/io.github.roky.MarkShot-autostart.desktop`
  (runs `markshot --background`). The "Start on login" setting turns this off
  per user (writes `Hidden=true` to `~/.config/autostart/`).

### 2.2 Capturing on Wayland (the main constraint)
Normal apps cannot read the screen directly on Wayland. MarkShot uses the
**xdg-desktop-portal Screenshot API** through `ashpd`
(`Screenshot::request().interactive(false)`):
1. Register the app ID with the host portal registry (`ashpd::register_host_app`)
   so the portal knows it's `io.github.roky.MarkShot` (non-Flatpak apps).
2. The **first** capture shows a one-time GNOME dialog, "Allow MarkShot to take
   screenshots?". After that it's silent (stored in the permission store).
3. The portal returns a PNG of the whole desktop. MarkShot shows it in a
   fullscreen window on every monitor (the "frozen screen"), and the user
   selects on top of that. This is the same approach Flameshot uses.
4. HiDPI / fractional scaling: map logical monitor geometry (`gdk::Monitor`) to
   physical pixels in the portal image; tested at 100 %, 125 % and 200 %.

On X11 sessions where no portal backend is available, `X11Backend` (`x11rb`)
grabs the root window instead.

### 2.3 Tray icon in the top bar
The tray uses **`ksni`** (pure-Rust StatusNotifierItem over D-Bus), inside the
main binary:
- Ubuntu: works out of the box (the `ubuntu-appindicators` extension is on by default).
- Debian GNOME: needs `gnome-shell-extension-appindicator` (a `Recommends:`;
  the app shows a hint in Preferences if the tray isn't visible).
- KDE, Cinnamon, Xfce, MATE: native support.

### 2.4 Window capture
On Wayland, apps can't list windows or their positions. Options, in order:
1. **GNOME (optional):** the `.deb` also installs a ~100-line helper,
   `markshot-helper@roky.github.io`, to `/usr/share/gnome-shell/extensions/`. GNOME
   extensions must be written in JavaScript, so this is the only non-Rust
   code. The helper doesn't capture anything; it only answers D-Bus calls
   `GetWindows()` (window rectangles in stacking order) and
   `GetFocusedWindow()`. MarkShot then crops the frozen screenshot.
   Preferences has a button: **Enable window detection**. This helper is
   **optional**, and MarkShot works fully without it.
2. **X11 sessions:** windows are read directly through `x11rb`
   (`_NET_CLIENT_LIST_STACKING`), so no helper is needed.
3. **Everything else:** window mode falls back to the portal's interactive
   mode (the desktop's own picker).

### 2.5 Known Wayland limitations (be honest in the README)
- **Include pointer:** the portal image has no cursor, and apps can't read the
  global pointer position. In the frozen overlay MarkShot knows where the
  pointer is and draws a themed cursor at that spot. For delayed full-screen
  shots this isn't possible without the GNOME helper.
- **Clipboard:** on GNOME a surface needs focus to set the clipboard. Quick Copy
  without UI therefore flashes a small focused toast ("Copied to clipboard") that
  sets the clipboard and closes. Users see it as feedback.
- **Global shortcuts:** see Phase 6. GNOME uses custom keybindings, KDE uses
  the GlobalShortcuts portal, and other desktops need manual setup (documented).

---

## 3. Repository layout (where every file lives)

Project root: `/home/roky/Documents/markshot`

```
markshot/                                    ← git repo root
├── PLAN.md                                  ← this file
├── README.md
├── LICENSE                                  ← MIT
├── Cargo.toml                               ← deps, features, [package.metadata.deb]
├── Cargo.lock                               ← committed (it's an application)
├── rust-toolchain.toml                      ← pins stable toolchain + clippy/rustfmt
├── build.rs                                 ← compiles GResource (CSS, icons) + dev gschema
├── Makefile                                 ← run / test / lint / deb / clean
├── .gitignore                               ← target/, dist/, *.deb
├── .github/workflows/
│   ├── ci.yml                               ← fmt + clippy + test + build .deb on push
│   └── release.yml                          ← on tag v*: build amd64 + arm64 .deb → GitHub Release
├── src/
│   ├── main.rs                              ← entry: tracing init, run adw::Application
│   ├── app.rs                               ← Application subclass, actions, single instance
│   ├── cli.rs                               ← clap definitions (§5 CLI)
│   ├── service.rs                           ← background mode, tray lifecycle
│   ├── settings.rs                          ← typed gio::Settings wrapper
│   ├── autostart.rs                         ← "Start on login" (XDG autostart override)
│   ├── tray.rs                              ← ksni tray (own thread) → async-channel
│   ├── capture/
│   │   ├── mod.rs                           ← CaptureService, Mode enum, Backend trait
│   │   ├── portal.rs                        ← ashpd Screenshot + host registration
│   │   ├── gnome_helper.rs                  ← zbus proxy to optional helper extension
│   │   ├── x11.rs                           ← x11rb fallback (feature "x11")
│   │   └── geometry.rs                      ← monitor/scale mapping (pure, unit-tested)
│   ├── overlay/
│   │   ├── mod.rs
│   │   ├── window.rs                        ← fullscreen frozen window per monitor
│   │   ├── region.rs                        ← selection, handles, keyboard, magnifier
│   │   ├── action_bar.rs                    ← [Capture][Copy][✕]
│   │   ├── launcher_bar.rs                  ← mode panel (Region/Screen/Window…)
│   │   └── countdown.rs
│   ├── output/
│   │   ├── mod.rs
│   │   ├── encode.rs                        ← image crate: PNG/JPEG/WebP
│   │   ├── save.rs
│   │   ├── clipboard.rs                     ← gdk4 clipboard + focused "Copied" toast
│   │   ├── notify.rs                        ← gio::Notification + actions
│   │   └── filename.rs                      ← template expansion (pure, unit-tested)
│   ├── shortcuts/
│   │   ├── mod.rs
│   │   ├── gnome.rs                         ← writes GNOME custom keybindings
│   │   ├── portal.rs                        ← GlobalShortcuts portal (KDE etc.)
│   │   └── takeover.rs                      ← back up / restore GNOME Print keys
│   ├── annotate/
│   │   ├── mod.rs                           ← flatten markers into the capture
│   │   ├── model.rs                         ← tools, shapes, hit-testing, undo/redo (unit-tested)
│   │   └── render.rs                        ← GTK render nodes (paths, text, pixelate)
│   └── prefs/
│       ├── mod.rs
│       └── window.rs                        ← Preferences window (adw::ApplicationWindow + PreferencesPages)
├── resources/
│   ├── resources.gresource.xml
│   ├── style.css
│   └── icons/                               ← tool icons used inside the app
├── data/
│   ├── io.github.roky.MarkShot.desktop
│   ├── io.github.roky.MarkShot-autostart.desktop
│   ├── io.github.roky.MarkShot.gschema.xml
│   ├── io.github.roky.MarkShot.metainfo.xml
│   ├── io.github.roky.MarkShot.service      ← D-Bus activation
│   └── icons/hicolor/{scalable,symbolic}/apps/…svg
├── helper-extension/                        ← OPTIONAL GNOME window-geometry helper (JS)
│   └── markshot-helper@roky.github.io/ (metadata.json, extension.js)
├── packaging/
│   ├── debian/ (copyright, changelog)       ← DEP-5 copyright + Debian changelog; dpkg triggers do schemas/icons
│   ├── Containerfile                        ← ubuntu:24.04 build image (oldest supported)
│   └── build-deb.sh                         ← cargo deb inside container → dist/*.deb
├── po/                                      ← translations (phase 10)
├── tools/headless/                          ← private headless GNOME Shell test harness
└── tests/
    └── cli.rs                               ← integration tests (CLI parsing, filename)
```

Unit tests live next to the code in `#[cfg(test)] mod tests`
(`filename.rs`, `geometry.rs`, `annotate/model.rs`, `encode.rs`).

Installed layout (inside the `.deb`):

```
/usr/bin/markshot
/usr/share/applications/io.github.roky.MarkShot.desktop
/etc/xdg/autostart/io.github.roky.MarkShot-autostart.desktop
/usr/share/glib-2.0/schemas/io.github.roky.MarkShot.gschema.xml
/usr/share/dbus-1/services/io.github.roky.MarkShot.service
/usr/share/metainfo/io.github.roky.MarkShot.metainfo.xml
/usr/share/icons/hicolor/…/io.github.roky.MarkShot*.svg
/usr/share/gnome-shell/extensions/markshot-helper@roky.github.io/   (optional helper)
/usr/share/doc/markshot/copyright, changelog.gz
```

---

## 4. Single `.deb` packaging (cargo-deb)

`Cargo.toml`:

```toml
[package.metadata.deb]
name = "markshot"
maintainer = "Roky"
copyright = "2026, Roky"
section = "graphics"
priority = "optional"
extended-description = "Spectacle-style screenshot and annotation tool."
depends = "$auto, xdg-desktop-portal, xdg-desktop-portal-gnome | xdg-desktop-portal-kde | xdg-desktop-portal-xapp | xdg-desktop-portal-gtk | xdg-desktop-portal-backend"
recommends = "gnome-shell-extension-appindicator | ubuntu-desktop | plasma-workspace"
suggests = "tesseract-ocr"
license-file = ["packaging/debian/copyright", "0"]
changelog = "packaging/debian/changelog"
assets = [
  ["target/release/markshot", "usr/bin/", "755"],
  ["data/io.github.roky.MarkShot.desktop", "usr/share/applications/", "644"],
  ["data/io.github.roky.MarkShot-autostart.desktop", "etc/xdg/autostart/", "644"],
  ["data/io.github.roky.MarkShot.gschema.xml", "usr/share/glib-2.0/schemas/", "644"],
  ["data/io.github.roky.MarkShot.metainfo.xml", "usr/share/metainfo/", "644"],
  ["data/io.github.roky.MarkShot.service", "usr/share/dbus-1/services/", "644"],
  ["data/icons/hicolor/**/*", "usr/share/icons/hicolor/", "644"],
  ["helper-extension/markshot-helper@roky.github.io/*", "usr/share/gnome-shell/extensions/markshot-helper@roky.github.io/", "644"],
]
```

`$auto` makes `dpkg-shlibdeps` add `libgtk-4-1`, `libadwaita-1-0`,
`libglib2.0-0`, `libc6 (>= …)` and so on with the correct
minimum versions.

**Build in an Ubuntu 24.04 container.** `dpkg-shlibdeps` records the
library versions of the machine the `.deb` was built on. A `.deb` built on
Ubuntu 26.04 would demand 26.04's glibc and GTK and refuse to install on
24.04 or Debian 13. So:

- `make deb`: builds inside `packaging/Containerfile` (`ubuntu:24.04` + Rust +
  `libgtk-4-dev libadwaita-1-dev pkg-config` + `cargo-deb`) using podman or
  docker. Output: `dist/markshot_<ver>-1_amd64.deb`, which works on every
  supported distro.
- `make deb-local`: runs `cargo deb` directly on the host. It's faster, but the
  result only runs on Ubuntu 26.04 or newer. Use it for quick testing.

`build-deb.sh` copies only the `.deb` from `target/debian/` into `dist/`, so
the result is **exactly one file**.

- Install with **`sudo apt install ./markshot_X-1_amd64.deb`**. `apt` pulls
  dependencies automatically, whereas `dpkg -i` does not.
- Schemas, icon cache and desktop database are refreshed by **dpkg triggers**,
  so maintainer scripts stay tiny.
- `postrm purge`: removes only system files. Per-user settings and keybindings
  can't be touched from `postrm`, so the app offers **Preferences → Reset
  shortcuts** and `markshot --reset-shortcuts`, and the README tells users to
  run it before uninstalling if they took over the Print key.
- Release profile: `lto = "thin"`, `codegen-units = 1`, `strip = true`,
  `opt-level = 3`, giving a small, fast binary.

---

## 5. Settings (GSettings schema `io.github.roky.MarkShot`)

| Key | Type | Default | Prefs page |
|---|---|---|---|
| `show-tray-icon` | b | `true` | General → "Show in Top Bar" |
| `start-on-login` | b | `true` | General |
| `run-in-background` | b | `true` | General (stay resident after closing windows) |
| `copy-to-clipboard` | b | `true` | General → After Capture |
| `show-notification` | b | `true` | General → After Capture |
| `auto-save` | b | `true` | General → Saving |
| `save-directory` | s | `''` (→ `~/Pictures/Screenshots`) | General → Saving |
| `filename-template` | s | `'Screenshot_%Y%m%d_%H%M%S'` | General → Saving (live preview) |
| `image-format` | s | `'png'` | General → Saving (png / jpeg / webp) — phase 9 |
| `jpeg-quality` | i | `90` (50–100) | General → Saving, shown for JPEG — phase 9 |
| `capture-delay` | i | `0` | Capture |
| `include-pointer` | b | `false` | Capture |
| `show-magnifier` | b | `true` | Capture → Region Selection |
| `remember-last-region` | b | `false` | Capture → Region Selection |
| `last-region` | (iiii) | `(0,0,0,0)` | hidden |
| `marker-color` / `marker-width` | s / d | red / `4` | hidden (last marker style) |
| `launcher-mode` | s | `'region'` | hidden (region / screen / window) |
| `shortcuts-enabled` | b | `true` | Shortcuts |
| `shortcut-launcher` | s | `'<Super><Shift>s'` | Shortcuts |
| `shortcut-region` | s | `'<Super><Shift>Print'` | Shortcuts |
| `shortcut-screen` | s | `''` | Shortcuts |
| `shortcut-copy-region` | s | `'<Control>Print'` | Shortcuts |
| `shortcut-copy-screen` | s | `'<Control><Shift>Print'` | Shortcuts |
| `shortcut-active-window` | s | `''` | Shortcuts |
| `takeover-print-key` | b | `false` | Shortcuts (Print, Shift+Print, Alt+Print) |
| `gnome-keys-backup` | a{sas} | `{}` | hidden (original GNOME Print bindings) |

Planned keys that were not built, because the app works without them:
`tray-click-action`, `default-mode`, `capture-backend`, `include-decorations`
/ `include-shadow`, `region-enter-action`, `copy-feedback`, `show-action-bar`,
`after-capture` and the editor's keys.

### CLI (`src/cli.rs`, clap; used by shortcuts, the tray and scripts)

```
markshot                       open launcher (starts service if needed)
markshot --background          start resident service only (autostart)
markshot --launcher            open launcher overlay
markshot --region | --screen | --monitor | --window | --active-window
markshot --copy-region | --copy-screen        Quick Copy, no file
markshot --delay 5 --screen    any mode with delay
markshot --preferences
markshot --reset-shortcuts     remove MarkShot keybindings, restore GNOME Print keys
markshot --quit
```

---

## 6. Phases

Each phase: goal → tasks → files → done when → commits.

Versions: the tags below (v0.1.0 … v1.2.3) were local development milestones
and were never published. The first public release, on 2026-12-17, is
**1.0.0**; it has everything in this plan. Notes that say "1.0.0" after
phase 10 mean that public release.

### Phase 0: Toolchain, repository, and an installable "hello" `.deb`

**Goal:** prove the build and packaging path on day one.

Tasks
1. Dev machine setup (one time):
   `rustup` (stable + clippy + rustfmt);
   `sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev podman`;
   `cargo install cargo-deb`.
2. `git init -b main`; `cargo init --name markshot`; add `LICENSE`,
   `.gitignore`, `README.md`, `PLAN.md`, `rust-toolchain.toml`.
3. `main.rs` + `app.rs`: an `adw::Application` that opens an empty
   `adw::ApplicationWindow`. Add `data/` files (desktop, gschema, icon) and `build.rs`.
4. `[package.metadata.deb]` in `Cargo.toml`, plus `packaging/Containerfile`,
   `packaging/build-deb.sh` and `packaging/debian/{copyright,changelog}` (maintainer scripts only if a later phase needs them).
5. `Makefile`:
   - `make run`: `cargo run` with `GSETTINGS_SCHEMA_DIR` pointing at the schema compiled by `build.rs`
   - `make test`: `cargo test`
   - `make lint`: `cargo fmt --check && cargo clippy --all-targets -- -D warnings`
   - `make deb`: container build → `dist/markshot_<ver>-1_amd64.deb`
   - `make deb-local`: host `cargo deb` (for this machine only)
   - `make install-deb`: `sudo apt install ./dist/*.deb`
   - `make clean`
6. Version is defined once in `Cargo.toml` (`version = "0.0.1"`); cargo-deb reads it.
7. `.github/workflows/ci.yml` on `ubuntu-24.04`: fmt, clippy, test,
   `cargo deb`, upload the `.deb` as an artifact (cache `~/.cargo` and `target/`).

Done when: `make deb && sudo apt install ./dist/markshot_0.0.1-1_amd64.deb`
makes "MarkShot" appear in the app grid and open a window; `sudo apt remove markshot`
removes it cleanly; lintian has no errors; the same `.deb` installs in an
Ubuntu 24.04 container.

Commits (on `main`):
- `chore: initialize cargo project with license, gitignore and plan`
- `feat(app): add minimal libadwaita application window`
- `build(deb): add cargo-deb metadata and ubuntu 24.04 container build`
- `build: add Makefile for run, test, lint and deb`
- `ci: fmt, clippy, test and build .deb on push`

---

### Phase 1: App skeleton, background service, tray icon, Preferences

**Goal:** MarkShot runs in the background with a top-bar icon that the
"Show in top bar" switch toggles live.

Tasks
1. `app.rs`: `adw::Application` with `ApplicationFlags::HANDLES_COMMAND_LINE`;
   `cli.rs` parses the arguments with clap inside the `command-line` handler;
   second invocations are forwarded to the running instance; `hold()` in
   background mode. Each action is a `gio::SimpleAction`
   (`app.capture-region`, `app.copy-screen`, …).
2. Autostart desktop file + "Start on login" setting.
3. `tray.rs`: `ksni::Tray` implementation on its own thread, with menu:
   Open MarkShot… · Rectangular Region · All Screens · Current Screen ·
   Active Window · Window Under Cursor · **Quick Copy ▸** (Region / Screen) ·
   Delay ▸ · Open Screenshots Folder · Preferences · Quit.
   (Trimmed in 1.0.0, see the notes below.)
   Clicks send an `Action` over `async_channel` to the main thread.
4. `service.rs` starts or stops the tray on `changed::show-tray-icon`.
5. `prefs/window.rs`: a Preferences window (`adw::ApplicationWindow` with
   `adw::PreferencesPage`s; a standalone window works without a parent, which a
   tray-only app needs), starting with the **General**
   page, bound with `settings.bind(...)`. Detect a missing tray host
   (no `org.kde.StatusNotifierWatcher` on D-Bus, checked via `zbus`) and show an
   `adw::Banner` with the fix (install `gnome-shell-extension-appindicator`).

Files: `src/{app,cli,service,settings,tray,autostart}.rs`, `src/prefs/`, `data/*.desktop`, gschema

Implementation notes (as built):
- The CLI is parsed by clap in the starting process; the command is forwarded
  to the running instance as a GAction (`app.capture` with `(mode, copy_only, delay)`,
  `app.launcher`, `app.preferences`, `app.quit`, …). Forwarding takes ~35 ms.
- `make run` sets `MARKSHOT_ICON_DIR` so the tray icon is found before the app is installed.
- Captures started from the tray menu (and the launcher) wait 200 ms (the
  shell's 150 ms fade plus a margin; 350 ms at first felt slow) before
  grabbing the screen: the click arrives while the shell is still fading the
  menu out, and grabbing at once put the menu in the screenshot (fixed in 1.0.0).
- Tray items show their keyboard shortcut at the right (`Rectangular Region
  Super+Shift+Print`), including the Print key takeover's keys, and update when
  the shortcuts change. It is part of the label text because GNOME's AppIndicator
  extension ignores dbusmenu's `shortcut` property (added in 1.0.0).
  Thin spaces push the shortcut right: the service measures the labels in the
  interface font (the shell's menus use it too), so the shortcuts end in one
  column at the menu's right edge, to within a thin space.
- 1.0.0 trims the tray menu to what the desktop's own screenshot tool doesn't
  do: Open MarkShot… · Rectangular Region · Open Screenshots Folder ·
  Preferences · About · Quit. Gone: All Screens, Current Screen, Active Window,
  Window Under Cursor, Quick Copy ▸, Delay ▸ and Recent Screenshots ▸. Their
  command-line flags and shortcuts stay; the delay is set in Preferences or the
  launcher. `recent-captures` (only the tray read it) is removed.
- Middle-click on the tray icon starts Rectangular Region (SecondaryActivate)
  at once, with no menu wait;
  left- and right-click open the menu. Right-click can't be used: GNOME's
  AppIndicator extension always opens the menu on it and never tells the app.
- Capture actions show a "Coming soon" notification until their phase lands.

Done when: after install + login, the icon appears in the top bar; the
Preferences switch hides and shows it instantly; `markshot --quit` stops everything.

Commits (branch `phase-1-skeleton` → merge, tag `v0.1.0`):
- `feat(app): add single-instance application with clap CLI and background mode`
- `feat(tray): add ksni tray icon with capture menu`
- `feat(prefs): add preferences dialog with show-in-top-bar toggle`
- `feat(app): add autostart and start-on-login setting`

---

### Phase 2: Capture backend and basic output

**Goal:** full-screen and current-monitor capture via the portal, saved,
copied and notified, plus Quick Copy for the screen.

Tasks
1. `capture/portal.rs`: `ashpd::register_host_app`, then
   `Screenshot::request().interactive(false).send().await`. Load the returned
   URI into `gdk::Texture` (display) and `image::RgbaImage` (processing).
2. `capture/geometry.rs`: monitor layout and scale → pixel rectangles (pure, unit-tested).
3. `capture/mod.rs`: `Backend` trait; modes `Screen` (all monitors) and
   `Monitor` (the one under the pointer, falling back to the primary).
4. `output/filename.rs`: `%Y %m %d %H %M %S` (chrono), `%N` counter, `%%`;
   sanitized; no overwrite (`_1`, `_2`).
5. `output/encode.rs` + `output/save.rs`: encode PNG in `gio::spawn_blocking`;
   default folder `~/Pictures/Screenshots` (`glib::user_special_dir`), created if missing.
6. `output/clipboard.rs`: `gdk::Clipboard::set_texture`, done from a focused
   surface. `CopiedToast` is a small focused window that sets the clipboard,
   shows "Copied to clipboard" for about 1.2 s and closes.
7. `output/notify.rs`: `gio::Notification` with a thumbnail and the actions
   `app.open-file`, `app.show-in-folder` (`org.freedesktop.FileManager1.ShowItems`
   via zbus) and `app.annotate`.
8. **Quick Copy screen** (`--copy-screen`): capture, then clipboard only. It never
   writes a file and ignores `auto-save` / `after-capture`.
9. `capture/x11.rs` (feature `x11`): `x11rb` `GetImage` fallback for X11
   sessions without a portal backend.

Done when: `markshot --screen` saves a correct PNG on a 2-monitor setup with
fractional scaling; `markshot --copy-screen` pastes into another app and
**creates no file**; the permission prompt appears only on the first run;
`cargo test` passes.

Implementation notes (as built):
- **X11 sessions read the screen directly first** (instant, no permission
  prompt), with the portal as the fallback; Wayland uses the portal.
- **GNOME's portal also saves its own copy** (`~/Pictures/Screenshot-N.png`).
  MarkShot deletes that file right after reading it, but only if it was written
  in the last two minutes.
- **Host registration needs the installed `.desktop` file.** Dev runs fall back
  to anonymous portal access. Installed builds register as `io.github.roky.MarkShot`
  and get GNOME's one-time permission prompt.
- **Mixed scales:** GNOME renders the whole desktop at the highest monitor scale.
  "Current Screen" crops, then resamples back to the monitor's native size
  (e.g. HDMI 100 % next to a laptop at 125 %: 2400×1350 → 1920×1080).
- **Toast = transparent fullscreen window.** It provides the focus GNOME requires
  to set the clipboard, and the compositor opens it on the pointer's monitor,
  which defines "Current Screen" (apps can't read the pointer on Wayland).
  Since 1.0.0 it is invisible and closes as soon as the clipboard is set;
  "Copied", "Saved" and "No text found" are desktop notifications instead of
  a pill on screen for 1.2 s. Text recognition runs before it opens.
  Each notification has a line on what to do next ("Paste it with Ctrl+V.",
  "Click to open it.") and shows the capture: the saved file, or a 256 px PNG
  thumbnail (`gio::BytesIcon`) when nothing was saved; MarkShot's icon otherwise.
- No flash: GNOME's screenshot portal always asks the shell for its flash and
  shutter sound. On GNOME, helper version 2 adds `Screenshot`, which runs
  `Shell.Screenshot` itself without them and returns a PNG in
  `$XDG_RUNTIME_DIR/markshot/` (MarkShot deletes it). Still answers only the
  owner of MarkShot's bus name, and obeys `disable-save-to-disk` like GNOME's
  own service. Without the helper (or helper 1) MarkShot uses the portal.
  Tested in the headless shell: only `Helper.Screenshot` was called.
- **Clipboard:** the app holds itself alive while it owns the clipboard, even with
  "Run in background" off.
- Preferences gained **After Capture** (copy to clipboard, notification) and
  **Saving** (auto-save, folder chooser, filename template with live example),
  pulled forward from phase 9.
- Fixed the Phase 1 tray icon showing as `•••` in dev runs: the AppIndicator
  extension searches only `IconThemePath`, with no theme index, so `make run`
  now points it at the folder holding the SVG.

Commits (branch `phase-2-capture`, tag `v0.2.0`):
- `feat(capture): add screenshot portal backend with host app registration`
- `feat(capture): add monitor geometry mapping with tests`
- `feat(output): encode and save captures with filename templates`
- `feat(output): copy to clipboard via focused toast`
- `feat(output): add notifications with open, folder and annotate actions`
- `feat(capture): add quick-copy screen mode`
- `feat(capture): add x11rb fallback backend`

---

### Phase 3: Frozen overlay, region selector and action bar

**Goal:** Spectacle-quality region selection with a **Copy button beside Capture**.

Tasks
1. `overlay/window.rs`: one undecorated `gtk::Window` per monitor,
   `fullscreen_on_monitor()`, drawing its slice of the frozen image with
   `gtk::Snapshot` (GPU-accelerated, smooth while dragging).
2. `overlay/region.rs`: drag to select (can span monitors; the coordinates are
   global); dim outside the selection; border with 8 resize handles; drag to move;
   size label; magnifier near the pointer; arrow keys move by 1 px, Shift+arrows
   resize, Ctrl+A selects the whole monitor, Esc cancels; remember last region.
   Pure selection maths (hit-testing handles, clamping) is unit-tested.
3. `overlay/action_bar.rs`: floating bar next to the selection (it flips above
   or inside near the screen edges and follows moves and resizes):

   ```
   ┌───────────────────────────────┐
   │        selected region        │
   └───────────────────────────────┘
     [📷 Capture] [⧉ Copy] [✎ Annotate] [✕]
   ```

   | Button | Key | Result |
   |---|---|---|
   | **Capture** | Enter / double-click | normal pipeline (save and/or copy, per settings) |
   | **Copy** | **Ctrl+C** | clipboard only, set while the overlay still has focus, then close |
   | **✕** | Esc | cancel |

   The image is cropped from the frozen screenshot (`image::imageops::crop`),
   so the bar never appears in it.
4. `--region` and `--copy-region` (copy mode makes **Copy** the default for Enter).

Files: `src/overlay/{window,region,action_bar}.rs`, `resources/style.css`, `src/capture/mod.rs`

Done when: select, resize, move and keyboard controls work across both monitors;
Copy pastes correctly with no file written; Esc always closes every overlay window.

Implementation notes (as built):
- Files: `overlay/mod.rs` (windows, input, drawing), `overlay/region.rs`
  (pure selection maths, unit-tested), `overlay/view.rs` (a widget that draws
  with GTK render nodes) and `overlay/action_bar.rs`.
- **One shared texture.** The whole frozen desktop is a single GPU texture; each
  monitor's window draws it offset by its own origin. Selections are in global
  logical coordinates, and drags keep reporting relative to the window they
  started in, so a selection can continue onto the other monitor.
- **Output size.** Areas on one monitor are resampled to that monitor's native
  pixels (same rule as Current Screen, `geometry::output_geometry`); areas that
  span monitors keep the screenshot's pixels. The size label shows the final size.
- **Clipboard while focused.** Copy (and Capture with "Copy to clipboard") sets
  the clipboard before the overlay closes, while it still has focus.
- **Extra controls:** double-click accepts, right-click clears or cancels,
  Space toggles the magnifier, Ctrl+A selects the screen under the pointer.
- New settings `show-magnifier`, `remember-last-region` and `last-region`, with
  a **Region Selection** group in Preferences.
- GTK's measured sizes include margins; the bar is positioned with margins, so
  they are subtracted before placing it (otherwise it drifts after each move).
- Annotate was shown disabled; phase 4 replaced it with markers drawn right in the overlay.
- Tested live with two monitors (HDMI 100 % + laptop 125 %), using Mutter's
  RemoteDesktop D-Bus API to drive the pointer and keyboard:
  - a 400×300 drag on HDMI saved a 400×300 file;
  - Quick Copy with Ctrl+A on the laptop put 1920×1080 on the clipboard and
    saved nothing;
  - Esc closed every overlay without saving;
  - a drag spanning both monitors, plus a nudge and a resize, gave the
    expected 375×263 px.

Commits (branch `phase-3-region`, tag `v0.3.0`):
- `refactor(capture): share logical-rect cropping and keep the app alive`
- `feat(overlay): add region selection with Capture and Copy buttons`
- `feat(prefs): add Region Selection settings`

---

### Phase 4: Markers on the region overlay

**Goal:** mark up the selection right in the overlay, then Capture or Copy;
no separate editor needed for quick annotations (as in Spectacle).

Tasks
1. `annotate/model.rs`: tools, styles, shapes and an undo/redo `Document`
   (pure data, unit-tested). Extended with editing and history in phase 8.
2. `annotate/render.rs`: draw markers with GTK render nodes (`gsk::Path`
   strokes and fills, Pango layouts, blur nodes), so the screen and the
   saved image use the same code.
3. `annotate::flatten`: burn markers into the cropped image with the overlay
   window's GPU renderer, at the output's full resolution.
4. `overlay/toolbar.rs`: tool buttons, colour and width popover, undo/redo;
   placed on the opposite side of the selection from the Capture/Copy bar.
5. Tools: Select (move/resize the area), Pen, Highlighter, Line, Arrow,
   Rectangle, Ellipse, Text, Numbered Marker, Blur. Single-key shortcuts
   (S P H L A R E T N B), Ctrl+Z / Ctrl+Shift+Z, right-click returns to Select.
6. Text is typed in a `gtk::Text` (input methods work, e.g. Bangla) styled like
   the final text; Enter or a click elsewhere places it.
7. Settings `marker-color` and `marker-width` remember the last style.

Files: `src/annotate/`, `src/overlay/{mod,toolbar,region,action_bar}.rs`,
`resources/icons/`, `resources/style.css`, `data/*.gschema.xml`

Done when: every tool draws inside the selection on both monitors, undo/redo
work, and Capture and Copy both produce images with the markers burnt in.

Implementation notes (as built):
- Markers are stored in global logical coordinates and clipped to the
  selection, so moving or resizing the area afterwards keeps them in place on
  the desktop. They can only be started inside the selection; the handles
  still resize it while a marker tool is active.
- The toolbar is one widget moved between the monitors' overlays, so tool,
  colour and undo state never need syncing between copies.
- (Blur was removed in v0.8.1; Pixelate from phase 8 replaces it.)
- Blur blurs the frozen desktop itself (a GSK blur node), so its edges look
  the same on screen and in the saved image.
- Export renders a snapshot (base crop + markers, scaled to output pixels)
  with the overlay window's renderer and downloads it as RGBA; if that fails
  the image is saved without markers and a warning is logged.
- Picking a colour while the Select tool is active switches to the Pen.
- The disabled Annotate button from phase 3 was removed.
- Tested live (HDMI 100 % + laptop 125 %): arrow, rectangle, ellipse, pen,
  highlighter, three numbered markers, blur and typed text ("hi there") drawn
  on the overlay and present at full resolution in the saved 1920×1080 file.

Commits (branch `phase-4-markers`, tag `v0.4.0`):
- `feat(overlay): add markers (pen, shapes, arrow, text, numbers, blur)`
- `docs(plan): add phase 4 markers and renumber later phases`

---

### Phase 5: Capture options (delay and pointer)

Tasks
1. `overlay/countdown.rs`: large countdown on the current monitor
   (`glib::timeout_add_seconds_local`), cancelled with Esc; the capture happens after it.
2. Delay in the tray menu (0/1/2/3/5/10 s) and in `--delay N`.
3. Include pointer: draw a themed cursor at the last known pointer position in
   the overlay (limited on Wayland, see §2.5; exact with the GNOME helper).
4. **Capture** page in Preferences.

Implementation notes (as built):
- The countdown is a small card window ("Capturing in 3", Cancel), not a
  full-screen overlay, so the desktop stays usable during the delay (open the
  menu you want to capture). Esc, Cancel or closing it cancels. It is
  destroyed 450 ms before the grab so the close animation is not in the shot.
- Include pointer: Wayland apps can't read the pointer position, so MarkShot
  uses the pointer-enter event of the full-screen window that appears right
  after the grab (the region overlay, or the transparent toast for screen and
  monitor captures). The pointer hasn't moved in between, so that position is
  where it was in the frozen frame. If no event arrives within 600 ms the
  shot is saved without a pointer and a warning is logged.
- The cursor image comes from the user's Xcursor theme
  (`org.gnome.desktop.interface` `cursor-theme`/`cursor-size`, following
  `Inherits`, then Adwaita), scaled to the monitor scale; a built-in arrow is
  the fallback.
- Bug found while testing: a `resizable(false)` window ignores the fullscreen
  size, so the toast was a small centred window and only saw the pointer when
  it was at the centre. The toast is resizable now.
- Preferences now has General and Capture pages; Capture holds Delay, Include
  Pointer and the region options.
- Tested in a private headless GNOME Shell 50 (input via Mutter
  RemoteDesktop): the countdown shows and Esc cancels it with no file saved;
  delayed and immediate screen captures contain the cursor at the pointer
  position; the region overlay shows the cursor in the frozen screen.

Commits (branch `phase-5-options`, tag `v0.5.0`):
- `feat(capture): add delay countdown`
- `feat(capture): add include-pointer option`
- `feat(prefs): add capture options page`

---

### Phase 6: Launcher (like native `Print`) and global shortcuts

**Goal:** one shortcut opens MarkShot the way `Print` opens GNOME's screenshot UI.

Tasks
1. `overlay/launcher_bar.rs`: `markshot --launcher` captures and freezes the
   screen, region selection is active immediately, and a panel appears at the
   bottom centre:

   ```
   ┌──────────────────────────────────────────────────────────────────┐
   │ [▭ Region] [🖵 Screen] [🗔 Window]   ☐ Pointer  ⏱ 0s ▾   [📷|🎥] ✕ │
   │                  ( ◉ Capture )   [⧉ Copy]   [✎ Annotate]          │
   └──────────────────────────────────────────────────────────────────┘
   ```

   - Keys: `R`/`S`/`W` switch mode, `P` toggles the pointer, Enter captures,
     Ctrl+C copies, Ctrl+E annotates, Esc closes. Pressing the shortcut again closes it.
   - It reopens in the last-used mode. Delay > 0 closes the panel, counts down, then captures.
   - (The planned 📷/🎥 toggle was dropped with screen recording.)
2. `shortcuts/gnome.rs` (GNOME, Ubuntu, Pop, Zorin): create relocatable
   `gio::Settings` entries under
   `org.gnome.settings-daemon.plugins.media-keys.custom-keybinding`
   (`/…/custom-keybindings/markshot-launcher/` etc.) with commands like
   `markshot --launcher`, and append their paths to `custom-keybindings`. Only
   MarkShot's own entries are edited; existing custom keys are never touched.
3. `shortcuts/portal.rs`: `ashpd` GlobalShortcuts portal for KDE Plasma (and
   newer GNOME as an alternative).
4. `shortcuts/takeover.rs`: when `takeover-print-key` is on, back up
   `org.gnome.shell.keybindings` `show-screenshot-ui` / `screenshot` /
   `screenshot-window` into `gnome-keys-backup`, set them to `[]`, and bind
   Print to MarkShot. Restore them when the setting is turned off and on
   `--reset-shortcuts`.
5. **Shortcuts** page in Preferences: shortcut recorder rows
   (`gtk::EventControllerKey` → `gtk::accelerator_name`), a conflict warning
   and "Reset to default".

Default map:

| Shortcut | Action | Needs Print takeover? |
|---|---|---|
| **Super+Shift+S** | **Open MarkShot launcher** | no |
| **Print** | **Open MarkShot launcher** (instead of GNOME's UI) | yes |
| Shift+Print | Full screen → normal pipeline | yes |
| Alt+Print | Active window → normal pipeline | yes |
| Super+Shift+Print | Region selector directly | no |
| Ctrl+Print | Quick Copy region | no |
| Ctrl+Shift+Print | Quick Copy current screen | no |

(Super+Shift+S, Ctrl+Print and Ctrl+Shift+Print are free on the dev machine,
which was checked on Ubuntu 26.04.)

Done when: every shortcut works from any app; the launcher opens in under
about 300 ms; turning takeover off gives Print back to GNOME.

Implementation notes (as built):
- The launcher is the region overlay with a panel at the bottom of the screen
  the pointer is on (`overlay/launcher_bar.rs`). Region / Screen are
  switched with **Alt+R / Alt+S** and the pointer with **Alt+P**: the plain
  letters already choose marker tools (phase 4). Screen mode selects the
  screen under the pointer; a click picks another. The region is kept while
  in Screen mode.
- The Window button, Ctrl+E (Annotate) and the photo/video toggle are left
  out until phases 7 and 8 instead of showing disabled controls (the photo/video
  toggle was later dropped with screen recording).
- Delay in the launcher: Capture reads "Capture in N s"; the overlay closes,
  counts down and grabs the same area again. Markers belong to the frozen
  image, so they are hidden while a delay is set.
- Running the launcher again while it is open closes it (like Print in GNOME).
- Shortcuts are settings (`shortcut-*`, GTK accelerator strings, empty =
  off). On GNOME-family desktops they become `markshot-<id>` custom
  keybindings whose commands run `markshot --…` (by name for installed
  copies, by full path for dev builds); other entries in
  `custom-keybindings` are never touched or reordered. Elsewhere they go to
  the GlobalShortcuts portal (written for KDE, not tested there yet).
- Takeover switches off `show-screenshot-ui` and `screenshot` (Print,
  Shift+Print) after MarkShot's own Print keys are in place, and restores
  them first when switched off, so Print always has a handler. Alt+Print stays
  GNOME's until window capture exists. `--reset-shortcuts` removes everything
  and sets `shortcuts-enabled` off.
- The recorder in Preferences pauses MarkShot's own keys while it listens.
  The compositor's shortcut inhibitor was tried first, but GNOME then shows an
  "Allow inhibiting shortcuts" prompt.
- Conflicts are found by comparing parsed accelerators against GNOME Shell,
  window manager, media keys, the user's custom shortcuts and MarkShot's own.
- Uninstalling can't touch per-user settings, so the README says to run
  `markshot --reset-shortcuts` first (otherwise Print stays off after a
  takeover). Phase 10 may revisit this.
- Tested in a private headless GNOME Shell 50 with its own dconf database
  (`XDG_CONFIG_HOME`), `gsd-media-keys` and a stand-in for gnome-keyring's
  GetEnvironment: Super+Shift+S and (with takeover) Print open the launcher;
  takeover on/off and `--reset-shortcuts` leave GNOME's keys and a
  pre-existing user shortcut exactly as before; recording Super+Shift+Print
  while it was registered recorded it instead of running it. Launcher: region
  500×300 capture, Screen mode, Alt+R/S/P, closing by running it again, and
  the delayed capture. Not measured: launcher open time (the portal grab
  dominates it).

Commits (branch `phase-6-launcher-shortcuts`, tag `v0.6.0`):
- `feat(launcher): add launcher panel with region and screen modes`
- `feat(shortcuts): register global shortcuts and the Print key takeover`
- `feat(prefs): add shortcuts page with recorder and reset`
- `docs: describe shortcuts and phase 6`

---

### Phase 7: Window capture (+ optional GNOME helper)

Tasks
1. `helper-extension/markshot-helper@roky.github.io/extension.js` (JavaScript, the only
   non-Rust code): exports `io.github.roky.MarkShot.Helper` on the session bus
   with `GetWindows()` → `a(sbiiii)` (title, focused, x, y, w, h, in stacking
   order) and `GetPointer()`. It contains no UI and no capture code.
2. Package it via `cargo-deb` assets to `/usr/share/gnome-shell/extensions/`.
   Preferences has an **Enable window detection** button that calls
   `org.gnome.Shell.Extensions.EnableExtension` (zbus); the button notes that a
   newly installed system extension needs one log-out/in to be discovered on Wayland.
3. `capture/gnome_helper.rs`: a `#[zbus::proxy]` for the helper; window
   rectangles → hover highlight in the overlay's Window mode; Active Window =
   the focused rectangle.
4. On X11, window rectangles come from `x11rb` (`_NET_CLIENT_LIST_STACKING`).
5. Everywhere else, window mode falls back to `Screenshot::request().interactive(true)`.
6. Decorations and shadow options (frame rectangle vs. buffer rectangle) where known.
7. From phase 6: add the **Window** mode to the launcher panel (Alt+W), a
   window shortcut setting, and take over Alt+Print (`screenshot-window`)
   with the Print key takeover.

Implementation notes (as built):
- The helper's UUID is `markshot-helper@roky.github.io` (GNOME requires a
  domain-like part after the `@`). It answers `GetWindows` and `GetPointer`
  only for the current owner of MarkShot's bus name
  (`io.github.roky.MarkShot`), since titles can be private; anyone may read
  its `Version` property. Frame rectangles are used, so client-side shadows
  are left out (task 6); no option for buffer rectangles was added.
- The Preferences switch uses GNOME Shell's own D-Bus
  (`org.gnome.Shell.Extensions`) through GIO, not zbus: GIO is already
  linked and the rest of MarkShot uses it. The module is
  `capture/windows.rs` (helper, X11 and the source choice together).
- `--window` captures the window under the pointer (helper or X11 pointer
  position) and `--active-window` the focused window, cropped from a
  screenshot (so overlapping windows show, as the README says). Window
  lists are fetched before any MarkShot window opens, so MarkShot's own
  windows (Preferences) can be captured too.
- Launcher Window mode (Alt+W) highlights the window under the pointer until
  a click picks one; no handles, no size label (the marker toolbar sits
  there). Without window positions, choosing Window closes the launcher and
  opens the desktop's screenshot UI, which also handles `--window` and
  `--active-window` there. GNOME answers "other" when that UI is closed; it
  is treated as a cancel. The portal can't preselect GNOME's Window mode.
- New optional `shortcut-active-window` (empty by default); the takeover adds
  Alt+Print → `--active-window` and switches off `screenshot-window`. Keys
  are backed up one by one, so an existing takeover picks up Alt+Print on
  upgrade without losing the original backup.
- The headless test harness moved to `tools/headless/` (see its README).
- Tested in a private headless GNOME Shell 50: helper refuses other callers;
  `--active-window` (500×300 front window) and `--window`; launcher Window
  mode hover and click; helper off → GNOME's picker for `--active-window` and
  for the launcher's Window button, Esc cancels quietly; the Preferences
  switch turns the helper on; Alt+Print with takeover captures the focused
  window (also MarkShot's Preferences), and switching takeover off restores
  `screenshot-window`. Not tested: X11 window listing (no X server with a
  window manager here; the frame maths is unit-tested) and HiDPI.

Commits (branch `phase-7-window`, tag `v0.7.0`):
- `test: add headless GNOME Shell test harness`
- `feat(helper): add optional GNOME helper exposing window geometry`
- `feat(capture): add window capture via helper, X11 or the desktop's picker`
- `feat(prefs): add window detection switch`
- `feat(shortcuts): add active-window shortcut and Alt+Print takeover`
- `docs: describe window capture and phase 7`

---

### Phase 8: Marker improvements (replaces the separate editor)

Decided at the start of phase 8: no separate editor window. The markers on the
selection overlay (phase 4) already cover annotating a capture, so phase 8
makes them editable instead of adding a second set of tools. Consequences:
markers exist only while selecting a region (Screen and Window captures, and
files already saved, can't be annotated; with a delay, markers drawn before the
countdown are burnt into the new grab, 1.2.3), and there is no
crop, zoom or Save As beyond what the selection and auto-save already do.

Tasks
1. `annotate/model.rs`: hit-testing and bounds for every marker, `translate`,
   and an undo/redo history of commands (add, remove, move, restyle) instead
   of only push/pop; unit-tested.
2. Select tool: clicking a marker selects it (dashed outline), dragging moves
   it, Delete/Backspace removes it; changing colour or width restyles it.
   Clicking elsewhere still moves/resizes the area, as before.
3. Pixelate tool (`X`): blocky mosaic of the frozen desktop, drawn the same
   on screen and in the saved image.
4. Remove the editor leftovers: the notification's Annotate button, the
   `app.editor` action and `markshot --editor FILE`.

Implementation notes (as built):
- Hit-testing is on the ink: lines, arrows and freehand within half the
  stroke width plus 4 px; rectangles and ellipses on their outline only (so
  dragging inside them still moves the area); pixelate and text
  anywhere in their box; numbered markers within their circle. The topmost
  marker wins. Area handles take priority over markers in Region mode.
- A move is previewed while dragging and recorded once on release, so one
  undo puts it back. Undo/redo deselects the marker.
- The toolbar shows the selected marker's colour and width; picking one
  restyles that marker only (the style for new markers is unchanged).
- Esc deselects a selected marker; with nothing selected it cancels, as before.
- Pixelate averages the frozen desktop over 10 px blocks once, when the first
  Pixelate marker appears, and draws it with nearest-neighbour scaling, so the
  blocks line up between the screen and the saved image.
- Tool label "Select Area" became "Select".
- v0.8.1: Blur was removed, since Pixelate does the same job (hiding
  details). Its key B is free; Pixelate stays on X. Neither is a secure
  redaction for sensitive text; a filled box would be.
- Tested headless (GNOME 50): moving a rectangle, deleting an arrow and
  undoing the delete, pixelating text, restyling an ellipse to green and thick
  and undoing it, Esc deselecting; the saved file matched the screen.

Commits (branch `phase-8-markers`, tag `v0.8.0`):
- `docs(plan): replace the editor with marker improvements`
- `feat(overlay): select, move, delete and restyle markers; add pixelate`
- `refactor: remove the unused editor entry points`
- `docs: describe markers and phase 8`
- `chore(release): v0.8.0`

Follow-up (branch `remove-blur`, tag `v0.8.1`):
- `refactor(annotate): remove the blur marker`
- `chore(release): v0.8.1`

---

### Phase 9: Output formats, recent captures, About

Revised at the start of phase 9 to keep it lean:
- Dropped "Save and copy" mode: it already exists (Copy to Clipboard +
  Save Automatically).
- Dropped "Copy file path": on Wayland only a focused window may set the
  clipboard, and clicking a notification or the tray menu gives MarkShot no
  focus.
- No Quick Copy or Advanced pages: the settings planned for them weren't
  needed (see §5). Preferences stays General · Capture · Shortcuts.

Tasks
1. Image format (`image-format`): PNG, JPEG (with `jpeg-quality`) or WebP
   (lossless), all via the `image` crate, so no system loaders are needed.
   JPEG drops the alpha channel. Preferences → Saving gets a Format row and a
   Quality row shown only for JPEG. The clipboard always gets PNG.
2. Recent captures (removed in 1.0.0): the last 5 saved files (`recent-captures`) in a tray
   submenu "Recent Screenshots"; a click opens the file. Files that no longer
   exist are left out.
3. About: `adw::AboutDialog` from a menu in the Preferences header bar and
   from the tray menu.

Implementation notes (as built):
- WebP is lossless only (the `image` crate has no lossy WebP encoder); a
  1920×1080 desktop came out around 25 KB as WebP and 90 KB as JPEG 90 in the
  headless test.
- Files are written as `<name>.<ext>.part` and renamed, as before.
- The recent list is updated after every save (newest first, no
  duplicates); the tray re-reads it when the setting changes.
- About opens over the focused MarkShot window, or on its own from the tray.
- Tested headless (GNOME 50): JPEG and WebP saves, the recent list, the
  Saving rows (Quality only for JPEG, filename example with `.jpg`) and the
  About dialog. The tray submenu itself is unit-tested only (no tray host in
  the headless shell).

Commits (branch `phase-9-output`, tag `v0.9.0`):
- `docs(plan): trim phase 9 and match the settings table to the code`
- `feat(output): add jpeg and webp formats`
- `feat(tray): add recent screenshots submenu`
- `feat(prefs): add about dialog`
- `docs: describe saving and phase 9`
- `chore(release): v0.9.0`

---

### Screen recording: dropped

Screen recording (planned as phase 10: ScreenCast portal + GStreamer) was
removed from the plan on 2026-12-13. MarkShot stays a screenshot tool; GNOME
(Ctrl+Shift+Alt+R) and KDE already ship recorders. Dropping it also removes
the GStreamer build and runtime dependencies and the launcher's photo/video
toggle. The later phases moved up by one.

---

### Phase 10: Hardening, multi-distro testing, release v1.0

Tasks (refined 2026-12-13 to what can be checked from this machine)
1. **Distro matrix.** `tools/distro-test.sh` installs the built `.deb` with
   `apt` in clean `ubuntu:24.04`, `ubuntu:26.04` and `debian:13` containers
   and runs `markshot --version` / `--help` and `glib-compile-schemas`
   (dependencies resolve, the binary links, the schema is valid). The GUI is
   tested in the headless GNOME session. KDE, Cinnamon and Xfce desktops
   can't be run here; the README matrix marks them "not tested".
2. **Error handling.**
   - Missing portal backend (no `org.freedesktop.portal.Desktop`, or no
     Screenshot interface) → its own message naming the package to install.
   - Save failures say why in plain words: disk full, no permission, folder
     missing.
   - Failure notifications get a **Try Again** button that repeats the capture.
   - Preferences warns under "Show Tray Icon" when no tray host is running
     (GNOME without the AppIndicator extension).
   - `clippy::unwrap_used` denied outside tests.
3. **i18n:** `gettext-rs` (system gettext) with every user-visible string
   wrapped in `gettext`, `po/markshot.pot` generated by `make pot`
   (`xgettext`, in the build container), `po/LINGUAS` (empty for now), `.mo`
   files installed to `/usr/share/locale` when translations are added.
4. **Validation:** `appstreamcli validate`, `desktop-file-validate`,
   `glib-compile-schemas --strict` and `lintian` clean (a man page,
   `data/markshot.1`, fixes `no-manual-page`). `make check-data` runs them; CI too.
5. `.github/workflows/release.yml`: pushing a `v*` tag builds on
   `ubuntu-24.04` (amd64) and `ubuntu-24.04-arm` (arm64) and attaches
   **only** the two `.deb` files to the GitHub Release.
6. README: install, shortcuts table, distro matrix, Wayland limitations,
   troubleshooting, uninstall steps.

Implementation notes (done 2026-12-13):
- `tools/distro-test.sh` found a real bug: a minimal Ubuntu 24.04 had no
  `glib-compile-schemas` (`libglib2.0-bin` isn't pulled in by GTK there),
  so the settings schema would never be compiled. The package now depends
  on `libglib2.0-bin`. All three images then passed.
- The tray-host warning already existed (Preferences banner, phase 1).
- The build image's xgettext (0.21) can't read Rust, so
  `tools/extract-strings.py` extracts `tr("…")`, `N_("…")` and
  `ngettext("…", "…")`. CI fails if `po/markshot.pot` is stale.
- cargo-deb refuses an asset pattern that matches nothing, so translations
  go in a `translated` package variant that `build-deb.sh` picks only when
  `po/LINGUAS` lists a language. No translations ship yet; a throwaway
  en_GB file proved the whole path (Preferences and launcher showed it).
- GNOME shortcut names stay English: they are stored in the user's settings
  and must not change with the language.
- Save errors lead with the reason, because notifications cut long text.
- Not tested: the release workflow (it runs only when a tag is pushed),
  KDE / Cinnamon / Xfce desktops, upgrading from 0.9.0 with apt.

Commits (branch `phase-10-release`, tag **`v1.0.0`**):
- `docs(plan): refine phase 10 and 11`
- `fix: explain missing portals and failed saves, offer to retry`
- `feat(i18n): add gettext support and translation template`
- `feat(deb): add man page and validate data files`
- `ci: build and attach amd64 and arm64 .deb to GitHub releases on tag`
- `test: add distro install matrix`
- `docs: complete README with install, usage and limitations`
- `chore(release): v1.0.0`

---

### Phase 11: Optional extras (after 1.0)

- **OCR:** an **Extract Text** button on the selection's action bar (and
  `markshot --ocr`) runs `tesseract` (a `Suggests:` dependency) on the
  selection and copies the text. The button is hidden when tesseract isn't
  installed.
- **Pin to screen:** a **Pin** button opens the capture in a small borderless
  window that can be dragged, zoomed with the scroll wheel, copied with
  Ctrl+C and closed with Esc or a double-click. GTK 4 has no "keep above"
  and Wayland apps can't ask for it, so GNOME's "Always on Top"
  (Alt+Space) is the way, on X11 too (no X11-only code for one feature).

  Done 2026-12-13 on branch `feat/ocr-pin` (v1.1.0), together with OCR:
  - The overlay's "copy mode" became a default action (Capture, Copy, Text),
    so `--extract-text` reuses the region overlay with Enter = Copy Text.
  - Text and Pin ignore the delay: they use the frozen image.
  - Small captures are scaled up 3× and made grey before tesseract (screen
    text is ~96 dpi; tesseract wants ~300). A Preferences screenshot read
    back exactly, including the banner text.
  - Tested in the headless GNOME session with tesseract 5.5 unpacked into a
    private folder (not installed): Copy Text put the right text on the
    clipboard; Pin opened, moved, zoomed, showed its menu and closed.

  Changed 2026-12-24:
  - `tesseract-ocr` is now a `Depends:`, not a `Suggests:` (about 6 MB with
    English), so Copy Text works right after installing.
  - The text is read and copied before the overlay closes. A window opened
    after a slow read didn't get focus from GNOME, so the copy failed.
  - A pin stays above other windows by itself on GNOME when the MarkShot
    Helper is on: helper version 3 adds `KeepAbove(title)`, which raises
    MarkShot's own windows only. The capture overlay asks for it too, or an
    older pin would cover it. Without the helper, and on other desktops,
    the window menu's "Always on Top" is still the way.
- **Run a command after saving** (`after-save-command`, e.g. an upload
  script): run with the file path as `%f`; the first line it prints (e.g. a
  URL) is shown in a notification with an Open button.

  Done 2026-12-13 on branch `feat/after-save-command` (v1.2.0). The command
  is split with `g_shell_parse_argv` and `%f` replaced inside the argument
  list, so odd file names can't inject shell code. Headless test: an
  "upload" script copied the file and its link showed in a notification; a
  failing command showed its error line.
- **APT repository:** `packaging/apt-repo.sh` builds a signed repo (Packages,
  Release, InRelease) from `dist/*.deb`, and `.github/workflows/apt-repo.yml`
  publishes it to GitHub Pages on release tags — only when a signing-key
  secret (`APT_SIGNING_KEY`) exists. Creating the key and turning on Pages
  is left to the owner.

  Done 2026-12-13 on branch `feat/apt-repo` (no version bump: nothing in the
  package changes). Tested locally with a throwaway key: a clean `debian:13`
  container added the repository with `signed-by`, installed 1.0.0,
  upgraded to 1.2.0 with apt, and refused the repository once `InRelease`
  was tampered with. The workflow itself runs only on GitHub.

One branch per feature (`feat/ocr` …), tagged `v1.x.0`.

---

## 7. Where to commit (summary)

**Local repo:** `/home/roky/Documents/markshot` (`git init -b main` in Phase 0).
**Remote (suggested):** a new GitHub repo `github.com/<your-username>/markshot`.
CI builds the `.deb` on every push, and tags publish it to GitHub Releases.

```
main ──●──●──────●──────●──────●──────●──────●──────●──────●──────●──────●──▶
      P0 setup   v0.1   v0.2   v0.3   v0.4   v0.5   v0.6   v0.7   v0.8   v0.9 → v1.0.0
```

| Phase | Branch | Main files committed | Tag |
|---|---|---|---|
| 0 | `main` | `PLAN.md`, `README.md`, `LICENSE`, `Cargo.toml`, `Cargo.lock`, `build.rs`, `Makefile`, `packaging/`, `data/`, `src/{main,app}.rs`, `.github/workflows/ci.yml` | — |
| 1 | `phase-1-skeleton` | `src/{app,cli,service,settings,tray,autostart}.rs`, `src/prefs/`, `data/` | `v0.1.0` |
| 2 | `phase-2-capture` | `src/capture/{mod,portal,geometry,x11}.rs`, `src/output/` | `v0.2.0` |
| 3 | `phase-3-region` | `src/overlay/{mod,region,view,action_bar}.rs`, `resources/style.css` | `v0.3.0` |
| 4 | `phase-4-markers` | `src/annotate/`, `src/overlay/toolbar.rs`, `resources/icons/` | `v0.4.0` |
| 5 | `phase-5-options` | `src/overlay/countdown.rs`, `src/capture/mod.rs`, `src/prefs/` | `v0.5.0` |
| 6 | `phase-6-launcher-shortcuts` | `src/overlay/launcher_bar.rs`, `src/shortcuts/`, `src/prefs/` | `v0.6.0` |
| 7 | `phase-7-window` | `helper-extension/`, `src/capture/gnome_helper.rs` | `v0.7.0` |
| 8 | `phase-8-markers` | `src/annotate/`, `src/overlay/` | `v0.8.0` |
| 9 | `phase-9-output` | `src/output/`, `src/tray.rs`, `src/prefs/` | `v0.9.0` |
| 10 | `phase-10-release` | `po/`, `.github/workflows/release.yml`, `README.md` | `v1.0.0` |
| 11 | `feat/ocr-pin` | `src/output/{ocr,pin}.rs`, `src/overlay/` | `v1.1.0` |
| 11 | `feat/after-save-command` | `src/output/command.rs` | `v1.2.0` |
| 11 | `feat/apt-repo` | `packaging/apt-repo.sh`, `.github/workflows/apt-repo.yml` | — |

Rules:
- Conventional Commits with scopes: `app`, `tray`, `prefs`, `capture`, `overlay`,
  `launcher`, `shortcuts`, `helper`, `annotate`, `output`, `deb`, `ci`, `i18n`.
- **Commit `Cargo.lock`** (it's an application, so builds must be reproducible).
- **Never commit:** `target/`, `dist/`, `*.deb`, `po/*.mo`. The `.deb` lives
  only in `dist/` locally and in GitHub Releases.
- Every commit passes `make lint && make test` (`cargo fmt`, `clippy -D warnings`, `cargo test`).
- Merge each phase with `git merge --no-ff`, then `git tag -a v0.N.0 -m "Phase N: …"`
  and `git push origin main --tags`.
- Bump `version` in `Cargo.toml` in the same commit as each tag.

---

## 8. Testing checklist (every phase)

- `make lint && make test` pass; `make deb` produces one `.deb`; it installs and
  upgrades over the previous version with `apt` on both 26.04 (host) and a
  24.04 container or VM.
- Two monitors + fractional scaling (125 %) for every capture mode.
- Quick Copy result pastes into GIMP, LibreOffice, a browser and Slack/Telegram.
- Esc never leaves a fullscreen overlay stuck; `markshot --quit` stops the tray thread and the process.
- First-run portal permission prompt appears once; denying it shows a helpful message.
- `sudo apt remove markshot` leaves no running processes; `--reset-shortcuts` restores GNOME's Print key.
