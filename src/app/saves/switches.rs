//! What a save turns on or off in the game, like No Death.
use super::*;
use veyveytool_core::save_settings::{self, Setting};
use veyveytool_saves::{Loaded, Node, meta};
use widgets::card_title;

/// Settings by the game's id.
#[derive(Default)]
pub(super) struct Wanted {
    of: HashMap<&'static str, Of>,
}

#[derive(Default)]
struct Of {
    /// Those of the save in the game.
    now: Vec<Setting>,
    /// Those of the save that one replaced, for when it's put back.
    before: Vec<Setting>,
}

impl Wanted {
    /// What the game should have now, unless no save ever wanted anything.
    fn take(&mut self, loaded: Loaded) -> Option<(&'static str, Vec<Setting>)> {
        let id = loaded.game?;
        let of = self.of.entry(id).or_default();
        match loaded.settings {
            Some(settings) => of.before = std::mem::replace(&mut of.now, settings),
            None => std::mem::swap(&mut of.now, &mut of.before),
        }
        let is_new = !of.now.is_empty() || !of.before.is_empty();
        is_new.then(|| (id, of.now.clone()))
    }
}

/// A setting that applies to an entry.
struct Row {
    setting: Setting,
    /// The folder it's from, if it isn't the entry's own.
    from: Option<String>,
}

fn rows(view: &View, id: EntryId) -> Vec<Row> {
    let within: Vec<&Node> = std::iter::successors(view.node(id), |node| {
        node.parent.and_then(|at| view.nodes.get(at))
    })
    .collect();
    let settings = (within.iter()).map(|node| match &node.meta {
        Some(meta) => meta.settings.as_slice(),
        None => &[],
    });
    (meta::effective(settings).into_iter())
        .map(|(far, setting)| Row {
            setting: setting.clone(),
            from: (far > 0).then(|| within[far].name.clone()),
        })
        .collect()
}

impl Desktop {
    /// Have the game follow the save that was just put into it.
    pub(super) fn follow_loaded(&mut self, loaded: Loaded, cx: &mut Context<Self>) {
        let Some((id, settings)) = self.saves.wanted.take(loaded) else {
            return;
        };
        let Some(game) = LINK_GAMES.into_iter().find(|game| game_id(*game) == id) else {
            return;
        };
        let request = Request::SaveSettings(game, settings);
        if let Some(mock) = &mut self.mock {
            if let Some(status) = mock.handle(&request, game) {
                mock.apply(&mut self.snapshot, game);
                if !status.is_empty() {
                    self.saves_notice(status, false, cx);
                }
            }
        } else if let Err(error) = self.client.send(request) {
            self.set_status(format!("The save's settings: {error:#}"), true);
        }
    }

    pub(super) fn has_switches(&self) -> bool {
        self.saves_game().is_some()
    }

    /// Choose what the edited saves turn on.
    pub(super) fn pick_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (entries, Some(game)) = (self.edited(), self.saves_game()) else {
            return;
        };
        if entries.is_empty() {
            return;
        }
        let row = |title: String, detail: String, edits: Vec<Edit>| PickItem {
            title,
            detail,
            action: Action::Saves(SavesAction::Edit(entries.clone(), edits.into())),
            game: None,
        };
        let turn_on = |command: &str| Edit::Setting(Setting::new(command, true), true);
        let view = self.saves.view.clone();
        let have = |command: &str| {
            entries.iter().all(|id| {
                let meta = view.node(*id).and_then(|node| node.meta.as_ref());
                meta.is_some_and(|meta| meta.settings.iter().any(|own| own.command == command))
            })
        };
        let offered = || save_settings::offered(game).filter(|(_, command, _)| !have(command));
        let on: Vec<_> = offered()
            .filter(|(section, _, control)| self.is_on_now(game, *section, control))
            .collect();
        let mut items = Vec::new();
        if on.len() > 1 {
            let names: Vec<_> = on.iter().map(|(.., name)| name.to_string()).collect();
            items.push(row(
                "All that's on now".into(),
                names.join(", "),
                on.iter().map(|(_, command, _)| turn_on(command)).collect(),
            ));
        }
        items.extend(offered().map(|(section, command, name)| {
            row(
                name.to_string(),
                section.label().into(),
                vec![turn_on(command)],
            )
        }));
        self.open_picker(items, "Turn on with this save…", window, cx);
    }

    fn is_on_now(&self, game: Game, section: Section, control: &Control) -> bool {
        if self.snapshot.connection.is_none() || self.snapshot.game != Some(game) {
            return false;
        }
        let values = self.snapshot.values.iter().find(|(of, _)| *of == section);
        let at = (catalog::controls(game, section).iter())
            .position(|other| other.key() == control.key());
        let value = values.zip(at).and_then(|((_, values), at)| values.get(at));
        value.is_some_and(|value| value.as_deref() == Some("On"))
    }

    pub(super) fn save_switches(
        &self,
        view: &View,
        id: EntryId,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let rows = rows(view, id);
        let game = self.saves_game()?;
        if rows.is_empty() {
            return None;
        }
        let title = row()
            .child(card_title("When loaded").flex_1())
            .child(self.icon_button(
                "save-add-switch",
                "add",
                "Turn something on with this save",
                Action::Saves(SavesAction::PickSwitch),
                true,
                cx,
            ));
        let rows: Vec<_> = (rows.into_iter())
            .map(|row| self.switch_row(id, game, row, cx))
            .collect();
        Some(column().gap_1().child(title).children(rows))
    }

    fn switch_row(&self, id: EntryId, game: Game, of: Row, cx: &mut Context<Self>) -> Div {
        let command = &of.setting.command;
        let name = save_settings::name(game, command);
        let change = |edit| Action::Saves(SavesAction::Edit(Rc::new([id]), Rc::new([edit])));
        let switch = of.setting.on().map(|on| {
            let flip = change(Edit::Setting(Setting::new(command, !on), true));
            scale::switch(SharedString::from(format!("save-switch-{command}")))
                .accessibility_label(name.clone())
                .checked(on)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.action(flip.clone(), window, cx)),
                )
        });
        let remove = of.from.is_none().then(|| {
            self.icon_button(
                format!("save-switch-remove-{command}"),
                "close",
                format!("Leave {name} as it is"),
                change(Edit::Setting(of.setting.clone(), false)),
                true,
                cx,
            )
            .xsmall()
        });
        row()
            .h(dp(28.))
            .gap_2()
            .text_size(dp(13.))
            .child(label(name).flex_1().truncate())
            .children(of.from.map(|folder| {
                row()
                    .gap_1()
                    .max_w(dp(120.))
                    .child(icon("folder").size(dp(14.)).text_color(MUTED.rgb()))
                    .child(muted(folder).text_size(dp(12.)).truncate())
            }))
            .child(match switch {
                Some(switch) => switch.into_any_element(),
                None => muted(of.setting.value.clone()).into_any_element(),
            })
            // The switches stay in line without it.
            .child(remove.map_or_else(
                || div().size(dp(20.)).flex_shrink_0().into_any_element(),
                IntoElement::into_any_element,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Loaded, Setting, Wanted, fixture::Library, rows};
    use veyveytool_saves::meta::Edit;

    #[test]
    fn putting_a_save_back_brings_back_its_settings() {
        let mut wanted = Wanted::default();
        let mut load = |settings: Option<&[Setting]>| {
            wanted.take(Loaded {
                game: Some("elden-ring"),
                settings: settings.map(<[Setting]>::to_vec),
            })
        };
        let with = [Setting::new("no-death", true)];
        let some = |settings: &[Setting]| Some(("elden-ring", settings.to_vec()));
        assert_eq!(load(Some(&[])), None);
        assert_eq!(load(Some(&with)), some(&with));
        assert_eq!(load(None), some(&[]));
        assert_eq!(load(None), some(&with));
        assert_eq!(load(Some(&[])), some(&[]));
        assert_eq!(load(Some(&[])), None);
    }

    #[test]
    fn a_save_shows_what_its_folders_bring() {
        let mut library = Library::new();
        let folder = library.folder("Practice");
        let save = library.save(Some(folder), "a");
        for (entry, command, on) in [
            (folder, "no-death", true),
            (folder, "silent", true),
            (save, "silent", false),
        ] {
            let edit = Edit::Setting(Setting::new(command, on), true);
            (library.organizer)
                .update_metadata(entry, |map| edit.apply(map))
                .unwrap();
        }
        let view = library.view();
        let shown: Vec<_> = (rows(&view, save).into_iter())
            .map(|row| (row.setting.command, row.setting.value, row.from))
            .collect();
        let text = |text: &str| text.to_owned();
        assert_eq!(
            shown,
            [
                (text("silent"), text("off"), None),
                (text("no-death"), text("on"), Some(text("Practice"))),
            ]
        );
        assert_eq!(rows(&view, folder).len(), 2);
        // What the details show is what's done.
        let loaded = library.organizer.settings(save);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0], Setting::new("silent", false));
    }
}
