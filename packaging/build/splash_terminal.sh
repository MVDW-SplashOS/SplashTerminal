# splash-terminal - SplashOS Terminal. Needs gtk4, splash_adwaita, rust and
# zig_0_17 (libghostty is written in Zig).
# The crates, libghostty and its Zig packages are in the release tarball:
# offline build.
export CARGO_HOME="$PWD/.cargo-home"
. ./env.sh
export ZIG=/usr/bin/zig-0.17
cargo build --release --offline

install -v -D -m755 target/release/splash-terminal /usr/bin/splash-terminal
install -v -D -m644 data/com.splashos.Terminal.desktop /usr/share/applications/com.splashos.Terminal.desktop
install -v -D -m644 data/com.splashos.Terminal.svg /usr/share/icons/hicolor/scalable/apps/com.splashos.Terminal.svg
# its page in Settings
install -v -D -m644 data/settings/com.splashos.Terminal.json /usr/share/splashos/settings/com.splashos.Terminal.json

# an older cache would hide the icon
gtk4-update-icon-cache -qtf /usr/share/icons/hicolor
update-desktop-database -q /usr/share/applications
