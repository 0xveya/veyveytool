//! The enemy list: pinned first, then bosses, then everyone else. A pane of
//! its own or what the boss's name drops down.
use super::super::*;
use super::picker::Place;
use gpui::component::v_virtual_list;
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
pub(super) enum Line {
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
        /// What tells it from others with its name.
        hint: Option<String>,
    },
}

impl Line {
    fn enemy(&self) -> Option<u32> {
        match self {
            Self::Group { .. } => None,
            Self::Enemy { id, .. } => Some(*id),
        }
    }

    fn height(&self) -> Pixels {
        dp(match self {
            Self::Group { .. } => 26.,
            Self::Enemy { .. } => 34.,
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
    let mut named = HashMap::<&str, Vec<&Enemy>>::new();
    for enemy in enemies {
        for (at, name) in enemy.names.iter().enumerate() {
            if !enemy.names[..at].contains(name) {
                named.entry(name).or_default().push(enemy);
            }
        }
    }
    let mut lines = Vec::new();
    for group in groups.into_iter().filter(|group| !group.rows.is_empty()) {
        lines.push(Line::Group {
            label: group.label,
            count: group.rows.len(),
        });
        lines.extend(group.rows.into_iter().map(|row| {
            Line::Enemy {
                group: group.label,
                pinned: group.pinned,
                id: row.enemy.id,
                hint: named
                    .get(row.name.as_str())
                    .filter(|named| named.len() > 1)
                    .map(|named| enemy_hint(row.enemy, named)),
                name: row.name,
                key: row.key,
            }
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

/// The first thing about an enemy that none of its namesakes has.
fn enemy_hint(enemy: &Enemy, namesakes: &[&Enemy]) -> String {
    let npc = |enemy: &Enemy| enemy.npc_param.map(|npc| format!("NPC {npc}"));
    let ai = |enemy: &Enemy| enemy.battle_ids.first().map(|id| format!("AI {id}"));
    let only = |hint: &dyn Fn(&Enemy) -> Option<String>| {
        let own = hint(enemy)?;
        let mut others = namesakes.iter().filter(|other| other.id != enemy.id);
        others
            .all(|other| hint(other).as_ref() != Some(&own))
            .then_some(own)
    };
    only(&npc)
        .or_else(|| only(&ai))
        .or_else(|| only(&|enemy| Some(enemy.model())))
        .or_else(|| npc(enemy))
        .unwrap_or_else(|| enemy.model())
}

pub(super) fn enemy_tooltip(
    enemy: &Enemy,
    has_ai: bool,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let ai = if has_ai { "" } else { " · No AI script" };
    let details = format!("{}{ai}", enemy_details(enemy));
    move |window, cx| gpui::component::tooltip::Tooltip::new(details.clone()).build(window, cx)
}

pub(super) fn group_header(label: &'static str, count: usize) -> Div {
    row()
        .size_full()
        .px_3()
        .child(
            muted(label)
                .text_size(dp(11.))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(div().flex_1())
        .child(muted(format!("{count}")).text_size(dp(10.)))
}

impl Desktop {
    /// The enemies to pick from, as a pane or in place of an empty one.
    pub(in crate::app::inspector) fn enemies_view(
        &mut self,
        title: Title,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.enemy_list(title, Place::Pane, window, cx)
    }

    /// The enemies a search finds, by group.
    fn found_enemies(&self, title: Title, catalog: &Catalog, query: &str) -> Vec<Line> {
        let query = query.to_lowercase();
        let groups = group_enemies(
            catalog.search(&query),
            &ListFilter {
                pinned: self.inspector.enemies.pinned.get(&title),
                bosses_only: self.inspector.enemies.bosses_only,
                searching: !query.is_empty(),
            },
            |enemy| catalog.has_ai(enemy),
        );
        lines(groups, &catalog.enemies)
    }

    /// What the search of a place lists, in order.
    pub(super) fn listed_enemies(&self, title: Title, place: Place) -> Vec<u32> {
        let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) else {
            return Vec::new();
        };
        let query = self.inspector.enemies.query(title, place);
        (self.found_enemies(title, catalog, query).iter())
            .filter_map(Line::enemy)
            .collect()
    }

    pub(super) fn enemy_list(
        &mut self,
        title: Title,
        place: Place,
        window: &mut Window,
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
        let search = self.enemy_search(title, place, window, cx);
        let query = self.inspector.enemies.query(title, place).to_owned();
        let lines = self.found_enemies(title, &catalog, &query);
        let shown = lines.iter().filter(|line| line.enemy().is_some()).count();
        let cursor = (self.inspector.enemies.cursor(title, place)).min(shown.saturating_sub(1));
        let marked = (lines.iter().filter_map(Line::enemy)).nth(cursor);
        let scroll = self.inspector.enemies.scroll(title, place);
        let area = (self.ui.bounds)
            .entry(format!("enemy-list-{title:?}-{place:?}"))
            .or_default()
            .clone();
        let width = scale::units(area.get().size.width);
        #[cfg(feature = "viewer3d")]
        let is_gallery = width >= super::gallery::LEAST;
        #[cfg(not(feature = "viewer3d"))]
        let is_gallery = false;
        if let Some(to_cursor) = self.inspector.enemies.take_moved(title, place)
            && let Some(at) = lines.iter().position(|line| line.enemy() == marked)
        {
            #[cfg(feature = "viewer3d")]
            let at = if is_gallery {
                super::gallery::shelf_of(&lines, at, width)
            } else {
                at
            };
            to_cursor.scroll_to_item(at, gpui::ScrollStrategy::Nearest);
        }
        let bosses_only = self.inspector.enemies.bosses_only;
        let list = if width == 0. {
            // Not known until it is there.
            div().into_any_element()
        } else if shown == 0 {
            column()
                .p_3()
                .child(muted("No enemy has that name"))
                .into_any_element()
        } else if is_gallery {
            #[cfg(feature = "viewer3d")]
            let list = self.enemy_gallery(title, catalog, lines, marked, (width, &scroll), cx);
            #[cfg(not(feature = "viewer3d"))]
            let list = div().into_any_element();
            list
        } else {
            let sizes = lines.iter().map(|line| size(px(0.), line.height()));
            v_virtual_list(
                cx.entity(),
                SharedString::from(format!("inspector-enemy-list-{title:?}-{place:?}")),
                Rc::new(sizes.collect()),
                move |this, range, _, cx| {
                    (lines[range].iter())
                        .map(|line| this.enemy_line(title, &catalog, line, marked, cx))
                        .collect()
                },
            )
            .track_scroll(&scroll)
            .into_any_element()
        };
        let mut installation = Some(self.installation_selector(title, cx));
        let desktop = cx.entity().downgrade();
        column()
            .size_full()
            .child(
                row()
                    .flex_shrink_0()
                    .gap_1()
                    .p_2()
                    .when(is_gallery, |s| s.px_3())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(is_gallery, |s| s.max_w(dp(SEARCH_WIDTH)).mr_2())
                            .child(search),
                    )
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
                    // Below the list where the search needs the room.
                    .when(is_gallery && width >= f32::from(dp(820.)), |s| {
                        s.child(div().flex_1()).children(installation.take())
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .on_prepaint(move |now, _, cx| {
                        if area.replace(now).size.width != now.size.width {
                            let desktop = desktop.clone();
                            cx.defer(move |cx| {
                                let _ = desktop.update(cx, |_, cx| cx.notify());
                            });
                        }
                    })
                    .child(list)
                    .vertical_scrollbar(&scroll),
            )
            .children(installation.map(|at| div().flex_shrink_0().p_1().child(at)))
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

    /// How many notes there are on an enemy.
    pub(super) fn notes_about(&self, title: Title, chr: u32, key: &str) -> usize {
        (self.inspector.notes.book.notes.iter())
            .filter(|note| note.is_for(title.short(), chr, key))
            .count()
    }

    fn enemy_line(
        &self,
        title: Title,
        catalog: &Catalog,
        line: &Line,
        marked: Option<u32>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (group, pinned, id, name, key, hint) = match line {
            Line::Group { label, count } => {
                return group_header(label, *count).into_any_element();
            }
            Line::Enemy {
                group,
                pinned,
                id,
                name,
                key,
                hint,
            } => (*group, *pinned, *id, name, key, hint),
        };
        let Some(enemy) = catalog.encounter(id) else {
            return div().into_any_element();
        };
        let accent = self.ui.appearance.accent();
        let selected = self.inspector.enemies.selected.get(&title) == Some(&id);
        let notes = self.notes_about(title, enemy.chr, key);
        div()
            .id(SharedString::from(format!("enemy-{group}-{id}")))
            .size_full()
            .px_3()
            .flex()
            .items_center()
            .overflow_hidden()
            .when(marked == Some(id), |s| s.bg(rgb(HOVER)))
            .when(selected, |s| s.text_color(rgb(accent)))
            .hover(|s| s.bg(rgb(HOVER)))
            .cursor_pointer()
            .when(!catalog.has_ai(enemy), |d| d.opacity(0.55))
            .tooltip(enemy_tooltip(enemy, catalog.has_ai(enemy)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.inspector_action(EncounterAction::Select(id).of(title), window, cx)
            }))
            .child(
                row()
                    .w_full()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(dp(13.))
                            .child(name.clone()),
                    )
                    .children(
                        hint.as_ref()
                            .map(|hint| muted(hint.clone()).text_size(dp(11.))),
                    )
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
            .into_any_element()
    }
}

pub(super) fn pin_button(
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
    use super::{
        Enemy, Line, ListFilter, SearchMatch, enemy_details, enemy_hint, group_enemies, lines,
    };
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
                Line::Enemy { id, hint, .. } => format!("{id} {hint:?}"),
            })
            .collect();
        assert_eq!(
            shown,
            [
                "Bosses 1",
                "1 Some(\"c0001\")",
                "Enemies 2",
                "2 None",
                "3 Some(\"c0003\")"
            ]
        );
    }

    #[test]
    fn namesakes_are_told_apart_by_what_differs() {
        let mut two = [enemy(1, true), enemy(2, true)];
        for enemy in &mut two {
            enemy.chr = 3040;
            enemy.npc_param = Some(304000);
        }
        two[0].battle_ids = vec![304000];
        two[1].battle_ids = vec![304001];
        let hints = |two: &[Enemy; 2]| [0, 1].map(|at| enemy_hint(&two[at], &[&two[0], &two[1]]));
        assert_eq!(hints(&two), ["AI 304000", "AI 304001"]);
        two[1].npc_param = Some(304100);
        assert_eq!(hints(&two), ["NPC 304000", "NPC 304100"]);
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
