# For a build with what vendor.sh got: . packaging/env.sh
here="$PWD"
[ -d "$here/ghostty/zig-pkg" ] || { echo "no $here/ghostty: run vendor.sh first" >&2; return 1; }
export GHOSTTY_SOURCE_DIR="$here/ghostty"
export GHOSTTY_ZIG_SYSTEM_DIR="$here/ghostty/zig-pkg"
export LIBGHOSTTY_VT_SYS_OPTIMIZE=ReleaseFast
export LIBGHOSTTY_VT_SYS_CPU=baseline
