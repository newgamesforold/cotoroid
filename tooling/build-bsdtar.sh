#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds the `bsdtar` that the Linux package ships in `tools/`: Cotoroid opens
# .7z and .rar mods with it, and many distributions do not install one
# (ADR-0054). Windows has its own (`tar.exe`).
#
# Usage:
#   tooling/build-bsdtar.sh <out-dir>    # writes <out-dir>/bsdtar and <out-dir>/LICENSE-bsdtar.txt
#
# The source is one pinned libarchive release, downloaded once into
# target/bsdtar-build and checked against the hash below. The compression
# libraries are linked in, so the result needs only the C library.
#
# Needs a C compiler, make, curl, xz and the static compression libraries
# (Debian and Ubuntu: zlib1g-dev liblzma-dev libbz2-dev).

set -euo pipefail

version="3.8.12"
sha256="eee4c0cd98fd69ca77fa1d8aaca8fc5ecbb93551f3f577ab4fa81cee86faa950"
url="https://github.com/libarchive/libarchive/releases/download/v$version/libarchive-$version.tar.xz"

fail() {
  echo "build-bsdtar: $1" >&2
  exit 1
}

[ "$#" -eq 1 ] || fail "usage: tooling/build-bsdtar.sh <out-dir>"
[ "$(uname -s)" = "Linux" ] || fail "this builds the Linux tool; run it on Linux"
mkdir -p "$1"
out="$(cd "$1" && pwd)"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
work="$repo_root/target/bsdtar-build"
source_dir="$work/libarchive-$version"
archive="$work/libarchive-$version.tar.xz"

mkdir -p "$work"
if ! printf '%s  %s\n' "$sha256" "$archive" | sha256sum --check --status 2>/dev/null; then
  echo "Downloading libarchive $version"
  curl --fail --silent --show-error --location --output "$archive" "$url"
  printf '%s  %s\n' "$sha256" "$archive" | sha256sum --check --status \
    || fail "$archive is not the pinned libarchive $version (SHA-256 differs)"
fi
rm -rf "$source_dir"
tar -xJf "$archive" -C "$work"

# A folder that holds only the static libraries, searched first, so the linker
# cannot pick the shared ones.
static="$work/static"
rm -rf "$static"
mkdir -p "$static"
for lib in z lzma bz2; do
  path="$(${CC:-cc} -print-file-name="lib$lib.a")"
  [ -f "$path" ] || fail "lib$lib.a not found; install zlib1g-dev, liblzma-dev and libbz2-dev (or your system's static versions)"
  ln -s "$(readlink -f "$path")" "$static/lib$lib.a"
done

echo "Building bsdtar $version"
log="$work/build.log"
(
  cd "$source_dir"
  ./configure --disable-shared --enable-static --enable-bsdtar=static \
    --disable-bsdcat --disable-bsdcpio --disable-bsdunzip \
    --disable-acl --disable-xattr --disable-rpath \
    --without-libb2 --without-lz4 --without-zstd --without-lzo2 \
    --without-openssl --without-nettle --without-mbedtls --without-xml2 --without-expat \
    CFLAGS="-O2" LDFLAGS="-L$static"
  make -j"$(nproc)" bsdtar
) >"$log" 2>&1 || {
  tail -n 40 "$log" >&2
  fail "the build failed; the whole log is $log"
}
cp -f "$source_dir/bsdtar" "$out/bsdtar"
strip "$out/bsdtar"

# Only the C library may be needed from the player's system.
extra="$(LC_ALL=C readelf -d "$out/bsdtar" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' \
  | grep -vE '^(libc|libm|libpthread|libdl|ld-linux-x86-64)\.so' || true)"
[ -z "$extra" ] || fail "bsdtar needs shared libraries a player may not have: $extra"

# It must open what it is shipped for. The .rar samples are libarchive's own.
case "$("$out/bsdtar" --version)" in
  *"libarchive $version"*) ;;
  *) fail "bsdtar --version does not say libarchive $version" ;;
esac
check="$work/check"
rm -rf "$check"
mkdir -p "$check/in/Override" "$check/7z" "$check/rar"
printf 'synthetic\n' >"$check/in/Override/a.txt"
"$out/bsdtar" -cf "$check/a.7z" --format 7zip -C "$check/in" Override
"$out/bsdtar" -xf "$check/a.7z" -C "$check/7z"
cmp "$check/in/Override/a.txt" "$check/7z/Override/a.txt" || fail "bsdtar does not open .7z files"
"$out/bsdtar" -xf "$source_dir/libarchive/test/test_read_format_rar5_multiple_files.rar.uu" -C "$check/rar"
[ -s "$check/rar/test4.bin" ] || fail "bsdtar does not open RAR 5 files"
[ "$("$out/bsdtar" -xOf "$source_dir/libarchive/test/test_read_format_rar_compress_best.rar.uu" testdir/test.txt | wc -c)" -gt 0 ] \
  || fail "bsdtar does not open RAR 4 files"

{
  echo "bsdtar $version, from libarchive: https://github.com/libarchive/libarchive"
  echo "Built unchanged from the release's source by tooling/build-bsdtar.sh."
  echo "It contains zlib (Jean-loup Gailly and Mark Adler), liblzma from XZ Utils"
  echo "(public domain or 0BSD) and libbzip2 (Copyright Julian Seward)."
  echo
  cat "$source_dir/COPYING"
  for lib in zlib1g-dev liblzma-dev libbz2-dev; do
    if [ -f "/usr/share/doc/$lib/copyright" ]; then
      printf '\n---- %s ----\n\n' "$lib"
      cat "/usr/share/doc/$lib/copyright"
    fi
  done
} >"$out/LICENSE-bsdtar.txt"
echo "Built $out/bsdtar"
