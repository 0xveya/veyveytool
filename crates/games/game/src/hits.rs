//! Counting the player's hits inside the game.
//!
//! The approach and the code it puts into the games come from AutoHitCounter:
//! small routines at the places where a game deals damage, lets the player
//! die, applies status effects and grabs them. They decide whether it was a
//! hit and count it in a block of memory of our own, which is only read from
//! outside.
use {
    anyhow::{Context, Result, bail, ensure},
    std::{
        collections::HashMap,
        fmt::Debug,
        sync::{Mutex, PoisonError},
    },
    veyveytool_memory::{
        address::Pointer,
        asm::{AsmFolder, LinkError},
        attached,
        game_version::Version,
        sys::{self, Swap, sys_error::SysResult},
    },
};

/// What a hook's place in the game holds without the hook.
pub enum Original {
    /// One of these. Compilers write some instructions in two ways.
    Code(&'static [&'static [u8]]),
    /// These bytes, then the distance to an address from the table.
    Near(&'static [u8], &'static str),
}

pub struct Hook {
    /// The routine, and the row of the table with its place.
    pub name: &'static str,
    pub original: Original,
}

/// How hits are counted in one game.
pub struct HitCounter {
    pub asm: fn() -> &'static AsmFolder,
    /// Routines the hooks call.
    pub helpers: &'static [&'static str],
    pub hooks: fn() -> &'static [Hook],
    /// What the routines remember between each other, 8 bytes each.
    pub flags: &'static [&'static str],
    /// The flags to put back when the player leaves the world.
    pub passing: &'static [&'static str],
    /// A tab-separated table: `name`, `kind` (`address` in the module or a
    /// plain `value`), then a column for every supported version.
    pub table: &'static str,
    pub version: fn() -> Option<String>,
    /// Eight unused bytes in the game that outlive this app.
    pub slot: fn() -> Result<Pointer>,
    pub allocate: fn(u32, Pointer) -> Result<u64>,
}

/// The attached game's version as the tables name it.
pub fn version<V: Version + Debug>() -> Option<String> {
    attached::version::<V>().map(|version| format!("{version:?}"))
}

/// What the routines have counted since they were put in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub hits: u32,
    /// New games started.
    pub runs: u32,
    /// Ticks of an effect that drains health without hitting.
    pub drains: u32,
}

const MAGIC: u64 = u64::from_le_bytes(*b"VEYHITS1");
const BLOCK: u32 = 0x3000;
const COUNTS: u64 = 0x10;
const FLAGS: u64 = 0x20;
/// Every hook's place and what was there: address, length, bytes.
const PLACES: u64 = 0x100;
const PLACE: u64 = 0x20;
const CODE: u64 = 0x400;
/// The longest original code a place can remember.
const LONGEST: usize = 0x16;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    name: &'static str,
    site: u64,
    original: Vec<u8>,
    jump: Vec<u8>,
}

/// The routines as they are in the attached game.
#[derive(Clone, Debug)]
struct Installed {
    owner: u64,
    block: u64,
    places: Vec<Place>,
}

/// One for every attachment, newest last. Only the current one counts.
static INSTALLED: Mutex<Vec<Installed>> = Mutex::new(Vec::new());

struct Table {
    addresses: HashMap<&'static str, u64>,
}

impl Table {
    fn new(text: &'static str, version: &str) -> Option<Self> {
        let mut lines = text.lines();
        let column = lines
            .next()?
            .split('\t')
            .skip(2)
            .position(|name| name == version)?;
        let mut addresses = HashMap::new();
        for line in lines {
            let mut cells = line.split('\t');
            let (name, kind) = (cells.next()?, cells.next()?);
            let value = cells.nth(column)?.strip_prefix("0x")?;
            let value = u64::from_str_radix(value, 16).ok()?;
            let base = match kind {
                "address" => attached::module_base(),
                _ => 0,
            };
            addresses.insert(name, base + value);
        }
        Some(Self { addresses })
    }

    fn get(&self, name: &'static str) -> Result<u64> {
        let found = self.addresses.get(name).copied();
        found.with_context(|| format!("No address for {name}"))
    }
}

fn near(from: u64, to: u64) -> Result<[u8; 4]> {
    let distance = to.wrapping_sub(from + 4);
    if attached::is_32() {
        return Ok((distance as u32).to_le_bytes());
    }
    let distance = i32::try_from(distance as i64).context("The code is too far away")?;
    Ok(distance.to_le_bytes())
}

impl HitCounter {
    /// Whether hits can be counted in the attached version.
    pub fn is_supported(&self) -> bool {
        self.versions()
            .any(|version| Some(version) == (self.version)().as_deref())
    }

    /// The versions hits can be counted in, as the tables name them.
    pub fn versions(&self) -> impl Iterator<Item = &'static str> {
        let header = self.table.lines().next().unwrap_or_default();
        header.split('\t').skip(2)
    }

    fn table(&self) -> Result<Table> {
        let version = (self.version)().context("The game's version isn't known")?;
        Table::new(self.table, &version)
            .context("Hits can't be counted automatically in this version of the game")
    }

    /// Whether the routines are in the game, as far as this app knows.
    pub fn is_installed(&self) -> bool {
        installed().is_some()
    }

    /// Puts the routines into the game, or finds the ones an earlier start of
    /// the app left there. Either all of them go in or none.
    pub fn install(&self) -> Result<()> {
        if installed().is_some() {
            return self.keep().map(|_| ());
        }
        let owner = attached::generation();
        let table = self.table()?;
        let slot = (self.slot)()?;
        let old = Old::read(slot)?;
        let mut places = Vec::new();
        for hook in (self.hooks)() {
            places.push(find_place(hook, &table, &old)?);
        }
        let block = if let Some(block) = self.adopt(&old, &table, &mut places) {
            self.forget_passing(block)?;
            block
        } else {
            let block = match old.unused() {
                Some(block) => block,
                None => {
                    // Before the slot points to another block, which is the
                    // only way to find these jumps again.
                    old.take_out()?;
                    let block = (self.allocate)(BLOCK, slot)?;
                    // Found again from here on, whatever goes wrong next.
                    sys::write_bytes(block, &[0; CODE as usize])?;
                    sys::write(block, MAGIC)?;
                    block
                }
            };
            let code = self.build(block, &table, &mut places)?;
            sys::write_bytes(block + PLACES, &remember(&places))?;
            sys::write_bytes(block + CODE, &code)?;
            sys::write(block + 8, hash(&code))?;
            block
        };
        let new = Installed {
            owner,
            block,
            places,
        };
        // Known before anything is changed, so that whatever went in can be
        // taken out again.
        {
            let mut all = lock();
            let old = all.len().saturating_sub(16);
            all.drain(..old);
            all.push(new.clone());
        }
        if let Err(error) = new.jump() {
            // What can't be taken out now is still known, and `keep` and
            // `remove` go on with it.
            if new.take_out().is_ok() {
                new.forget();
            }
            return Err(error);
        }
        ensure!(owner == attached::generation(), "The game was closed");
        Ok(())
    }

    /// The block an earlier start left, if its code is what this one would
    /// write.
    fn adopt(&self, old: &Old, table: &Table, places: &mut [Place]) -> Option<u64> {
        let block = old.block?;
        let code = self.build(block, table, places).ok()?;
        let same = sys::read::<u64>(block + 8).ok()? == hash(&code);
        let mut there = vec![0; code.len()];
        sys::read_bytes(block + CODE, &mut there).ok()?;
        (same && there == code).then_some(block)
    }

    /// The routines linked for `block`, and the jumps to them.
    fn build(&self, block: u64, table: &Table, places: &mut [Place]) -> Result<Vec<u8>> {
        let folder = (self.asm)();
        let mut addresses = HashMap::new();
        let mut end = block + CODE;
        for &name in self
            .helpers
            .iter()
            .chain(places.iter().map(|place| &place.name))
        {
            addresses.insert(name, end);
            let size = folder.template(name).bytes.len() as u64;
            end = (end + size).next_multiple_of(16);
        }
        ensure!(end <= block + u64::from(BLOCK), "The routines don't fit");
        let mut code = vec![0xcc; (end - block - CODE) as usize];
        let mut put = |name: &'static str, place: Option<&Place>| -> Result<()> {
            let address = addresses[name];
            let original = place.map_or(&[][..], |place| &place.original);
            let linked = folder.template(name).link(address, |symbol| {
                if let Some(at) = self.flags.iter().position(|flag| *flag == symbol) {
                    return Some(block + FLAGS + at as u64 * 8);
                }
                match symbol {
                    "hits" => Some(block + COUNTS),
                    "runs" => Some(block + COUNTS + 4),
                    "drains" => Some(block + COUNTS + 8),
                    "resume" => place.map(|place| place.site + original.len() as u64),
                    "original" => original
                        .first_chunk()
                        .map(|start| u32::from_le_bytes(*start).into()),
                    _ if self.helpers.contains(&symbol) => addresses.get(symbol).copied(),
                    _ => table.addresses.get(symbol).copied(),
                }
            });
            let mut linked = linked.map_err(|error: LinkError| {
                anyhow::anyhow!("The routine {name} can't be used: {error}")
            })?;
            // `original` stands for five bytes, but a place for a number has
            // only four.
            if let Some(at) = (folder.template(name).relocations.iter())
                .find(|relocation| relocation.symbol == "original")
            {
                linked[at.offset as usize + 4] = original[4];
            }
            let at = (address - block - CODE) as usize;
            code[at..at + linked.len()].copy_from_slice(&linked);
            Ok(())
        };
        for name in self.helpers {
            put(name, None)?;
        }
        for place in places.iter() {
            put(place.name, Some(place))?;
        }
        for place in places {
            let mut jump = vec![0x90; place.original.len()];
            jump[0] = 0xe9;
            jump[1..5].copy_from_slice(&near(place.site + 1, addresses[place.name])?);
            place.jump = jump;
        }
        Ok(code)
    }

    /// Puts back jumps the game itself has removed: some games restore their
    /// code. Returns whether any was gone.
    pub fn keep(&self) -> Result<bool> {
        let Some(installed) = installed() else {
            return Ok(false);
        };
        installed.jump()
    }

    /// Takes the routines out of the game's code again. Their block stays, as
    /// a thread may still return into it, and is used again the next time.
    pub fn remove(&self) -> Result<()> {
        let Some(installed) = installed() else {
            return Ok(());
        };
        installed.take_out()?;
        installed.forget();
        Ok(())
    }

    /// `None` while the routines aren't in the game.
    pub fn read(&self) -> Result<Option<Counts>> {
        let Some(installed) = installed() else {
            return Ok(None);
        };
        let [hits, runs, drains] = sys::read::<[u32; 3]>(installed.block + COUNTS)?;
        Ok(Some(Counts { hits, runs, drains }))
    }

    /// Forgets what a loading screen interrupted, like a grab that never
    /// ended.
    pub fn left_world(&self) -> Result<()> {
        let Some(installed) = installed() else {
            return Ok(());
        };
        self.forget_passing(installed.block)
    }

    fn forget_passing(&self, block: u64) -> Result<()> {
        for (at, flag) in self.flags.iter().enumerate() {
            if self.passing.contains(flag) {
                sys::write::<u64>(block + FLAGS + at as u64 * 8, 0)?;
            }
        }
        Ok(())
    }
}

fn lock() -> std::sync::MutexGuard<'static, Vec<Installed>> {
    INSTALLED.lock().unwrap_or_else(PoisonError::into_inner)
}

fn installed() -> Option<Installed> {
    let owner = attached::generation();
    (lock().iter())
        .find(|installed| installed.owner == owner)
        .cloned()
}

impl Installed {
    fn forget(&self) {
        lock().retain(|other| other.owner != self.owner);
    }

    /// Writes every jump that isn't there. Returns whether one was missing.
    fn jump(&self) -> Result<bool> {
        let mut missing = Vec::new();
        for place in &self.places {
            let now = read(place.site, place.original.len())?;
            if now == place.jump {
                continue;
            }
            if now != place.original {
                bail!("Another tool has changed the game's code at {}", place.name);
            }
            missing.push(place);
        }
        let swaps: Vec<_> = (missing.iter())
            .map(|place| Swap {
                at: place.site,
                from: &place.original,
                to: &place.jump,
            })
            .collect();
        sys::swap_code(&swaps)?;
        Ok(!missing.is_empty())
    }

    /// Puts back the game's code wherever our jump is.
    fn take_out(&self) -> Result<()> {
        let mut swaps = Vec::new();
        let mut foreign = None;
        for place in &self.places {
            let now = read(place.site, place.jump.len())?;
            if now == place.jump {
                swaps.push(Swap {
                    at: place.site,
                    from: &place.jump,
                    to: &place.original,
                });
            } else if now != place.original {
                foreign = Some(place.name);
            }
        }
        sys::swap_code(&swaps)?;
        match foreign {
            Some(name) => bail!("Another tool has changed the game's code at {name}"),
            None => Ok(()),
        }
    }
}

/// The block an earlier start of the app left in the game.
#[derive(Default)]
struct Old {
    block: Option<u64>,
    places: Vec<(u64, Vec<u8>)>,
}

impl Old {
    fn read(slot: Pointer) -> Result<Self> {
        let block = sys::read::<u64>(slot)?;
        if block == 0 || !sys::read::<u64>(block).is_ok_and(|magic| magic == MAGIC) {
            return Ok(Self::default());
        }
        let bytes = read(block + PLACES, (CODE - PLACES) as usize)?;
        let places = (bytes.as_chunks::<{ PLACE as usize }>().0.iter())
            .map_while(|place| {
                let site = u64::from_le_bytes(*place.first_chunk()?);
                let length = usize::from(place[8]);
                (site != 0 && length <= LONGEST).then(|| (site, place[9..9 + length].to_vec()))
            })
            .collect();
        Ok(Self {
            block: Some(block),
            places,
        })
    }

    /// The block if no code was ever finished in it, so nothing can run there.
    fn unused(&self) -> Option<u64> {
        self.block
            .filter(|block| sys::read::<u64>(*block + 8).is_ok_and(|hash| hash == 0))
    }

    /// Whether a jump at `site` goes into this block.
    fn owns(&self, site: u64, now: &[u8]) -> bool {
        let (Some(block), Some([0xe9, distance @ ..])) = (self.block, now.first_chunk::<5>())
        else {
            return false;
        };
        let distance = i32::from_le_bytes(*distance);
        let mut target = (site + 5).wrapping_add_signed(distance.into());
        if attached::is_32() {
            target &= u64::from(u32::MAX);
        }
        (block..block + u64::from(BLOCK)).contains(&target)
    }

    fn take_out(&self) -> Result<()> {
        let mut jumps = Vec::new();
        for (site, original) in &self.places {
            let now = read(*site, original.len())?;
            if self.owns(*site, &now) {
                jumps.push((*site, now, original));
            }
        }
        let swaps: Vec<_> = (jumps.iter())
            .map(|(at, from, to)| Swap { at: *at, from, to })
            .collect();
        Ok(sys::swap_code(&swaps)?)
    }
}

fn read(address: u64, length: usize) -> SysResult<Vec<u8>> {
    let mut bytes = vec![0; length];
    sys::read_bytes(address, &mut bytes)?;
    Ok(bytes)
}

/// Where a hook goes and what the game has there.
fn find_place(hook: &Hook, table: &Table, old: &Old) -> Result<Place> {
    let site = table.get(hook.name)?;
    let known: Vec<Vec<u8>> = match &hook.original {
        Original::Code(codes) => codes.iter().map(|code| code.to_vec()).collect(),
        Original::Near(start, target) => {
            let distance = near(site + start.len() as u64, table.get(target)?)?;
            vec![[start, &distance[..]].concat()]
        }
    };
    let longest = known.iter().map(Vec::len).max().unwrap_or_default();
    let now = read(site, longest)?;
    let original = if old.owns(site, &now) {
        let left = old.places.iter().find(|(place, _)| *place == site);
        left.map(|(_, original)| original.clone())
    } else {
        known.into_iter().find(|code| now.starts_with(code))
    };
    let name = hook.name;
    let original = original.with_context(|| {
        format!("Another tool has changed the game's code at {name}, or it's a different version")
    })?;
    ensure!(
        (5..=LONGEST).contains(&original.len()),
        "{name} is no place"
    );
    Ok(Place {
        name,
        site,
        original,
        jump: Vec::new(),
    })
}

fn remember(places: &[Place]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for place in places {
        bytes.extend(place.site.to_le_bytes());
        bytes.push(place.original.len() as u8);
        bytes.extend(&place.original);
        bytes.resize(bytes.len().next_multiple_of(PLACE as usize), 0);
    }
    bytes.resize((CODE - PLACES) as usize, 0);
    bytes
}

/// FNV-1a, to tell this version's routines from another's.
fn hash(code: &[u8]) -> u64 {
    code.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// Checks a game crate runs on its own table and routines.
pub mod check {
    use super::*;

    /// Goes through every version of the table: the routines link, fit, and
    /// jump back behind the place they came from, and nothing in the table or
    /// the list of flags is left over.
    pub fn all_versions(counter: &HitCounter, versions: &[&str]) {
        const BLOCK_AT: u64 = 0x1_3fff_0000;
        for version in versions {
            let table = Table::new(counter.table, version).expect(version);
            let mut places: Vec<_> = (counter.hooks)()
                .iter()
                .map(|hook| Place {
                    name: hook.name,
                    site: table.get(hook.name).unwrap(),
                    original: match &hook.original {
                        Original::Code(codes) => codes[0].to_vec(),
                        Original::Near(start, _) => [start, &[0; 4][..]].concat(),
                    },
                    jump: Vec::new(),
                })
                .collect();
            let block = if attached::is_32() { 0x10000 } else { BLOCK_AT };
            counter.build(block, &table, &mut places).expect(version);
            assert!(remember(&places).len() as u64 == CODE - PLACES, "{version}");
            let sites: std::collections::HashSet<_> =
                places.iter().map(|place| place.site).collect();
            assert_eq!(
                sites.len(),
                places.len(),
                "{version}: two hooks at one place"
            );
        }
        let folder = (counter.asm)();
        let used: std::collections::HashSet<_> = (folder.functions.iter())
            .flat_map(|function| function.relocations)
            .map(|relocation| relocation.symbol)
            .collect();
        let names: Vec<_> = (counter.hooks)().iter().map(|hook| hook.name).collect();
        let called = |name: &str| {
            ((counter.hooks)().iter())
                .any(|hook| matches!(&hook.original, Original::Near(_, target) if *target == name))
        };
        for hook in (counter.hooks)() {
            if let Original::Code(codes) = &hook.original {
                assert!(codes.iter().all(|code| (5..=LONGEST).contains(&code.len())));
            }
        }
        for flag in counter.flags {
            assert!(used.contains(flag), "nothing uses {flag}");
        }
        for flag in counter.passing {
            assert!(counter.flags.contains(flag), "{flag} is no flag");
        }
        for row in counter.table.lines().skip(1) {
            let name = row.split('\t').next().unwrap();
            assert!(
                used.contains(name) || names.contains(&name) || called(name),
                "nothing uses {name}"
            );
        }
        for function in folder.functions {
            let name = function.name;
            assert!(
                names.contains(&name) || counter.helpers.contains(&name),
                "nothing uses the routine {name}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        veyveytool_memory::{
            asm::{AsmTemplate, Relocation},
            game_version::{DarkSouls3Version, GameVersion},
            testing::{FakeGame, fail_writes, reattach},
        },
    };

    const BASE: u64 = 0x1_4000_0000;
    const SLOT: u64 = BASE + 0x9000;
    const BLOCK_AT: u64 = 0x1_3fff_0000;
    const HIT: u64 = BASE + 0x1000;
    const FALL: u64 = BASE + 0x1100;

    /// `inc [rip+hits]; jmp resume`
    const COUNT: AsmTemplate = AsmTemplate {
        name: "hit",
        bytes: &[0xff, 0x05, 0, 0, 0, 0, 0xe9, 0, 0, 0, 0],
        relocations: &[near("hits", 2, -4), near("resume", 7, -4)],
    };
    /// `mov byte ptr [rip+flag], 1; call helper; jmp resume`
    const FALLING: AsmTemplate = AsmTemplate {
        name: "fall",
        bytes: &[
            0xc6, 0x05, 0, 0, 0, 0, 1, 0xe8, 0, 0, 0, 0, 0xe9, 0, 0, 0, 0,
        ],
        relocations: &[
            near("flag", 2, -5),
            near("helper", 8, -4),
            near("resume", 13, -4),
        ],
    };
    const HELPER: AsmTemplate = AsmTemplate {
        name: "helper",
        bytes: &[0xc3],
        relocations: &[],
    };

    const fn near(symbol: &'static str, offset: u32, addend: i64) -> Relocation {
        Relocation {
            symbol,
            offset,
            size: 4,
            relative: true,
            addend,
        }
    }

    static ASM: AsmFolder = AsmFolder {
        functions: &[COUNT, FALLING, HELPER],
    };
    static HOOKS: &[Hook] = &[
        Hook {
            name: "hit",
            original: Original::Code(&[&[0x33, 0xd2, 0x90, 0x90, 0x90], &[0x31, 0xd2, 1, 2, 3]]),
        },
        Hook {
            name: "fall",
            original: Original::Near(&[0xe8], "function"),
        },
    ];
    static COUNTER: HitCounter = HitCounter {
        asm: || &ASM,
        helpers: &["helper"],
        hooks: || HOOKS,
        flags: &["flag"],
        passing: &["flag"],
        table: "name\tkind\tVersion1_15_1\tVersion1_15_2\n\
            hit\taddress\t0x5\t0x1000\nfall\taddress\t0x6\t0x1100\nfunction\taddress\t0x7\t0x2000",
        version: version::<DarkSouls3Version>,
        slot: || Ok(Pointer::new(SLOT, None)),
        allocate: |_, slot| {
            // Every call gives another place, as the game would.
            let last = sys::read::<u64>(SLOT + 8)?;
            let block = if last == 0 { BLOCK_AT } else { last - 0x1_0000 };
            sys::write(slot, block)?;
            sys::write(SLOT + 8, block)?;
            Ok(block)
        },
    };

    fn game(version: DarkSouls3Version) -> FakeGame {
        let mut game = FakeGame::new(GameVersion::DarkSouls3(version));
        let call = (0x2000i32 - 0x1105).to_le_bytes();
        game.write(HIT, &[0x31, 0xd2, 1, 2, 3])
            .write(FALL, &[&[0xe8][..], &call].concat())
            .put(SLOT, [0u64; 2])
            .write(BLOCK_AT, &[0; BLOCK as usize])
            .write(BLOCK_AT - 0x1_0000, &[0; BLOCK as usize]);
        game
    }

    fn target(site: u64) -> u64 {
        let jump = read(site, 5).unwrap();
        assert_eq!(jump[0], 0xe9);
        let distance = i32::from_le_bytes(jump[1..].try_into().unwrap());
        (site + 5).wrapping_add_signed(distance.into())
    }

    #[test]
    fn routines_go_in_count_and_come_out() {
        let before = game(DarkSouls3Version::Version1_15_2);
        let original = [before.bytes(HIT, 5), before.bytes(FALL, 5)];
        let (_, after) = before.run(|| {
            assert!(COUNTER.is_supported());
            assert_eq!(COUNTER.read().unwrap(), None);
            COUNTER.install().unwrap();
            assert_eq!(COUNTER.read().unwrap(), Some(Counts::default()));

            let code = read(target(HIT), COUNT.bytes.len()).unwrap();
            let rel = |at: usize| i32::from_le_bytes(code[at..at + 4].try_into().unwrap());
            let counted = (target(HIT) + 6).wrapping_add_signed(rel(2).into());
            assert_eq!(counted, BLOCK_AT + COUNTS);
            let back = (target(HIT) + 11).wrapping_add_signed(rel(7).into());
            assert_eq!(back, HIT + 5);

            sys::write(counted, 3u32).unwrap();
            assert_eq!(COUNTER.read().unwrap().unwrap().hits, 3);

            sys::write(BLOCK_AT + FLAGS, 1u64).unwrap();
            COUNTER.left_world().unwrap();
            assert_eq!(sys::read::<u64>(BLOCK_AT + FLAGS).unwrap(), 0);
            COUNTER.remove().unwrap();
            assert!(!COUNTER.is_installed());
        });
        assert_eq!([after.bytes(HIT, 5), after.bytes(FALL, 5)], original);
    }

    #[test]
    fn whatever_went_in_comes_out_after_a_failure() {
        for skip in 0.. {
            let before = game(DarkSouls3Version::Version1_15_2);
            let original = [before.bytes(HIT, 5), before.bytes(FALL, 5)];
            let (has_failed, after) = before.run(|| {
                fail_writes(skip, 1000);
                let out = COUNTER.install();
                fail_writes(0, 0);
                COUNTER.remove().unwrap();
                out.is_err()
            });
            let now = [after.bytes(HIT, 5), after.bytes(FALL, 5)];
            assert_eq!(now, original, "{skip}");
            if !has_failed {
                assert!(skip > 2);
                break;
            }
        }
    }

    #[test]
    fn a_block_is_used_again() {
        game(DarkSouls3Version::Version1_15_2).run(|| {
            for _ in 0..3 {
                COUNTER.install().unwrap();
                COUNTER.remove().unwrap();
            }
            assert_eq!(sys::read::<u64>(SLOT + 8).unwrap(), BLOCK_AT);
        });
    }

    #[test]
    fn a_block_that_was_never_finished_is_filled_later() {
        game(DarkSouls3Version::Version1_15_2).run(|| {
            sys::write(SLOT, BLOCK_AT).unwrap();
            sys::write(SLOT + 8, BLOCK_AT).unwrap();
            sys::write(BLOCK_AT, MAGIC).unwrap();
            COUNTER.install().unwrap();
            assert_eq!(sys::read::<u64>(SLOT).unwrap(), BLOCK_AT);
            assert_eq!(COUNTER.read().unwrap(), Some(Counts::default()));
        });
    }

    #[test]
    fn a_restored_place_gets_its_jump_again() {
        game(DarkSouls3Version::Version1_15_2).run(|| {
            COUNTER.install().unwrap();
            assert!(!COUNTER.keep().unwrap());
            sys::write_bytes(HIT, &[0x31, 0xd2, 1, 2, 3]).unwrap();
            assert!(COUNTER.keep().unwrap());
            target(HIT);
            // Someone else's code is left alone.
            sys::write_bytes(HIT, &[0xe9, 0, 0, 0, 0]).unwrap();
            assert!(COUNTER.keep().is_err());
            assert!(COUNTER.remove().is_err(), "it isn't out completely");
            assert_eq!(read(HIT, 5).unwrap(), [0xe9, 0, 0, 0, 0]);
        });
    }

    #[test]
    fn all_or_nothing() {
        let mut changed = game(DarkSouls3Version::Version1_15_2);
        changed.write(FALL, &[0xe9, 1, 2, 3, 4]);
        let (_, after) = changed.run(|| assert!(COUNTER.install().is_err()));
        assert_eq!(after.bytes(HIT, 5).unwrap(), [0x31, 0xd2, 1, 2, 3]);
    }

    #[test]
    fn a_new_start_of_the_app_finds_the_routines() {
        game(DarkSouls3Version::Version1_15_2).run(|| {
            COUNTER.install().unwrap();
            sys::write(BLOCK_AT + COUNTS, 7u32).unwrap();
            reattach();
            assert!(!COUNTER.is_installed());
            COUNTER.install().unwrap();
            assert_eq!(COUNTER.read().unwrap().unwrap().hits, 7);

            // Another version of the routines replaces them in a new block.
            sys::write(BLOCK_AT + 8, 1u64).unwrap();
            reattach();
            COUNTER.install().unwrap();
            assert_eq!(COUNTER.read().unwrap().unwrap().hits, 0);
            assert!(target(HIT) < BLOCK_AT);
            COUNTER.remove().unwrap();
            assert_eq!(read(HIT, 5).unwrap(), [0x31, 0xd2, 1, 2, 3]);
        });
    }

    #[test]
    fn other_versions_are_refused() {
        game(DarkSouls3Version::Version1_14_0).run(|| {
            assert!(!COUNTER.is_supported());
            assert!(COUNTER.install().is_err());
        });
    }

    #[test]
    fn tables_and_routines_are_checked() {
        game(DarkSouls3Version::Version1_15_2)
            .run(|| check::all_versions(&COUNTER, &["Version1_15_2"]));
    }
}
