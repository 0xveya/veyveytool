pub mod error;
pub use error::ParseError;
use {
    crate::{
        attached::{
            AddressSize, GameProcess, ParseState,
            parse::{
                BLOODBORNE_CUSA_IDS, EBOOT_SIGNATURE, is_of_another_game,
                parse_pe_for_version_and_address_size,
            },
        },
        game_version::{BloodborneVersion, Game, GameVersion},
        sys::Pid,
    },
    nix::sys::uio::{RemoteIoVec, process_vm_readv},
    std::{
        fs,
        io::{BufRead, BufReader, IoSliceMut},
        path::PathBuf,
    },
};

pub(crate) fn parse_process(game: Game, pid: Pid, comm: String) -> Option<GameProcess> {
    if game == Game::Bloodborne {
        return parse_bloodborne(pid, comm);
    }

    let mut parse_errors: Vec<ParseError> = Vec::new();

    let (exe_path, module_base) = match scan_maps_for_path(pid, game) {
        Ok(v) => v,
        Err(err) => {
            parse_errors.push(err);
            Default::default()
        }
    };

    if is_of_another_game(game, &exe_path) {
        return None;
    }

    let (address_size, game_version, parse_state, image_size) =
        parse_pe_for_version_and_address_size(game, &exe_path, parse_errors);

    Some(GameProcess {
        pid,
        game_version,
        comm,
        exe_path,
        module_base,
        address_size,
        image_size,
        parse_state,
    })
}

/// `None` until the emulator has loaded the game's eboot.
fn parse_bloodborne(pid: Pid, comm: String) -> Option<GameProcess> {
    let is_emulator = matches!(comm.as_str(), "shadps4" | "shadPS4.exe" | "shadPS4:Main");
    let (module_base, parse_state) = match if is_emulator { check_cusa(pid) } else { Ok(()) } {
        Ok(()) => (scan_eboot_base(pid)?, ParseState::Valid),
        Err(err) => (0, ParseState::Invalid(vec![err])),
    };

    Some(GameProcess {
        pid,
        game_version: GameVersion::Bloodborne(BloodborneVersion::Version1_09),
        comm,
        exe_path: PathBuf::new(),
        module_base,
        address_size: AddressSize::Bits64,
        image_size: 0,
        parse_state,
    })
}

/// Checks that the emulator was started with Bloodborne.
fn check_cusa(pid: Pid) -> Result<(), ParseError> {
    let cmdline = fs::read_to_string(format!("/proc/{pid}/cmdline")).map_err(|err| {
        ParseError::ParseCusa {
            error_kind: Some(err.kind()),
        }
    })?;
    if BLOODBORNE_CUSA_IDS.iter().any(|id| cmdline.contains(id)) {
        Ok(())
    } else {
        Err(ParseError::ParseCusa { error_kind: None })
    }
}

fn scan_eboot_base(pid: Pid) -> Option<u64> {
    let maps_path = format!("/proc/{pid}/maps");
    let maps_file = fs::File::open(maps_path).ok()?;
    let reader = BufReader::new(maps_file);

    for line in reader.lines() {
        let Ok(line) = line else {
            continue;
        };

        let mut parts = line.split_whitespace();

        let Some(address_range) = parts.next() else {
            continue;
        };

        let Some(permissions) = parts.next() else {
            continue;
        };

        if !permissions.contains('r') || !permissions.contains('w') || !permissions.contains('x') {
            continue;
        }

        let Some(ranges) = address_range.split_once('-') else {
            continue;
        };

        let Ok(section_base) = u64::from_str_radix(ranges.0, 16) else {
            continue;
        };

        if match_eboot_signature(pid, section_base) {
            return Some(section_base);
        }
    }

    None
}

fn match_eboot_signature(pid: Pid, base: u64) -> bool {
    const LEN: usize = EBOOT_SIGNATURE.len();
    let mut buffer = [0x0; LEN];

    let local_iov = IoSliceMut::new(&mut buffer);
    let remote_iov = RemoteIoVec {
        base: base as usize,
        len: LEN,
    };

    let read = process_vm_readv(pid.as_nix(), &mut [local_iov], &[remote_iov]);

    read == Ok(LEN) && buffer == EBOOT_SIGNATURE
}

fn scan_maps_for_path(pid: Pid, game: Game) -> Result<(PathBuf, u64), ParseError> {
    let path = format!("/proc/{pid}/maps");

    let file = fs::File::open(path).map_err(|err| ParseError::ScanMaps {
        pid,
        error_kind: Some(err.kind()),
    })?;
    let reader = BufReader::new(file);
    let valid_exe_names = valid_exe_names(game);

    for line in reader.lines().map_while(Result::ok) {
        if !valid_exe_names.iter().any(|name| line.contains(name)) {
            continue;
        }
        let base = line
            .split_once('-')
            .and_then(|(handle, _)| u64::from_str_radix(handle, 16).ok());
        if let (Some(base), Some(pos)) = (base, line.find('/')) {
            return Ok((PathBuf::from(&line[pos..]), base));
        }
    }
    Err(ParseError::ScanMaps {
        pid,
        error_kind: None,
    })
}

fn valid_exe_names(game: Game) -> &'static [&'static str] {
    match game {
        Game::DarkSouls1 => &["DarkSoulsRemastered.exe"],
        Game::DarkSouls2 => &["DarkSoulsII.exe"],
        Game::DarkSouls3 => &["DarkSoulsIII.exe"],
        Game::EldenRing => &["eldenring.exe", "start_protected_game.exe"],
        Game::Bloodborne => unreachable!(),
    }
}
