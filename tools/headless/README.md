# Headless GNOME Shell test harness

Runs MarkShot against a private, headless GNOME Shell so features can be
tested without touching the real desktop:

- its own D-Bus session (`dbus-run-session`) and a 1920×1080 virtual monitor;
- its own dconf database (`XDG_CONFIG_HOME` in `$SCRATCH`), so settings and
  keyboard shortcuts written during a test never reach the real session.
  Never run a second dconf service on the real `~/.config/dconf/user`: two
  writers overwrite each other's changes.
- extensions from `$SCRATCH/xdgdata/gnome-shell/extensions/` (symlink
  `helper-extension/markshot-helper@roky.github.io` there to test the helper).

Needs `gnome-shell`, `python3-gi` and, for shortcut tests,
`/usr/libexec/gsd-media-keys`.

```sh
make schemas            # MarkShot's schema in target/schemas
SCRATCH=$(mktemp -d) tools/headless/run.sh my-test.sh
```

A test script, roughly:

```sh
export GSETTINGS_SCHEMA_DIR=$PWD/target/schemas
B=$PWD/target/release/markshot
$B --background &
python3 -I "$HARNESS/drive.py" <<X
wait 1; home; wait 1; key Escape; wait 1; goto 700 400
run $B --launcher
wait 2; shot $SCRATCH/launcher.png; key Escape
X
$B --quit
```

Notes:
- The shell starts in the overview, and walking the pointer from the top-left
  corner can open it again: send `key Escape` after `home`.
- `drive.py` tracks the pointer only within one process; start each input
  sequence with `home`.
- Custom shortcuts need `gsd-media-keys` running plus `fake_keyring.py`
  (media-keys asks gnome-keyring for its environment before running a
  command).
