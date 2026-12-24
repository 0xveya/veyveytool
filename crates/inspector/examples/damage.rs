//! Damages files of the installed games and reads them with every parser, to
//! find input that makes one panic, take gigabytes or run for minutes.
//!
//! Overflow checks have to be on, so not in release mode:
//! `cargo run -p veyveytool-inspector --example damage -- ROUNDS GAME_DIR...`
//!
//! Prints one line per kind of file, and what it takes to repeat a failure.
use rayon::prelude::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use veyveytool_formats::{bnd, dcx};
use veyveytool_unpacker::{GameFiles, KeySource, bhd5, crypto::RsaKey};
use veyveytool_viewport::glam::Mat4;

/// Files of each kind that are damaged, and how large they may be.
const SAMPLES: usize = 40;
const LARGEST_SAMPLE: usize = 400_000;
/// What reading one file may take.
const MEMORY: isize = 1 << 30;
const TIME: Duration = Duration::from_secs(4);

struct Measuring;

thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
    static DOING: RefCell<String> = const { RefCell::new(String::new()) };
}

fn grow(by: isize) {
    let live = LIVE.get() + by;
    LIVE.set(live);
    PEAK.set(PEAK.get().max(live));
}

// SAFETY: forwards to the system's allocator and only counts.
unsafe impl GlobalAlloc for Measuring {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grow(layout.size() as isize);
        // SAFETY: the caller upholds the same contract.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        grow(layout.size() as isize);
        // SAFETY: the caller upholds the same contract.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        grow(-(layout.size() as isize));
        // SAFETY: the caller upholds the same contract.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new: usize) -> *mut u8 {
        grow(new as isize - layout.size() as isize);
        // SAFETY: the caller upholds the same contract.
        unsafe { System.realloc(ptr, layout, new) }
    }
}

#[global_allocator]
static GLOBAL: Measuring = Measuring;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Kind {
    Dcx,
    Binder,
    Header(bhd5::Format),
    Textures,
    Dds,
    Script,
    Events,
    Lua,
    Havok,
    Model,
    Effect,
    Network,
    Clip,
    Params,
    Matbin,
}

struct Sample {
    kind: Kind,
    name: String,
    data: Vec<u8>,
    /// What else it takes to read it: a compendium or a network.
    with: Option<Vec<u8>>,
}

fn read(kind: Kind, data: &[u8], with: Option<&[u8]>) -> bool {
    match kind {
        Kind::Dcx => dcx::decompress(data).is_ok(),
        Kind::Binder => bnd::read(data).is_ok(),
        Kind::Header(format) => bhd5::parse(data, format).is_ok(),
        Kind::Textures => veyveytool_textures::tpf(data).is_ok(),
        Kind::Dds => veyveytool_textures::decode_dds("", data, 512).is_ok(),
        Kind::Script => match veyveytool_esd::parse(data) {
            Ok(script) => {
                std::hint::black_box(format!("{script:?}"));
                std::hint::black_box(veyveytool_esd::functions(&script, &|_| false));
                for condition in script
                    .groups
                    .values()
                    .flat_map(|group| group.values())
                    .flat_map(|state| &state.conditions)
                {
                    std::hint::black_box(veyveytool_esd::decompile(&condition.evaluator));
                }
                true
            }
            Err(_) => false,
        },
        Kind::Events => veyveytool_tae::parse(data).is_ok(),
        Kind::Lua => {
            let names = veyveytool_luadec::chunk::main_string_constants(data).is_ok();
            veyveytool_luadec::decompile_chunk(data).is_ok_and(|functions| {
                let text: usize = functions.iter().map(|f| f.source().len()).sum();
                text > 0 && names
            })
        }
        Kind::Havok => veyveytool_havok::parse(data, with).is_ok(),
        Kind::Model => {
            let whole = veyveytool_viewport::Flver::parse(data).is_ok();
            veyveytool_viewport::Flver::parse_geometry_only(data, true).is_ok() && whole
        }
        Kind::Effect => match veyveytool_fxr::read(data) {
            Ok(effect) => {
                let context = veyveytool_sfx::Context {
                    resolve: &|_| None,
                    transform: &|_| Mat4::IDENTITY,
                    stop: f32::INFINITY,
                    limit: 4000,
                };
                for age in [0.0, 0.3, 2.0] {
                    veyveytool_sfx::play(&effect, age, &context, 1, &mut Vec::new());
                }
                true
            }
            Err(_) => false,
        },
        Kind::Network => veyveytool_morpheme::network(data).is_ok(),
        Kind::Clip => {
            let network = with.and_then(|data| veyveytool_morpheme::network(data).ok());
            network.is_some_and(|network| veyveytool_morpheme::animation(data, &network).is_ok())
        }
        Kind::Params => {
            let read = veyveytool_params::Param::parse(data.to_vec());
            read.is_ok_and(|param| param.ids().iter().all(|id| param.row(*id).is_some()))
        }
        Kind::Matbin => veyveytool_textures::matbin_albedo(data).is_some(),
    }
}

/// `xorshift`, so a round can be repeated.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }
}

fn damage(data: &mut Vec<u8>, random: &mut Random) {
    if random.below(20) == 0 {
        data.truncate(random.below(data.len()));
        return;
    }
    for _ in 0..1 + random.below(3) {
        let wide = random.below(2) == 1;
        let size = if wide { 8 } else { 4 };
        if data.len() < size {
            return;
        }
        // Most of what says where other things are is at the start.
        let reach = match random.below(4) {
            0 => 0x80,
            1 => 0x800,
            2 => 0x8000,
            _ => data.len(),
        };
        let at = random.below(reach.min(data.len() - size + 1)) & !3;
        let mut old = [0; 8];
        old[..size].copy_from_slice(&data[at..at + size]);
        let old = u64::from_le_bytes(old);
        let len = data.len() as u64;
        let new = match random.below(14) {
            0 => 0,
            1 => u64::MAX,
            2 => (-(1 + random.below(128) as i64)) as u64,
            3 => i32::MAX as u64,
            4 => i32::MIN as u32 as u64,
            5 => i64::MAX as u64,
            6 => i64::MIN as u64,
            7 => old.wrapping_add(1 + random.below(16) as u64),
            8 => old.wrapping_sub(1 + random.below(16) as u64),
            9 => old.wrapping_mul(1 + random.below(1000) as u64),
            10 => len - random.below(64).min(data.len()) as u64,
            11 => random.below(100_000) as u64,
            // Two things that refer to the same third.
            12 => {
                let other = random.below(data.len() - size + 1) & !3;
                let mut value = [0; 8];
                value[..size].copy_from_slice(&data[other..other + size]);
                u64::from_le_bytes(value)
            }
            _ => random.next(),
        };
        data[at..at + size].copy_from_slice(&new.to_le_bytes()[..size]);
    }
}

fn kind_of(name: &str, data: &[u8]) -> Option<Kind> {
    let name = name.to_ascii_lowercase();
    let name = name.trim_end_matches(".dcx");
    Some(match () {
        () if data.starts_with(b"DCX\0") => Kind::Dcx,
        () if data.starts_with(b"BND") => Kind::Binder,
        () if data.starts_with(b"TPF\0") => Kind::Textures,
        () if data.starts_with(b"DDS ") => Kind::Dds,
        () if data.starts_with(b"\x1bLua") => Kind::Lua,
        () if data.starts_with(b"FXR\0") => Kind::Effect,
        () if name.ends_with(".esd") => Kind::Script,
        () if name.ends_with(".tae") => Kind::Events,
        () if name.ends_with(".hkx") => Kind::Havok,
        () if name.ends_with(".flver") || name.ends_with(".flv") => Kind::Model,
        () if name.ends_with(".nmb") => Kind::Network,
        () if name.ends_with(".nsa") => Kind::Clip,
        () if name.ends_with(".param") => Kind::Params,
        () if name.ends_with(".matbin") => Kind::Matbin,
        () => return None,
    })
}

type Samples = Mutex<BTreeMap<Kind, Vec<Sample>>>;

fn collect(name: &str, data: Vec<u8>, with: Option<&[u8]>, samples: &Samples, depth: usize) {
    if depth > 4 {
        return;
    }
    let Some(kind) = kind_of(name, &data) else {
        return;
    };
    match kind {
        Kind::Dcx => {
            if let Ok(inner) = dcx::decompress(&data) {
                collect(name, inner, with, samples, depth + 1);
            }
        }
        Kind::Binder => {
            for file in bnd::read(&data).into_iter().flatten().collect::<Vec<_>>() {
                collect(&file.name, file.data, None, samples, depth + 1);
            }
            let files = bnd::read(&data).unwrap_or_default();
            let find = |end: &str| {
                files
                    .iter()
                    .find(|file| file.name.ends_with(end))
                    .map(|file| &*file.data)
            };
            let with = find(".compendium").or_else(|| find(".nmb"));
            for file in files.iter().filter(|_| with.is_some()) {
                collect(&file.name, file.data.clone(), with, samples, depth + 1);
            }
        }
        Kind::Textures => {
            for (name, dds) in veyveytool_textures::tpf(&data).unwrap_or_default() {
                collect(&name, dds, None, samples, depth + 1);
            }
        }
        _ => {}
    }
    if data.len() > LARGEST_SAMPLE {
        return;
    }
    DOING.set(format!("undamaged {kind:?} {name}"));
    if !catch_unwind(AssertUnwindSafe(|| read(kind, &data, with))).unwrap_or_default() {
        return;
    }
    let mut samples = samples.lock().expect("no thread panicked");
    let samples = samples.entry(kind).or_default();
    if samples.len() < SAMPLES {
        samples.push(Sample {
            kind,
            name: name.to_owned(),
            data,
            with: with.map(<[u8]>::to_vec),
        });
    }
}

fn files_in(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_in(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn collect_game(folder: &Path, samples: &Samples) {
    let mut loose = Vec::new();
    files_in(folder, &mut loose);
    let step = (loose.len() / 600).max(1);
    loose.par_iter().step_by(step).for_each(|path| {
        if path.metadata().is_ok_and(|file| file.len() < 40_000_000)
            && let Ok(data) = std::fs::read(path)
        {
            collect(&path.to_string_lossy(), data, None, samples, 0);
        }
    });
    let keys = KeySource::default();
    let Ok(files) = GameFiles::open(folder, &keys) else {
        return;
    };
    for archive in &files.archives {
        let format = archive.header.format;
        let plain = std::fs::read(&archive.header_path).ok().and_then(|raw| {
            if raw.starts_with(b"BHD5") {
                return Some(raw);
            }
            let key = keys.key(files.game, folder, &archive.name)?;
            RsaKey::from_pem(&key).ok()?.decrypt(&raw).ok()
        });
        if let Some(plain) = plain {
            let mut samples = samples.lock().expect("no thread panicked");
            let samples = samples.entry(Kind::Header(format)).or_default();
            samples.push(Sample {
                kind: Kind::Header(format),
                name: archive.name.clone(),
                data: plain,
                with: None,
            });
        }
        let entries = &archive.header.entries;
        let step = (entries.len() / 400).max(1);
        entries.par_iter().step_by(step).for_each(|entry| {
            if entry.len() < 40_000_000
                && let Ok(data) = archive.read_entry_fast(entry)
            {
                collect(
                    archive.name_of(entry).unwrap_or("?"),
                    data,
                    None,
                    samples,
                    0,
                );
            }
        });
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let rounds: u64 = args
        .next()
        .and_then(|rounds| rounds.parse().ok())
        .expect("how many rounds");
    std::panic::set_hook(Box::new(|info| {
        let doing = DOING.with_borrow(String::clone);
        println!("PANIC {doing}: {info}");
    }));
    let samples = Samples::default();
    for folder in args {
        collect_game(Path::new(&folder), &samples);
    }
    let samples = samples.into_inner().expect("no thread panicked");
    for (kind, samples) in &samples {
        let started = Instant::now();
        let totals = Mutex::new((0u64, 0u64, 0isize));
        samples.par_iter().for_each(|sample| {
            for round in 1..=rounds {
                let mut data = sample.data.clone();
                let mut random = Random(round.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
                damage(&mut data, &mut random);
                let doing = format!("{:?} {} round {round}", sample.kind, sample.name);
                DOING.set(doing.clone());
                let live = LIVE.get();
                PEAK.set(live);
                let start = Instant::now();
                let result = catch_unwind(AssertUnwindSafe(|| {
                    read(*kind, &data, sample.with.as_deref())
                }));
                let (took, peak) = (start.elapsed(), PEAK.get() - live);
                if took > TIME {
                    println!("SLOW {doing}: {took:?}");
                }
                if peak > MEMORY {
                    println!("MEMORY {doing}: {} MB", peak >> 20);
                }
                let mut totals = totals.lock().expect("no thread panicked");
                totals.0 += u64::from(matches!(result, Ok(true)));
                totals.1 += u64::from(matches!(result, Ok(false)));
                totals.2 = totals.2.max(peak);
            }
        });
        let (read, refused, peak) = totals.into_inner().expect("no thread panicked");
        println!(
            "{kind:?}: {} files, {read} read, {refused} refused, at most {} MB, {:?}",
            samples.len(),
            peak >> 20,
            started.elapsed()
        );
    }
}
