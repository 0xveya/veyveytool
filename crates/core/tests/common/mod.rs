use std::{path::Path, sync::LazyLock};

/// Gives these tests an empty data folder of their own. Whatever reads or saves user data
/// needs it first, such as the service.
pub fn use_own_data() {
    static FOLDER: LazyLock<()> = LazyLock::new(|| {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(env!("CARGO_CRATE_NAME"));
        if folder.exists() {
            std::fs::remove_dir_all(&folder).unwrap();
        }
        veyveytool_storage::use_data_dir(folder).unwrap();
    });
    LazyLock::force(&FOLDER);
}
