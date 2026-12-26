#!/usr/bin/env bash
# Run the terminal only on a private display with a disposable home.
set -euo pipefail
cd "$(dirname "$0")/.."
umask 077
export PATH="$PWD/.tools/usr/bin:$PATH"
unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
export VET_PARENT_DISPLAY="${DISPLAY:-}"
exec xvfb-run -a -s '-screen 0 1400x900x24 -nolisten tcp' python3 scripts/terminal.py "$@"
