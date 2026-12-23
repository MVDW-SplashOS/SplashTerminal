# Terminal

The terminal of SplashOS: GTK 4 and libadwaita, after the
[GNOME Human Interface Guidelines](https://developer.gnome.org/hig/), with
[libghostty](https://ghostty.org) as the emulator. Written in Rust.

libghostty reads what programs write and keeps the screen; the window, the
drawing of the text and everything one can click is GTK.

## What it does

- Tabs, with an overview, that can be dragged to another window
- Search in everything that is still there, also while more is written
- Colours that follow the light and dark style: Splash, Catppuccin, Gruvbox,
  Nord, Solarized, Tokyo Night and Tango
- Links: hold Ctrl and click, or right-click
- Asks before it stops a running command, or pastes text that could run at once
- Tells when a long command is done and one is looking elsewhere
- Says it in the header bar when one is root or on another computer
- Pictures (Kitty graphics), all underline styles, box drawing without gaps,
  input methods, screen readers

Programs cannot read the clipboard, and cannot make the terminal open files.
There are no split panes.

## Command line

    splash-terminal [--tab] [-d FOLDER] [--title TITLE] [-- COMMAND…]

`splash-terminal --help` lists everything.

## Settings

In Preferences, and under Apps in SplashOS Settings. They are in
`~/.config/splashos/settings/com.splashos.Terminal.json`;
`data/settings/com.splashos.Terminal.json` declares them.

## Building

Needs Rust, GTK 4.14, libadwaita 1.5 and Zig 0.17, for libghostty. With
internet:

    LIBGHOSTTY_VT_SYS_OPTIMIZE=ReleaseFast cargo build --release

Without: run `packaging/vendor.sh` once, then

    . packaging/env.sh
    cargo build --release --offline

The release tarballs have everything that `vendor.sh` gets.

## Tests

    cargo test --lib
    env -u WAYLAND_DISPLAY GDK_BACKEND=x11 xvfb-run -a cargo test --test gui
    tests/input.py target/debug/splash-terminal

The last one uses the program with real keys and a real mouse, on a display of
its own. `SPLASH_SHOTS=<folder>` keeps pictures.

## Licence

GPL-3.0-or-later. libghostty is MIT.
