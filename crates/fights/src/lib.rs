//! Recorded boss fights, without any game or window code.
pub mod attempt;
pub mod contact;
pub mod health;
pub mod movement;
pub mod record;

/// Time in an attempt: the game's 10 MHz clock, from when the attempt began.
pub type Ticks = u64;
