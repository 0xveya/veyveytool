use super::*;

/// A FromSoftware PC release whose files the unpacker understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize)]
pub enum GameKind {
    DarkSoulsPtde,
    DarkSoulsRemastered,
    DarkSouls2,
    DarkSouls2Scholar,
    DarkSouls3,
    Sekiro,
    EldenRing,
    Nightreign,
}

impl GameKind {
    pub const ALL: [Self; 8] = [
        Self::DarkSoulsPtde,
        Self::DarkSoulsRemastered,
        Self::DarkSouls2,
        Self::DarkSouls2Scholar,
        Self::DarkSouls3,
        Self::Sekiro,
        Self::EldenRing,
        Self::Nightreign,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::DarkSoulsPtde => "Dark Souls (Prepare to Die)",
            Self::DarkSoulsRemastered => "Dark Souls Remastered",
            Self::DarkSouls2 => "Dark Souls II",
            Self::DarkSouls2Scholar => "Dark Souls II: Scholar of the First Sin",
            Self::DarkSouls3 => "Dark Souls III",
            Self::Sekiro => "Sekiro",
            Self::EldenRing => "Elden Ring",
            Self::Nightreign => "Elden Ring Nightreign",
        }
    }

    /// Files whose presence identifies the game directory.
    pub(super) fn expected(self) -> &'static [&'static str] {
        match self {
            Self::DarkSoulsPtde => &["DARKSOULS.exe"],
            Self::DarkSoulsRemastered => &["DarkSoulsRemastered.exe"],
            Self::DarkSouls2 => &["DarkSoulsII.exe", "HqChrEbl.bhd"],
            Self::DarkSouls2Scholar => &["DarkSoulsII.exe", "LqChrEbl.bhd"],
            Self::DarkSouls3 => &["DarkSoulsIII.exe"],
            Self::Sekiro => &["sekiro.exe"],
            Self::EldenRing => &["eldenring.exe"],
            Self::Nightreign => &["nightreign.exe"],
        }
    }

    pub fn format(self) -> Format {
        match self {
            Self::DarkSoulsPtde | Self::DarkSoulsRemastered => Format::DarkSouls1,
            Self::DarkSouls2 | Self::DarkSouls2Scholar => Format::DarkSouls2,
            Self::DarkSouls3 | Self::Sekiro => Format::DarkSouls3,
            Self::EldenRing | Self::Nightreign => Format::EldenRing,
        }
    }

    /// BinderKeys directory name.
    pub(super) fn keys(self) -> Option<&'static str> {
        Some(match self {
            Self::DarkSoulsPtde => "DarkSouls_PC",
            Self::DarkSoulsRemastered => return None,
            Self::DarkSouls2 => "DarkSouls2_PC",
            Self::DarkSouls2Scholar => "DarkSouls2Scholar_PC",
            Self::DarkSouls3 => "DarkSouls3_PC",
            Self::Sekiro => "Sekiro_PC",
            Self::EldenRing => "EldenRing_PC",
            Self::Nightreign => "EldenRingNightreign_PC",
        })
    }

    /// Whether this release ships loose files instead of BHD5/BDT archives.
    pub fn is_loose(self) -> bool {
        self.archives().is_empty()
    }

    /// Archive headers in load order (later archives override earlier ones).
    pub(super) fn archives(self) -> &'static [&'static str] {
        match self {
            Self::DarkSoulsPtde => &[
                "dvdbnd0.bhd5",
                "dvdbnd1.bhd5",
                "dvdbnd2.bhd5",
                "dvdbnd3.bhd5",
            ],
            Self::DarkSoulsRemastered => &[],
            Self::DarkSouls2 => &[
                "GameDataEbl.bhd",
                "HqChrEbl.bhd",
                "HqMapEbl.bhd",
                "HqObjEbl.bhd",
                "HqPartsEbl.bhd",
            ],
            Self::DarkSouls2Scholar => &[
                "GameDataEbl.bhd",
                "LqChrEbl.bhd",
                "LqMapEbl.bhd",
                "LqObjEbl.bhd",
                "LqPartsEbl.bhd",
            ],
            Self::DarkSouls3 => &[
                "Data0.bhd",
                "Data1.bhd",
                "Data2.bhd",
                "Data3.bhd",
                "Data4.bhd",
                "Data5.bhd",
                "DLC1.bhd",
                "DLC2.bhd",
            ],
            Self::Sekiro => &[
                "Data1.bhd",
                "Data2.bhd",
                "Data3.bhd",
                "Data4.bhd",
                "Data5.bhd",
            ],
            Self::EldenRing => &[
                "Data0.bhd",
                "Data1.bhd",
                "Data2.bhd",
                "Data3.bhd",
                "DLC.bhd",
                "sd/sd.bhd",
                "sd/sd_dlc02.bhd",
            ],
            Self::Nightreign => &[
                "Data0.bhd",
                "Data1.bhd",
                "Data2.bhd",
                "Data3.bhd",
                "dlc01.bhd",
                "sd/sd.bhd",
                "sd/sd_dlc01.bhd",
            ],
        }
    }

    /// Detect the game in `dir` (the folder holding the exe).
    pub fn detect(dir: &Path) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|game| game.expected().iter().all(|file| exists_ci(dir, file)))
            .with_context(|| {
                format!(
                    "{} is not a supported FromSoftware game directory",
                    dir.display()
                )
            })
    }
}

fn exists_ci(dir: &Path, name: &str) -> bool {
    resolve_ci(dir, name).is_some()
}

/// Find `rel` under `dir`, ignoring ASCII case (game files mix cases).
pub(crate) fn resolve_ci(dir: &Path, rel: &str) -> Option<PathBuf> {
    let mut current = dir.to_path_buf();
    for part in rel.split(['/', '\\']).filter(|p| !p.is_empty()) {
        let direct = current.join(part);
        if direct.exists() {
            current = direct;
            continue;
        }
        let found = std::fs::read_dir(&current).ok()?.flatten().find(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(part))
        })?;
        current = found.path();
    }
    Some(current)
}
