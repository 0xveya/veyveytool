#!/usr/bin/env bash
# release.sh BINARY FOLDER
#
# Writes the finished PKGBUILD for a release binary to FOLDER, with the files
# it would otherwise download next to it. BINARY keeps its release name,
# veyveytool-<version>-linux-x86_64, which says the version.
set -euo pipefail

if [[ $# -ne 2 ]]; then
  sed -n '2,6s/^# \?//p' "$0" >&2
  exit 2
fi
binary=$1 folder=$2
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../../.." && pwd)

name=$(basename "$binary")
if [[ ! $name =~ ^veyveytool-([0-9]+\.[0-9]+\.[0-9]+)-linux-x86_64$ ]]; then
  echo "Not the name of a release binary: $name" >&2
  exit 1
fi
version=${BASH_REMATCH[1]}

mkdir -p "$folder"
if [[ ! $binary -ef $folder/$name ]]; then
  cp "$binary" "$folder/$name"
fi
cp "$root/assets/veyveytool.desktop" "$folder/veyveytool-$version.desktop"
cp "$root/assets/app-icon-256.png" "$folder/veyveytool-$version.png"
cp "$root/LICENSE" "$folder/veyveytool-$version-LICENSE"

sum() { sha256sum "$folder/$1" | cut -d' ' -f1; }
sed -e "s/@VERSION@/$version/" \
  -e "s/@BINARY@/$(sum "$name")/" \
  -e "s/@DESKTOP@/$(sum "veyveytool-$version.desktop")/" \
  -e "s/@ICON@/$(sum "veyveytool-$version.png")/" \
  -e "s/@LICENSE@/$(sum "veyveytool-$version-LICENSE")/" \
  -e '/^# Filled in for each release/d' \
  "$here/PKGBUILD.in" >"$folder/PKGBUILD"
echo "$folder/PKGBUILD"
