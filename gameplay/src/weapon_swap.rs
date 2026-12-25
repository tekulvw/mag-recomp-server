//! Exchanging the primary weapons of a player and a dead enemy (2.12 worlds,
//! `MAG_GAMEPLAY_V212_WEAPON_SCAVENGE=swap`); see `weapon_scavenge` for the
//! request and docs/retail-v212-integration.md for the behaviour.
#[cfg(test)]
use super::*;

#[cfg(test)]
#[path = "weapon_swap_tests.rs"]
mod tests;
