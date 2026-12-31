#!/bin/sh
# Packs built programs for download into `dist`: an archive for Linux, or an installer and a portable archive for Windows.
# The latter needs NSIS 3.
#   packaging/release.sh <version> <linux|windows> <folder with the programs and WEBRTC-LICENSES.md> <third-party licenses>
set -eu
cd "$(dirname "$0")/.."
version=${1#v} system=$2 programs=$3 licenses=$4
name=tessera-$version-$system-amd64
rm -rf "dist/$name"
mkdir -p "dist/$name"
cp README.md LICENSE NOTICE "dist/$name/"
{ cat "$licenses"; printf '\n%s\nThe WebRTC library and what is in it:\n\n' "================================================================================"; cat "$programs/WEBRTC-LICENSES.md"; printf '\n%s\nThe Inter font:\n\n' "================================================================================"; cat assets/Inter-LICENSE.txt; printf '\n%s\nThe icons:\n\n' "================================================================================"; cat assets/icons-LICENSE.txt; printf '\n%s\nMediaPipe\047s selfie segmenter by Google, which finds people in a picture, and the changed copy of webrtc-sys by LiveKit:\n\n' "================================================================================"; cat vendor/webrtc-sys/LICENSE; printf '\n%s\n' "================================================================================"; cat packaging/pdf-LICENSES.txt; } > "dist/$name/THIRD-PARTY-LICENSES.txt"
case $system in
linux)
    install -m755 "$programs/tessera" "$programs/tessera-widget" "dist/$name/"
    install -Dm755 packaging/install.sh "dist/$name/packaging/install.sh"
    install -m644 packaging/tessera.desktop packaging/tessera.svg "dist/$name/packaging/"
    tar -C dist --owner=0 --group=0 -c "$name" | xz -9 > "dist/$name.tar.xz" ;;
windows)
    cp "$programs/tessera.exe" "$programs/tessera-widget.exe" "dist/$name/"
    # Windows wants four numbers, and knows nothing of a name behind them.
    makensis -V2 -DVERSION="$version" -DNUMBERS="${version%%-*}.0" -DFILES="$PWD/dist/$name" -DOUT="$PWD/dist/$name-setup.exe" packaging/windows.nsi
    # Without an installation, everything stays in the folder.
    cp packaging/portable.txt "dist/$name/"
    rm -f "dist/$name-portable.zip"
    (cd dist && zip -9qr "$name-portable.zip" "$name") ;;
*) echo "unknown system: $system" >&2; exit 1 ;;
esac
rm -rf "dist/$name"
