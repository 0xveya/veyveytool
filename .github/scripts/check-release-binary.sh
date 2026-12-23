#!/usr/bin/env bash
# check-release-binary.sh BINARY VERSION: fails unless BINARY can be published.
set -euo pipefail
binary=$1 version=$2

fail() {
    echo "$binary: $*" >&2
    exit 1
}

shown=$("$binary" --version | tr -d '\r')
[[ $shown == "veyveytool $version" ]] || fail "reports \"$shown\", expected version $version"

config=$(mktemp -d)
trap 'rm -rf "$config"' EXIT
VEYVEYTOOL_UPDATE_CONFIG=$config/update.toml "$binary" update config | grep -q '^mode: release' ||
    fail "doesn't update from releases: built without VEYVEYTOOL_INSTALL_KIND=release"

# DS Map's drawings have no license. Each pack names the page it's from.
! grep -qa 'dsmap\.link' "$binary" || fail "contains map data from DS Map"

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
