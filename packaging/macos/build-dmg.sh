#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds "Fractal Forge.app" as a universal (Apple Silicon + Intel) binary
# and packs it into a .dmg. Run on macOS from the repository root:
#
#   packaging/macos/build-dmg.sh            # -> dist/FractalForge-<version>.dmg
#
# Without signing settings the app is ad-hoc signed: it runs on this Mac,
# and elsewhere after right-click > Open (Gatekeeper asks once). Signing and
# notarization turn on when these environment variables are set; their
# values belong in the keychain or in CI secrets, never in this repository:
#
#   FF_SIGN_IDENTITY        "Developer ID Application: ..." certificate name
#                           in the keychain; signs with the hardened runtime
#   FF_NOTARY_PROFILE       a notarytool keychain profile (made once with
#                           `xcrun notarytool store-credentials`); submits
#                           the .dmg for notarization and staples the ticket
#   FF_BUNDLE_ID            bundle identifier (default app.fractalforge.FractalForge)
#   FF_ARCHS                "universal" (default), "arm64" or "x86_64"
set -euo pipefail

cd "$(dirname "$0")/../.."
root=$(pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
bundle_id=${FF_BUNDLE_ID:-app.fractalforge.FractalForge}
archs=${FF_ARCHS:-universal}
dist="$root/dist"
app="$dist/Fractal Forge.app"
dmg="$dist/FractalForge-$version.dmg"

if [ "$(uname)" != "Darwin" ]; then
  echo "build-dmg.sh runs on macOS only" >&2
  exit 1
fi

case "$archs" in
  universal) targets="aarch64-apple-darwin x86_64-apple-darwin" ;;
  arm64) targets="aarch64-apple-darwin" ;;
  x86_64) targets="x86_64-apple-darwin" ;;
  *) echo "FF_ARCHS must be universal, arm64 or x86_64" >&2; exit 1 ;;
esac

# The app supports macOS 11 and later (Info.plist says the same).
export MACOSX_DEPLOYMENT_TARGET=11.0
binaries=()
for t in $targets; do
  rustup target add "$t" >/dev/null
  cargo build --release --locked -p ff-app --target "$t"
  binaries+=("target/$t/release/fractal-forge")
done

rm -rf "$app" "$dmg"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create "${binaries[@]}" -output "$app/Contents/MacOS/fractal-forge"
lipo -info "$app/Contents/MacOS/fractal-forge"
sed -e "s/@VERSION@/$version/g" -e "s/@BUNDLE_ID@/$bundle_id/g" \
  packaging/macos/Info.plist.in > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
cp LICENSE NOTICE.md "$app/Contents/Resources/"

# License texts of the third-party crates that NOTICE.md lists (MIT asks for
# the notice to travel with copies of the app). They are read from the
# crates Cargo downloaded, so their texts are not copied into this
# repository.
third_party="$app/Contents/Resources/THIRD-PARTY-LICENSES.txt"
cargo metadata --locked --format-version 1 > "$dist/metadata.json"
python3 - "$dist/metadata.json" egui_code_editor opener > "$third_party" <<'PY'
import json, pathlib, sys

packages = json.load(open(sys.argv[1]))["packages"]
print("Fractal Forge includes these crates under their own licenses.\n")
for name in sys.argv[2:]:
    pkg = next(p for p in packages if p["name"] == name)
    folder = pathlib.Path(pkg["manifest_path"]).parent
    texts = [f for f in sorted(folder.iterdir()) if f.name.upper().startswith("LICENSE")]
    if not texts:
        sys.exit(f"{name}: no license file in the crate")
    print(f"{name} {pkg['version']} ({pkg['license']}) {pkg.get('repository') or ''}")
    print("=" * 72)
    for f in texts:
        print(f"--- {f.name} ---\n{f.read_text().rstrip()}\n")
PY
rm "$dist/metadata.json"

# The icon (the Mandelbrot set on a rounded tile) is drawn by ff-cli from
# the same code that sets the running app's Dock icon, so no image file is
# committed.
icon_work=$(mktemp -d)
cargo build --release --locked -p ff-cli
./target/release/ff-cli icon --size 1024 -o "$icon_work/icon.png"
iconset="$icon_work/AppIcon.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$icon_work/icon.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" "$icon_work/icon.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"
rm -rf "$icon_work"

if [ -n "${FF_SIGN_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp --sign "$FF_SIGN_IDENTITY" "$app"
else
  echo "FF_SIGN_IDENTITY is not set: ad-hoc signing (not for distribution)"
  codesign --force --sign - "$app"
fi
codesign --verify --strict --verbose=2 "$app"

staging=$(mktemp -d)
cp -R "$app" "$staging/"
ln -s /Applications "$staging/Applications"
# hdiutil fails now and then with "Resource busy" while XProtect (macOS 13
# and later) is still scanning the files just written; it succeeds when
# tried again a moment later, so give it a few tries.
for attempt in 1 2 3 4 5; do
  if hdiutil create -volname "Fractal Forge" -srcfolder "$staging" -ov -format UDZO "$dmg"; then
    break
  fi
  if [ "$attempt" -eq 5 ]; then
    echo "hdiutil create failed 5 times" >&2
    exit 1
  fi
  echo "hdiutil create failed (attempt $attempt of 5); trying again in $((attempt * 5)) s" >&2
  sleep $((attempt * 5))
done
rm -rf "$staging"

if [ -n "${FF_SIGN_IDENTITY:-}" ]; then
  codesign --force --timestamp --sign "$FF_SIGN_IDENTITY" "$dmg"
fi
if [ -n "${FF_NOTARY_PROFILE:-}" ]; then
  xcrun notarytool submit "$dmg" --keychain-profile "$FF_NOTARY_PROFILE" --wait
  xcrun stapler staple "$dmg"
  spctl --assess --type open --context context:primary-signature --verbose "$dmg"
fi

echo "built $dmg"
