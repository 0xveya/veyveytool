//! Switches a game forgets in a loading screen, and setting them again.

use {
    std::sync::{Mutex, PoisonError},
    veyveytool_memory::appdata::log_failed,
};

pub struct Switch {
    /// What it is called when it can't be set.
    pub name: &'static str,
    pub is_wanted: fn() -> bool,
    pub turn_on: fn() -> anyhow::Result<()>,
}

/// The switches a load hasn't got back yet.
#[derive(Default)]
pub struct Owed(Mutex<Vec<&'static Switch>>);

impl Owed {
    /// Turn on those that are wanted. What fails is owed.
    pub fn restore(&self, switches: &'static [Switch]) {
        let mut owed = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for switch in switches.iter().filter(|switch| (switch.is_wanted)()) {
            if let Err(error) = (switch.turn_on)() {
                log_failed(&format!("Restore {}", switch.name), Err(error));
                owed.push(switch);
            }
        }
    }

    /// Try again what is still owed and wanted.
    pub fn retry(&self) {
        let mut owed = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        owed.retain(|switch| (switch.is_wanted)() && (switch.turn_on)().is_err());
    }

    /// Owe nothing: the next load restores everything anyway.
    pub fn clear(&self) {
        let mut owed = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        owed.clear();
    }
}
