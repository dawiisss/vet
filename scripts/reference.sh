#!/usr/bin/env bash
# Build an unpacked Electron reference without modifying the original checkout.
set -euo pipefail
umask 077
cd "$(dirname "$0")/../legacy-electron"
base=$(mktemp -d "${TMPDIR:-/tmp}/vet-reference.XXXXXXXX")
echo "$base"
ref="$base/source"
mkdir "$ref" "$base/home"
git ls-files -z --cached --others --exclude-standard -- src resources build packaging stubs '*.json' '*.ts' '*.mjs' LICENSE README.md CHANGELOG.md ':!rust' > "$base/files"
tar --null -T "$base/files" -cf - | tar -C "$ref" -xf -
git rev-parse HEAD > "$base/revision"
git diff HEAD --binary -- . ':!rust' | sha256sum > "$base/diff.sha256"
xargs -0 sha256sum < "$base/files" | sha256sum > "$base/input.sha256"
# Include local native modules and Electron. A real copy avoids rebuilding in the source.
cp -a --reflink=auto node_modules "$ref/"
export ELECTRON_CACHE="${ELECTRON_CACHE:-$HOME/.cache/electron}"
export ELECTRON_BUILDER_CACHE="${ELECTRON_BUILDER_CACHE:-$HOME/.cache/electron-builder}"
export HOME="$base/home" XDG_CONFIG_HOME="$base/home/.config" XDG_CACHE_HOME="$base/home/.cache"
cd "$ref"
npm run typecheck > "$base/typecheck.log" 2>&1
npm run lint > "$base/lint.log" 2>&1
npm test -- --runInBand --json --outputFile=../jest.json > "$base/tests.log" 2>&1
npm run build > "$base/build.log" 2>&1
./node_modules/.bin/electron-builder --linux --dir --publish never --config.npmRebuild=false --config.electronDist=node_modules/electron/dist > "$base/package.log" 2>&1
test -x dist/linux-unpacked/vet
