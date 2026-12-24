//! The enemy list: pinned first, then bosses, then everyone else.
use super::super::*;
use gpui::component::{VirtualListScrollHandle, v_virtual_list};
use std::collections::BTreeSet;
use std::rc::Rc;
use veyveytool_inspector::{Enemy, SearchMatch};

/// A search result with the key its pin and notes use.
struct Row<'a> {
    enemy: &'a Enemy,
    name: String,
    key: String,
}

struct Group<'a> {
    label: &'static str,
    pinned: bool,
    rows: Vec<Row<'a>>,
}

/// A line of the list as it is drawn, which happens only for those in view.
enum Line {
    Group {
        label: &'static str,
        count: usize,
    },
    Enemy {
        /// Which group it is in, as a pinned enemy's row looks different.
        group: &'static str,
        pinned: bool,
        id: u32,
        name: String,
        key: String,
        /// Another enemy has the same name.
        shares_name: bool,
    },
}

impl Line {
    fn height(&self) -> Pixels {
        dp(match self {
            Self::Group { .. } => 26.,
            Self::Enemy { .. } => 50.,
        })
    }
}

struct ListFilter<'a> {
    pinned: Option<&'a BTreeSet<String>>,
    bosses_only: bool,
    searching: bool,
}

/// Sort results into groups, keeping their order. "Bosses" also hides enemies
/// without AI, but a search finds regular enemies and pins always show.
fn group_enemies<'a>(
    hits: Vec<SearchMatch<'a>>,
    filter: &ListFilter<'_>,
    has_ai: impl Fn(&Enemy) -> bool,
) -> [Group<'a>; 3] {
    let group = |label, pinned| Group {
        label,
        pinned,
        rows: Vec::new(),
    };
    let mut groups = [
        group("Pinned", true),
        group("Bosses", false),
        group("Enemies", false),
    ];
    for SearchMatch { enemy, name, .. } in hits {
        let key = enemy.key();
        let index = if filter.pinned.is_some_and(|pinned| pinned.contains(&key)) {
            0
        } else if filter.bosses_only && ((!enemy.boss && !filter.searching) || !has_ai(enemy)) {
            continue;
        } else if enemy.boss {
            1
        } else {
            2
        };
        groups[index].rows.push(Row { enemy, name, key });
    }
    groups
}

/// The groups with a heading each, leaving out empty ones.
fn lines(groups: [Group<'_>; 3], enemies: &[Enemy]) -> Vec<Line> {
    let mut named = HashMap::<&str, usize>::new();
    for enemy in enemies {
        for (at, name) in enemy.names.iter().enumerate() {
            if !enemy.names[..at].contains(name) {
                *named.entry(name).or_default() += 1;
            }
        }
    }
    let mut lines = Vec::new();
    for group in groups.into_iter().filter(|group| !group.rows.is_empty()) {
        lines.push(Line::Group {
            label: group.label,
            count: group.rows.len(),
        });
        lines.extend(group.rows.into_iter().map(|row| Line::Enemy {
            group: group.label,
            pinned: group.pinned,
            id: row.enemy.id,
            shares_name: named.get(row.name.as_str()).is_some_and(|count| *count > 1),
            name: row.name,
            key: row.key,
        }));
    }
    lines
}

/// "c5320 · NPC 532000 · AI 532000, 532001".
fn enemy_details(enemy: &Enemy) -> String {
    let mut text = enemy.model();
    if let Some(npc) = enemy.npc_param {
        text.push_str(&format!(" · NPC {npc}"));
    }
    if !enemy.battle_ids.is_empty() {
        let ids: Vec<_> = enemy.battle_ids.iter().map(u32::to_string).collect();
        text.push_str(&format!(" · AI {}", ids.join(", ")));
    }
    text
}

/// What tells apart enemies that share a name.
fn enemy_hint(enemy: &Enemy) -> String {
    enemy
        .npc_param
        .map(|npc| format!("NPC {npc}"))
        .unwrap_or_else(|| enemy.model())
}

fn group_header(label: &'static str, count: usize) -> Div {
    row()
        .size_full()
        .px_3()
        .bg(rgb(SURFACE))
        .border_b_1()
        .border_color(rgb(DIVIDER))
        .child(
            muted(label)
                .text_size(dp(11.))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(div().flex_1())
        .child(muted(format!("{count}")).text_size(dp(10.)))
}

impl Desktop {
    pub(in crate::app::inspector) fn enemies_view(
        &mut self,
        context: FeatureContext,
        title: Title,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let catalog = match self.inspector.enemies.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => catalog.clone(),
            Some(Load::Failed(error)) => return self.catalog_error(title, error, cx),
            _ => {
                return column()
                    .p_3()
                    .child(muted(format!("Reading {}…", title.label())))
                    .into_any_element();
            }
        };
        let filter = self.workspace.ensure(context).filter.to_lowercase();
        let bosses_only = self.inspector.enemies.bosses_only;
        let groups = group_enemies(
            catalog.search(&filter),
            &ListFilter {
                pinned: self.inspector.enemies.pinned.get(&title),
                bosses_only,
                searching: !filter.is_empty(),
            },
            |enemy| catalog.has_ai(enemy),
        );
        let shown: usize = groups.iter().map(|group| group.rows.len()).sum();
        let scroll = self
            .ui
            .scrolls
            .entry(format!("inspector-enemies-{title:?}"))
            .or_default()
            .clone();
        let list = if shown == 0 {
            div()
                .p_3()
                .child(self.no_matches(context, Field::Filter, cx))
                .into_any_element()
        } else {
            let lines = lines(groups, &catalog.enemies);
            let sizes = lines.iter().map(|line| size(px(0.), line.height()));
            v_virtual_list(
                cx.entity(),
                SharedString::from(format!("inspector-enemy-list-{title:?}")),
                Rc::new(sizes.collect()),
                move |this, range, _, cx| {
                    (lines[range].iter())
                        .map(|line| this.enemy_line(title, &catalog, line, cx))
                        .collect()
                },
            )
            .track_scroll(&VirtualListScrollHandle::from(scroll.clone()))
            .into_any_element()
        };
        column()
            .size_full()
            .child(self.installation_selector(title, cx))
            .child(
                row()
                    .flex_shrink_0()
                    .gap_1()
                    .p_2()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .child(self.chip(
                        "bosses-only",
                        "Bosses",
                        InspectorAction::BossesOnly(true),
                        bosses_only,
                        cx,
                    ))
                    .child(self.chip(
                        "all-enemies",
                        "All",
                        InspectorAction::BossesOnly(false),
                        !bosses_only,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(muted(format!("{shown}")).text_size(dp(11.))),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .vertical_scrollbar(&scroll),
            )
            .into_any_element()
    }

    /// Why the catalog didn't load, with the way to fix it.
    fn catalog_error(&self, title: Title, error: &str, cx: &Context<Self>) -> AnyElement {
        let has_install = self.chosen_installation(title).is_some();
        let fix = if has_install {
            self.button(
                "inspector-reload",
                "Retry",
                Action::Inspector(EncounterAction::Reload.of(title)),
                true,
                cx,
            )
        } else {
            self.button(
                "inspector-open-games",
                "Open Games settings",
                Action::SettingsPage(views::SettingsPage::Games),
                true,
                cx,
            )
        };
        column()
            .p_3()
            .gap_2()
            .when(has_install, |col| {
                col.child(self.installation_selector(title, cx))
            })
            .child(muted(error.to_owned()))
            .child(fix.small())
            .into_any_element()
    }

    fn enemy_line(
        &self,
        title: Title,
        catalog: &Catalog,
        line: &Line,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (group, pinned, id, name, key, shares_name) = match line {
            Line::Group { label, count } => {
                return group_header(label, *count).into_any_element();
            }
            Line::Enemy {
                group,
                pinned,
                id,
                name,
                key,
                shares_name,
            } => (*group, *pinned, *id, name, key, *shares_name),
        };
        let Some(enemy) = catalog.encounter(id) else {
            return div().into_any_element();
        };
        let accent = self.ui.appearance.accent();
        let selected = self.inspector.enemies.selected.get(&title) == Some(&id);
        let notes = (self.inspector.notes.book.notes.iter())
            .filter(|note| note.is_for(title.short(), enemy.chr, key))
            .count();
        div()
            .id(SharedString::from(format!("enemy-{group}-{id}")))
            .size_full()
            .px_3()
            .py_1p5()
            .overflow_hidden()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .when(selected, |s| {
                s.bg(rgb(HOVER)).border_l_2().border_color(rgb(accent))
            })
            .hover(|s| s.bg(rgb(HOVER)))
            .cursor_pointer()
            .when(!catalog.has_ai(enemy), |d| {
                d.opacity(0.55).tooltip(|window, cx| {
                    gpui::component::tooltip::Tooltip::new("No AI script").build(window, cx)
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.inspector_action(EncounterAction::Select(id).of(title), window, cx)
            }))
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .child(label(name.clone()).flex_1().truncate().text_size(dp(13.)))
                    .when(shares_name, |r| {
                        r.child(muted(enemy_hint(enemy)).text_size(dp(10.)))
                    })
                    .when(enemy.boss, |r| {
                        r.child(muted("boss").text_size(dp(11.)).text_color(rgb(0xe5534b)))
                    })
                    .when(notes > 0, |r| {
                        r.child(muted(format!("{notes} ✎")).text_size(dp(11.)))
                    })
                    .child(pin_button(
                        title,
                        format!("pin-enemy-{group}-{id}"),
                        pinned,
                        key.clone(),
                        accent,
                        cx,
                    )),
            )
            .child(
                muted(enemy_details(enemy))
                    .text_size(dp(10.))
                    .text_color(rgb(0x85818e)),
            )
            .into_any_element()
    }
}

fn pin_button(
    title: Title,
    id: String,
    pinned: bool,
    key: String,
    accent: u32,
    cx: &Context<Desktop>,
) -> impl IntoElement + use<> {
    div()
        .id(SharedString::from(id))
        .px_1()
        .py_0p5()
        .rounded(dp(4.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(BORDER)))
        .tooltip(move |window, cx| {
            gpui::component::tooltip::Tooltip::new(if pinned { "Unpin" } else { "Pin to top" })
                .build(window, cx)
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.inspector_action(
                EncounterAction::TogglePin(key.clone()).of(title),
                window,
                cx,
            );
        }))
        .child(
            icon("pin")
                .size(dp(12.))
                .text_color(rgb(if pinned { accent } else { 0x6e6a78 })),
        )
}

#[cfg(test)]
mod tests {
    use super::{Enemy, Line, ListFilter, SearchMatch, enemy_details, group_enemies, lines};
    use std::collections::BTreeSet;

    fn enemy(id: u32, boss: bool) -> Enemy {
        Enemy {
            id,
            chr: id,
            npc_param: None,
            think_param: None,
            behavior_variation: None,
            names: vec![format!("Enemy {id}")],
            alias: None,
            boss,
            battle_ids: vec![],
        }
    }

    /// Ids per group; enemies from 100 up have no AI script.
    fn grouped(
        enemies: &[Enemy],
        pinned: Option<&BTreeSet<String>>,
        bosses_only: bool,
        searching: bool,
    ) -> [Vec<u32>; 3] {
        let hits = enemies
            .iter()
            .map(|enemy| SearchMatch {
                enemy,
                name: enemy.names[0].clone(),
                rank: 0,
            })
            .collect();
        let filter = ListFilter {
            pinned,
            bosses_only,
            searching,
        };
        group_enemies(hits, &filter, |enemy| enemy.id < 100)
            .map(|group| group.rows.iter().map(|row| row.enemy.id).collect())
    }

    #[test]
    fn bosses_only_hides_enemies_until_searching_but_never_pins() {
        let enemies = [
            enemy(2, true),
            enemy(1, false),
            enemy(101, true),
            enemy(102, false),
        ];
        let pinned = BTreeSet::from([enemies[3].key()]);
        let empty: Vec<u32> = vec![];
        assert_eq!(
            grouped(&enemies, None, true, false),
            [empty.clone(), vec![2], empty.clone()]
        );
        assert_eq!(
            grouped(&enemies, None, true, true),
            [empty.clone(), vec![2], vec![1]]
        );
        assert_eq!(
            grouped(&enemies, Some(&pinned), true, false),
            [vec![102], vec![2], empty.clone()]
        );
        assert_eq!(
            grouped(&enemies, None, false, false),
            [empty, vec![2, 101], vec![1, 102]]
        );
    }

    #[test]
    fn only_enemies_with_a_namesake_are_told_apart() {
        let mut enemies = [enemy(1, true), enemy(2, false), enemy(3, false)];
        enemies[1].names = vec!["Knight".into(), "Knight".into()];
        enemies[2].names = vec!["Enemy 1".into(), "Other".into()];
        let hits = enemies
            .iter()
            .map(|enemy| SearchMatch {
                enemy,
                name: enemy.names[0].clone(),
                rank: 0,
            })
            .collect();
        let filter = ListFilter {
            pinned: None,
            bosses_only: false,
            searching: false,
        };
        let shown: Vec<_> = lines(group_enemies(hits, &filter, |_| true), &enemies)
            .iter()
            .map(|line| match line {
                Line::Group { label, count } => format!("{label} {count}"),
                Line::Enemy {
                    id, shares_name, ..
                } => format!("{id} {shares_name}"),
            })
            .collect();
        assert_eq!(
            shown,
            ["Bosses 1", "1 true", "Enemies 2", "2 false", "3 true"]
        );
    }

    #[test]
    fn details_leave_out_what_is_unknown() {
        let mut enemy = enemy(5320, true);
        assert_eq!(enemy_details(&enemy), "c5320");
        enemy.npc_param = Some(532000);
        enemy.battle_ids = vec![532000, 532001];
        assert_eq!(
            enemy_details(&enemy),
            "c5320 · NPC 532000 · AI 532000, 532001"
        );
    }
}
