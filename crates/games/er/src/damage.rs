//! Every hit the game works out, read from a hook in its damage code.
//!
//! The hook replaces one instruction near the end of the function every hit
//! goes through, where the damage is final. Its code and the hits it copies sit
//! in the unused ends of the exe's sections, which nothing in the game refers
//! to. Hits are numbered, so a reader that is too slow knows how many it missed.
use {
    crate::{offsets::module_offsets::BasePointer, resources::ASM},
    anyhow::ensure,
    std::{
        fs::{File, TryLockError},
        sync::{Mutex, PoisonError},
        time::{Duration, Instant},
    },
    veyveytool_memory::{
        address::POINTER,
        asm::AsmFunction,
        attached::{self, version},
        game_version::EldenRingVersion::{self, Version2_7_2},
        slice_ops::read_from_slice,
        sys::{self, Access, Swap, read, read_bytes, sys_error::SysResult, write_bytes},
    },
};

/// `mov r14, [rsp+0x50]` in the function at `+0x444bd0`.
const SITE: u64 = 0x444d1f;
/// How long to wait until another veyveytool has changed the hook.
const ALONE_WITHIN: Duration = Duration::from_secs(2);
const ORIGINAL: [u8; 5] = [0x4c, 0x8b, 0x74, 0x24, 0x50];
/// The end of `.text`.
const CODE: u64 = 0x29a7400;
/// The end of `.data`: how many hits have been given a slot.
const COUNT: u64 = 0x4869c00;
/// The ends of `.tls` and `.idata`, the sections with room that the exe itself
/// declares writable.
const PAGES: [u64; 2] = [0x4b1e200, 0x4c15200];
const PAGE_SLOTS: u64 = 4;
const SLOTS: u64 = PAGE_SLOTS * PAGES.len() as u64;
const SLOT: u64 = 0x380;
/// Where a slot holds the game's own record of the hit.
const RECORD_AT: usize = 0x80;
pub const RECORD_SIZE: usize = 0x270;
const HIT_SIZE: usize = RECORD_AT + RECORD_SIZE;
const _: () = assert!(HIT_SIZE as u64 <= SLOT);

/// A character in a hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Party {
    pub address: u64,
    pub handle: u64,
    pub npc_param: u32,
}

#[derive(Clone, Debug)]
pub struct Hit {
    /// Hits since the hook was installed, counted from 0.
    pub number: u64,
    /// When the frame it happened in began, in the game's 10 MHz clock.
    pub frame_began: u64,
    pub victim: Party,
    /// After the hit.
    pub victim_hp: i32,
    /// `None` when no character did it, such as for a hazard.
    pub attacker: Option<Party>,
    /// Where the damage function was called from, relative to the exe.
    pub caller: u32,
    /// Two switches that the damage function keeps beside the record, in the
    /// lowest two bytes. What they mean isn't known.
    pub switches: u32,
    /// The game's whole record of the hit.
    pub record: Box<[u8; RECORD_SIZE]>,
}

impl Hit {
    fn field<T: bytemuck::AnyBitPattern>(&self, at: usize) -> T {
        bytemuck::pod_read_unaligned(&self.record[at..at + size_of::<T>()])
    }
    /// In the enemies' or the player's attack parameters, see `player_table`.
    pub fn attack(&self) -> u32 {
        self.field(0x40)
    }
    pub fn player_table(&self) -> bool {
        self.field::<u32>(0x44) == 1
    }
    /// What the hit does, even when No Death keeps the HP from dropping.
    pub fn damage(&self) -> i32 {
        self.field(0x228)
    }
    pub fn stamina_damage(&self) -> i32 {
        self.field(0x22c)
    }
    /// How strongly the victim reacts.
    pub fn damage_level(&self) -> u8 {
        self.field(0x24)
    }
    /// Whether it landed. Attacks without damage, such as the push of a leaping
    /// boss's body, are worked out as well but don't land.
    pub fn landed(&self) -> bool {
        self.field::<u8>(0x25d) != 0
    }

    fn parse(slot: &[u8; HIT_SIZE], base: u64) -> SysResult<Self> {
        let party = |at: u64, param: u64| -> SysResult<Party> {
            Ok(Party {
                address: read_from_slice(slot, at)?,
                handle: read_from_slice(slot, at + 8)?,
                npc_param: read_from_slice(slot, param)?,
            })
        };
        let attacker = party(0x28, 0x38)?;
        let mut record = Box::new([0; RECORD_SIZE]);
        record.copy_from_slice(&slot[RECORD_AT..]);
        Ok(Self {
            number: read_from_slice::<u64>(slot, 0)?.wrapping_sub(1),
            frame_began: read_from_slice(slot, 0x8)?,
            victim: party(0x10, 0x20)?,
            victim_hp: read_from_slice(slot, 0x24)?,
            attacker: (attacker.address != 0).then_some(attacker),
            caller: read_from_slice::<u64>(slot, 0x40)?.wrapping_sub(base) as u32,
            switches: u32::from(read_from_slice::<u16>(slot, 0x3c)?),
            record,
        })
    }
}

fn at(rva: u64) -> u64 {
    attached::module_base() + rva
}

/// The hook's code for the attached game.
fn code() -> anyhow::Result<Vec<u8>> {
    let mut fun: AsmFunction = ASM.get_function("damage_hook");
    fun.patch::<POINTER>("count_loc", at(COUNT));
    fun.patch::<POINTER>("first_page", at(PAGES[0]));
    fun.patch::<POINTER>("second_page", at(PAGES[1]));
    fun.patch::<POINTER>("flipper_loc", BasePointer::CsFlipperImp);
    fun.patch_rel32("hook_loc", at(CODE), at(SITE) + ORIGINAL.len() as u64, 4)?;
    Ok(fun.bytes)
}

fn jump() -> [u8; 5] {
    let distance = (CODE - (SITE + 5)) as u32;
    let mut bytes = [0xe9; 5];
    bytes[1..].copy_from_slice(&distance.to_le_bytes());
    bytes
}

/// Whether hits can be read in this version of the game.
pub fn supported() -> bool {
    version::<EldenRingVersion>() == Some(Version2_7_2)
}

/// Replaces the instruction at the site. It is one instruction before and after,
/// so no thread can be in the middle of it.
fn swap(from: [u8; 5], to: [u8; 5]) -> SysResult {
    sys::swap_code(&[Swap {
        at: at(SITE),
        from: &from,
        to: &to,
    }])
}

/// Installs the hook, or takes over one that an earlier veyveytool left.
/// Changes nothing unless the code and every place it uses are as expected.
/// Returns the number of the next hit.
fn install() -> anyhow::Result<u64> {
    crate::mem::ensure_game()?;
    ensure!(supported(), "Hits can only be read in Elden Ring 2.7.2");
    let code = code()?;
    let room = [
        (CODE, code.len(), Access::Execute),
        (COUNT, 8, Access::Write),
        (PAGES[0], (PAGE_SLOTS * SLOT) as usize, Access::Write),
        (PAGES[1], (PAGE_SLOTS * SLOT) as usize, Access::Write),
    ];
    for (rva, len, access) in room {
        ensure!(
            sys::allows(at(rva), len, access)?,
            "The game's memory at +{rva:#x} isn't set up as expected"
        );
    }
    let site = read::<[u8; 5]>(at(SITE))?;
    let mut found = vec![0; code.len()];
    read_bytes(at(CODE), &mut found)?;
    if found == code {
        // A thread may still be in it, so it stays as it is.
        ensure!(
            site == jump() || site == ORIGINAL,
            "Something else changed the game's damage code"
        );
    } else {
        ensure!(
            site == ORIGINAL,
            "The game's damage code isn't the expected one. Restart the game if another \
             version of veyveytool was attached to it"
        );
        for (rva, len, _) in room {
            let mut bytes = vec![0; len];
            read_bytes(at(rva), &mut bytes)?;
            ensure!(
                bytes.iter().all(|&byte| byte == 0),
                "The game's memory at +{rva:#x} is in use. Restart the game"
            );
        }
        write_bytes(at(CODE), &code)?;
        let mut written = vec![0; code.len()];
        read_bytes(at(CODE), &mut written)?;
        ensure!(written == code, "The hook's code didn't arrive whole");
    }
    let next = read::<u64>(at(COUNT))?;
    if site != jump() {
        swap(ORIGINAL, jump())?;
    }
    Ok(next)
}

/// Puts the game's own instruction back. The hook's code stays, unused, until
/// the game closes, because a thread may still be in it.
fn remove() -> anyhow::Result<()> {
    if installed()? {
        swap(jump(), ORIGINAL)?;
    }
    Ok(())
}

/// Keeps every other veyveytool from changing the hook as long as it is there. One
/// that can't be kept out is no reason not to read hits: [`swap`] looks at the code
/// again.
fn alone() -> Option<File> {
    // Tests have a game of their own and leave the folder of the player alone.
    if cfg!(test) {
        return None;
    }
    let folder = veyveytool_memory::appdata::app_data_dir().ok()?;
    let file = File::create(folder.join("damage.lock")).ok()?;
    let start = Instant::now();
    while let Err(TryLockError::WouldBlock) = file.try_lock() {
        // The other one can be suspended.
        if start.elapsed() > ALONE_WITHIN {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Some(file)
}

/// Whether the hook is in the game's code.
fn installed() -> SysResult<bool> {
    Ok(read::<[u8; 5]>(at(SITE))? == jump())
}

/// How many readers the attached game has, with the attachment they belong to.
static READERS: Mutex<(u64, usize)> = Mutex::new((0, 0));

/// Reads hits in order. The hook stays in the game while there is a reader.
///
/// Don't use it inside [`veyveytool_memory::frame::scope`], whose cached pages
/// would hide that a slot changed while it was read.
pub struct Reader {
    next: u64,
    attachment: u64,
}

impl Drop for Reader {
    fn drop(&mut self) {
        let mut readers = READERS.lock().unwrap_or_else(PoisonError::into_inner);
        // Readers of an earlier attachment have nothing to take out any more.
        if readers.0 != self.attachment || attached::generation() != self.attachment {
            return;
        }
        readers.1 -= 1;
        if readers.1 > 0 {
            return;
        }
        let _alone = alone();
        if let Err(error) = remove() {
            // It does no harm there, and the next reader takes it over.
            let _ = veyveytool_memory::appdata::log_error(&error);
        }
    }
}

#[derive(Debug, Default)]
pub struct Batch {
    pub hits: Vec<Hit>,
    /// Hits that were overwritten before they could be read.
    pub lost: u64,
}

impl Reader {
    /// Whether hits still arrive. Another veyveytool that read hits as well
    /// takes the hook out when it is done, since it can't know of this one.
    pub fn is_connected(&self) -> SysResult<bool> {
        installed()
    }

    /// Starts with the next hit.
    pub fn open() -> anyhow::Result<Self> {
        let mut readers = READERS.lock().unwrap_or_else(PoisonError::into_inner);
        let attachment = attached::generation();
        if readers.0 != attachment {
            *readers = (attachment, 0);
        }
        let _alone = alone();
        let next = install()?;
        readers.1 += 1;
        Ok(Self { next, attachment })
    }

    /// The hits since the last call.
    pub fn take(&mut self) -> SysResult<Batch> {
        let mut batch = Batch::default();
        match self.take_into(&mut batch) {
            // Those that were read already aren't read again.
            Err(error) if batch.hits.is_empty() && batch.lost == 0 => Err(error),
            _ => Ok(batch),
        }
    }

    fn take_into(&mut self, batch: &mut Batch) -> SysResult<()> {
        let count = read::<u64>(at(COUNT))?;
        while self.next < count {
            let oldest = count.saturating_sub(SLOTS);
            if self.next < oldest {
                batch.lost += oldest - self.next;
                self.next = oldest;
            }
            let slot = at(PAGES[(self.next / PAGE_SLOTS) as usize % PAGES.len()])
                + self.next % PAGE_SLOTS * SLOT;
            let mut bytes = [0; HIT_SIZE];
            read_bytes(slot, &mut bytes)?;
            let number = read_from_slice::<u64>(&bytes, 0)?;
            if number <= self.next {
                // Still being written.
                break;
            }
            // The number is cleared before the rest of a slot changes, so
            // reading it again also covers the copy above.
            let again = read::<u64>(slot)?;
            if number == self.next + 1 && again == number {
                batch
                    .hits
                    .push(Hit::parse(&bytes, attached::module_base())?);
            } else {
                batch.lost += 1;
            }
            self.next += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;
    use veyveytool_memory::{
        game_version::GameVersion,
        testing::{FakeGame, reattach},
    };

    const BASE: u64 = 0x1_4000_0000;

    /// The count of readers belongs to the whole process, so the tests take
    /// turns.
    fn turn() -> MutexGuard<'static, ()> {
        static TURN: Mutex<()> = Mutex::new(());
        TURN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn game() -> FakeGame {
        let mut game = FakeGame::new(GameVersion::EldenRing(Version2_7_2));
        for page in [SITE, CODE, COUNT, PAGES[0], PAGES[1]] {
            game.write(BASE + page, &[0]);
        }
        game.write(BASE + SITE, &ORIGINAL);
        game
    }

    /// What the hook's code leaves behind for one hit.
    fn hit(number: u64, attack: u32) {
        let slot = BASE + PAGES[(number / 4 % 2) as usize] + number % 4 * 0x380;
        let mut bytes = [0u8; HIT_SIZE];
        bytes[..8].copy_from_slice(&(number + 1).to_le_bytes());
        bytes[0x3c] = 1;
        bytes[0x40..0x48].copy_from_slice(&(BASE + 0x445848).to_le_bytes());
        bytes[RECORD_AT + 0x40..RECORD_AT + 0x44].copy_from_slice(&attack.to_le_bytes());
        write_bytes(slot, &bytes).unwrap();
        write_bytes(BASE + COUNT, &(number + 1).to_le_bytes()).unwrap();
    }

    fn attacks(batch: &Batch) -> Vec<u32> {
        batch.hits.iter().map(Hit::attack).collect()
    }

    #[test]
    fn hits_arrive_in_order_and_overwritten_ones_are_counted() {
        let _turn = turn();
        game().run(|| {
            let mut reader = Reader::open().unwrap();
            for number in 0..8 {
                hit(number, 100 + number as u32);
            }
            let batch = reader.take().unwrap();
            assert_eq!(attacks(&batch), (100..108).collect::<Vec<_>>());
            assert_eq!(batch.lost, 0);
            let first = &batch.hits[0];
            assert_eq!((first.caller, first.switches), (0x445848, 1));
            // Three more than there is room for.
            for number in 8..19 {
                hit(number, 100 + number as u32);
            }
            let batch = reader.take().unwrap();
            assert_eq!(batch.lost, 3);
            assert_eq!(attacks(&batch), (111..119).collect::<Vec<_>>());
            assert!(reader.take().unwrap().hits.is_empty());
        });
    }

    #[test]
    fn a_hit_that_is_still_written_waits() {
        let _turn = turn();
        game().run(|| {
            let mut reader = Reader::open().unwrap();
            hit(0, 1);
            // The second one has its number, but its slot isn't done.
            write_bytes(BASE + COUNT, &2u64.to_le_bytes()).unwrap();
            assert_eq!(attacks(&reader.take().unwrap()), [1]);
            hit(1, 2);
            assert_eq!(attacks(&reader.take().unwrap()), [2]);
        });
    }

    #[test]
    fn the_last_reader_takes_the_hook_out() {
        let _turn = turn();
        game().run(|| {
            let (first, second) = (Reader::open().unwrap(), Reader::open().unwrap());
            drop(first);
            assert!(second.is_connected().unwrap());
            drop(second);
            assert_eq!(read::<[u8; 5]>(BASE + SITE).unwrap(), ORIGINAL);
        });
    }

    #[test]
    fn a_hook_left_by_a_crash_is_taken_over() {
        let _turn = turn();
        game().run(|| {
            std::mem::forget(Reader::open().unwrap());
            hit(0, 1);
            reattach();
            let mut reader = Reader::open().unwrap();
            hit(1, 2);
            // Not the hit from before.
            assert_eq!(attacks(&reader.take().unwrap()), [2]);
            drop(reader);
            assert!(!installed().unwrap());
        });
    }

    #[test]
    fn unexpected_memory_is_left_alone() {
        let _turn = turn();
        let mut changed_code = game();
        changed_code.write(BASE + SITE, &[0x90]);
        let mut used_space = game();
        used_space.write(BASE + PAGES[1] + 0x500, &[1]);
        for game in [changed_code, used_space] {
            let before = game.bytes(BASE + SITE, 5);
            let (result, after) = game.run(|| Reader::open().is_err());
            assert!(result);
            assert_eq!(after.bytes(BASE + SITE, 5), before);
            assert_eq!(after.bytes(BASE + CODE, 5), Some(vec![0; 5]));
        }
    }
}
