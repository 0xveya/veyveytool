use crate::{Catalog, Title};
use anyhow::Result;

use veyveytool_params::GameParams;
impl Catalog {
    /// The game's attack params (DSR GameParam, DS3 Data0.bdt, Elden Ring
    /// regulation.bin), read once.
    pub fn params(&self) -> Option<std::sync::Arc<GameParams>> {
        use veyveytool_params::{Layout, decrypt_regulation};
        self.params
            .get_or_init(|| {
                let load = || -> Result<GameParams> {
                    match self.title {
                        Title::DarkSoulsRemastered | Title::DarkSoulsPtde => {
                            let data = self
                                .source()
                                .read("/param/GameParam/GameParam.parambnd.dcx")?;
                            GameParams::from_binder(&data, Layout::Ds1)
                        }
                        Title::DarkSouls3 => {
                            let raw = std::fs::read(self.dir.join("Data0.bdt"))?;
                            GameParams::from_binder(
                                &decrypt_regulation(&raw, Layout::Ds3)?,
                                Layout::Ds3,
                            )
                        }
                        Title::EldenRing => {
                            let raw = std::fs::read(self.dir.join("regulation.bin"))?;
                            GameParams::from_binder(
                                &decrypt_regulation(&raw, Layout::Er)?,
                                Layout::Er,
                            )
                        }
                        _ => anyhow::bail!("no attack params for {}", self.title.label()),
                    }
                };
                load()
                    .map(std::sync::Arc::new)
                    .map_err(|error| format!("{error:#}"))
            })
            .as_ref()
            .ok()
            .cloned()
    }
    pub fn params_error(&self) -> Option<&str> {
        self.params.get()?.as_ref().err().map(String::as_str)
    }
}
