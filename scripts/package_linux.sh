#!/usr/bin/env bash
# Build Linux release artifacts (.tar.gz, .deb, .rpm) for Vet.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$PWD/.tools/usr/bin:$PATH"

VERSION="$(awk -F'"' '/^version =/{print $2; exit}' Cargo.toml)"
DEB_VERSION="${VERSION//-/\~}"
RPM_VERSION="${VERSION//-/\~}"
PACMAN_VERSION="${VERSION//-/_}"
ARCH="$(uname -m)"
DEB_ARCH="$(case "$ARCH" in x86_64) echo amd64 ;; aarch64) echo arm64 ;; *) echo "$ARCH" ;; esac)"
PKG_NAME="vet-${VERSION}-linux-${ARCH}"
DIST_DIR="$PWD/target/dist"
STAGE_DIR="$DIST_DIR/$PKG_NAME"
ARCHIVE="$DIST_DIR/${PKG_NAME}.tar.gz"
DEB_FILE="$DIST_DIR/vet_${DEB_VERSION}_${DEB_ARCH}.deb"
RPM_FILE="$DIST_DIR/vet-${RPM_VERSION}-1.${ARCH}.rpm"
PACMAN_FILE="$DIST_DIR/vet-${PACMAN_VERSION}-1-${ARCH}.pkg.tar.zst"
APPIMAGE_FILE="$DIST_DIR/vet-${VERSION}-${ARCH}.AppImage"

cargo build --workspace --release --locked
python3 scripts/generate_notices.py

rm -rf "$STAGE_DIR" "$ARCHIVE" "$DEB_FILE" "$RPM_FILE" "$PACMAN_FILE" "$APPIMAGE_FILE"
mkdir -p "$STAGE_DIR/bin" "$STAGE_DIR/share/applications" "$STAGE_DIR/share/doc/vet" "$STAGE_DIR/share/icons/hicolor/scalable/apps" "$STAGE_DIR/share/pixmaps"

install -m 0755 target/release/vet "$STAGE_DIR/bin/vet"
if command -v strip >/dev/null 2>&1; then
  strip --strip-unneeded "$STAGE_DIR/bin/vet"
fi
install -m 0644 packaging/com.vet.app.desktop "$STAGE_DIR/share/applications/com.vet.app.desktop"
install -m 0644 assets/icon.svg "$STAGE_DIR/share/icons/hicolor/scalable/apps/com.vet.app.svg"
install -m 0644 assets/icon.png "$STAGE_DIR/share/pixmaps/com.vet.app.png"
install -m 0644 LICENSE "$STAGE_DIR/share/doc/vet/LICENSE"
install -m 0644 packaging/THIRD_PARTY_NOTICES.md "$STAGE_DIR/share/doc/vet/THIRD_PARTY_NOTICES.md"

tar -C "$DIST_DIR" -czf "$ARCHIVE" "$PKG_NAME"

ARTIFACTS=("${PKG_NAME}.tar.gz")

if command -v dpkg-deb >/dev/null 2>&1; then
  DEB_ROOT="$(mktemp -d -p "$PWD/target" deb-stage-XXXXXX)"
  chmod 0755 "$DEB_ROOT"
  trap 'rm -rf "$DEB_ROOT"' EXIT
  mkdir -p "$DEB_ROOT/DEBIAN" "$DEB_ROOT/usr/bin" "$DEB_ROOT/usr/share/applications" "$DEB_ROOT/usr/share/doc/vet" "$DEB_ROOT/usr/share/icons/hicolor/scalable/apps" "$DEB_ROOT/usr/share/pixmaps"
  install -m 0755 "$STAGE_DIR/bin/vet" "$DEB_ROOT/usr/bin/vet"
  install -m 0644 "$STAGE_DIR/share/applications/com.vet.app.desktop" "$DEB_ROOT/usr/share/applications/com.vet.app.desktop"
  install -m 0644 "$STAGE_DIR/share/icons/hicolor/scalable/apps/com.vet.app.svg" "$DEB_ROOT/usr/share/icons/hicolor/scalable/apps/com.vet.app.svg"
  install -m 0644 "$STAGE_DIR/share/pixmaps/com.vet.app.png" "$DEB_ROOT/usr/share/pixmaps/com.vet.app.png"
  install -m 0644 "$STAGE_DIR/share/doc/vet/LICENSE" "$DEB_ROOT/usr/share/doc/vet/LICENSE"
  install -m 0644 "$STAGE_DIR/share/doc/vet/THIRD_PARTY_NOTICES.md" "$DEB_ROOT/usr/share/doc/vet/THIRD_PARTY_NOTICES.md"
  INSTALLED_KB="$(du -sk "$DEB_ROOT/usr" | awk '{print $1}')"
  cat > "$DEB_ROOT/DEBIAN/control" <<EOF
Package: vet
Version: ${DEB_VERSION}
Section: utils
Priority: optional
Architecture: ${DEB_ARCH}
Installed-Size: ${INSTALLED_KB}
Maintainer: Vet Maintainers <maintainers@vet.local>
Description: Vet — GPU-accelerated terminal, native editor, and developer workspace
 Native Rust terminal emulator, code editor, and integrated developer workspace.
EOF
  dpkg-deb --root-owner-group --build "$DEB_ROOT" "$DEB_FILE" >/dev/null
  rm -rf "$DEB_ROOT"
  ARTIFACTS+=("$(basename "$DEB_FILE")")
fi

if command -v rpmbuild >/dev/null 2>&1; then
  RPM_TOP="$(mktemp -d -p "$PWD/target" rpm-stage-XXXXXX)"
  mkdir -p "$RPM_TOP"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
  cat > "$RPM_TOP/SPECS/vet.spec" <<EOF
Name:           vet
Version:        ${RPM_VERSION}
Release:        1
Summary:        Vet — GPU-accelerated terminal, native editor, and developer workspace
License:        MIT
AutoReqProv:    no
%define _build_id_links none

%description
Native Rust terminal emulator, code editor, and integrated developer workspace.

%install
mkdir -p %{buildroot}/usr/bin %{buildroot}/usr/share/applications %{buildroot}/usr/share/doc/vet %{buildroot}/usr/share/icons/hicolor/scalable/apps %{buildroot}/usr/share/pixmaps
install -m 0755 "${STAGE_DIR}/bin/vet" %{buildroot}/usr/bin/vet
install -m 0644 "${STAGE_DIR}/share/applications/com.vet.app.desktop" %{buildroot}/usr/share/applications/com.vet.app.desktop
install -m 0644 "${STAGE_DIR}/share/icons/hicolor/scalable/apps/com.vet.app.svg" %{buildroot}/usr/share/icons/hicolor/scalable/apps/com.vet.app.svg
install -m 0644 "${STAGE_DIR}/share/pixmaps/com.vet.app.png" %{buildroot}/usr/share/pixmaps/com.vet.app.png
install -m 0644 "${STAGE_DIR}/share/doc/vet/LICENSE" %{buildroot}/usr/share/doc/vet/LICENSE
install -m 0644 "${STAGE_DIR}/share/doc/vet/THIRD_PARTY_NOTICES.md" %{buildroot}/usr/share/doc/vet/THIRD_PARTY_NOTICES.md

%files
/usr/bin/vet
/usr/share/applications/com.vet.app.desktop
/usr/share/icons/hicolor/scalable/apps/com.vet.app.svg
/usr/share/pixmaps/com.vet.app.png
/usr/share/doc/vet/LICENSE
/usr/share/doc/vet/THIRD_PARTY_NOTICES.md
EOF
  rpmbuild --quiet --define "_topdir $RPM_TOP" -bb "$RPM_TOP/SPECS/vet.spec"
  cp "$RPM_TOP/RPMS/${ARCH}/vet-${RPM_VERSION}-1.${ARCH}.rpm" "$RPM_FILE"
  rm -rf "$RPM_TOP"
  ARTIFACTS+=("$(basename "$RPM_FILE")")
fi

if command -v bsdtar >/dev/null 2>&1 && command -v zstd >/dev/null 2>&1; then
  PAC_ROOT="$(mktemp -d -p "$PWD/target" pacman-stage-XXXXXX)"
  chmod 0755 "$PAC_ROOT"
  mkdir -p "$PAC_ROOT/usr/bin" "$PAC_ROOT/usr/share/applications" "$PAC_ROOT/usr/share/licenses/vet" "$PAC_ROOT/usr/share/doc/vet" "$PAC_ROOT/usr/share/icons/hicolor/scalable/apps" "$PAC_ROOT/usr/share/pixmaps"
  install -m 0755 "$STAGE_DIR/bin/vet" "$PAC_ROOT/usr/bin/vet"
  install -m 0644 "$STAGE_DIR/share/applications/com.vet.app.desktop" "$PAC_ROOT/usr/share/applications/com.vet.app.desktop"
  install -m 0644 "$STAGE_DIR/share/icons/hicolor/scalable/apps/com.vet.app.svg" "$PAC_ROOT/usr/share/icons/hicolor/scalable/apps/com.vet.app.svg"
  install -m 0644 "$STAGE_DIR/share/pixmaps/com.vet.app.png" "$PAC_ROOT/usr/share/pixmaps/com.vet.app.png"
  install -m 0644 "$STAGE_DIR/share/doc/vet/LICENSE" "$PAC_ROOT/usr/share/licenses/vet/LICENSE"
  install -m 0644 "$STAGE_DIR/share/doc/vet/THIRD_PARTY_NOTICES.md" "$PAC_ROOT/usr/share/doc/vet/THIRD_PARTY_NOTICES.md"
  INSTALLED_BYTES="$(du -sb "$PAC_ROOT/usr" | awk '{print $1}')"
  BUILD_DATE="$(date +%s)"
  cat > "$PAC_ROOT/.PKGINFO" <<EOF
# Generated by Vet package_linux.sh
pkgname = vet
pkgbase = vet
pkgver = ${PACMAN_VERSION}-1
pkgdesc = GPU-accelerated terminal, native editor, and developer workspace
url = https://github.com/dawiisss/vet
builddate = ${BUILD_DATE}
packager = Vet Maintainers <maintainers@vet.local>
size = ${INSTALLED_BYTES}
arch = ${ARCH}
license = MIT
depend = glibc
depend = gcc-libs
depend = libxkbcommon
optdepend = vulkan-icd-loader: hardware-accelerated wgpu rendering
optdepend = wayland: native Wayland display support
optdepend = libx11: native X11 display support
optdepend = openssh: SSH and SFTP connections
optdepend = git: Git source control panel
optdepend = docker: Docker container management
EOF
  (
    cd "$PAC_ROOT"
    LANG=C bsdtar --uid 0 --gid 0 --create --file - --format=mtree \
      --options='!all,use-set,type,uid,gid,mode,time,size,md5,sha256,link' \
      .PKGINFO usr | gzip -c -f -n > .MTREE
    LANG=C bsdtar --uid 0 --gid 0 --create --file - .PKGINFO .MTREE usr | zstd -c -T0 -19 > "$PACMAN_FILE"
  )
  rm -rf "$PAC_ROOT"
  ARTIFACTS+=("$(basename "$PACMAN_FILE")")
fi

APPIMAGETOOL_BIN="${APPIMAGETOOL:-}"
if [[ -z "$APPIMAGETOOL_BIN" ]] && command -v appimagetool >/dev/null 2>&1; then
  APPIMAGETOOL_BIN="$(command -v appimagetool)"
fi
if [[ -n "$APPIMAGETOOL_BIN" && -x "$APPIMAGETOOL_BIN" ]]; then
  APPDIR_WORK="$(mktemp -d -p "$PWD/target" appimage-stage-XXXXXX)"
  APPDIR="$APPDIR_WORK/Vet.AppDir"
  mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/doc/vet" "$APPDIR/usr/share/icons/hicolor/scalable/apps" "$APPDIR/usr/share/pixmaps"
  install -m 0755 "$STAGE_DIR/bin/vet" "$APPDIR/usr/bin/vet"
  install -m 0644 "$STAGE_DIR/share/applications/com.vet.app.desktop" "$APPDIR/usr/share/applications/com.vet.app.desktop"
  install -m 0644 "$STAGE_DIR/share/applications/com.vet.app.desktop" "$APPDIR/com.vet.app.desktop"
  install -m 0644 "$STAGE_DIR/share/icons/hicolor/scalable/apps/com.vet.app.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/com.vet.app.svg"
  install -m 0644 "$STAGE_DIR/share/pixmaps/com.vet.app.png" "$APPDIR/usr/share/pixmaps/com.vet.app.png"
  install -m 0644 "$STAGE_DIR/share/pixmaps/com.vet.app.png" "$APPDIR/com.vet.app.png"
  install -m 0644 "$STAGE_DIR/share/pixmaps/com.vet.app.png" "$APPDIR/.DirIcon"
  install -m 0644 "$STAGE_DIR/share/doc/vet/LICENSE" "$APPDIR/usr/share/doc/vet/LICENSE"
  install -m 0644 "$STAGE_DIR/share/doc/vet/THIRD_PARTY_NOTICES.md" "$APPDIR/usr/share/doc/vet/THIRD_PARTY_NOTICES.md"
  cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/vet" "$@"
EOF
  chmod 0755 "$APPDIR/AppRun"
  ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN=1 "$APPIMAGETOOL_BIN" --no-appstream "$APPDIR" "$APPIMAGE_FILE" >/dev/null
  chmod 0755 "$APPIMAGE_FILE"
  rm -rf "$APPDIR_WORK"
  ARTIFACTS+=("$(basename "$APPIMAGE_FILE")")
fi

(
  cd "$DIST_DIR"
  sha256sum "${ARTIFACTS[@]}" > SHA256SUMS
)

SHA="$(awk -v f="${PKG_NAME}.tar.gz" '$2 == f {print $1}' "$DIST_DIR/SHA256SUMS")"
cat > "$DIST_DIR/vet-linux-${ARCH}.manifest" <<EOF
channel=stable
platform=linux
arch=${ARCH}
version=${VERSION}
artifact=${PKG_NAME}.tar.gz
sha256=${SHA}
---
Vet ${VERSION} Linux release archive.
EOF

echo "Dist artifacts in $DIST_DIR:"
ls -lh "$DIST_DIR"
cat "$DIST_DIR/SHA256SUMS"
