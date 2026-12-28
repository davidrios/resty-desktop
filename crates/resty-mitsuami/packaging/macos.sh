#!/usr/bin/env bash
# Packages the built native app as an app bundle in a disk image, which opens to the app beside a
# link to Applications:
#
#   macos.sh <binary> <output folder>
#
# The bundle has the name, id and executable the Tauri app's had, so it replaces that one and a login
# entry made by it still works. It's signed ad hoc, not notarized (see the README).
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

codesign --force --sign - "$app"
codesign --verify --strict "$app"
ln -s /Applications "$work/dmg/Applications"

# hdiutil fails now and then on CI's runners ("Resource busy").
file="$output/${name// /.}_${version}_$(uname -m | sed s/arm64/aarch64/).dmg"
for try in 1 2 3 4 5; do
  if hdiutil create -volname "$name" -srcfolder "$work/dmg" -fs HFS+ -format UDZO -ov "$file"; then
    exit 0
  fi
  sleep $((try * 5))
done
echo "macos.sh: couldn't make the disk image" >&2
exit 1
