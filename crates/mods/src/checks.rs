//! Pre-launch validation for a mod set: missing folders/DLLs, regulation.bin
//! game-version mismatch, dual mod loaders (`dinput8.dll` + ME2), and Seamless
//! Co-op safety notice.

use crate::{
    ModSet, SetKind,
    clashes::winning_regulation,
    regulation::{RegulationCheck, check_regulation_version},
};
use std::path::Path;
use veyveytool_launch::{GameLaunchOptions, LaunchGame};

/// Category of pre-launch mod issue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckKind {
    NothingEnabled,
    MissingPath,
    RegulationMismatch,
    DualLoader,
    Unsupported,
    /// A DLL that is none, or one for 32-bit games.
    BadDll,
    /// Sounds in an `sd` folder, which the games since Elden Ring read past
    /// the engine's own file functions.
    NoSounds,
    /// The game has nothing that keeps it offline, and Steam is online.
    Online,
    SeamlessCoopNotice,
}

impl CheckKind {
    /// Whether it's only told, and the game starts without asking.
    pub const fn is_note(self) -> bool {
        matches!(self, Self::NoSounds | Self::SeamlessCoopNotice)
    }
}

/// One pre-launch finding shown before starting a modded game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModCheck {
    pub kind: CheckKind,
    pub message: String,
    /// If `true`, the player can still choose "Start anyway".
    pub can_continue: bool,
}

/// How much of a mod a game can load without a changed game folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    /// Files and DLLs.
    Full,
    /// Only DLLs: the game reads its files in its own way.
    DllsOnly,
    /// Nothing: a 32-bit game.
    Nothing,
}

pub const fn support(game: LaunchGame) -> Support {
    match game {
        LaunchGame::EldenRing
        | LaunchGame::EldenRingNightreign
        | LaunchGame::DarkSouls3
        | LaunchGame::Sekiro
        | LaunchGame::ArmoredCore6
        // Its files lie unpacked in its folder.
        | LaunchGame::DarkSoulsRemastered => Support::Full,
        LaunchGame::DarkSouls2Scholar => Support::DllsOnly,
        LaunchGame::DarkSouls2 | LaunchGame::DarkSoulsPtde => Support::Nothing,
    }
}

/// Whether `game` goes online on its own. Those with Easy Anti-Cheat stay
/// offline without it, and Sekiro has no online play.
const fn goes_online(game: LaunchGame) -> bool {
    !game.has_eac() && !matches!(game, LaunchGame::Sekiro)
}

/// Run all pre-launch checks for `set` against `game_dir` (the directory
/// holding the game executable, e.g. `ELDEN RING/Game`) and `launch_options`.
/// `is_steam_offline`: whether Steam is in offline mode.
pub fn check_set(
    set: &ModSet,
    game_dir: Option<&Path>,
    launch_options: &GameLaunchOptions,
    is_steam_offline: bool,
) -> Vec<ModCheck> {
    let mut checks = Vec::new();

    if set.kind == SetKind::SeamlessCoop {
        match set.active_launcher() {
            Some((exe, _)) if exe.is_file() => {
                checks.push(ModCheck {
                    kind: CheckKind::SeamlessCoopNotice,
                    message: "Seamless Co-op starts its own launcher (auto-attach stays off)"
                        .into(),
                    can_continue: true,
                });
            }
            Some((exe, _)) => {
                checks.push(ModCheck {
                    kind: CheckKind::MissingPath,
                    message: format!("Seamless Co-op launcher is missing: {}", exe.display()),
                    can_continue: false,
                });
            }
            None => {
                checks.push(ModCheck {
                    kind: CheckKind::NothingEnabled,
                    message: "Seamless Co-op launcher is disabled".into(),
                    can_continue: false,
                });
            }
        }
        return checks;
    }

    let enabled_assets = set.enabled_asset_dirs();
    let enabled_dlls = set.enabled_dlls();
    if enabled_assets.is_empty() && enabled_dlls.is_empty() {
        checks.push(ModCheck {
            kind: CheckKind::NothingEnabled,
            message: "No mods are enabled in this set".into(),
            can_continue: false,
        });
        return checks;
    }

    let unsupported = match support(set.game) {
        Support::Full => None,
        Support::Nothing => Some((
            format!("Mods can't be loaded in {}", set.game.label()),
            false,
        )),
        Support::DllsOnly if enabled_assets.is_empty() => None,
        Support::DllsOnly => Some((
            format!("{} only loads DLL mods, no changed files", set.game.label()),
            !enabled_dlls.is_empty(),
        )),
    };
    if let Some((message, can_continue)) = unsupported {
        checks.push(ModCheck {
            kind: CheckKind::Unsupported,
            message,
            can_continue,
        });
    }

    if goes_online(set.game) && !is_steam_offline && support(set.game) != Support::Nothing {
        checks.push(ModCheck {
            kind: CheckKind::Online,
            message: format!(
                "{} can go online with mods and get you banned: put Steam in offline mode first",
                set.game.label()
            ),
            can_continue: true,
        });
    }

    for entry in set.entries.iter().filter(|e| e.enabled) {
        let p = entry.kind.path();
        if !p.exists() {
            checks.push(ModCheck {
                kind: CheckKind::MissingPath,
                message: format!("{} is gone: {}", entry.name, p.display()),
                can_continue: true,
            });
        }
    }

    if matches!(
        set.game,
        LaunchGame::EldenRing | LaunchGame::EldenRingNightreign | LaunchGame::ArmoredCore6
    ) {
        for entry in &enabled_assets {
            if has_folder(entry.kind.path(), "sd") {
                checks.push(ModCheck {
                    kind: CheckKind::NoSounds,
                    message: format!("The custom sounds of {} aren't loaded", entry.name),
                    can_continue: true,
                });
            }
        }
    }

    for entry in enabled_dlls {
        let path = entry.kind.path();
        if path.is_file() && !is_x64_dll(path) {
            checks.push(ModCheck {
                kind: CheckKind::BadDll,
                message: format!("{} isn't a 64-bit DLL and won't load", entry.name),
                can_continue: true,
            });
        }
    }

    if let Some(game_dir) = game_dir {
        // 1. Check regulation.bin version mismatch.
        if let Some((entry, mod_reg)) = winning_regulation(set) {
            let game_reg = game_dir.join(mod_reg.file_name().unwrap_or_default());
            if game_reg.is_file()
                && let Some(result) = check_regulation_version(&mod_reg, &game_reg, set.game)
            {
                match result {
                    RegulationCheck::Mismatch {
                        mod_version,
                        game_version,
                    } => {
                        checks.push(ModCheck {
                            kind: CheckKind::RegulationMismatch,
                            message: format!(
                                "{} is made for version {mod_version}, the game is {game_version}",
                                entry.name
                            ),
                            can_continue: true,
                        });
                    }
                    RegulationCheck::Unreadable { .. } => {
                        checks.push(ModCheck {
                            kind: CheckKind::RegulationMismatch,
                            message: format!(
                                "The regulation of {} is not one of {}",
                                entry.name,
                                set.game.label()
                            ),
                            can_continue: true,
                        });
                    }
                    RegulationCheck::Match { .. } => {}
                }
            }
        }

        // 2. A second mod loader. On Linux it only runs when the player's own
        //    environment asks for it: veyveytool's switches it off.
        let asked = cfg!(windows) || launch_options.env.to_ascii_lowercase().contains("dinput8");
        if asked && game_dir.join("dinput8.dll").is_file() {
            checks.push(ModCheck {
                kind: CheckKind::DualLoader,
                message: "Another mod loader runs too: dinput8.dll in the game folder".into(),
                can_continue: true,
            });
        }
    }

    checks
}

fn has_folder(dir: &Path, name: &str) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut entries| {
        entries
            .any(|e| e.is_ok_and(|e| e.file_name().eq_ignore_ascii_case(name) && e.path().is_dir()))
    })
}

/// Whether the file at `path` is a DLL a 64-bit game can load.
fn is_x64_dll(path: &Path) -> bool {
    use std::io::Read;
    let mut head = Vec::new();
    let read = std::fs::File::open(path).and_then(|file| file.take(4096).read_to_end(&mut head));
    let Some(at) = head.get(0x3c..0x40).filter(|_| read.is_ok()) else {
        return false;
    };
    let at = u32::from_le_bytes([at[0], at[1], at[2], at[3]]) as usize;
    let Some(pe) = head.get(at..at.saturating_add(24)) else {
        return false;
    };
    let (machine, flags) = ([pe[4], pe[5]], u16::from_le_bytes([pe[22], pe[23]]));
    head.starts_with(b"MZ")
        && pe.starts_with(b"PE\0\0")
        && machine == [0x64, 0x86]
        && flags & 0x2000 != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ModEntry, ModEntryKind};
    use std::fs;

    #[test]
    fn detects_dual_loader_in_game_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let game_dir = tmp.path().join("Game");
        let mod_dir = tmp.path().join("MyMod");
        fs::create_dir_all(game_dir.join("mods")).unwrap();
        fs::create_dir_all(mod_dir.join("parts")).unwrap();
        fs::write(game_dir.join("dinput8.dll"), b"eml").unwrap();
        fs::write(game_dir.join("mods/modengine2.dll"), b"me2").unwrap();
        fs::write(mod_dir.join("parts/x.partsbnd.dcx"), b"x").unwrap();

        let set = ModSet {
            id: "s".into(),
            name: "MyMod".into(),
            game: LaunchGame::EldenRing,
            root_dir: mod_dir.clone(),
            source: None,
            kind: SetKind::Managed,
            entries: vec![ModEntry {
                id: "m".into(),
                name: "MyMod".into(),
                enabled: true,
                kind: ModEntryKind::AssetDir { path: mod_dir },
            }],
            isolated_save: None,
            accepted: None,
            summary: String::new(),
        };

        let mut opts = GameLaunchOptions::default_for(LaunchGame::EldenRing);
        let kinds = |set: &ModSet, opts: &GameLaunchOptions| -> Vec<CheckKind> {
            let checks = check_set(set, Some(&game_dir), opts, false);
            checks.iter().map(|c| c.kind).collect()
        };
        let own = if cfg!(windows) {
            vec![CheckKind::DualLoader]
        } else {
            vec![]
        };
        assert_eq!(kinds(&set, &opts), own);
        opts.env = "WINEDLLOVERRIDES=dinput8=n,b".into();
        assert_eq!(kinds(&set, &opts), [CheckKind::DualLoader]);

        // Sounds are told, and don't hold up the start.
        fs::create_dir_all(set.entries[0].kind.path().join("SD/wem")).unwrap();
        opts.env.clear();
        assert!(kinds(&set, &opts).contains(&CheckKind::NoSounds));
        assert!(CheckKind::NoSounds.is_note());

        // A file that only looks like a DLL is told before the start.
        opts.env.clear();
        let fake = tmp.path().join("fake.dll");
        fs::write(&fake, b"nonsense").unwrap();
        let mut with_dll = set.clone();
        with_dll.entries.push(ModEntry {
            id: "d".into(),
            name: "fake.dll".into(),
            enabled: true,
            kind: ModEntryKind::Dll {
                path: fake,
                load_delay_ms: 0,
                optional: false,
                init_symbol: None,
            },
        });
        assert!(kinds(&with_dll, &opts).contains(&CheckKind::BadDll));

        // A game that can't load the mod says so instead of starting without it.
        opts.env.clear();
        for game in [LaunchGame::DarkSouls2Scholar, LaunchGame::DarkSouls2] {
            let set = ModSet {
                game,
                ..set.clone()
            };
            let checks = check_set(&set, None, &opts, true);
            assert_eq!(checks.len(), 1);
            assert_eq!(checks[0].kind, CheckKind::Unsupported);
            assert!(!checks[0].can_continue);
        }

        // Only the games without Easy Anti-Cheat can go online with mods.
        let warns = |game, is_steam_offline| {
            let set = ModSet {
                game,
                ..set.clone()
            };
            let checks = check_set(&set, None, &opts, is_steam_offline);
            checks.iter().any(|c| c.kind == CheckKind::Online)
        };
        for game in LaunchGame::ALL {
            let expected = matches!(
                game,
                LaunchGame::DarkSoulsRemastered
                    | LaunchGame::DarkSouls2Scholar
                    | LaunchGame::DarkSouls3
            );
            assert_eq!(warns(game, false), expected, "{game:?}");
            assert!(!warns(game, true));
        }
    }
}
