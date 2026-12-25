//! Copies of files that take little or no space, and never change with the
//! original.
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

/// What stays free on a disk, so that games can still save.
pub const KEPT_FREE: u64 = 256 << 20;

/// The size of a filesystem's blocks, on nearly all of them.
const BLOCK: usize = 4096;

/// Copies the contents of `from` to a new file at `to`, sharing the data of
/// both until one is written to if the filesystem can. Returns whether they
/// share it. If it fails, nothing is left at `to`.
///
/// # Errors
/// [`io::ErrorKind::AlreadyExists`] if something is at `to`, and
/// [`io::ErrorKind::StorageFull`] if less than [`KEPT_FREE`] would be left.
pub fn copy(from: &Path, to: &Path) -> io::Result<bool> {
    let mut source = File::open(from)?;
    match reflink_copy::reflink(from, to) {
        Ok(()) => return Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(error),
        // It can't here; there are many ways to say so.
        Err(_) => {}
    }
    let size = source.metadata()?.len();
    if free_space(to).is_some_and(|free| free < size.saturating_add(KEPT_FREE)) {
        return Err(io::ErrorKind::StorageFull.into());
    }
    let mut target = File::create_new(to)?;
    compress(&target);
    copy_data(&mut source, &mut target).inspect_err(|_| {
        let _ = fs::remove_file(to);
    })?;
    Ok(false)
}

/// Copies everything but blocks of zeros, which the target has anyway where
/// nothing is written.
fn copy_data(source: &mut File, target: &mut File) -> io::Result<()> {
    let mut buffer = vec![0; 64 * BLOCK];
    let mut size = 0;
    loop {
        let mut filled = 0;
        while filled < buffer.len() {
            match source.read(&mut buffer[filled..]) {
                Ok(0) => break,
                Ok(read) => filled += read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        let blocks: Vec<_> = buffer[..filled].chunks(BLOCK).collect();
        for run in blocks.chunk_by(|a, b| is_zero(a) == is_zero(b)) {
            let bytes: usize = run.iter().map(|block| block.len()).sum();
            if !is_zero(run[0]) {
                target.seek(SeekFrom::Start(size))?;
                run.iter().try_for_each(|block| target.write_all(block))?;
            }
            size += bytes as u64;
        }
        if filled < buffer.len() {
            break;
        }
    }
    target.set_len(size)
}

fn is_zero(block: &[u8]) -> bool {
    block.iter().all(|byte| *byte == 0)
}

/// Whether [`copy`] of `file` to somewhere in `folder`, which needn't exist
/// yet, takes no space.
#[must_use]
pub fn is_free(file: &Path, folder: &Path) -> bool {
    let Some(folder) = existing(folder) else {
        return false;
    };
    // Only trying tells: it's up to both files' folders and settings.
    let probe = folder.join(format!(".veyveytool-{:016x}.tmp", fastrand::u64(..)));
    let is_free = reflink_copy::reflink(file, &probe).is_ok();
    if is_free {
        let _ = fs::remove_file(probe);
    }
    is_free
}

fn existing(path: &Path) -> Option<PathBuf> {
    let folder = path.ancestors().find(|path| path.is_dir())?;
    Some(folder.to_owned())
}

/// How much can still be written to the disk that `path` is or would be on.
#[must_use]
pub fn free_space(path: &Path) -> Option<u64> {
    let folder = existing(path)?;
    #[cfg(unix)]
    {
        let disk = rustix::fs::statvfs(&folder).ok()?;
        Some(disk.f_bavail.saturating_mul(disk.f_frsize))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        let folder: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0;
        // SAFETY: the path ends with a zero, and what isn't asked for may be
        // null.
        let is_known = unsafe {
            GetDiskFreeSpaceExW(
                folder.as_ptr(),
                &raw mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (is_known != 0).then_some(free)
    }
}

/// Lets Windows compress what is written to the file from now on. It's only
/// about space, so it's fine if the filesystem can't.
#[cfg(windows)]
fn compress(file: &File) {
    use std::{os::windows::io::AsRawHandle, ptr};
    use windows_sys::Win32::{
        Storage::FileSystem::COMPRESSION_FORMAT_DEFAULT,
        System::{IO::DeviceIoControl, Ioctl::FSCTL_SET_COMPRESSION},
    };
    let format = COMPRESSION_FORMAT_DEFAULT;
    let mut returned = 0;
    // SAFETY: the handle is open, and the size is that of `format`.
    unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_COMPRESSION,
            (&raw const format).cast(),
            size_of_val(&format) as u32,
            ptr::null_mut(),
            0,
            &raw mut returned,
            ptr::null_mut(),
        );
    }
}

#[cfg(not(windows))]
const fn compress(_: &File) {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Like an Elden Ring save: characters in some places, zeros elsewhere.
    fn save(size: usize) -> Vec<u8> {
        let mut data = vec![0; size];
        for start in (0..size).step_by(80_000) {
            for (at, byte) in data[start..].iter_mut().take(20_000).enumerate() {
                *byte = (at * at / 7 % 251) as u8;
            }
        }
        data
    }

    /// A usual folder and one in `VEYVEYTOOL_TEST_CLONES`, which has to be on a
    /// filesystem that shares data.
    fn disks() -> Vec<(tempfile::TempDir, bool)> {
        let clones = std::env::var_os("VEYVEYTOOL_TEST_CLONES");
        let clones = clones.filter(|path| !path.is_empty());
        let clones = clones.map(|path| (tempfile::tempdir_in(path).unwrap(), true));
        let usual = (tempfile::tempdir().unwrap(), false);
        [usual].into_iter().chain(clones).collect()
    }

    /// How much of the disk a file takes, where that can be told.
    #[cfg(unix)]
    fn taken(path: &Path) -> u64 {
        use std::os::unix::fs::MetadataExt;
        path.metadata().unwrap().blocks() * 512
    }

    #[cfg(windows)]
    fn taken(path: &Path) -> u64 {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetCompressedFileSizeW;
        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut high = 0;
        // SAFETY: the path ends with a zero.
        let low = unsafe { GetCompressedFileSizeW(path.as_ptr(), &raw mut high) };
        u64::from(high) << 32 | u64::from(low)
    }

    #[test]
    fn a_copy_and_its_original_never_change_each_other() {
        for (from, from_clones) in disks() {
            for (to, to_clones) in disks() {
                let (a, b) = (from.path().join("a"), to.path().join("ß ' b"));
                for data in [
                    Vec::new(),
                    vec![0; 5],
                    vec![0; 300_000],
                    b"small".to_vec(),
                    save(700_001),
                    [vec![0; 64 * BLOCK], vec![1]].concat(),
                    [save(64 * BLOCK), vec![0; 70_000]].concat(),
                ] {
                    fs::write(&a, &data).unwrap();
                    let is_shared = copy(&a, &b).unwrap();
                    assert!(fs::read(&b).unwrap() == data);
                    if from_clones && to_clones && data.len() > BLOCK {
                        assert!(is_shared && is_free(&a, to.path()));
                    }
                    println!(
                        "{} to {}: {} of {} bytes, shared: {is_shared}",
                        from.path().display(),
                        to.path().display(),
                        taken(&b),
                        data.len(),
                    );
                    // In place, as another program may.
                    let write = |path: &Path, text: &[u8]| {
                        let mut file = File::options().write(true).open(path).unwrap();
                        file.write_all(text).unwrap();
                    };
                    write(&a, b"other");
                    assert!(fs::read(&b).unwrap() == data);
                    fs::write(&a, &data).unwrap();
                    write(&b, b"mine");
                    assert!(fs::read(&a).unwrap() == data);
                    fs::remove_file(&b).unwrap();
                    assert!(fs::read(&a).unwrap() == data);
                }
            }
        }
    }

    #[test]
    fn zeros_take_no_space() {
        for (dir, _) in disks() {
            let (a, b) = (dir.path().join("a"), dir.path().join("b"));
            // Larger than the pieces it's read in, and than NTFS compresses at
            // once.
            fs::write(
                &a,
                [vec![7; 1000], vec![0; 4 << 20], vec![7; 1000]].concat(),
            )
            .unwrap();
            copy_data(&mut File::open(&a).unwrap(), &mut {
                let target = File::create_new(&b).unwrap();
                compress(&target);
                target
            })
            .unwrap();
            assert!(fs::read(&a).unwrap() == fs::read(&b).unwrap());
            let taken = taken(&b);
            // ReFS can't skip any, but shares them instead.
            assert!(
                taken < 1 << 20 || is_free(&a, dir.path()),
                "takes {taken} bytes"
            );
        }
    }

    #[test]
    fn nothing_is_replaced_or_left_behind() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        fs::write(&a, "mine").unwrap();
        fs::write(&b, "yours").unwrap();
        let error = copy(&a, &b).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&b).unwrap(), "yours");
        assert!(copy(&dir.path().join("gone"), &dir.path().join("c")).is_err());
        assert!(copy(dir.path(), &dir.path().join("c")).is_err());
        let _ = is_free(&a, &dir.path().join("not/there/yet"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn there_is_space_somewhere() {
        let dir = tempfile::tempdir().unwrap();
        assert!(free_space(&dir.path().join("not/there/yet")).unwrap() > 0);
    }
}
