//! What a save is about: reading it from the game, setting it by hand, and
//! filtering by it.
use super::*;
use veyveytool_core::facts::Facts;
use veyveytool_runs::Run;
use veyveytool_saves::{
    Describe,
    filter::{self, Filter},
    keys::Extra,
    meta::{Edit, FieldEdit, KNOWN_FIELDS, Pair, TAG_KEY, field_key, parse_tags},
};

/// How a field is called.
pub(super) fn field_name(key: &str) -> String {
    match key {
        "ng" => "NG+".into(),
        _ => {
            let text = key.replace('-', " ");
            let mut chars = text.chars();
            let first = chars.next().map(|first| first.to_uppercase().to_string());
            first.unwrap_or_default() + chars.as_str()
        }
    }
}

/// How a field's value is written.
pub(super) fn field_value(key: &str, value: &str) -> String {
    match (key, value.parse::<u32>()) {
        ("ng", Ok(0)) => "NG".into(),
        ("ng", Ok(1)) => "NG+".into(),
        ("ng", Ok(cycle)) => format!("NG+{cycle}"),
        _ => value.to_owned(),
    }
}

/// How what's typed as a field's value is stored: `ng+2` as the number it's
/// compared by.
fn typed_value(key: &str, text: &str) -> String {
    match text.to_lowercase().strip_prefix("ng") {
        Some(cycle) if key == "ng" => match cycle.trim_start_matches('+') {
            "" if cycle.is_empty() => "0".to_owned(),
            "" => "1".to_owned(),
            number => number.to_owned(),
        },
        _ => text.to_owned(),
    }
}

pub(super) fn pair_of(run: &Run, split: Option<&veyveytool_runs::Split>) -> Pair {
    Pair {
        run: run.key.clone(),
        run_name: run.name.clone(),
        split: split.map(|split| split.key.clone()).unwrap_or_default(),
        split_name: split.map(|split| split.name.clone()).unwrap_or_default(),
    }
}

/// Edits of these entries, as one row of a picker.
fn edit_row(entries: &Rc<[EntryId]>, title: String, detail: String, edits: Vec<Edit>) -> PickItem {
    PickItem {
        title,
        detail,
        action: Action::Saves(SavesAction::Edit(entries.clone(), edits.into())),
        game: None,
    }
}

impl Desktop {
    /// The run that's open, if it wasn't deleted.
    pub(super) fn open_run(&self) -> Option<&Run> {
        self.saves.runs.get(self.saves.run.as_deref()?)
    }

    /// What the attached game says right now, if it's the game whose saves are
    /// shown. The rest of it follows as [`Request::Detected`] under the token.
    ///
    /// [`Request::Detected`]: veyveytool_saves::Request::Detected
    pub(super) fn describe_game(
        &mut self,
        game: Option<Game>,
        with_run: bool,
        cx: &mut Context<Self>,
    ) -> Describe {
        let preferences = self.saves.preferences;
        let with_run = with_run && preferences.add_to_run;
        self.describe_as(game, with_run, preferences.describe, cx)
    }

    pub(super) fn describe_as(
        &mut self,
        game: Option<Game>,
        with_run: bool,
        with_game: bool,
        cx: &mut Context<Self>,
    ) -> Describe {
        let run = (self.open_run().filter(|_| with_run)).filter(|run| {
            // A run of another game isn't what's played.
            run.game.is_empty() || game.is_none_or(|game| game_id(game) == run.game)
        });
        let split =
            (run.zip(self.saves.run_list.split.as_deref())).and_then(|(run, key)| run.split(key));
        // Without a chosen split it's the one whose boss is next, if the game
        // can tell.
        let open_run = run.filter(|_| split.is_none()).cloned();
        let pairs: Vec<_> = (run.filter(|_| split.is_some()))
            .map(|run| pair_of(run, split))
            .into_iter()
            .collect();
        let (snapshot, links) = if with_game {
            self.capture_game(game)
        } else {
            Default::default()
        };
        let mut describe = Describe {
            token: 0,
            snapshot,
            links,
            pairs,
        };
        let facts = describe.snapshot.is_some().then(|| self.ask_facts());
        let Some(facts) = facts.flatten() else {
            describe
                .pairs
                .extend(open_run.map(|run| pair_of(&run, None)));
            return describe;
        };
        self.saves.token += 1;
        let token = self.saves.token;
        describe.token = token;
        cx.spawn(async move |this, cx| {
            // Nothing comes back if the player isn't loaded anymore.
            let facts = facts.await.unwrap_or_default();
            let pair = open_run.map(|run| {
                let split = veyveytool_core::saves::next_split(&run, &facts.alive);
                pair_of(&run, split)
            });
            let _ = this.update(cx, |this, _| {
                this.saves.send(veyveytool_saves::Request::Detected {
                    token,
                    facts: facts.fields,
                    killed: facts.killed,
                    pair,
                });
            });
        })
        .detach();
        describe
    }

    fn ask_facts(&self) -> Option<tokio::sync::oneshot::Receiver<Facts>> {
        let (reply, facts) = tokio::sync::oneshot::channel();
        if self.mock.is_some() {
            let _ = reply.send(mock::facts(self.snapshot.game?));
        } else {
            self.client.send(Request::Facts(reply)).ok()?;
        }
        Some(facts)
    }

    /// The fields the last poll of the game already knows.
    pub(super) fn known_facts(
        &mut self,
        game: Game,
        place: Option<&str>,
    ) -> std::collections::BTreeMap<String, String> {
        let cycle = Section::ALL.into_iter().find_map(|section| {
            ["New Game", "New Game Cycle", "Clear Count"]
                .into_iter()
                .find_map(|name| self.game_value(game, section, name))
        });
        let area = place.and_then(|place| self.area_of_place(game, place));
        [("ng", cycle), ("area", area)]
            .into_iter()
            .filter_map(|(key, value)| Some((key.to_owned(), value?)))
            .collect()
    }

    pub(super) fn edit_entries(&mut self, entries: &[EntryId], edits: &[Edit]) {
        if !entries.is_empty() {
            self.saves.send(veyveytool_saves::Request::Edit(
                entries.to_vec(),
                edits.to_vec(),
            ));
        }
    }

    /// The entries an edit is for: in a run, only the highlighted save row;
    /// in the tree, all marked entries when any are marked, else the selected entry.
    pub(super) fn edited(&self) -> Rc<[EntryId]> {
        if self.open_run().is_some() {
            return match &self.saves.run_list.row {
                Some(runs::RunRow::Save { save, .. }) if self.saves.view.node(*save).is_some() => {
                    Rc::from([*save])
                }
                _ => Rc::from([]),
            };
        }
        self.saves.targets().into()
    }

    /// Whether every one of these entries has something already.
    fn all_have(
        &self,
        entries: &[EntryId],
        has: impl Fn(&veyveytool_saves::meta::Meta) -> bool,
    ) -> bool {
        entries.iter().all(|id| {
            let node = self.saves.view.node(*id);
            node.and_then(|node| node.meta.as_deref()).is_some_and(&has)
        })
    }

    pub(super) fn pick_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.edited();
        if entries.is_empty() {
            return;
        }
        let tags = self.saves.view.values.get(TAG_KEY).cloned();
        let items = (tags.into_iter().flatten())
            .map(|tag| {
                let tagged = self.all_have(&entries, |meta| meta.tags.contains(&tag));
                let detail = if tagged { "Remove" } else { "Tag" };
                let edits = vec![Edit::Tag(tag.clone(), !tagged)];
                edit_row(&entries, format!("#{tag}"), detail.into(), edits)
            })
            .collect();
        let typed = move |text: &str| {
            let tags = parse_tags(text);
            let title: Vec<_> = tags.iter().map(|tag| format!("#{tag}")).collect();
            let edits = tags.into_iter().map(|tag| Edit::Tag(tag, true)).collect();
            (!title.is_empty())
                .then(|| edit_row(&entries, title.join(" "), "New tag".into(), edits))
        };
        self.open_combo(items, "Tag…", typed, window, cx);
    }

    /// Choose which detail to set.
    pub(super) fn pick_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edited().is_empty() {
            return;
        }
        let used = self.saves.view.values.keys().cloned();
        let mut keys: Vec<String> = KNOWN_FIELDS.map(str::to_owned).into();
        keys.extend(used.filter(|key| key != TAG_KEY && !KNOWN_FIELDS.contains(&key.as_str())));
        let row = |key: String, detail: &str| PickItem {
            title: field_name(&key),
            detail: detail.into(),
            action: Action::Saves(SavesAction::PickValue(key)),
            game: None,
        };
        let items = keys.into_iter().map(|key| row(key, "")).collect();
        let typed = move |text: &str| {
            let key = field_key(text);
            // `tag` would be confused with the tags in a filter.
            (!key.is_empty() && key != TAG_KEY).then(|| row(key, "New detail"))
        };
        self.open_combo(items, "Detail to set…", typed, window, cx);
    }

    pub(super) fn pick_value(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.edited();
        if entries.is_empty() {
            return;
        }
        let view = self.saves.view.clone();
        let field = |edit| vec![Edit::Field(key.to_owned(), edit)];
        let metas: Vec<_> = (entries.iter())
            .filter_map(|id| view.node(*id)?.meta.as_deref())
            .collect();
        let mut items = Vec::new();
        let mut listed = std::collections::HashSet::new();
        // Going back to what was detected comes first.
        let detected = metas.iter().find_map(|meta| {
            let taken = meta.snapshot.as_ref()?;
            taken.facts.get(key).cloned()
        });
        if let Some(value) = &detected {
            listed.insert(value.clone());
            items.push(edit_row(
                &entries,
                field_value(key, value),
                "Detected".into(),
                field(FieldEdit::Reset),
            ));
        }
        for value in view.values.get(key).into_iter().flatten() {
            if listed.insert(value.clone()) {
                items.push(edit_row(
                    &entries,
                    field_value(key, value),
                    "Used before".into(),
                    field(FieldEdit::Set(value.clone())),
                ));
            }
        }
        for (value, detail) in self.values_of_game(key) {
            if listed.insert(value.clone()) {
                items.push(edit_row(
                    &entries,
                    field_value(key, &value),
                    detail.into(),
                    field(FieldEdit::Set(value)),
                ));
            }
        }
        if metas.iter().any(|meta| meta.field(key).is_some()) {
            // A detected value has to be hidden, or it would come back.
            let edit = if detected.is_some() {
                FieldEdit::Hide
            } else {
                FieldEdit::Reset
            };
            items.push(edit_row(
                &entries,
                "None".into(),
                String::new(),
                field(edit),
            ));
        }
        let key = key.to_owned();
        let typed = move |text: &str| {
            (!text.is_empty()).then(|| {
                let value = typed_value(&key, text);
                let edit = Edit::Field(key.clone(), FieldEdit::Set(value.clone()));
                edit_row(
                    &entries,
                    field_value(&key, &value),
                    field_name(&key),
                    vec![edit],
                )
            })
        };
        self.open_combo(items, "Value…", typed, window, cx);
    }

    /// What a field can be in the library's game.
    fn values_of_game(&mut self, key: &str) -> Vec<(String, &'static str)> {
        let Some(game) = self.saves_game() else {
            return Vec::new();
        };
        match key {
            "boss" => (veyveytool_core::facts::boss_names(game).into_iter())
                .map(|boss| (boss, "Boss"))
                .collect(),
            "area" => (self.areas(game).into_iter())
                .map(|area| (area, "Area"))
                .collect(),
            "weapon" => library::entries(game, Library::Items)
                .into_iter()
                .filter(|item| item.detail == "Weapons")
                .map(|item| (item.name, "Weapon"))
                .collect(),
            "ng" => (0..8).map(|cycle| (cycle.to_string(), "")).collect(),
            _ => Vec::new(),
        }
    }

    /// Choose the run, or a split of one, the selection is for.
    pub(super) fn pick_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.edited();
        if entries.is_empty() {
            return;
        }
        let runs: Vec<Run> = self.game_runs().cloned().collect();
        let mut items = Vec::new();
        // The open run's splits are the likely ones.
        let is_open = |run: &&Run| Some(&run.key) == self.saves.run.as_ref();
        let (open, others): (Vec<_>, Vec<_>) = runs.iter().partition(is_open);
        for run in open.into_iter().chain(others) {
            let splits = run.splits.iter().map(Some).chain([None]);
            items.extend(splits.map(|split| {
                let pair = pair_of(run, split);
                let paired = self.all_have(&entries, |meta| {
                    (meta.runs.iter()).any(|own| own.run == pair.run && own.split == pair.split)
                });
                let title = split.map_or("Whole run", |split| &split.name).to_owned();
                let detail = if paired {
                    format!("{} · Remove", run.name)
                } else {
                    run.name.clone()
                };
                edit_row(&entries, title, detail, vec![Edit::Pair(pair, !paired)])
            }));
        }
        if items.is_empty() {
            return self.saves_action(SavesAction::NewRun, window, cx);
        }
        self.open_picker(items, "Split or run…", window, cx);
    }

    /// Everything there's to filter by.
    pub(super) fn pick_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut items = Vec::new();
        let row = |title: String, detail: String, part: String| PickItem {
            title,
            detail,
            action: Action::Saves(SavesAction::AddFilter(part)),
            game: None,
        };
        for (key, values) in &self.saves.view.values {
            items.extend(values.iter().map(|value| {
                let (title, detail) = if key == TAG_KEY {
                    (format!("#{value}"), "Tag".to_owned())
                } else {
                    (field_value(key, value), field_name(key))
                };
                row(title, detail, filter::part(key, value))
            }));
        }
        for (what, title) in [("note", "Has a note"), ("link", "Has a link")] {
            items.push(row(title.into(), String::new(), format!("has:{what}")));
        }
        let typed = move |text: &str| {
            (!text.is_empty()).then(|| row(text.to_owned(), "Filter".into(), text.to_owned()))
        };
        self.open_combo(items, "Filter by…", typed, window, cx);
    }

    pub(in crate::app) fn filter_saves(&mut self, text: String) {
        self.saves.filter = text;
        let view = self.saves.view.clone();
        let filter = Filter::parse(&self.saves.filter);
        self.saves.tree.filter(&view, filter);
        self.saves.selected_changed();
        if let (Some(row), Some(scroll)) = (self.saves.tree.row(), self.ui.lists.get("saves")) {
            scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
    }

    pub(super) fn add_filter(&mut self, part: &str) {
        let filter = self.saves.filter.trim();
        if filter.split_whitespace().any(|own| own == part) {
            return;
        }
        let text = format!("{filter} {part}").trim().to_owned();
        self.filter_saves(text);
    }

    pub(super) fn saves_extra(
        &mut self,
        extra: Extra,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match extra {
            Extra::Filter if self.saves.run.is_none() => {
                let narrow = self.saves.room.get().width < dp(760.);
                if narrow && self.saves.filter.is_empty() {
                    self.pick_filter(window, cx);
                } else {
                    self.focus_field(Field::SavesFilter, window, cx);
                }
            }
            Extra::Filter => {}
            Extra::Tag => self.pick_tag(window, cx),
            Extra::Field => self.pick_field(window, cx),
            Extra::Run => self.pick_run(window, cx),
            Extra::Icon => {
                let view = &self.saves.view;
                let things = (self.edited().iter())
                    .filter_map(|id| veyveytool_saves::icons::entry(view, *id))
                    .collect();
                self.pick_icon(things, window, cx);
            }
            Extra::Runs => self.open_window(List::Runs, false, window, cx),
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{field_value, typed_value};

    #[test]
    fn typed_cycles_are_stored_as_numbers_and_shown_as_typed() {
        for (typed, stored, shown) in [
            ("ng", "0", "NG"),
            ("NG+", "1", "NG+"),
            ("ng+3", "3", "NG+3"),
            ("2", "2", "NG+2"),
        ] {
            assert_eq!(typed_value("ng", typed), stored);
            assert_eq!(field_value("ng", stored), shown);
        }
        // Only the cycle is written like that.
        assert_eq!(typed_value("area", "NG tower"), "NG tower");
        assert_eq!(field_value("level", "1"), "1");
        assert_eq!(field_value("ng", "many"), "many");
    }
}
