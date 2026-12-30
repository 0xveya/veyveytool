#!/usr/bin/env bash
# notices.sh FILE [CRATE]: writes the licences of everything in the published
# binaries, or only of what is in CRATE, as releases carry them. Needs
# cargo-about.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
file=$1
mkdir -p "$(dirname "$file")"
if [[ -n ${2:-} ]]; then
    tree=(--package "$2")
    about=(--manifest-path "$(cargo pkgid --package "$2" | sed 's|^path+file://||; s|#.*||')/Cargo.toml")
else
    tree=(--workspace)
    about=(--workspace)
fi
crates=$(cargo tree --locked "${tree[@]}" --edges normal --target all --prefix none)
has() { grep -q "^$1 v" <<<"$crates"; }

rule() { printf '\n%80s\n\n' '' | tr ' ' '-'; }

# part CRATE TITLE FILE: code and data in one of our crates that isn't a crate.
part() {
    has "$1" || return 0
    printf '%s\n\n' "$2"
    cat "$3"
    rule
}

# bundled CRATE FILE...: licences of what a crate brings along from others,
# which cargo-about doesn't look for.
metadata=$(cargo metadata --locked --format-version 1)
bundled() {
    local crate=$1 manifest file
    shift
    manifest=$(jq -er --arg crate "$crate" \
        'first(.packages[] | select(.name == $crate) | .manifest_path)' <<<"$metadata")
    for file; do
        part "$crate" "$file in $crate" "$(dirname "$manifest")/$file"
    done
}

{
    echo "Third-party software and data in veyveytool, setup and veyveytool-unpack"
    rule
    part veyveytool-ds1 "SilkySouls - https://github.com/borgCode/SilkySouls" \
        crates/games/ds1/src/resources/LICENSE.SilkySouls
    part veyveytool-er "TarnishedTool - https://github.com/borgCode/TarnishedTool" \
        crates/games/er/src/resources/LICENSE.TarnishedTool
    part veyveytool-unpacker "BinderKeys - https://github.com/JKAnderson/BinderKeys" \
        crates/unpacker/data/binder-keys/LICENSE
    part veyveytool-av1 "rav1d - https://github.com/memorysafety/rav1d" \
        crates/av1/LICENSE.rav1d
    part veyveytool-line-breaks "Line breaks of Unicode - https://www.unicode.org" \
        crates/line-breaks/LICENSE-UNICODE
    part veyveytool "Material Symbols - https://fonts.google.com/icons" assets/icons/LICENSE
    part veyveytool-names "$(cat crates/names/data/SOURCE)
and other GPL-3.0 projects named in https://github.com/0xveya/veyveytool#credits" LICENSE
    bundled gpui-kit-assets LICENSE-LUCIDE
    bundled hudhook vendor/minhook/LICENSE.txt
    bundled imgui-sys third-party/imgui-docking/imgui/LICENSE.txt
    bundled gilrs SDL_GameControllerDB/LICENSE
    bundled wayland-protocols protocols/COPYING
    bundled wayland-protocols-plasma plasma-wayland-protocols/COPYING.LIB
    bundled encoding_rs LICENSE-WHATWG
    bundled regex-syntax src/unicode_tables/LICENSE-UNICODE
    bundled tracing-core src/spin/LICENSE
    cargo about generate --locked --fail "${about[@]}" packaging/notices.hbs
} >"$file"
echo "$file: $(wc -l <"$file") lines"
