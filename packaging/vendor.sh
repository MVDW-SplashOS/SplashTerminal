#!/bin/sh
# Gets everything the build needs from the internet: afterwards it works
# offline. Makes vendor/, ghostty/ and .cargo/config.toml. Needs zig.
set -e
cd "$(dirname "$0")/.."

# The release that the revision of libghostty-vt in Cargo.toml is made for;
# its crates/libghostty-vt-sys/build.rs has the same version and checksum.
VERSION=1.1.0
SHA256=e6bc7f1299b57c74c61fbf8d8a05cc102974d0a848731dae568bb7a362eee570

mkdir -p .cargo
cargo vendor --locked vendor > .cargo/config.toml
# the same files as the last time: a new date, of a folder too, would build crates again
find vendor -exec touch -h -d 2020-01-01 {} +

# (the workflow has kept ghostty/ of this very script)
if [ "${GHOSTTY_KEPT-}" = true ] && [ -d ghostty/zig-pkg ]; then
    exit 0
fi

rm -rf ghostty ghostty.tar.gz
curl -fsSL -o ghostty.tar.gz "https://release.files.ghostty.org/libghostty-vt/$VERSION/libghostty-vt-$VERSION.tar.gz"
echo "$SHA256  ghostty.tar.gz" | sha256sum -c
mkdir ghostty
tar -xzf ghostty.tar.gz -C ghostty --strip-components=1
rm ghostty.tar.gz
# into ghostty/zig-pkg, with the checksums of build.zig.zon. Only what this
# build uses: the rest is for the Ghostty app.
prefix="$(mktemp -d)"
(cd ghostty && zig build -Demit-lib-vt=true -Demit-xcframework=false -Dapp-runtime=none -Dcpu=baseline -Doptimize=ReleaseFast --prefix "$prefix" --cache-dir "$prefix/cache")
rm -rf "$prefix"
ls ghostty/zig-pkg
