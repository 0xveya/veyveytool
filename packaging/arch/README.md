# Arch Linux packages

- `veyveytool-bin` installs the binary of a release. `release.sh BINARY FOLDER`
  writes its `PKGBUILD` with the version and checksums of that release, and puts
  the files it would download next to it. The `PKGBUILD` alone is attached to
  each release: `makepkg -si` downloads the rest.
- `veyveytool-git` builds the newest commit.

Neither is in the AUR.
