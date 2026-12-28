#!/usr/bin/env bash
# Packages the built native app for this machine's architecture, as a .deb, an .rpm and an AppImage:
#
#   linux.sh <binary> <output folder>
#
# None of them brings glibc, so the build's is the oldest they run on: build on the oldest
# distribution with GTK 4.10 and libadwaita 1.4 (Ubuntu 24.04). Needs curl, jq, file, patchelf,
# binutils, the GTK 4 and libadwaita development files, and librsvg2-common.
set -euo pipefail

binary=$1
mkdir -p "$2"
output=$(cd "$2" && pwd)

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
id=com.nraboy.restydesktop.native
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

VERSION=$(jq -re .version "$root/src-tauri/tauri.conf.json")
machine=$(uname -m)
case "$machine" in
  x86_64)
    ARCH=amd64 nfpm_arch=x86_64 appimage_arch=amd64
    nfpm_sha=494554fc9105c0bcea5c5e8e6cb9b4ac155ff5b22f27501c9e9e8d8803ca1c15
    linuxdeploy_sha=c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d
    runtime_sha=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
    ;;
  aarch64)
    ARCH=arm64 nfpm_arch=arm64 appimage_arch=aarch64
    nfpm_sha=c8fbda66464c76d0dff238ac6edbca5d818c14b333a10611f7dd9a492b7cefde
    linuxdeploy_sha=620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff
    runtime_sha=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444
    ;;
  *)
    echo "linux.sh: no packages for $machine" >&2
    exit 1
    ;;
esac

# A release's files can be replaced under the same tag, so each tool is checked before it runs.
fetch() {
  curl -fsSL --retry 3 -o "$work/$1" "$2"
  echo "$3  $work/$1" | sha256sum -c --quiet -
}
fetch nfpm.tar.gz \
  "https://github.com/goreleaser/nfpm/releases/download/v2.49.2/nfpm_2.49.2_Linux_$nfpm_arch.tar.gz" "$nfpm_sha"
tar -xzf "$work/nfpm.tar.gz" -C "$work" nfpm
fetch linuxdeploy \
  "https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-$machine.AppImage" \
  "$linuxdeploy_sha"
fetch linuxdeploy-plugin-gtk.sh \
  https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/7a3fbc31a9e5075073ff8790f26effbac5f84453/linuxdeploy-plugin-gtk.sh \
  b0f4cbc684a0103a9651f0955b635eaea0096b3a66c0f5a2c2aa337960375171
# What the AppImage starts with. Without it, linuxdeploy downloads the newest one, unchecked.
fetch runtime \
  "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$machine" "$runtime_sha"
chmod +x "$work/linuxdeploy" "$work/linuxdeploy-plugin-gtk.sh"

# What all three install.
STAGE="$work/AppDir"
install -Dm755 "$binary" "$STAGE/usr/bin/resty-desktop"
install -Dm644 "$here/$id.desktop" "$STAGE/usr/share/applications/$id.desktop"
for icon in 32x32:32x32 128x128:128x128 128x128@2x:256x256; do
  install -Dm644 "$root/src-tauri/icons/${icon%:*}.png" "$STAGE/usr/share/icons/hicolor/${icon#*:}/apps/$id.png"
done
install -Dm644 "$root/LICENSE" "$STAGE/usr/share/doc/resty-desktop/copyright"

# The newest glibc symbol the binary uses is the oldest glibc it starts on.
GLIBC=$(objdump -T "$STAGE/usr/bin/resty-desktop" | grep -oP 'GLIBC_\K[0-9.]+' | sort -Vu | tail -1)
export ARCH VERSION STAGE GLIBC
"$work/nfpm" package --config "$here/nfpm.yaml" --packager deb \
  --target "$output/Resty.Desktop_${VERSION}_$ARCH.deb"
"$work/nfpm" package --config "$here/nfpm.yaml" --packager rpm \
  --target "$output/Resty.Desktop-$VERSION-1.$machine.rpm"

# The AppImage brings GTK and libadwaita too, but not the GPU drivers. CI has no FUSE, so the tools
# unpack themselves. linuxdeploy's own patchelf and strip are too old for some distributions'
# libraries: the system's patchelf is used, and nothing is stripped (they come stripped).
export APPIMAGE_EXTRACT_AND_RUN=1 NO_STRIP=1 DEPLOY_GTK_VERSION=4
PATCHELF=$(command -v patchelf)
export PATCHELF
unset ARCH VERSION # linuxdeploy's appimage plugin reads both, with other meanings
"$work/linuxdeploy" --appdir "$STAGE" --plugin gtk
# The plugin's hook forces X11 and Adwaita. Without these lines the app runs on Wayland and follows
# the user's theme, as an installed one does.
sed -i -e '/^COLOR_SCHEME=/,/^APPIMAGE_GTK_THEME=/d' -e '/^export GDK_BACKEND=/d' -e '/^export GTK_THEME=/d' \
  "$STAGE"/apprun-hooks/*gtk*.sh
# GTK's media backends load the host's GStreamer, which may want a newer GLib than the AppImage's.
rm -rf "${STAGE:?}"/usr/lib/gtk-4.0/*/media
version=$(jq -re .version "$root/src-tauri/tauri.conf.json")
file="$output/Resty.Desktop_${version}_$appimage_arch.AppImage"
LDAI_RUNTIME_FILE="$work/runtime" LDAI_OUTPUT=$file OUTPUT=$file "$work/linuxdeploy" --appdir "$STAGE" \
  --desktop-file "$STAGE/usr/share/applications/$id.desktop" \
  --icon-file "$STAGE/usr/share/icons/hicolor/256x256/apps/$id.png" \
  --output appimage
