#!/usr/bin/env bash
# notices.sh FILE: writes the licences of everything in the published binaries,
# as releases carry them. Needs cargo-about.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
file=$1
mkdir -p "$(dirname "$file")"

rule() { printf '\n%80s\n\n' '' | tr ' ' '-'; }

# part TITLE FILE: code and data that isn't a crate.
part() {
    printf '%s\n\n' "$1"
    cat "$2"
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
        part "$file in $crate" "$(dirname "$manifest")/$file"
    done
}

{
    echo "Third-party software and data in veyveytool"
    rule
    part "SilkySouls - https://github.com/borgCode/SilkySouls" \
        crates/games/ds1/src/resources/LICENSE.SilkySouls
    part "TarnishedTool - https://github.com/borgCode/TarnishedTool" \
        crates/games/er/src/resources/LICENSE.TarnishedTool
    part "BinderKeys - https://github.com/JKAnderson/BinderKeys" \
        crates/unpacker/data/binder-keys/LICENSE
    part "Line breaks of Unicode - https://www.unicode.org" crates/line-breaks/LICENSE-UNICODE
    part "Material Symbols - https://fonts.google.com/icons" assets/icons/LICENSE
    part "$(cat crates/names/data/SOURCE)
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
    cargo about generate --locked --fail --workspace packaging/notices.hbs
} >"$file"
echo "$file: $(wc -l <"$file") lines"
