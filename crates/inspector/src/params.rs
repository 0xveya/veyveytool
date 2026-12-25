use crate::{Catalog, Source, Title};
use anyhow::Result;
use std::path::Path;
use std::sync::Arc;
use veyveytool_params::{GameParams, Layout, decrypt_regulation, overworld::Overworld};

pub(crate) fn load_params(
    title: Title,
    dir: &Path,
    source: &dyn Source,
) -> std::result::Result<Arc<GameParams>, String> {
    let load = || -> Result<GameParams> {
        match title {
            Title::DarkSoulsRemastered | Title::DarkSoulsPtde => {
                let data = source.read("/param/GameParam/GameParam.parambnd.dcx")?;
                GameParams::from_binder(&data, Layout::Ds1)
            }
            Title::DarkSouls3 => {
                let raw = std::fs::read(dir.join("Data0.bdt"))?;
                GameParams::from_binder(&decrypt_regulation(&raw, Layout::Ds3)?, Layout::Ds3)
            }
            Title::EldenRing => {
                let raw = std::fs::read(dir.join("regulation.bin"))?;
                GameParams::from_binder(&decrypt_regulation(&raw, Layout::Er)?, Layout::Er)
            }
            _ => anyhow::bail!("no attack params for {}", title.label()),
        }
    };
    load().map(Arc::new).map_err(|error| format!("{error:#}"))
}

impl Catalog {
    /// The game's attack params (DSR GameParam, DS3 Data0.bdt, Elden Ring
    /// regulation.bin), read once.
    pub fn params(&self) -> Option<Arc<GameParams>> {
        self.params
            .get_or_init(|| load_params(self.title, &self.dir, self.source()))
            .as_ref()
            .ok()
            .cloned()
    }

    /// Reads what every enemy needs and is only read once, so that the first
    /// one opens as fast as the others.
    pub fn warm_up(&self) {
        self.params();
        #[cfg(feature = "viewer3d")]
        if self.title == Title::EldenRing {
            self.matbins();
        }
    }

    /// Where Elden Ring's dungeons and graces lie.
    pub fn overworld(&self) -> Result<Overworld> {
        anyhow::ensure!(self.title == Title::EldenRing, "only Elden Ring has them");
        let raw = std::fs::read(self.dir.join("regulation.bin"))?;
        Overworld::read(&decrypt_regulation(&raw, Layout::Er)?)
    }
    pub fn params_error(&self) -> Option<&str> {
        self.params.get()?.as_ref().err().map(String::as_str)
    }
}
