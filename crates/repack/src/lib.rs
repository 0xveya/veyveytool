//! Browse, extract, convert and repack FromSoftware containers and assets.
pub mod browse;
pub mod kind;
pub mod manifest;
pub mod open;
pub mod pack;

pub use browse::{ContainerEntry, TexturePreview, list_container, preview_dds, read_entry_chain};
pub use kind::{
    Capabilities, FileKind, classify_path, dcx_preset_name, inspect_capabilities, is_container_name,
};
pub use manifest::{Manifest, find_manifest, is_packable_path, read_manifest};
pub use open::{
    OpenOptions, OpenReport, ParamFormat, ScriptFormat, TextFormat, TextureFormat, open_bytes,
    open_file, open_paths, unpacked_folder_name,
};
pub use pack::{PackOptions, PackReport, is_inside_game_dir, pack_path, pack_paths};
pub use veyveytool_params::{Layout, paramdef::ParamDefSet};

#[cfg(test)]
mod tests;
