pub mod error;
pub use error::ParseError;
use {
    crate::{
        attached::{
            AddressSize, GameProcess, ParseState,
            parse::{BLOODBORNE_CUSA_IDS, EBOOT_SIGNATURE, parse_pe_for_version_and_address_size},
        },
        game_version::{BloodborneVersion, Game, GameVersion},
        sys::Pid,
    },
    nix::sys::uio::{RemoteIoVec, process_vm_readv},
    std::{
        fs,
        io::{BufRead, BufReader, IoSliceMut, Read},
        path::PathBuf,
        time::{Duration, Instant},
    },
};

pub(crate) fn parse_process(game: Game, pid: Pid, comm: String) -> GameProcess {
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

    let (address_size, game_version, parse_state) =
        parse_pe_for_version_and_address_size(game, &exe_path, parse_errors);

    GameProcess {
        pid,
        game_version,
        comm,
        exe_path,
        module_base,
        address_size,
        parse_state,
    }
}

fn parse_bloodborne(pid: Pid, comm: String) -> GameProcess {
    let mut parse_errors: Vec<ParseError> = Vec::new();

    if comm == "shadps4" || comm == "shadPS4.exe" || comm == "shadPS4:Main" {
        match fs::read_to_string(format!("/proc/{pid}/cmdline")) {
            Ok(s) => {
                if !BLOODBORNE_CUSA_IDS.iter().any(|id| s.contains(id)) {
                    parse_errors.push(ParseError::ParseCusa { error_kind: None });
                }
            }
            Err(err) => parse_errors.push(ParseError::ParseCusa {
                error_kind: Some(err.kind()),
            }),
        };
    }

    let start = Instant::now();
    let timeout = Duration::from_secs(10);

    let mut module_base = 0;

    while module_base == 0 && start.elapsed() < timeout {
        if let Some(base) = scan_eboot_base(pid) {
            module_base = base
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    let parse_state = if parse_errors.is_empty() {
        ParseState::Valid
    } else {
        ParseState::Invalid(parse_errors)
    };

    GameProcess {
        pid,
        game_version: GameVersion::Bloodborne(BloodborneVersion::Version1_09),
        comm,
        exe_path: PathBuf::new(),
        module_base,
        address_size: AddressSize::Bits64,
        parse_state,
    }
}

fn scan_eboot_base(pid: Pid) -> Option<u64> {
    let maps_path = format!("/proc/{pid}/maps");
    let maps_file = fs::File::open(maps_path).unwrap();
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

    let _ = process_vm_readv(pid.as_nix(), &mut [local_iov], &[remote_iov]);

    buffer == EBOOT_SIGNATURE
}

fn _parse_environ_for_path(pid: Pid, game: Game) -> Result<PathBuf, ParseError> {
    let path = format!("/proc/{pid}/environ");
    let target_field = "PWD";
    let mut file = fs::File::open(path).map_err(|err| ParseError::ExeNotFound {
        pid,
        error_kind: Some(err.kind()),
    })?;

    let mut buffer = Vec::new();
    file.read_to_end(&mut buffer)
        .map_err(|err| ParseError::ExeNotFound {
            pid,
            error_kind: Some(err.kind()),
        })?;

    for env_var_bytes in buffer.split(|&b| b == 0) {
        if env_var_bytes.is_empty() {
            continue;
        }

        let env_var_str = String::from_utf8_lossy(env_var_bytes);

        if let Some((field, value)) = env_var_str.split_once('=')
            && field == target_field
        {
            for name in valid_exe_names(game) {
                let exe_path = PathBuf::from(value).join(name);
                if exe_path.exists() {
                    return Ok(exe_path);
                }
            }
        }
    }

    Err(ParseError::ExeNotFound {
        pid,
        error_kind: None,
    })
}

fn scan_maps_for_path(pid: Pid, game: Game) -> Result<(PathBuf, u64), ParseError> {
    let path = format!("/proc/{pid}/maps");

    let file = fs::File::open(path).map_err(|err| ParseError::ScanMaps {
        pid,
        error_kind: Some(err.kind()),
    })?;
    let reader = BufReader::new(file);
    let valid_exe_names = valid_exe_names(game);

    for line in reader.lines() {
        let line = line.unwrap();
        for name in valid_exe_names {
            if line.contains(name) {
                let base = line
                    .split_once('-')
                    .map(|(handle, _)| u64::from_str_radix(handle, 16))
                    .unwrap();

                let pos = line.find('/').unwrap();
                let exe_path = PathBuf::from(&line[pos..]);
                return Ok((exe_path, base.unwrap()));
            }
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
