#!/usr/bin/env bash
# Builds Alo for the Mac (Apple silicon and Intel in one app), on a Mac:
#   bash desktop/scripts/build-mac.sh 0.3.14
# First time: Xcode's command line tools (xcode-select --install), Rust (rustup.rs), Node.js 22, Python 3.
# It leaves dist/Alo-Mac.dmg and dist/Alo-Mac.app.tar.gz. Publish those from the computer that has the signing
# key: python3 installer/publish.py 0.3.14 <that folder> mac. Neither key belongs on this Mac.
set -euo pipefail
VERSION=${1:?which version? for example 0.3.14}
[[ $VERSION =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "a version looks like 0.3.14"; exit 1; }
[[ $(uname) == Darwin ]] || { echo "this needs a Mac"; exit 1; }
cd "$(dirname "$0")/.."
command -v pnpm >/dev/null || npm install -g pnpm@10
rustup target add aarch64-apple-darwin x86_64-apple-darwin
if [ ! -f src-tauri/models/kokoro/model.onnx ]; then
  python3 -m venv .venv-models && .venv-models/bin/pip -q install onnx && .venv-models/bin/python scripts/models.py
fi
pnpm install --frozen-lockfile
(cd src-tauri && cargo test --lib --release)
trap 'rm -f src-tauri/version.ci.json' EXIT
echo "{\"version\": \"$VERSION\"}" > src-tauri/version.ci.json
pnpm tauri build --target universal-apple-darwin --config src-tauri/version.ci.json
OUT=src-tauri/target/universal-apple-darwin/release/bundle
lipo -archs "$OUT/macos/Alo.app/Contents/MacOS/Alo"
mkdir -p ../dist
cp "$OUT"/dmg/*"$VERSION"*.dmg ../dist/Alo-Mac.dmg
tar -C "$OUT/macos" -czf ../dist/Alo-Mac.app.tar.gz Alo.app
ls -la ../dist
