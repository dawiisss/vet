#!/usr/bin/env bash
# Run X11 smoke tests (SQLite FTS5 history, profiles, snippets, and clipboard panels).
set -euo pipefail
cd "$(dirname "$0")/.."
umask 077
export PATH="$PWD/.tools/usr/bin:$PATH"
unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
export VET_PARENT_DISPLAY="${DISPLAY:-}"
exec xvfb-run -a -s '-screen 0 1600x950x24 -nolisten tcp' python3 scripts/storage_panels.py "$@"
