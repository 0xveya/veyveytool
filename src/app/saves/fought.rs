//! The recorded fights that were played from a save.
use super::*;
use crate::app::fights;
use veyveytool_saves::{Origin, Played};
use veyveytool_storage::{FoughtFrom, FoughtSave};

/// The only game whose fights are recorded.
const GAME: Game = Game::EldenRing;

#[derive(Default)]
pub(super) struct Fought {
    /// How often fights had changed when they were read, see
    /// [`Desktop::fights_changes`].
    read: Option<(u64, u64)>,
    saves: Vec<FoughtSave>,
    from: Vec<FoughtFrom>,
}

impl Fought {
    /// The bosses that were fought from the save with this stored id.
    fn of(&self, save: &str) -> impl Iterator<Item = &FoughtFrom> {
        let save = (self.saves.iter().find(|one| one.key == save)).map(|one| one.id);
        (self.from.iter()).filter(move |fought| Some(fought.save) == save)
    }
}

/// The end of a save's path. Where the file has the game's own name, the folder
/// says more than that.
pub(in crate::app) fn short_name(path: &str) -> String {
    let is_games = |file: &str| {
        let mut known = veyveytool_saves::games::KNOWN.iter();
        known.any(|known| file.starts_with(known.file))
    };
    match path.rsplit_once('/') {
        Some((folders, file)) if is_games(file) => {
            folders.rsplit('/').next().unwrap_or(folders).to_owned()
        }
        Some((_, file)) => file.to_owned(),
        None => path.to_owned(),
    }
}

impl Desktop {
    /// Reads which fights are from which save if any were added, and looks for
    /// the saves of those that aren't known to be from one.
    pub(in crate::app) fn follow_fights(&mut self, cx: &mut Context<Self>) {
        let now = self.fights_changes();
        if self.saves.fought.read == Some(now) || self.persistence.quitting {
            return;
        }
        self.saves.fought.read = Some(now);
        let invented = self.mock.is_some();
        let current = self.snapshot.fights.current;
        cx.spawn(async move |this, cx| {
            let read = cx.background_executor().spawn(async move {
                let Some(fights) = fights::store(invented)? else {
                    return anyhow::Ok(Default::default());
                };
                let mut unplaced = fights.unplaced(game_id(GAME))?;
                unplaced.retain(|one| Some(one.id) != current);
                Ok((unplaced, fights.saves()?, fights.fought_from()?))
            });
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                let (unplaced, saves, from) = match read {
                    Ok(read) => read,
                    Err(error) => {
                        return this.set_status(
                            format!("Read which saves were fought from: {error:#}"),
                            true,
                        );
                    }
                };
                (this.saves.fought.saves, this.saves.fought.from) = (saves, from);
                if !unplaced.is_empty() {
                    let played = unplaced.into_iter().map(|one| Played {
                        fight: one.id,
                        boss: one.boss_name,
                        character: one.player.name,
                        play_time: one.player.play_time,
                        began_at: one.began_at,
                    });
                    this.start_saves(cx);
                    (this.saves).send(veyveytool_saves::Request::Origins(
                        game_id(GAME),
                        played.collect(),
                    ));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn keep_origins(&mut self, origins: Vec<Origin>, cx: &mut Context<Self>) {
        if origins.is_empty() {
            return;
        }
        let origins = (origins.into_iter())
            .map(|origin| (origin.fight, origin.save.to_string(), origin.name))
            .collect();
        self.change_fights(move |fights| fights.place(origins), cx);
    }

    /// The save's entry in the library, by the number it has with the fights.
    pub(in crate::app) fn fought_save(&self, save: &FoughtSave) -> Option<EntryId> {
        self.saves.view.stored_as(&save.key)
    }

    /// The bosses that were fought from a save, to open their fights.
    pub(super) fn save_fights(&mut self, save: EntryId, cx: &mut Context<Self>) -> Option<Div> {
        if self.saves_game() != Some(GAME) {
            return None;
        }
        self.follow_fights(cx);
        let key = self.saves.view.stored_id(save)?.to_string();
        let rows: Vec<_> = (self.saves.fought.of(&key))
            .map(|fought| {
                let count = match fought.attempts {
                    1 => "1 fight".to_owned(),
                    many => format!("{many} fights"),
                };
                let show = fights::Edit::ShowFrom(fought.boss.clone(), fought.save);
                self.button(
                    format!("save-fought-{}", fought.boss),
                    "",
                    Action::Fights(show),
                    true,
                    cx,
                )
                .ghost()
                .small()
                .w_full()
                .accessibility_label(format!("{}, {count}", fought.boss_name))
                .child(
                    row()
                        .w_full()
                        .gap_2()
                        .child(label(fought.boss_name.clone()).truncate())
                        .child(div().flex_1())
                        .child(muted(count).flex_shrink_0()),
                )
            })
            .collect();
        let title = widgets::card_title("Boss fights");
        (!rows.is_empty()).then(|| column().gap_1().child(title).children(rows))
    }
}

#[cfg(test)]
mod tests {
    use super::{Fought, FoughtFrom, FoughtSave, short_name};

    #[test]
    fn a_save_is_called_what_the_user_called_it() {
        assert_eq!(short_name("no hit/fort gael/ER0000.sl2"), "fort gael");
        assert_eq!(short_name("no hit/ER0000.sl2_0"), "no hit");
        assert_eq!(short_name("ER0000.sl2"), "ER0000.sl2");
        assert_eq!(short_name("ng+7/Malenia"), "Malenia");
    }

    #[test]
    fn a_save_has_only_its_own_fights() {
        let save = |id, key: &str| FoughtSave {
            id,
            key: key.into(),
            name: String::new(),
        };
        let from = |save, boss: &str| FoughtFrom {
            save,
            boss: boss.into(),
            boss_name: String::new(),
            attempts: 1,
        };
        let fought = Fought {
            read: None,
            saves: vec![save(1, "a"), save(2, "b")],
            from: vec![from(1, "x"), from(2, "y"), from(1, "z")],
        };
        let of = |key| fought.of(key).map(|one| &*one.boss).collect::<Vec<_>>();
        assert_eq!(of("a"), ["x", "z"]);
        assert_eq!(of("b"), ["y"]);
        assert!(of("c").is_empty());
    }
}
