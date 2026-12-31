//! Elden Ring puts a copy of the raw `regulation.bin` into its save file, where
//! there's room for one of its own size. With a bigger one it can't save at all.
//! The copy is only there for playing online, so the game's manager is made to
//! forget it as soon as the params are read from it, like me3 does.

use crate::{dl_vfs, state};
use std::fs::File;
use std::io::Read;
use std::time::Duration;

/// Room in the save file, after its checksum.
const ROOM: u64 = 0x24_0000;
const MANAGER: &[u8] = b".?AVCSRegulationManagerImp@CS@@\0";
/// The first and the end pointer of the list of params in the manager.
const PARAMS: [usize; 2] = [0x18, 0x20];
const STEP: Duration = Duration::from_millis(250);
/// How often the list has to be the same before it's complete.
const STEADY: usize = 6;
const TRIES: usize = 600;

/// Waits for the params in the background, if a mod's regulation is too big.
pub fn watch() {
    let Some(mod_file) = state::get().and_then(|host| host.vfs.resolve_disk("regulation.bin"))
    else {
        return;
    };
    let path = mod_file.display.clone();
    let size = std::fs::metadata(&path).map_or(0, |file| file.len());
    if size <= ROOM {
        return;
    }
    state::log_line(&format!("[save] the regulation is too big: {size} bytes"));
    std::thread::spawn(move || {
        let mut start = [0; 16];
        let read = File::open(&path).and_then(|mut file| file.read_exact(&mut start));
        let is_done = read.is_ok() && forget(size as usize, &start);
        state::log_line(if is_done {
            "[save] left the regulation out of the save file"
        } else {
            "[save] could not leave the regulation out of the save file"
        });
    });
}

fn forget(size: usize, start: &[u8; 16]) -> bool {
    let (mut manager, mut last, mut steady) = (None, [0; 2], 0);
    for _ in 0..TRIES {
        std::thread::sleep(STEP);
        // SAFETY: only reads the sections of the loaded game.
        manager = manager.or_else(|| unsafe { dl_vfs::find_object(MANAGER) });
        let Some((_, object)) = manager else {
            continue;
        };
        let params = PARAMS.map(|at| read_word(object + at).unwrap_or(0));
        steady = if params == last { steady + 1 } else { 0 };
        last = params;
        if params[0] == params[1] || steady < STEADY {
            continue;
        }
        if let Some(raw) = raw_copy(object, size, start) {
            // SAFETY: `raw` and the length behind it are writable words of the
            // manager. The bytes stay where they are, as only the game's own
            // allocator could free them.
            unsafe {
                (raw as *mut usize).write_volatile(0);
                ((raw + 8) as *mut usize).write_volatile(0);
            }
            return true;
        }
    }
    false
}

/// Where in the manager the raw file is: a pointer to its bytes, then its size.
fn raw_copy(object: usize, size: usize, start: &[u8; 16]) -> Option<usize> {
    (object + 8..object + 0x100).step_by(8).find(|&at| {
        read_word(at + 8) == Some(size)
            && read_word(at).is_some_and(|bytes| {
                dl_vfs::is_writable_ptr(bytes)
                    // SAFETY: the page is there, and the start of the file is smaller.
                    && unsafe { (bytes as *const [u8; 16]).read_unaligned() } == *start
            })
    })
}

fn read_word(at: usize) -> Option<usize> {
    // SAFETY: the page is there and the address is aligned.
    (at.is_multiple_of(8) && dl_vfs::is_writable_ptr(at))
        .then(|| unsafe { (at as *const usize).read_volatile() })
}
