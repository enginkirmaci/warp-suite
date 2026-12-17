#!/usr/bin/env bash
# Build the warp-suite helper and register the shared build target's suite
# apps in ~/.warp/apps.json so the apps launch the binaries you just built.
#
#   register-dev.sh             build the helper in debug and register
#                               .build/target/debug
#   register-dev.sh --release   build the helper in release and register
#                               .build/target/release
#   register-dev.sh --dry-run   print the commands, run nothing
#
# Build the apps first (for example `cargo build -p warp-agent`). This only
# builds the helper; the helper scans the flat target directory and registers
# whatever suite apps are there. CARGO_TARGET_DIR overrides .build/target.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"

profile="debug"
dry=0
while [ $# -gt 0 ]; do
    case "$1" in
        --release) profile="release"; shift ;;
        --dry-run) dry=1; shift ;;
        -h|--help) sed -n '2,13p' "$0"; exit 0 ;;
        *) echo "unknown arg: $1" >&2; exit 1 ;;
    esac
done

target_dir="${CARGO_TARGET_DIR:-$root/.build/target}"
case "$target_dir" in
    /*) ;;
    *) target_dir="$root/$target_dir" ;;
esac
profile_dir="$target_dir/$profile"
helper="$profile_dir/warp-suite"

cargo_args=(build)
if [ "$profile" = release ]; then
    cargo_args+=(--release)
fi
cargo_args+=(-p warp-suite-cli)

if [ "$dry" = 1 ]; then
    printf '+ (cd %s && cargo' "$root"
    printf ' %s' "${cargo_args[@]}"
    printf ')\n'
    printf '+ %s register --bundle %s\n' "$helper" "$profile_dir"
    exit 0
fi

command -v cargo >/dev/null || { echo "register-dev: cargo required" >&2; exit 1; }
(cd "$root" && cargo "${cargo_args[@]}")
if [ ! -x "$helper" ]; then
    echo "register-dev: helper not found at $helper" >&2
    exit 1
fi
"$helper" register --bundle "$profile_dir"
