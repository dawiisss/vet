#!/usr/bin/env bash

# Vet (Very Easy Terminal) installer & updater script for Linux systems.
# Designed to be fetched and executed directly:
#   curl -fsSL https://raw.githubusercontent.com/dawiisss/vet/main/install.sh | bash

set -euo pipefail

# Color helpers
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[0;33m'
BLUE='\033[0;34m'
NC='\033[0m' # No Color

echo -e "${BLUE}=== Vet (Very Easy Terminal) installer ===${NC}"

# Repository metadata
REPO_OWNER="dawiisss"
REPO_NAME="vet"
FALLBACK_VERSION="2.0.0"

fetch_text() {
  local url="$1"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO- "$url"
  else
    echo -e "${RED}Error: Neither curl nor wget is installed.${NC}" >&2
    exit 1
  fi
}

download_file() {
  local url="$1"
  local dest="$2"
  echo -e "Downloading ${url}..."
  if command -v curl >/dev/null 2>&1; then
    curl -fL -o "$dest" "$url"
  elif command -v wget >/dev/null 2>&1; then
    wget -O "$dest" "$url"
  else
    echo -e "${RED}Error: Neither curl nor wget is installed.${NC}" >&2
    exit 1
  fi
}

# 1. Fetch latest release metadata from GitHub API
echo -e "Checking latest release version..."
RELEASE_JSON="$(fetch_text "https://api.github.com/repos/${REPO_OWNER}/${REPO_NAME}/releases/latest" 2>/dev/null || true)"
LATEST_TAG="$(printf '%s\n' "$RELEASE_JSON" | grep -m1 '"tag_name":' | sed -E 's/.*"([^"]+)".*/\1/' || true)"

if [ -z "$LATEST_TAG" ]; then
  echo -e "${YELLOW}Could not fetch latest release tag from GitHub API (rate limit or network issue).${NC}"
  echo -e "Falling back to version: v${FALLBACK_VERSION}"
  VERSION="${FALLBACK_VERSION}"
  TAG_NAME="v${FALLBACK_VERSION}"
else
  TAG_NAME="$LATEST_TAG"
  VERSION="${LATEST_TAG#v}"
  echo -e "Found latest release: ${TAG_NAME}"
fi

DEB_VERSION="${VERSION//-/\~}"
RPM_VERSION="${VERSION//-/\~}"
PACMAN_VERSION="${VERSION//-/_}"

TMP_DIR="$(mktemp -d -t vet-install-XXXXXX)"
trap 'rm -rf "$TMP_DIR"' EXIT

# Detect architecture
ARCH="$(uname -m)"
if [ "$ARCH" = "x86_64" ]; then
  DEB_ARCH="amd64"
  RPM_ARCH="x86_64"
elif [ "$ARCH" = "aarch64" ] || [ "$ARCH" = "arm64" ]; then
  DEB_ARCH="arm64"
  RPM_ARCH="aarch64"
  ARCH="aarch64"
else
  echo -e "${YELLOW}Warning: Unknown architecture ${ARCH}. Defaulting to x86_64/amd64.${NC}"
  ARCH="x86_64"
  DEB_ARCH="amd64"
  RPM_ARCH="x86_64"
fi

# 2. Detect distribution and package manager
IS_DEB=false
IS_RPM=false
IS_ARCH=false
PACKAGE_SOURCE=""

if [ -f /etc/os-release ]; then
  ID="$(grep -E '^ID=' /etc/os-release | cut -d= -f2 | tr -d '"' || true)"
  ID_LIKE="$(grep -E '^ID_LIKE=' /etc/os-release | cut -d= -f2 | tr -d '"' || true)"
  if [[ "$ID" =~ ^(debian|ubuntu)$ ]] || [[ "$ID_LIKE" =~ (debian|ubuntu) ]]; then
    IS_DEB=true
  elif [[ "$ID" =~ ^(fedora|rhel|centos|rocky|almalinux|suse|opensuse) ]] || [[ "$ID_LIKE" =~ (fedora|rhel|centos|suse|opensuse) ]]; then
    IS_RPM=true
  elif [[ "$ID" =~ ^(arch|manjaro|endeavouros|garuda|cachyos)$ ]] || [[ "$ID_LIKE" =~ arch ]]; then
    IS_ARCH=true
  fi
fi

if [ "$IS_DEB" = false ] && [ "$IS_RPM" = false ] && [ "$IS_ARCH" = false ]; then
  if command -v apt-get >/dev/null 2>&1; then
    IS_DEB=true
  elif command -v dnf >/dev/null 2>&1 || command -v yum >/dev/null 2>&1; then
    IS_RPM=true
  elif command -v pacman >/dev/null 2>&1; then
    IS_ARCH=true
  fi
fi

# Detect an existing Vet installation (v1.x Electron or v2.x Rust) so updates
# replace it in-place rather than leaving duplicate installs behind.
if [ "$IS_ARCH" = true ] && command -v pacman >/dev/null 2>&1; then
  if pacman -Q vet-bin >/dev/null 2>&1; then
    PACKAGE_SOURCE="aur"
  elif pacman -Q vet >/dev/null 2>&1; then
    PACKAGE_SOURCE="pacman"
  fi
elif [ "$IS_DEB" = true ] && command -v dpkg-query >/dev/null 2>&1; then
  if dpkg-query -W -f='${db:Status-Status}' vet 2>/dev/null | grep -qx installed; then
    PACKAGE_SOURCE="deb"
  fi
elif [ "$IS_RPM" = true ] && command -v rpm >/dev/null 2>&1; then
  if rpm -q vet >/dev/null 2>&1; then
    PACKAGE_SOURCE="rpm"
  fi
fi
if [ -z "$PACKAGE_SOURCE" ] && [ -f "$HOME/.local/bin/vet.AppImage" ]; then
  PACKAGE_SOURCE="appimage"
fi

# Resolve release asset URLs (preferring exact matches from release JSON when available)
BASE_DOWNLOAD_URL="https://github.com/${REPO_OWNER}/${REPO_NAME}/releases/download/${TAG_NAME}"
resolve_asset_url() {
  local pattern="$1"
  local fallback="$2"
  local found=""
  if [ -n "$RELEASE_JSON" ]; then
    found="$(printf '%s\n' "$RELEASE_JSON" \
      | grep -E "\"browser_download_url\":.*${pattern}" \
      | sed -E 's/.*"browser_download_url": "([^"]+)".*/\1/' \
      | head -n 1 || true)"
  fi
  if [ -n "$found" ]; then
    printf '%s' "$found"
  else
    printf '%s' "$fallback"
  fi
}

DEB_URL="$(resolve_asset_url "_${DEB_ARCH}\.deb" "${BASE_DOWNLOAD_URL}/vet_${DEB_VERSION}_${DEB_ARCH}.deb")"
RPM_URL="$(resolve_asset_url "\.${RPM_ARCH}\.rpm" "${BASE_DOWNLOAD_URL}/vet-${RPM_VERSION}-1.${RPM_ARCH}.rpm")"
PACMAN_URL="$(resolve_asset_url "(\.pkg\.tar\.zst|\.pacman)" "${BASE_DOWNLOAD_URL}/vet-${PACMAN_VERSION}-1-${ARCH}.pkg.tar.zst")"
APPIMAGE_URL="$(resolve_asset_url "\.AppImage" "${BASE_DOWNLOAD_URL}/vet-${VERSION}-${ARCH}.AppImage")"
SHA_URL="$(resolve_asset_url "SHA256SUMS-vet-linux\.txt" "${BASE_DOWNLOAD_URL}/SHA256SUMS-vet-linux.txt")"

# Download SHA-256 manifest once if available for download integrity verification
SHA_FILE="${TMP_DIR}/SHA256SUMS-vet-linux.txt"
HAS_SHA=false
if download_file "$SHA_URL" "$SHA_FILE" 2>/dev/null; then
  HAS_SHA=true
fi

verify_sha256() {
  local file="$1"
  local asset_name="$2"
  if [ "$HAS_SHA" = false ] || ! command -v sha256sum >/dev/null 2>&1; then
    return 0
  fi
  local expected
  expected="$(awk -v f="$asset_name" '$2 == f {print $1; exit}' "$SHA_FILE" || true)"
  if [ -z "$expected" ]; then
    return 0
  fi
  local actual
  actual="$(sha256sum "$file" | awk '{print $1}')"
  if [ "$actual" != "$expected" ]; then
    echo -e "${RED}Error: SHA-256 verification failed for ${asset_name}!${NC}" >&2
    echo -e "  Expected: ${expected}" >&2
    echo -e "  Actual:   ${actual}" >&2
    exit 1
  fi
  echo -e "${GREEN}SHA-256 verified (${asset_name}).${NC}"
}

installed=false

# Legacy v1.x Electron packages created an untracked `/usr/bin/vet -> /opt/Vet/vet`
# symlink via a post-install hook, which conflicts when upgrading to v2.x (where
# `/usr/bin/vet` is tracked directly by the package manager).
cleanup_legacy_vet_symlink() {
  if [ -L /usr/bin/vet ] && [ "$(readlink /usr/bin/vet 2>/dev/null || true)" = "/opt/Vet/vet" ]; then
    local owned=false
    if command -v pacman >/dev/null 2>&1 && pacman -Qo /usr/bin/vet >/dev/null 2>&1; then
      owned=true
    elif command -v dpkg-query >/dev/null 2>&1 && dpkg-query -S /usr/bin/vet >/dev/null 2>&1; then
      owned=true
    elif command -v rpm >/dev/null 2>&1 && rpm -qf /usr/bin/vet >/dev/null 2>&1; then
      owned=true
    fi
    if [ "$owned" = false ]; then
      echo -e "${YELLOW}Removing legacy v1.x untracked symlink /usr/bin/vet -> /opt/Vet/vet...${NC}"
      sudo rm -f /usr/bin/vet
    fi
  fi
}

# Handle existing Arch AUR installation
if [ "$PACKAGE_SOURCE" = "aur" ]; then
  if ! command -v git >/dev/null 2>&1 || ! command -v makepkg >/dev/null 2>&1; then
    echo -e "${RED}Error: Updating vet-bin requires git and makepkg.${NC}"
    exit 1
  fi

  AUR_DIR="${TMP_DIR}/vet-bin"
  echo -e "${BLUE}Updating existing vet-bin installation from the AUR...${NC}"
  echo -e "${YELLOW}Tip: To switch to the direct upstream .pkg.tar.zst package instead, run 'sudo pacman -R vet-bin' and re-run this script.${NC}"
  if ! git clone --depth=1 "https://aur.archlinux.org/vet-bin.git" "$AUR_DIR"; then
    echo -e "${RED}Error: Could not download the vet-bin AUR package.${NC}"
    exit 1
  fi

  if ! (cd "$AUR_DIR" && makepkg --syncdeps --install --noconfirm); then
    echo -e "${RED}Error: The vet-bin AUR update failed.${NC}"
    exit 1
  fi

  echo -e "${GREEN}Vet has been updated from the AUR.${NC}"
  installed=true
fi

# Install or update Arch Linux (.pkg.tar.zst) via pacman
if [ "$installed" = false ] && [ "$IS_ARCH" = true ] && [ "$PACKAGE_SOURCE" != "appimage" ] && command -v pacman >/dev/null 2>&1; then
  PACMAN_NAME="$(basename "$PACMAN_URL")"
  PACMAN_FILE="${TMP_DIR}/${PACMAN_NAME}"
  if download_file "$PACMAN_URL" "$PACMAN_FILE"; then
    verify_sha256 "$PACMAN_FILE" "$PACMAN_NAME"
    if [ "$PACKAGE_SOURCE" = "pacman" ]; then
      echo -e "${BLUE}Updating Vet to ${TAG_NAME} via pacman...${NC}"
    else
      echo -e "${BLUE}Installing Vet ${TAG_NAME} via pacman...${NC}"
    fi
    cleanup_legacy_vet_symlink
    sudo pacman -U --noconfirm "$PACMAN_FILE"
    echo -e "${GREEN}Vet ${TAG_NAME} has been installed via pacman.${NC}"
    installed=true
  else
    if [ "$PACKAGE_SOURCE" = "pacman" ]; then
      echo -e "${RED}Error: Could not download the latest Arch package; existing installation was not changed.${NC}"
      exit 1
    fi
    echo -e "${YELLOW}Arch package download failed. Falling back to AppImage...${NC}"
  fi
fi

# Install or update Debian / Ubuntu (.deb) via apt / dpkg
if [ "$installed" = false ] && [ "$IS_DEB" = true ] && [ "$PACKAGE_SOURCE" != "appimage" ]; then
  DEB_NAME="$(basename "$DEB_URL")"
  DEB_FILE="${TMP_DIR}/${DEB_NAME}"
  if download_file "$DEB_URL" "$DEB_FILE"; then
    verify_sha256 "$DEB_FILE" "$DEB_NAME"
    if [ "$PACKAGE_SOURCE" = "deb" ]; then
      echo -e "${BLUE}Updating Vet to ${TAG_NAME} via APT...${NC}"
    else
      echo -e "${BLUE}Installing Vet ${TAG_NAME} via APT...${NC}"
    fi
    cleanup_legacy_vet_symlink
    deb_success=false
    if command -v apt >/dev/null 2>&1; then
      if sudo apt install -y "$DEB_FILE"; then
        deb_success=true
      fi
    else
      if sudo dpkg -i "$DEB_FILE" || sudo apt-get install -f -y; then
        deb_success=true
      fi
    fi

    if [ "$deb_success" = true ]; then
      echo -e "${GREEN}Vet ${TAG_NAME} has been installed via APT.${NC}"
      installed=true
    else
      if [ "$PACKAGE_SOURCE" = "deb" ]; then
        echo -e "${RED}Error: Debian package update failed; existing installation was not changed.${NC}"
        exit 1
      fi
      echo -e "${YELLOW}Debian package installation failed. Falling back to AppImage...${NC}"
    fi
  else
    if [ "$PACKAGE_SOURCE" = "deb" ]; then
      echo -e "${RED}Error: Could not download the latest Debian package; existing installation was not changed.${NC}"
      exit 1
    fi
    echo -e "${YELLOW}Debian package download failed. Falling back to AppImage...${NC}"
  fi
fi

# Install or update Fedora / RHEL / openSUSE (.rpm) via dnf / rpm
if [ "$installed" = false ] && [ "$IS_RPM" = true ] && [ "$PACKAGE_SOURCE" != "appimage" ]; then
  RPM_NAME="$(basename "$RPM_URL")"
  RPM_FILE="${TMP_DIR}/${RPM_NAME}"
  if download_file "$RPM_URL" "$RPM_FILE"; then
    verify_sha256 "$RPM_FILE" "$RPM_NAME"
    if [ "$PACKAGE_SOURCE" = "rpm" ]; then
      echo -e "${BLUE}Updating Vet to ${TAG_NAME} via RPM...${NC}"
    else
      echo -e "${BLUE}Installing Vet ${TAG_NAME} via RPM...${NC}"
    fi
    cleanup_legacy_vet_symlink
    if command -v dnf >/dev/null 2>&1; then
      if sudo dnf install -y "$RPM_FILE"; then
        installed=true
      elif [ "$PACKAGE_SOURCE" = "rpm" ]; then
        echo -e "${RED}Error: RPM update failed; existing installation was not changed.${NC}"
        exit 1
      else
        echo -e "${YELLOW}RPM installation failed. Falling back to AppImage...${NC}"
      fi
    else
      if sudo rpm -U "$RPM_FILE"; then
        installed=true
      elif [ "$PACKAGE_SOURCE" = "rpm" ]; then
        echo -e "${RED}Error: RPM update failed; existing installation was not changed.${NC}"
        exit 1
      else
        echo -e "${YELLOW}RPM installation failed. Falling back to AppImage...${NC}"
      fi
    fi
    if [ "$installed" = true ]; then
      echo -e "${GREEN}Vet ${TAG_NAME} has been installed via RPM.${NC}"
    fi
  else
    if [ "$PACKAGE_SOURCE" = "rpm" ]; then
      echo -e "${RED}Error: Could not download the latest RPM package; existing installation was not changed.${NC}"
      exit 1
    fi
    echo -e "${YELLOW}RPM package download failed. Falling back to AppImage...${NC}"
  fi
fi

# Fallback (or existing AppImage upgrade): Install AppImage to ~/.local/bin
if [ "$installed" = false ]; then
  APPIMAGE_NAME="$(basename "$APPIMAGE_URL")"
  APPIMAGE_FILE="${TMP_DIR}/${APPIMAGE_NAME}"
  if [ "$PACKAGE_SOURCE" = "appimage" ]; then
    echo -e "${BLUE}Updating Vet AppImage to ${TAG_NAME}...${NC}"
  else
    echo -e "${BLUE}Installing Vet ${TAG_NAME} AppImage...${NC}"
  fi
  if download_file "$APPIMAGE_URL" "$APPIMAGE_FILE"; then
    verify_sha256 "$APPIMAGE_FILE" "$APPIMAGE_NAME"

    mkdir -p "$HOME/.local/bin"
    mkdir -p "$HOME/.local/share/applications"
    mkdir -p "$HOME/.local/share/icons/hicolor/128x128/apps"

    DEST_APPIMAGE="$HOME/.local/bin/vet.AppImage"
    install -m 0755 "$APPIMAGE_FILE" "$DEST_APPIMAGE"
    ln -sf "$DEST_APPIMAGE" "$HOME/.local/bin/vet"

    echo -e "Setting up desktop launcher..."
    ICON_DEST="$HOME/.local/share/icons/hicolor/128x128/apps/com.vet.app.png"
    ICON_URL="https://raw.githubusercontent.com/${REPO_OWNER}/${REPO_NAME}/${TAG_NAME}/assets/icon.png"
    download_file "$ICON_URL" "$ICON_DEST" >/dev/null 2>&1 || true

    # Replace legacy v1.x desktop file if present so there is no duplicate launcher entry
    rm -f "$HOME/.local/share/applications/vet.desktop"

    cat <<EOF > "$HOME/.local/share/applications/com.vet.app.desktop"
[Desktop Entry]
Type=Application
Version=1.5
Name=Vet
GenericName=Terminal and Editor
Comment=GPU-accelerated terminal, native code editor, and developer workspace
Exec=$DEST_APPIMAGE
Icon=$ICON_DEST
Terminal=false
Categories=System;TerminalEmulator;Development;
StartupNotify=true
StartupWMClass=com.vet.app
Keywords=terminal;shell;editor;ssh;git;docker;
EOF
    chmod 0644 "$HOME/.local/share/applications/com.vet.app.desktop"

    echo -e "${GREEN}Vet ${TAG_NAME} AppImage installed to ${DEST_APPIMAGE}.${NC}"
    installed=true
  else
    echo -e "${RED}Error: Failed to download the AppImage asset from GitHub Releases.${NC}"
    exit 1
  fi
fi

echo -e "${GREEN}Done! Start Vet by running 'vet' in your terminal or launching it from your application menu.${NC}"
if [ "$PACKAGE_SOURCE" = "appimage" ] || [ ! -x /usr/bin/vet ]; then
  echo -e "Make sure '${HOME}/.local/bin' is in your PATH."
fi
