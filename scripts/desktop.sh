#!/usr/bin/env bash
# No input is ever sent to the user's current display.
set -euo pipefail
cd "$(dirname "$0")/.."
umask 077
export PATH="$PWD/.tools/usr/bin:$PATH"
unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
export VET_PARENT_DISPLAY="${DISPLAY:-}"
exec xvfb-run -a -s '-screen 0 2200x950x24 -nolisten tcp' python3 scripts/desktop.py "$@"
