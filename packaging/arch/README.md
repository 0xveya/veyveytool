# Arch Linux packages

- `veyveytool-bin` installs the binary of a release. `release.sh BINARY FOLDER`
  writes its `PKGBUILD` with the version and checksums of that release, and puts
  the files it would download next to it. The `PKGBUILD` alone is attached to
  each release: `makepkg -si` downloads the rest.
- `veyveytool-git` builds the newest commit.

While the repository is private, `makepkg` can't download from it. For
`veyveytool-bin`, download the binary with `gh release download` and run
`release.sh` from a checkout; `makepkg -si` in `FOLDER` then uses the files that
are there. For `veyveytool-git`, let git sign in with `gh auth setup-git` first.

Neither is in the AUR.
