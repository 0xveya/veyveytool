//! The icons things in the app have.
use anyhow::Result;
use veyveytool_icons::Icons;

pub fn load() -> Result<Icons> {
    veyveytool_storage::global()?.load_list(&veyveytool_storage::ICONS)
}

pub fn save(icons: &Icons) -> Result<()> {
    veyveytool_storage::global()?.save_list(&veyveytool_storage::ICONS, icons)
}
