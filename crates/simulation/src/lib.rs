//! Whether the attacks of a boss reach the player and where both of them go, calculated the
//! way Elden Ring does it.
//!
//! Only the rules are here. What they work on comes from outside: the poses and hitboxes
//! from the game's files, and where everyone was from a recorded fight.
//!
//! [`VERSION`](veyveytool_fights::gaps::VERSION) has to go up with every change that can give
//! a recorded fight other results.
//!
//! Lengths are in metres, and `y` is up. A model faces along its negative `z`.
pub mod body;
pub mod boss;
pub mod capsule;
pub mod courses;
pub mod moving;
pub mod player;
pub mod recorded;
pub mod swings;
pub mod touch;
pub mod turning;
