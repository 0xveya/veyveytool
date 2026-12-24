//! Read-only lifecycle information for frontend polling and new-game workflows.
use {
    crate::{mem, offsets::Offset},
    veyveytool_memory::{
        attached,
        sys::{self, sys_error::SysResult},
    },
};

#[derive(Debug, Clone, Copy)]
pub struct Snapshot {
    pub pid: u32,
    pub loaded: bool,
    pub fading: bool,
    pub ready: bool,
    pub in_game_time_ms: i64,
}

impl Snapshot {
    /// Practice actions need a character in the world with the screen
    /// faded in; say which of the two is missing.
    pub fn ensure_ready(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.loaded, "Load a character first");
        anyhow::ensure!(self.ready, "Wait for the game to finish loading");
        Ok(())
    }
}

pub fn snapshot() -> SysResult<Snapshot> {
    mem::ensure_game()?;
    let game = mem::non_null(sys::read_pointer(Offset::GameDataMan.get()?))?;
    let loaded = crate::is_player_loaded();
    let menu = crate::utility::menu()?;
    let fading = sys::read::<u32>(menu + 0xb8u64)? != 0;
    let ready = loaded && !fading && sys::read::<u32>(menu + 0x258u64)? != 0;
    Ok(Snapshot {
        pid: attached::pid()?.as_u32(),
        loaded,
        fading,
        ready,
        in_game_time_ms: sys::read(game + 0xa4u64)?,
    })
}

/// The character's play time in milliseconds.
pub fn play_time() -> SysResult<u32> {
    let game = mem::non_null(sys::read_pointer(Offset::GameDataMan.get()?))?;
    sys::read(game + 0xa4u64)
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Transitions {
    pub loaded: bool,
    pub unloaded: bool,
    pub faded_in: bool,
    pub new_game: bool,
}

#[derive(Default)]
pub struct StateTracker {
    pid: Option<u32>,
    loaded: bool,
    faded_in: bool,
}

impl StateTracker {
    /// Call serially on each snapshot; reset the tracker on detach.
    pub fn observe(&mut self, snapshot: Snapshot) -> Transitions {
        if self.pid != Some(snapshot.pid) {
            *self = Self {
                pid: Some(snapshot.pid),
                ..Self::default()
            };
        }
        let loaded = snapshot.loaded && !self.loaded;
        let unloaded = !snapshot.loaded && self.loaded;
        if !snapshot.loaded {
            self.faded_in = false;
        }
        let faded_in = snapshot.loaded && snapshot.ready && !self.faded_in;
        if faded_in {
            self.faded_in = true;
        }
        self.loaded = snapshot.loaded;
        Transitions {
            loaded,
            unloaded,
            faded_in,
            new_game: loaded && (0..5000).contains(&snapshot.in_game_time_ms),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Snapshot, StateTracker};
    #[test]
    fn load_and_fade_edges_do_not_repeat_new_game_actions() {
        let mut tracker = StateTracker::default();
        let mut snapshot = Snapshot {
            pid: 1,
            loaded: false,
            fading: true,
            ready: false,
            in_game_time_ms: 0,
        };
        assert!(!tracker.observe(snapshot).new_game);
        snapshot.loaded = true;
        let edge = tracker.observe(snapshot);
        assert!(edge.loaded && edge.new_game && !edge.faded_in);
        assert!(!tracker.observe(snapshot).new_game);
        snapshot.fading = false;
        snapshot.ready = true;
        assert!(tracker.observe(snapshot).faded_in);
        assert!(!tracker.observe(snapshot).faded_in);
        snapshot.loaded = false;
        assert!(tracker.observe(snapshot).unloaded);
        snapshot.loaded = true;
        snapshot.in_game_time_ms = 6000;
        assert!(!tracker.observe(snapshot).new_game);
        snapshot.pid = 2;
        snapshot.in_game_time_ms = 0;
        assert!(tracker.observe(snapshot).new_game);
    }
}
