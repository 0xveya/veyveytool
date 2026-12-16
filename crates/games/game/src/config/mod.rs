pub mod attach;

use {
    serde::{Deserialize, Serialize},
    std::path::PathBuf,
    veyveytool_memory::appdata::AppDataError,
};

pub trait Config: Serialize + for<'a> Deserialize<'a> + Default + Clone {
    fn get_path() -> Result<PathBuf, AppDataError>;
    fn read() -> Result<Self, AppDataError>
    where
        Self: Sized;
    fn write(&self) -> Result<(), AppDataError>;
    fn update<F>(modifier: F) -> Result<(), AppDataError>
    where
        F: FnOnce(&mut Self);
}
