//! Every attack of the enemy as pictures, in as many columns as fit.
use super::*;
use gpui::component::{VirtualListScrollHandle, v_virtual_list};
use std::{collections::BTreeMap, rc::Rc};

const GAP: f32 = 8.;
/// The line under a tile.
const UNDER: f32 = 20.;

fn columns(width: f32) -> usize {
    (((width - 24. + GAP) / (tiles::WIDTH + GAP)) as usize).max(1)
}

/// The acts that use an attack, each once. Attacks outside of acts count as
/// act 0.
fn acts_text(acts: impl Iterator<Item = u32>) -> String {
    let numbers: std::collections::BTreeSet<u32> = acts.filter(|act| *act > 0).collect();
    let numbers: Vec<String> = numbers.iter().map(u32::to_string).collect();
    match numbers.len() {
        0 => String::new(),
        1 => format!("Act {}", numbers[0]),
        _ => format!("Acts {}", numbers.join(", ")),
    }
}

impl Desktop {
    pub(super) fn attacks_grid(
        &mut self,
        title: Title,
        data: &Arc<EnemyData>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        let Some(tae) = &data.tae else {
            return column()
                .p_4()
                .children(data.notes.iter().map(|note| muted(note.clone())))
                .into_any_element();
        };
        let queued = data.attacks();
        let numbered = if queued.is_empty() {
            data.numbered_attacks()
        } else {
            BTreeMap::new()
        };
        let what = if numbered.is_empty() {
            "Used in the fight"
        } else {
            "Attacks"
        };
        let acts: Rc<HashMap<u64, String>> = Rc::new(
            (queued.iter())
                .map(|(id, acts)| (*id, acts_text(acts.iter().map(|(_, act)| *act))))
                .chain((numbered.iter()).map(|(id, acts)| (*id, acts_text(acts.iter().copied()))))
                .map(|(id, text)| (u64::from(id), text))
                .collect(),
        );
        let of_ai = |id: u64| acts.contains_key(&id);
        let all = tae.animations.len();
        let from_ai = tae.animations.iter().filter(|a| of_ai(a.id)).count();
        let only_ai = from_ai > 0 && self.inspector.encounters[title].playback.attacks_only;
        let shown: Rc<Vec<u64>> = Rc::new(
            (tae.animations.iter().map(|a| a.id))
                .filter(|id| !only_ai || of_ai(*id))
                .collect(),
        );
        let bounds = self
            .ui
            .bounds
            .entry(format!("inspector-grid-{title:?}"))
            .or_default()
            .clone();
        let columns = columns(f32::from(bounds.get().size.width));
        let desktop = cx.entity().downgrade();
        let scroll = self
            .ui
            .scrolls
            .entry(format!("inspector-anims-{title:?}"))
            .or_default()
            .clone();
        let heights = shown.chunks(columns).map(|ids| {
            let line = ids.iter().any(|id| {
                acts.get(id).is_some_and(|acts| !acts.is_empty())
                    || self.attack_words(title, data, &[*id]) != format!("a{id}")
            });
            let under = if line { UNDER } else { 0. };
            size(px(0.), px(tiles::HEIGHT + under + GAP))
        });
        let heights = Rc::new(heights.collect::<Vec<_>>());
        let data = data.clone();
        let list = v_virtual_list(
            cx.entity(),
            SharedString::from(format!("inspector-grid-list-{title:?}")),
            heights,
            move |this, range, _, cx| {
                range
                    .map(|line| {
                        let from = line * columns;
                        let to = (from + columns).min(shown.len());
                        let tiles = shown[from..to].iter();
                        row().items_start().gap(px(GAP)).children(tiles.map(|id| {
                            let acts = acts.get(id).cloned().unwrap_or_default();
                            this.attack_tile(title, &data, *id, acts, cx)
                        }))
                    })
                    .collect()
            },
        )
        .track_scroll(&VirtualListScrollHandle::from(scroll.clone()));
        let choice = |id: &'static str, text: String, only: bool| {
            let action = EncounterAction::AttacksOnly(only).of(title);
            self.chip(id, text, action, only_ai == only, cx)
        };
        column()
            .size_full()
            .when(from_ai > 0, |c| {
                c.child(
                    row()
                        .flex_shrink_0()
                        .gap_1()
                        .px_3()
                        .pt_2()
                        .child(choice("anims-attacks", format!("{what} · {from_ai}"), true))
                        .child(choice(
                            "anims-all",
                            format!("Every animation · {all}"),
                            false,
                        )),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .on_prepaint(move |area, _, cx| {
                        let before = bounds.replace(area);
                        if before.size.width != area.size.width {
                            let desktop = desktop.clone();
                            cx.defer(move |cx| {
                                let _ = desktop.update(cx, |_, cx| cx.notify());
                            });
                        }
                    })
                    .child(list)
                    .vertical_scrollbar(&scroll),
            )
            .into_any_element()
    }

    fn attack_tile(
        &self,
        title: Title,
        data: &Arc<EnemyData>,
        id: u64,
        acts: String,
        cx: &Context<Self>,
    ) -> Div {
        let label = self.attack_words(title, data, &[id]);
        // Where nothing is known about an attack, its number is its name.
        let number = Some(format!("a{id}")).filter(|number| *number != label);
        let acts = Some(acts).filter(|acts| !acts.is_empty());
        let under: Vec<String> = number.into_iter().chain(acts).collect();
        let selected = self.inspector.encounters[title].playback.animation == Some(id);
        let tile = tiles::Tile {
            id: format!("attack-{id}"),
            look: tiles::Look::Picture,
            label,
            number: format!("a{id}"),
            since: None,
            chance: None,
            preview: vec![id],
            fallback: "No picture".into(),
            chain: vec![id],
            ambiguous: false,
            selected,
            follows: false,
            select: EncounterAction::Attack(id),
            name: None,
            scale: 1.,
        };
        column()
            .gap_0p5()
            .child(self.act_tile(title, data, tile, cx))
            .when(!under.is_empty(), |c| {
                c.child(
                    muted(under.join(" · "))
                        .w(px(tiles::WIDTH))
                        .px_1()
                        .truncate()
                        .text_size(dp(11.)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{GAP, acts_text, columns, tiles};

    #[test]
    fn acts_are_named_once() {
        assert_eq!(acts_text([0].into_iter()), "");
        assert_eq!(acts_text([4, 4].into_iter()), "Act 4");
        assert_eq!(acts_text([12, 4].into_iter()), "Acts 4, 12");
    }

    #[test]
    fn tiles_fill_the_width_without_sticking_out() {
        assert_eq!(columns(0.), 1);
        for width in [300., 777., 1160., 2400.] {
            let count = columns(width) as f32;
            let used = count * tiles::WIDTH + (count - 1.) * GAP;
            assert!(used <= width - 24. && used + tiles::WIDTH + GAP > width - 24.);
        }
    }
}
