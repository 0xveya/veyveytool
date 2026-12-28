//! Recorded boss fights, without any game or window code.
pub mod attacks;
pub mod attempt;
pub mod contact;
pub mod gaps;
pub mod health;
pub mod lengths;
pub mod movement;
pub mod openings;
pub mod player;
pub mod punishes;
pub mod record;
pub mod recorder;
pub mod rules;
pub mod share;
pub mod side;
pub mod track;
pub mod uses;
pub mod weapons;

/// Time in an attempt: the game's 10 MHz clock, from when the attempt began.
pub type Ticks = u64;
