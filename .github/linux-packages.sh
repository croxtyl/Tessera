#!/bin/sh
# What building Tessera needs on Ubuntu 22.04, the oldest system releases are made for.
set -eu
export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -qy --no-install-recommends ca-certificates
# WebRTC needs clang 21 or newer, which this Ubuntu doesn't have. LLVM's own packages do.
clang=22
install -Dm644 "$(dirname "$0")/llvm.asc" /etc/apt/keyrings/llvm.asc
echo "deb [signed-by=/etc/apt/keyrings/llvm.asc] https://apt.llvm.org/jammy/ llvm-toolchain-jammy-$clang main" > /etc/apt/sources.list.d/llvm.list
apt-get update -q
apt-get install -qy --no-install-recommends \
    build-essential "clang-$clang" cmake curl "libclang-$clang-dev" pkg-config \
    libasound2-dev libglib2.0-dev libgtk-3-dev libwebkit2gtk-4.1-dev "$@"
ln -sf "/usr/bin/clang-$clang" /usr/local/bin/clang
ln -sf "/usr/bin/clang++-$clang" /usr/local/bin/clang++
