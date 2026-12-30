#!/usr/bin/env bash
# check-release-binary.sh BINARY VERSION: fails unless BINARY can be published.
set -euo pipefail
binary=$1 version=$2

fail() {
    echo "$binary: $*" >&2
    exit 1
}

shown=$("$binary" --version | tr -d '\r')
case $(basename "$binary") in
veyveytool-unpack-*)
    licenses=--licenses
    [[ $shown == "veyveytool-unpack "* ]] || fail "reports \"$shown\""
    ;;
veyveytool-setup-*)
    licenses=--licenses
    [[ $shown == "veyveytool-setup "* ]] || fail "reports \"$shown\""
    ;;
*)
    licenses=licenses
    [[ $shown == "veyveytool $version" ]] || fail "reports \"$shown\", expected version $version"
    "$binary" agent overlay bundled || fail "missing or broken in-game overlay"
    config=$(mktemp -d)
    trap 'rm -rf "$config"' EXIT
    VEYVEYTOOL_UPDATE_CONFIG=$config/update.toml "$binary" update config | grep -q '^mode: release' ||
        fail "doesn't update from releases: built without VEYVEYTOOL_INSTALL_KIND=release"
    ;;
esac
[[ $("$binary" $licenses | head -n1) == "Third-party software and data in veyveytool"* ]] ||
    fail "has no third-party notices: built without VEYVEYTOOL_NOTICES"

case $binary in
*.exe)
    # Not part of Windows, so the binary wouldn't start on a fresh install.
    ! grep -qaiE 'vcruntime140|msvcp140|libstdc\+\+-6|libgcc_s_seh' "$binary" ||
        fail "needs a C++ runtime that Windows doesn't come with"
    ;;
*)
    ! ldd "$binary" | grep 'not found' || fail "needs a library that isn't installed"
    ;;
esac
echo "$binary: $shown, $(du -h "$binary" | cut -f1)"
