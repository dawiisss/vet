#!/usr/bin/env bash
# Rehearse clean install, path verification, in-place upgrade, and uninstall of the Linux release archive.
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="$(awk -F'"' '/^version =/{print $2; exit}' Cargo.toml)"
ARCH="$(uname -m)"
PKG_NAME="vet-${VERSION}-linux-${ARCH}"
DIST_DIR="$PWD/target/dist"
ARCHIVE="$DIST_DIR/${PKG_NAME}.tar.gz"

if [[ ! -f "$ARCHIVE" ]]; then
  ./scripts/package_linux.sh
fi

(cd "$DIST_DIR" && sha256sum -c SHA256SUMS)

WORK="$(mktemp -d -p "$PWD/target" pkg-rehearsal-XXXXXX)"
trap 'rm -rf "$WORK"' EXIT

HOME_DIR="$WORK/home"
PREFIX="$WORK/prefix"
mkdir -p "$HOME_DIR" "$PREFIX"

# 1. Clean install into isolated prefix.
tar -C "$WORK" -xzf "$ARCHIVE"
cp -a "$WORK/$PKG_NAME/." "$PREFIX/"
test -x "$PREFIX/bin/vet"
test -f "$PREFIX/share/applications/com.vet.app.desktop"
test -f "$PREFIX/share/icons/hicolor/scalable/apps/com.vet.app.svg"
test -f "$PREFIX/share/pixmaps/com.vet.app.png"
test -f "$PREFIX/share/doc/vet/LICENSE"
test -f "$PREFIX/share/doc/vet/THIRD_PARTY_NOTICES.md"
grep -q "StartupWMClass=com.vet.app" "$PREFIX/share/applications/com.vet.app.desktop"
grep -q "Icon=com.vet.app" "$PREFIX/share/applications/com.vet.app.desktop"

# 2. Verify XDG paths resolve cleanly under HOME_DIR.
PATHS_OUT="$(HOME="$HOME_DIR" XDG_CONFIG_HOME="$HOME_DIR/.config" XDG_DATA_HOME="$HOME_DIR/.local/share" XDG_STATE_HOME="$HOME_DIR/.local/state" XDG_CACHE_HOME="$HOME_DIR/.cache" XDG_RUNTIME_DIR="$WORK/run" "$PREFIX/bin/vet" --paths)"
echo "$PATHS_OUT" | grep -q "^app_id=com.vet.app$"
echo "$PATHS_OUT" | grep -q "/vet$"

# 3. Verify --profile rejects parent traversal.
if HOME="$HOME_DIR" "$PREFIX/bin/vet" --profile "$HOME_DIR/bad/../dir" --paths >/dev/null 2>&1; then
  echo "ERROR: vet accepted parent traversal in --profile!" >&2
  exit 1
fi

# 4. Rehearse in-place upgrade over prior install.
mkdir -p "$HOME_DIR/.config/vet"
printf '{ theme: "catppuccin-mocha" }\n' > "$HOME_DIR/.config/vet/config.json5"
cp -a "$WORK/$PKG_NAME/." "$PREFIX/"
grep -q "catppuccin-mocha" "$HOME_DIR/.config/vet/config.json5"

# 5. Rehearse clean uninstall.
rm -rf "$PREFIX/bin/vet" "$PREFIX/share/applications/com.vet.app.desktop" "$PREFIX/share/icons/hicolor/scalable/apps/com.vet.app.svg" "$PREFIX/share/pixmaps/com.vet.app.png" "$PREFIX/share/doc/vet"
test ! -e "$PREFIX/bin/vet"
test ! -e "$PREFIX/share/applications/com.vet.app.desktop"
test ! -e "$PREFIX/share/icons/hicolor/scalable/apps/com.vet.app.svg"
test ! -e "$PREFIX/share/pixmaps/com.vet.app.png"

echo "Package install, upgrade, and uninstall rehearsal PASSED."
