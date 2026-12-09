//! The run / category / tags editor shared by custom workspaces and map
//! instances: the first version of the tagging system (see
//! `veyveytool_core::scope`).
use super::map::ScopeTarget;
use super::*;
use veyveytool_core::scope::{Scope, parse_tags};

pub(super) struct ScopeEdit {
    pub(super) target: ScopeTarget,
    pub(super) name: String,
    pub(super) run: String,
    pub(super) category: String,
    pub(super) tags: String,
    pub(super) games: Vec<String>,
}

impl Desktop {
    pub(super) fn begin_scope_edit(&mut self, target: ScopeTarget) {
        let (name, scope) = match target {
            ScopeTarget::Workspace(id) => match self.custom.get(id) {
                Some(w) => (w.name.clone(), w.scope()),
                None => return,
            },
            ScopeTarget::MapInstance(id) => {
                match self.maps.instances.entries.iter().find(|i| i.id == id) {
                    Some(i) => (i.name.clone(), i.scope.clone()),
                    None => return,
                }
            }
        };
        // Fresh inputs so the fields show this target's values.
        self.inputs.retain(|key, _| !key.contains("Scope"));
        self.scope_edit = Some(ScopeEdit {
            target,
            name,
            run: scope.run,
            category: scope.category,
            tags: scope.tags.join(", "),
            games: scope.games,
        });
    }

    pub(super) fn save_scope_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.scope_edit.take() else {
            return;
        };
        let scope = Scope {
            games: edit.games.clone(),
            run: edit.run.trim().chars().take(60).collect(),
            category: edit.category.trim().chars().take(60).collect(),
            tags: parse_tags(&edit.tags),
            run_id: None,
            save_id: None,
        };
        match edit.target {
            ScopeTarget::Workspace(id) => {
                if let Some(w) = self.custom.get_mut(id) {
                    let mut games = scope.games.into_iter();
                    w.game = games.next();
                    w.games = games.collect();
                    w.run = scope.run;
                    w.category = scope.category;
                    w.tags = scope.tags;
                }
                self.custom_revision += 1;
                self.schedule_custom_save(cx);
            }
            ScopeTarget::MapInstance(id) => {
                if let Some(i) = self.maps.instances.entries.iter_mut().find(|i| i.id == id) {
                    let name = edit.name.trim();
                    if !name.is_empty() {
                        i.name = name.chars().take(60).collect();
                    }
                    let run_id = i.scope.run_id.take();
                    let save_id = i.scope.save_id.take();
                    i.scope = Scope {
                        run_id,
                        save_id,
                        ..scope
                    };
                }
                if let Err(error) = self.maps.instances.save() {
                    self.set_status(format!("Save map notes: {error:#}"), true);
                }
            }
        }
    }

    pub(super) fn toggle_scope_game(&mut self, game: Game) {
        if let Some(edit) = &mut self.scope_edit {
            let id = veyveytool_core::route::game_id(game).to_string();
            if let Some(index) = edit.games.iter().position(|g| *g == id) {
                edit.games.remove(index);
            } else {
                edit.games.push(id);
            }
        }
    }

    /// The inline editor row, when editing `target`.
    pub(super) fn scope_editor(
        &mut self,
        target: ScopeTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let edit = self.scope_edit.as_ref().filter(|e| e.target == target)?;
        let (name, run, category, tags, games) = (
            edit.name.clone(),
            edit.run.clone(),
            edit.category.clone(),
            edit.tags.clone(),
            edit.games.clone(),
        );
        let context = self.context();
        let mut chips = row().gap_1().flex_wrap();
        for game in veyveytool_core::custom::GAMES {
            let on = games
                .iter()
                .any(|g| g == veyveytool_core::route::game_id(game));
            chips = chips.child(
                self.button(
                    format!("scope-game-{game:?}"),
                    veyveytool_core::custom::game_label(game),
                    Action::ScopeGame(game),
                    true,
                    cx,
                )
                .xsmall()
                .ghost()
                .selected(on)
                .tooltip(if on {
                    "Part of this run"
                } else {
                    "Add to this run (several games make a multi-game run)"
                }),
            );
        }
        let field = |this: &mut Self,
                     field: Field,
                     value: String,
                     placeholder: &'static str,
                     width: f32,
                     window: &mut Window,
                     cx: &mut Context<Self>| {
            div().w(px(width)).child(
                this.input(context, field, value, placeholder, window, cx)
                    .small(),
            )
        };
        let mut editor = row()
            .w_full()
            .gap_2()
            .flex_wrap()
            .p_2()
            .rounded_md()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER));
        if matches!(target, ScopeTarget::MapInstance(_)) {
            editor = editor.child(field(
                self,
                Field::ScopeName,
                name,
                "Instance name",
                160.,
                window,
                cx,
            ));
        }
        editor = editor
            .child(field(
                self,
                Field::ScopeRun,
                run,
                "Run, e.g. Marathon",
                170.,
                window,
                cx,
            ))
            .child(field(
                self,
                Field::ScopeCategory,
                category,
                "Category, e.g. All Bosses",
                190.,
                window,
                cx,
            ))
            .child(field(
                self,
                Field::ScopeTags,
                tags,
                "Tags: route, practice",
                170.,
                window,
                cx,
            ))
            .child(chips)
            .child(div().flex_1())
            .child(
                self.button("scope-save", "Save", Action::SaveScope, true, cx)
                    .small()
                    .primary(),
            )
            .child(
                self.button("scope-cancel", "Cancel", Action::CancelScope, true, cx)
                    .small()
                    .ghost(),
            );
        Some(editor.into_any_element())
    }
}
