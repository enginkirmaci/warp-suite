#!/bin/sh
# Bootstrap inside an extracted warp-suite bundle. The bundled warp-installer owns
# installation, registration and the recorded file list.
#
#   bundle-install.sh              install this bundle for the current user
#   bundle-install.sh --uninstall  remove the last installed bundle
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
if [ "${1:-}" = "--uninstall" ]; then
    exec "$here/bin/warp-installer" uninstall --bundle
fi
exec "$here/bin/warp-installer" install --bundle "$here"
