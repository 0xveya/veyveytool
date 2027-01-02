pub mod attach_config_error;
mod bb_attach;
mod ds2_attach;
mod ds3_attach;
mod er_attach;

use {
    crate::config::{
        Config,
        attach::{
            attach_config_error::ApplyAttachError, bb_attach::BbAttachConfig,
            ds2_attach::Ds2AttachConfig, ds3_attach::Ds3AttachConfig, er_attach::ErAttachConfig,
        },
    },
    serde::{Deserialize, Serialize},
    std::{
        fs,
        path::{Path, PathBuf},
        sync::{LazyLock, RwLock, RwLockReadGuard},
    },
    veyveytool_memory::appdata::{AppDataError, app_data_dir, log_error, log_error_in},
};

pub(crate) static CONFIG: LazyLock<RwLock<AttachConfig>> = LazyLock::new(|| {
    let config = match AttachConfig::read() {
        Ok(c) => c,
        Err(error) => {
            let _ = log_error(&error);
            AttachConfig::default()
        }
    };
    RwLock::new(config)
});

pub fn read_config() -> RwLockReadGuard<'static, AttachConfig> {
    CONFIG
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

// Options that a file doesn't have, because it's older or empty, are as in `Default`.
#[derive(Serialize, Deserialize, Debug, Default, Clone)]
#[serde(default)]
pub struct AttachConfig {
    pub dark_souls_2: Ds2AttachConfig,
    pub dark_souls_3: Ds3AttachConfig,
    pub bloodborne: BbAttachConfig,
    pub elden_ring: ErAttachConfig,
}

impl AttachConfig {
    fn load(path: &Path) -> Result<Self, AppDataError> {
        match fs::read_to_string(path) {
            Ok(contents) => match toml::from_str(&contents) {
                Ok(config) => Ok(config),
                Err(error) => {
                    // It'd fail each time and couldn't be saved over.
                    let kept = path.with_extension("toml.broken");
                    fs::rename(path, &kept)?;
                    let note = format!(
                        "Attach options start over, the damaged file is kept as {}: {error}",
                        kept.display()
                    );
                    let _ = log_error_in(path.parent().unwrap_or(path), &note);
                    Ok(Self::default())
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err.into()),
        }
    }

    // The lock file stays put across atomic replacements of the TOML file.
    // Other resident workspaces may have saved since this one attached.
    fn save_change(
        &mut self,
        path: &Path,
        modify: impl FnOnce(&mut Self),
    ) -> Result<(), AppDataError> {
        let lock = fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut candidate = Self::load(path)?;
        modify(&mut candidate);
        let temp = path.with_extension("tmp");
        fs::write(&temp, toml::to_string(&candidate)?)?;
        fs::rename(temp, path)?;
        *self = candidate;
        Ok(())
    }
}

impl Config for AttachConfig {
    fn get_path() -> Result<PathBuf, AppDataError> {
        let appdata_dir = app_data_dir()?;
        Ok(appdata_dir.join("attach_options.toml"))
    }

    fn read() -> Result<Self, AppDataError> {
        Self::load(&Self::get_path()?)
    }

    fn write(&self) -> Result<(), AppDataError> {
        Self::default().save_change(&Self::get_path()?, |config| config.clone_from(self))
    }

    /// Changes the live config and saves it, so the next read sees the change.
    fn update<F>(modifier: F) -> Result<(), AppDataError>
    where
        F: FnOnce(&mut AttachConfig),
    {
        let mut config = CONFIG
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        config.save_change(&Self::get_path()?, modifier)
    }
}

pub fn apply_attach_entries(attach_entries: &[&dyn AttachEntry]) -> Result<(), ApplyAttachError> {
    let mut options = Vec::new();
    {
        let mut config = CONFIG
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match AttachConfig::read() {
            Ok(latest) => *config = latest,
            // The options as last read are better than none.
            Err(error) => {
                let _ = log_error(&error);
            }
        }
    }

    for entry in attach_entries {
        if let Err(error) = entry.apply() {
            let _ = log_error(&format!("{}: {error:#}", entry.name()));
            options.push(entry.name());
        }
    }
    if options.is_empty() {
        Ok(())
    } else {
        Err(ApplyAttachError { options })
    }
}

pub trait AttachEntry: Sync {
    fn name(&self) -> &'static str;
    fn apply(&self) -> anyhow::Result<()>;
}

#[macro_export]
macro_rules! impl_attach_field_bool {
    ($struct_name:ident, $module:ident, $game:ident) => {
        veyveytool_game::declare_command!($struct_name);

        impl veyveytool_game::command::ToggleCommand for $struct_name {
            fn is(&self) -> veyveytool_memory::sys::sys_error::SysResult<bool> {
                Ok($crate::config::attach::read_config().$game.$struct_name)
            }
            fn set(&self, state: bool) -> anyhow::Result<()> {
                <$crate::config::attach::AttachConfig as $crate::config::Config>::update(|c| {
                    c.$game.$struct_name = state;
                })?;
                Ok(())
            }
            fn key(&self) -> Option<&'static str> {
                None
            }
        }

        impl $crate::config::attach::AttachEntry for $struct_name {
            fn name(&self) -> &'static str {
                stringify!($struct_name)
            }
            fn apply(&self) -> anyhow::Result<()> {
                if veyveytool_game::command::ToggleCommand::is(self)? {
                    veyveytool_game::command::ToggleCommand::set(&$module::$struct_name, true)
                } else {
                    Ok(())
                }
            }
        }

        $crate::register_attach_entry!($game, $struct_name);
    };
}

#[macro_export]
macro_rules! impl_attach_field_option {
    ($struct_name:ident, $module:ident, $game:ident, $type:ty) => {
        veyveytool_game::declare_command!($struct_name);

        impl veyveytool_game::command::OptionCommand<$type> for $struct_name {
            fn get(&self) -> Option<$type> {
                $crate::config::attach::read_config().$game.$struct_name
            }
            fn set(&self, val: Option<$type>) -> anyhow::Result<()> {
                <$crate::config::attach::AttachConfig as $crate::config::Config>::update(|c| {
                    c.$game.$struct_name = val;
                })?;
                Ok(())
            }
        }

        impl $crate::config::attach::AttachEntry for $struct_name {
            fn name(&self) -> &'static str {
                stringify!($struct_name)
            }
            fn apply(&self) -> anyhow::Result<()> {
                if let Some(val) = veyveytool_game::command::OptionCommand::get(self) {
                    veyveytool_game::command::ValueCommand::<$type>::set(
                        &$module::$struct_name,
                        val,
                    )
                } else {
                    Ok(())
                }
            }
        }

        $crate::register_attach_entry!($game, $struct_name);
    };
}

#[macro_export]
macro_rules! register_attach_entry {
    (dark_souls_2, $struct_name:ident) => {
        const _: () = {
            #[linkme::distributed_slice(DARK_SOULS_2_ATTACH_ENTRIES)]
            static ENTRY: &'static dyn $crate::config::attach::AttachEntry = &$struct_name;
        };
    };

    (dark_souls_3, $struct_name:ident) => {
        const _: () = {
            #[linkme::distributed_slice(DARK_SOULS_3_ATTACH_ENTRIES)]
            static ENTRY: &'static dyn $crate::config::attach::AttachEntry = &$struct_name;
        };
    };

    (bloodborne, $struct_name:ident) => {
        const _: () = {
            #[linkme::distributed_slice(BLOODBORNE_ATTACH_ENTRIES)]
            static ENTRY: &'static dyn $crate::config::attach::AttachEntry = &$struct_name;
        };
    };

    (elden_ring, $struct_name:ident) => {
        const _: () = {
            #[linkme::distributed_slice(ELDEN_RING_ATTACH_ENTRIES)]
            static ENTRY: &'static dyn $crate::config::attach::AttachEntry = &$struct_name;
        };
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_old_and_damaged_files_can_be_read_and_changed() {
        let dir = std::env::temp_dir().join(format!("veyveytool-old-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("attach_options.toml");
        for (text, no_damage) in [
            ("", false),
            ("[elden_ring]\nNoDamage = true\n", true),
            ("[elden_ring\nNoDamage = tr", false),
        ] {
            fs::write(&path, text).unwrap();
            let mut config = AttachConfig::load(&path).unwrap();
            assert_eq!(config.elden_ring.NoDamage, no_damage, "{text:?}");
            assert!(config.elden_ring.EffectsFpsFix, "{text:?}");
            config
                .save_change(&path, |c| {
                    c.dark_souls_2.NoDeath = true;
                    c.elden_ring.EffectsFpsFix = false;
                })
                .unwrap();
            let saved = AttachConfig::load(&path).unwrap();
            assert!(!saved.elden_ring.EffectsFpsFix, "{text:?}");
            assert!(saved.dark_souls_2.NoDeath, "{text:?}");
            assert_eq!(saved.elden_ring.NoDamage, no_damage, "{text:?}");
        }
        assert_eq!(
            fs::read_to_string(path.with_extension("toml.broken")).unwrap(),
            "[elden_ring\nNoDamage = tr"
        );
        let log = fs::read_to_string(dir.join("errors.log")).unwrap();
        assert!(log.contains("attach_options.toml.broken"), "{log}");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn resident_saves_merge_and_failed_writes_keep_the_live_value() {
        let dir = std::env::temp_dir().join(format!("veyveytool-settings-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("attach_options.toml");
        let mut first = AttachConfig::default();
        let mut second = AttachConfig::default();
        first
            .save_change(&path, |c| c.dark_souls_2.NoDeath = true)
            .unwrap();
        second
            .save_change(&path, |c| c.elden_ring.NoDamage = true)
            .unwrap();
        let saved = AttachConfig::load(&path).unwrap();
        assert!(saved.dark_souls_2.NoDeath && saved.elden_ring.NoDamage);
        fs::create_dir(path.with_extension("tmp")).unwrap();
        assert!(
            second
                .save_change(&path, |c| c.elden_ring.NoDamage = false)
                .is_err()
        );
        assert!(
            second.elden_ring.NoDamage && AttachConfig::load(&path).unwrap().elden_ring.NoDamage
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
