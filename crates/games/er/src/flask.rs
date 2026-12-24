//! Site of Grace flask actions, ported from TarnishedTool's FlaskService.
use crate::{
    event::execute_talk_command, ez_state::query, offsets::menu_man, pointer_cache::ResolvedPtr,
    utils::player_loaded_check,
};
use anyhow::{Result, ensure};
use std::time::{Duration, Instant};
use veyveytool_memory::{
    address::{ChainReadExt, Pointer},
    sys::{read, write},
};

const GOODS: i32 = 3;
const GOLDEN_SEED: i32 = 10010;
const SACRED_TEAR: i32 = 10020;
const CRIMSON: i32 = 1000;
const CERULEAN: i32 = 1050;
const MAX_TIER: i32 = 12;
const MAX_CHARGES: i32 = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Upgrade,
    AddCharge,
    Allot,
}

#[derive(Clone, Copy)]
enum Upgrade {
    Potency(i32),
    Charges { crimson: i32, cerulean: i32 },
}

/// A confirmation in the game. Poll on the game worker until answered or unloaded.
pub struct Pending {
    upgrade: Upgrade,
    tier: i32,
    result: Pointer,
    deadline: Instant,
}

fn dialog_result() -> Result<Pointer> {
    let popup = ResolvedPtr::MenuMan
        .get()
        .read_ptr(menu_man::popup_menu())?;
    ensure!(!popup.is_null(), "Flask dialog unavailable");
    Ok(popup + menu_man::DIALOG_RESULT)
}

fn message(text: i32) -> Result<()> {
    execute_talk_command(17, &[7, text, 1, 0, 1], 0)
}

fn has(id: i32) -> Result<bool> {
    Ok(query(&[16, GOODS, id])? == 1)
}

fn has_at_least(id: i32, count: i32) -> Result<bool> {
    Ok(query(&[47, GOODS, id, 4, count, 0])? == 1)
}

fn change(id: i32, amount: i32) -> Result<()> {
    execute_talk_command(52, &[GOODS, id, amount], 0)
}

fn replace(from: i32, to: i32) -> Result<()> {
    execute_talk_command(59, &[from, to, 1], 0)
}

fn allocation(kind: i32) -> Result<i32> {
    let charges = query(&[109, kind])?;
    ensure!(
        (0..=MAX_CHARGES).contains(&charges),
        "Invalid flask allocation"
    );
    Ok(charges)
}

// Each tier has two goods IDs per colour, empty and charged.
fn flask_tier() -> Result<Option<i32>> {
    for tier in 0..=MAX_TIER {
        let id = CRIMSON + 2 * tier;
        if has(id)? || has(id + 1)? {
            return Ok(Some(tier));
        }
    }
    Ok(None)
}

fn seed_cost(total: i32) -> i32 {
    ((total - 4) / 2 + 1).clamp(1, 5)
}

impl Action {
    pub fn begin(self) -> Result<Option<Pending>> {
        player_loaded_check()?;
        let upgrade = match self {
            Self::Allot => {
                execute_talk_command(105, &[], 0)?;
                return Ok(None);
            }
            Self::Upgrade => Upgrade::Potency(query(&[110])?),
            Self::AddCharge => Upgrade::Charges {
                crimson: allocation(0)?,
                cerulean: allocation(1)?,
            },
        };
        let Some(tier) = flask_tier()? else {
            message(13040150)?;
            return Ok(None);
        };
        let text = match upgrade {
            Upgrade::Potency(level) => {
                ensure!(level >= 0, "Invalid flask level");
                if level > 13 || tier == MAX_TIER {
                    message(13040000)?;
                    return Ok(None);
                }
                20011001
            }
            Upgrade::Charges { crimson, cerulean } => {
                if crimson + cerulean >= MAX_CHARGES {
                    message(13040120)?;
                    return Ok(None);
                }
                20011010 + seed_cost(crimson + cerulean)
            }
        };
        let result = dialog_result()?;
        write(result, -1i32)?;
        execute_talk_command(17, &[8, text, 3, 4, 2], 0)?;
        Ok(Some(Pending {
            upgrade,
            tier,
            result,
            deadline: Instant::now() + Duration::from_secs(30),
        }))
    }
}

impl Pending {
    fn answer(&self) -> Result<Option<bool>> {
        if Instant::now() >= self.deadline || dialog_result()? != self.result {
            return Ok(Some(false));
        }
        Ok(match read::<i32>(self.result)? {
            -1 => None,
            result => Some(result == 1),
        })
    }

    /// Returns a final status when the dialog closes. Never retry a failed write.
    pub fn poll(&self) -> Result<Option<&'static str>> {
        player_loaded_check()?;
        match self.answer()? {
            None => return Ok(None),
            Some(false) => return Ok(Some("Flask upgrade cancelled")),
            Some(true) => {}
        }
        let id = CRIMSON + 2 * self.tier;
        ensure!(
            has(id)? || has(id + 1)?,
            "Flask changed during confirmation"
        );
        match self.upgrade {
            Upgrade::Potency(level) => {
                ensure!(
                    query(&[110])? == level,
                    "Flask level changed during confirmation"
                );
                if !has(SACRED_TEAR)? {
                    message(20011000)?;
                    return Ok(Some("No Sacred Tears"));
                }
                execute_talk_command(109, &[level + 1], 0)?;
                change(SACRED_TEAR, -1)?;
                for base in [CRIMSON, CERULEAN] {
                    for variant in [0, 1] {
                        let old = base + self.tier * 2 + variant;
                        if has(old)? {
                            replace(old, old + 2)?;
                        }
                    }
                }
                sync_charges(self.tier + 1)?;
                message(13040020)?;
                Ok(Some("Flasks upgraded"))
            }
            Upgrade::Charges { crimson, cerulean } => {
                ensure!(
                    allocation(0)? == crimson && allocation(1)? == cerulean,
                    "Flask allocation changed during confirmation"
                );
                let cost = seed_cost(crimson + cerulean);
                if !has_at_least(GOLDEN_SEED, cost)? {
                    message(20011010)?;
                    return Ok(Some("Not enough Golden Seeds"));
                }
                change(GOLDEN_SEED, -cost)?;
                execute_talk_command(108, &[crimson + 1, 0], 0)?;
                sync_charges(self.tier)?;
                message(13040140)?;
                Ok(Some("Flask charge added"))
            }
        }
    }
}

fn sync_charges(tier: i32) -> Result<()> {
    for (kind, base) in [(0, CRIMSON), (1, CERULEAN)] {
        let count = allocation(kind)?;
        // Replacing the empty variant requests one charge.
        if count == 0 {
            continue;
        }
        let empty = base + tier * 2;
        if has(empty)? {
            replace(empty, empty + 1)?;
        }
        for added in 0..=count {
            if has_at_least(empty + 1, count)? {
                break;
            }
            ensure!(added < count, "Could not refill flasks");
            change(empty + 1, 1)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offsets::module_offsets::BasePointer;
    use veyveytool_memory::{
        address::Address,
        game_version::{EldenRingVersion::*, GameVersion},
        testing::FakeGame,
    };

    #[test]
    fn only_a_current_dialog_can_confirm_an_upgrade() {
        for (version, offset) in [(Version1_2_0, 0x78), (Version2_7_2, 0x80)] {
            let (base, mut game) = FakeGame::new(GameVersion::EldenRing(version))
                .run(|| BasePointer::MenuMan.u64_address());
            game.put(base, 0x10000u64);
            game.put(0x10000 + offset, 0x20000u64);
            game.put(0x201a0, -1i32);
            game.run(|| {
                let mut dialog = Pending {
                    upgrade: Upgrade::Potency(1),
                    tier: 0,
                    result: dialog_result().unwrap(),
                    deadline: Instant::now() + Duration::from_secs(30),
                };
                assert_eq!(dialog.result, 0x201a0);
                assert_eq!(dialog.answer().unwrap(), None);
                write(dialog.result, 0i32).unwrap();
                assert_eq!(dialog.answer().unwrap(), Some(false));
                write(dialog.result, 1i32).unwrap();
                assert_eq!(dialog.answer().unwrap(), Some(true));
                write(0x10000 + offset, 0x30000u64).unwrap();
                assert_eq!(dialog.answer().unwrap(), Some(false));
                write(0x10000 + offset, 0x20000u64).unwrap();
                dialog.deadline = Instant::now();
                assert_eq!(dialog.answer().unwrap(), Some(false));
            });
        }
    }

    #[test]
    fn golden_seed_cost_rises_every_two_charges() {
        assert_eq!(
            [4, 5, 6, 7, 8, 9, 10, 11, 12, 13].map(seed_cost),
            [1, 1, 2, 2, 3, 3, 4, 4, 5, 5]
        );
    }
}
