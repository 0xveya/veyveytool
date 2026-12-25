# veyveytool-clone

Copies files so that the copy takes as little space as the filesystem allows.
A copy is always a file of its own: writing to one side, replacing or deleting
it never changes the other. So there are no hard links and no symlinks here,
which would share what a program writes in place.

- Where files can share their data until one is written to (btrfs, XFS and
  bcachefs on Linux, ReFS and Dev Drives on Windows), a copy takes no space.
- Elsewhere the data is copied, without the parts that are only zeros. That's
  about three quarters of an Elden Ring save.
- On NTFS the copy is compressed by Windows too, which every program reads as
  usual. An Elden Ring save takes an eighth to a sixth of its size. Encrypted
  saves, like those of Dark Souls, can't get smaller.
- A copy that needs space stops before the disk is full, so games can still
  save.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Cloning uses
[reflink-copy](https://github.com/cargo-bins/reflink-copy) (MIT or Apache-2.0).
