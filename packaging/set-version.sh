#!/bin/sh
# Gives the program the version of a release: `packaging/set-version.sh v1.25.32`.
set -eu
cd "$(dirname "$0")/.."
version=${1#v}
if [ "$(printf '%s' "$version" | grep -cxE '[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?')" != 1 ] || [ "$(printf '%s' "$version" | wc -l)" != 0 ]; then
    echo "'$1' is not a version like v1.25.32" >&2; exit 1
fi
for file in Cargo.toml crates/widget-host/Cargo.toml; do
    sed "1,/^version = /s/^version = .*/version = \"$version\"/" "$file" > "$file.new"; mv "$file.new" "$file"
done
sed '/^name = "tessera\(-widget\)\{0,1\}"$/{n;s/^version = .*/version = "'"$version"'"/;}' Cargo.lock > Cargo.lock.new; mv Cargo.lock.new Cargo.lock
echo "$version"
