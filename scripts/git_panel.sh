#!/usr/bin/env bash
# Run X11 smoke tests (Git Source Control panel, staged/unstaged diff viewer, commit, graph).
set -euo pipefail
cd "$(dirname "$0")/.."
umask 077
export PATH="$PWD/.tools/usr/bin:$PATH"
unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
export VET_PARENT_DISPLAY="${DISPLAY:-}"
exec xvfb-run -a -s '-screen 0 1600x950x24 -nolisten tcp' python3 scripts/git_panel.py "$@"
