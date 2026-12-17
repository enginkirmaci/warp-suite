#!/usr/bin/env bash
# Runs INSIDE an extracted warp-suite bundle (the same layout build.sh stages
# and the release publishes): installs the Linux deliverables into ~/.local,
# asks the installed warp-suite helper to register the installed apps in
# ~/.warp/apps.json, and records every path it wrote, so uninstall (this
# script's --uninstall, or scripts/deploy/deploy.sh --uninstall) removes
# exactly those files and nothing else. User data under ~/.warp is left alone
# apart from that registry, which uninstall does not remove yet.
#
#   WARP_SUITE_BIN                 install the binaries here (default: ~/.local/bin)
#   bundle-install.sh --uninstall  remove the recorded install (exact paths)
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
bin_root="${WARP_SUITE_BIN:-${XDG_BIN_HOME:-$HOME/.local/bin}}"
data_root="${XDG_DATA_HOME:-$HOME/.local/share}"
state_dir="$data_root/warp-suite"
record="$state_dir/installed.txt"

mode=install
case "${1:-}" in
    "") ;;
    --uninstall) mode=uninstall ;;
    -h|--help)
        sed -n '2,11p' "$0"
        exit 0
        ;;
    *)
        echo "bundle-install.sh: unknown argument: $1" >&2
        exit 2
        ;;
esac

prune_payload_dirs() {
    local path="$1"
    # Leave the shared bin/applications/icons directories in place (existing
    # installs kept them); prune only per-app payload directories that became
    # empty, stopping at data_root.
    case "$path" in
        "$data_root"/applications/*|"$data_root"/icons/*) return 0 ;;
        "$data_root"/*) ;;
        *) return 0 ;;
    esac
    local dir
    dir="$(dirname "$path")"
    while [ "$dir" != "$data_root" ] && [ "$dir" != "/" ] && [ "$dir" != "." ]; do
        rmdir "$dir" 2>/dev/null || break
        dir="$(dirname "$dir")"
    done
}

if [ "$mode" = uninstall ]; then
    if [ ! -f "$record" ]; then
        echo "nothing recorded in $record"
        exit 0
    fi
    removed=0
    while IFS= read -r path; do
        [ -n "$path" ] || continue
        if [ -e "$path" ] || [ -L "$path" ]; then
            rm -f "$path" && removed=$((removed+1))
            prune_payload_dirs "$path"
        fi
    done < "$record"
    rm -f "$record"
    rmdir "$state_dir" 2>/dev/null || true
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$data_root/applications" || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -tf "$data_root/icons/hicolor" || true
    echo "removed $removed files"
    exit 0
fi

if [ ! -x "$here/bin/warp-suite" ]; then
    echo "bundle-install.sh: bundle has no helper (bin/warp-suite); rebuild the bundle" >&2
    exit 1
fi

mkdir -p "$bin_root" "$state_dir"
# Keep paths from an earlier install of a different subset (build.sh --app).
previous="$(cat "$record" 2>/dev/null || true)"
: > "$record"
[ -n "$previous" ] && printf '%s\n' "$previous" >> "$record"

for f in "$here"/bin/*; do
    [ -e "$f" ] || continue
    install -m755 "$f" "$bin_root/"
    echo "$bin_root/$(basename "$f")" >> "$record"
done

# The registry is the only place the apps look for their siblings; the helper
# that shipped in bin/ records every app now installed in bin_root.
"$bin_root/warp-suite" register --bundle "$bin_root"

app_dir="$data_root/applications"
mkdir -p "$app_dir"
for f in "$here"/applications/*.desktop; do
    [ -e "$f" ] || continue
    name="$(basename "$f")"
    sed "s|__WARP_SUITE_BIN__|$bin_root|g" "$f" > "$app_dir/$name"
    echo "$app_dir/$name" >> "$record"
done

icon_root="$data_root/icons/hicolor"
mkdir -p "$icon_root"
if [ -d "$here/icons/hicolor" ]; then
    cp -r "$here/icons/hicolor/." "$icon_root/"
    (cd "$here/icons/hicolor" && find . -type f) | while IFS= read -r rel; do
        echo "$icon_root/${rel#./}" >> "$record"
    done
fi

# Per-app payloads: bundle share/<path> installs under $data_root/<path>, for
# example share/<app>/fcitx5 -> ~/.local/share/<app>/fcitx5. The payload
# carries its licence with it; no system fcitx5 directory is written.
if [ -d "$here/share" ]; then
    cp -a "$here/share/." "$data_root/"
    (cd "$here/share" && find . -type f) | while IFS= read -r rel; do
        echo "$data_root/${rel#./}" >> "$record"
    done
fi

sort -u -o "$record" "$record"

command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$app_dir" || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -tf "$icon_root" || true
echo "installed $(wc -l < "$record") files: $bin_root, $app_dir, $icon_root"
