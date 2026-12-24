#!/usr/bin/env bash
# Builds the AppImage from the release binary.
#   packaging/linux/build-appimage.sh <to-recomp-launcher> <out.AppImage>
#
# linuxdeploy copies the libraries the binary links (xkbcommon, xcb…) into the AppDir; appimagetool
# packs it. The Vulkan loader and the GPU driver are never bundled: they belong to the machine
# (the launcher loads them at run time, as it does fontconfig, Wayland and D-Bus).
# The tools are pinned and checked, the same ones for every release.
# Needs: curl, patchelf, file; FUSE, or APPIMAGE_EXTRACT_AND_RUN=1 (the release workflow sets it).
set -euo pipefail

binary=$(realpath "${1:?usage: build-appimage.sh <binary> <out.AppImage>}")
out=$(realpath -m "${2:?usage: build-appimage.sh <binary> <out.AppImage>}")
root=$(cd "$(dirname "$0")/../.." && pwd)

linuxdeploy_url=https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage
linuxdeploy_sha256=c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d
appimagetool_url=https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
appimagetool_sha256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fetch() { # url sha256 file
  curl -fsSL --retry 3 -o "$work/$3" "$1"
  echo "$2  $work/$3" | sha256sum -c --quiet -
  chmod +x "$work/$3"
}
fetch "$linuxdeploy_url" "$linuxdeploy_sha256" linuxdeploy
fetch "$appimagetool_url" "$appimagetool_sha256" appimagetool

# The icon is looked up by the desktop file's `Icon=`.
cp "$root/assets/app-icons/icon.png" "$work/org.torecomp.launcher.png"

# The binary is stripped by cargo already; the bundled strip cannot read the newest libraries.
export NO_STRIP=1

"$work/linuxdeploy" --appdir "$work/AppDir" \
  --executable "$binary" \
  --desktop-file "$root/packaging/linux/org.torecomp.launcher.desktop" \
  --icon-file "$work/org.torecomp.launcher.png" \
  --exclude-library 'libvulkan*'

mkdir -p "$(dirname "$out")"
ARCH=x86_64 "$work/appimagetool" --no-appstream "$work/AppDir" "$out"
