# MarkShot

A Spectacle-style screenshot and annotation app for Debian-based Linux
(Ubuntu 24.04+, Debian 13+, Linux Mint 22+, Pop!_OS 24.04+), written in Rust
with GTK4 and libadwaita.

> **Status:** early development: the launcher (Super+Shift+S, optionally Print),
> region, full-screen and current-screen capture, markers on the selection (pen,
> arrow, shapes, text, numbers, blur), Quick Copy, delay and include-pointer work
> (phase 6 of 11). Window capture, the editor and recording are next.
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
| Super+Shift+S | Open the launcher (region or screen, pointer, delay, Capture / Copy) |
| Super+Shift+Print | Select a region |
| Ctrl+Print | Select a region and copy it (nothing saved) |
| Ctrl+Shift+Print | Copy the current screen (nothing saved) |

On GNOME, **Preferences → Shortcuts → Use the Print Key** makes Print open the
launcher and Shift+Print capture all screens instead of GNOME's screenshot UI.
GNOME's keys are restored when you switch it off.

The same actions are available from the command line: `markshot --launcher`,
`--region`, `--screen`, `--monitor`, `--copy-region`, `--copy-screen`, with
`--delay N`. See `markshot --help`.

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
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev \
     libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev rustup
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
