#!/bin/sh
# Installs a downloaded release or a finished build. PREFIX defaults to ~/.local, so no root is
# needed; packages set DESTDIR and PREFIX=/usr. `--remove` takes it away again.
set -eu
cd "$(dirname "$0")/.."
prefix=${PREFIX:-$HOME/.local}
root=${DESTDIR:-}$prefix
built=${CARGO_TARGET_DIR:-target}/release
# In a downloaded release the programs are right here.
[ ! -x tessera ] || built=.

if [ "${1:-}" = --remove ]; then
    rm -f "$root/bin/tessera" "$root/bin/tessera-widget" "$root/share/applications/tessera.desktop" \
        "$root/share/icons/hicolor/scalable/apps/tessera.svg"
else
    for program in tessera tessera-widget; do
        [ -x "$built/$program" ] || { echo "Build it first: cargo build --release --workspace" >&2; exit 1; }
        install -Dm755 "$built/$program" "$root/bin/$program"
    done
    install -Dm644 packaging/tessera.desktop "$root/share/applications/tessera.desktop"
    install -Dm644 packaging/tessera.svg "$root/share/icons/hicolor/scalable/apps/tessera.svg"
fi

# Packages leave this to the package manager.
if [ -z "${DESTDIR:-}" ] && command -v update-desktop-database >/dev/null; then
    update-desktop-database -q "$root/share/applications" || true
fi
