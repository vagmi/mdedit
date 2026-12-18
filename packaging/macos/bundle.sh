#!/bin/bash
# Builds mdedit.app and a .dmg for Apple Silicon, signs both, and (when the
# Apple ID variables are set) notarizes and staples them.
#
#   packaging/macos/bundle.sh                 # ad-hoc signed, for this machine
#   MACOS_SIGN_IDENTITY="Developer ID Application: …" \
#   APPLE_ID=… APPLE_ID_PASSWORD=… APPLE_TEAM_ID=… packaging/macos/bundle.sh
#
# Environment:
#   VERSION              the version to write (default: the workspace's)
#   BUILD                CFBundleVersion (default: the commit count)
#   MACOS_SIGN_IDENTITY  a Developer ID Application identity; "-" (ad-hoc) if unset
#   APPLE_ID, APPLE_ID_PASSWORD (app-specific), APPLE_TEAM_ID: notarize when all set
#   SKIP_BUILD=1         use the binary already in target/
#
# Output: target/macos/mdedit.app and target/macos/mdedit-<version>-arm64.dmg
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
here="$root/packaging/macos"
cd "$root"

target=aarch64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=12.0
version=${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}
version=${version#v}
build=${BUILD:-$(git rev-list --count HEAD 2>/dev/null || echo 1)}
identity=${MACOS_SIGN_IDENTITY:--}
out="$root/target/macos"
app="$out/mdedit.app"
dmg="$out/mdedit-$version-arm64.dmg"

echo "==> mdedit $version ($build), signing with: $identity"

if [ "${SKIP_BUILD:-}" != 1 ]; then
  cargo build --release --locked -p mdedit-app --target "$target"
fi
bin="$root/target/$target/release/mdedit"
[ -x "$bin" ] || { echo "no binary at $bin" >&2; exit 1; }

echo "==> assembling $app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/mdedit"
# strip before signing: any change afterwards breaks the signature
strip -x "$app/Contents/MacOS/mdedit"
sed -e "s/@VERSION@/$version/" -e "s/@BUILD@/$build/" "$here/Info.plist" > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" >/dev/null
cp "$here/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
# the `mdedit` shell command (mdedit › Install Command Line Tool… links it)
mkdir -p "$app/Contents/Resources/bin"
install -m 0755 "$here/mdedit" "$app/Contents/Resources/bin/mdedit"
printf 'APPL????' > "$app/Contents/PkgInfo"

sign() {
  local ts=()
  # a secure timestamp needs Apple's server, and only counts for Developer ID
  [ "$identity" != "-" ] && ts=(--timestamp)
  codesign --force --sign "$identity" --options runtime ${ts[@]+"${ts[@]}"} "$@"
}

echo "==> signing the app"
sign --entitlements "$here/mdedit.entitlements" "$app"
codesign --verify --strict --verbose=2 "$app"

notarize() {
  [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_ID_PASSWORD:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ]
}

submit() {
  echo "==> notarizing $(basename "$1") (waits for Apple)"
  xcrun notarytool submit "$1" --apple-id "$APPLE_ID" --password "$APPLE_ID_PASSWORD" --team-id "$APPLE_TEAM_ID" --wait
}

if notarize; then
  # notarize and staple the app itself, so it opens offline once copied out of the dmg
  zip="$out/mdedit-notarize.zip"
  ditto -c -k --keepParent "$app" "$zip"
  submit "$zip"
  rm -f "$zip"
  xcrun stapler staple "$app"
fi

echo "==> building $dmg"
rm -f "$dmg"
stage=$(mktemp -d)
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -volname "mdedit $version" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg" >/dev/null
rm -rf "$stage"
[ "$identity" != "-" ] && sign "$dmg"

if notarize; then
  submit "$dmg"
  xcrun stapler staple "$dmg"
  spctl --assess --type open --context context:primary-signature --verbose "$dmg" || true
fi

( cd "$out" && shasum -a 256 "$(basename "$dmg")" > "$(basename "$dmg").sha256" )
echo "==> done"
ls -la "$out"
