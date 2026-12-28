#!/usr/bin/env bash
# Packages the built native app as an app bundle in a disk image, which opens to the app beside a
# link to Applications:
#
#   macos.sh <binary> <output folder>
#
# The bundle has the name, id and executable the Tauri app's had, so it replaces that one and a login
# entry made by it still works.
#
# With MACOS_SIGN_IDENTITY (a Developer ID Application identity in a keychain), the app and the disk
# image are signed and notarized with an App Store Connect API key: MACOS_NOTARY_KEY (the .p8's path),
# MACOS_NOTARY_KEY_ID and, for a team key, MACOS_NOTARY_ISSUER. Each gets its ticket stapled, so
# macOS opens it without asking, even offline. Without it, the app is signed ad hoc, for trying
# locally: macOS blocks a downloaded one.
set -euo pipefail

binary=$1
mkdir -p "$2"
output=$(cd "$2" && pwd)

root=$(cd "$(dirname "$0")/../../.." && pwd)
conf="$root/src-tauri/tauri.conf.json"
name=$(jq -re .productName "$conf")
id=$(jq -re .identifier "$conf")
version=$(jq -re .version "$conf")
numbers=${version%%-*} # a bundle's version has no pre-release part
copyright=$(jq -re .bundle.copyright "$conf")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/dmg/$name.app"

mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m755 "$binary" "$app/Contents/MacOS/resty-desktop"
cp "$root/src-tauri/icons/icon.icns" "$app/Contents/Resources/AppIcon.icns"

# Mixed localizations: the bundle has no `.lproj` folders, so this lets the frameworks' own strings
# follow the user's language.
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleAllowMixedLocalizations</key>
  <true/>
  <key>CFBundleDisplayName</key>
  <string>$name</string>
  <key>CFBundleExecutable</key>
  <string>resty-desktop</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>$id</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>$name</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>$numbers</string>
  <key>CFBundleVersion</key>
  <string>$numbers</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.utilities</string>
  <key>LSMinimumSystemVersion</key>
  <string>${MACOSX_DEPLOYMENT_TARGET:-11.0}</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSHumanReadableCopyright</key>
  <string>$copyright</string>
  <key>NSPrincipalClass</key>
  <string>NSApplication</string>
</dict>
</plist>
PLIST
# Why macOS asks for access to the user's folders.
/usr/libexec/PlistBuddy -c "Merge $root/src-tauri/Info.plist" "$app/Contents/Info.plist" >/dev/null
plutil -lint "$app/Contents/Info.plist"

# Submits a zip or a disk image and waits. Prints Apple's log and stops if it isn't accepted.
issuer=()
if [ -n "${MACOS_NOTARY_ISSUER:-}" ]; then
  issuer=(--issuer "$MACOS_NOTARY_ISSUER")
fi
notary() {
  xcrun notarytool "$@" --key "$MACOS_NOTARY_KEY" --key-id "$MACOS_NOTARY_KEY_ID" \
    ${issuer[@]+"${issuer[@]}"}
}
notarize() {
  local result
  result=$(notary submit "$1" --wait --timeout 30m --output-format json) || true
  echo "$result"
  if [ "$(jq -r .status <<<"$result")" != Accepted ]; then
    notary log "$(jq -r .id <<<"$result")" || true
    echo "macos.sh: $1 wasn't notarized" >&2
    exit 1
  fi
}

if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp --sign "$MACOS_SIGN_IDENTITY" "$app"
  codesign --verify --strict "$app"
  # The app has a ticket of its own, for the copy in Applications.
  ditto -c -k --keepParent "$app" "$work/app.zip"
  notarize "$work/app.zip"
  xcrun stapler staple "$app"
  spctl --assess --type execute --verbose "$app"
else
  codesign --force --sign - "$app"
  codesign --verify --strict "$app"
fi
ln -s /Applications "$work/dmg/Applications"

# hdiutil fails now and then on CI's runners ("Resource busy").
file="$output/${name// /.}_${version}_$(uname -m | sed s/arm64/aarch64/).dmg"
made=false
for try in 1 2 3 4 5; do
  if hdiutil create -volname "$name" -srcfolder "$work/dmg" -fs HFS+ -format UDZO -ov "$file"; then
    made=true
    break
  fi
  sleep $((try * 5))
done
if [ "$made" = false ]; then
  echo "macos.sh: couldn't make the disk image" >&2
  exit 1
fi

if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
  codesign --force --timestamp --sign "$MACOS_SIGN_IDENTITY" "$file"
  notarize "$file"
  xcrun stapler staple "$file"
  spctl --assess --type open --context context:primary-signature --verbose "$file"
fi
