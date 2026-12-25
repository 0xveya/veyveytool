//! The enemies as pictures, for a pane that has the room.
use super::super::*;
use super::list::{Line, enemy_tooltip, group_header, pin_button};
use gpui::component::{VirtualListScrollHandle, v_virtual_list};
use std::rc::Rc;

/// The least width of a card.
const CARD: f32 = 190.;
const GAP: f32 = 8.;
/// The name under the picture, and what tells it from its namesakes.
const TEXT: f32 = 48.;
const EDGE: f32 = 12.;

/// Panes narrower than this list the names.
pub(super) const LEAST: f32 = 3. * CARD;

/// How many cards fit beside each other, and how wide each is.
fn cards(width: f32) -> (usize, f32) {
    let room = width - 2. * EDGE;
    let count = (((room + GAP) / (CARD + GAP)) as usize).max(1);
    (count, (room - (count - 1) as f32 * GAP) / count as f32)
}

/// A line of the gallery: a heading, or the cards of `lines` from here to there.
#[derive(Debug, PartialEq)]
enum Shelf {
    Heading(usize),
    Cards(std::ops::Range<usize>),
}

fn shelves(lines: &[Line], columns: usize) -> Vec<Shelf> {
    let mut shelves = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        match (line, shelves.last_mut()) {
            (Line::Group { .. }, _) => shelves.push(Shelf::Heading(at)),
            (_, Some(Shelf::Cards(cards))) if cards.len() < columns => cards.end = at + 1,
            _ => shelves.push(Shelf::Cards(at..at + 1)),
        }
    }
    shelves
}

/// The shelf with the card of `line`.
pub(super) fn shelf_of(lines: &[Line], line: usize, width: f32) -> usize {
    let shelves = shelves(lines, cards(width).0);
    (shelves.iter())
        .position(|shelf| matches!(shelf, Shelf::Cards(cards) if cards.contains(&line)))
        .unwrap_or(0)
}

impl Desktop {
    /// The list as cards, in a pane `width` wide.
    pub(super) fn enemy_gallery(
        &mut self,
        title: Title,
        catalog: Arc<Catalog>,
        lines: Vec<Line>,
        marked: Option<u32>,
        (width, scroll): (f32, &VirtualListScrollHandle),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_thumbnails(cx);
        let (columns, card) = cards(width);
        let picture = (card * 0.7).round();
        let shelves = shelves(&lines, columns);
        let sizes = shelves.iter().map(|shelf| {
            let height = match shelf {
                Shelf::Heading(_) => 30.,
                Shelf::Cards(_) => picture + TEXT + GAP,
            };
            size(px(0.), dp(height))
        });
        v_virtual_list(
            cx.entity(),
            SharedString::from(format!("inspector-gallery-{title:?}")),
            Rc::new(sizes.collect()),
            move |this, range, _, cx| {
                (shelves[range].iter())
                    .map(|shelf| match shelf {
                        Shelf::Heading(at) => match &lines[*at] {
                            Line::Group { label, count } => {
                                group_header(label, *count).into_any_element()
                            }
                            Line::Enemy { .. } => div().into_any_element(),
                        },
                        Shelf::Cards(cards) => row()
                            .px(dp(EDGE))
                            .gap(dp(GAP))
                            .items_start()
                            .children(lines[cards.clone()].iter().map(|line| {
                                this.enemy_card(title, &catalog, line, marked, (card, picture), cx)
                            }))
                            .into_any_element(),
                    })
                    .collect()
            },
        )
        .track_scroll(scroll)
        .into_any_element()
    }

    fn enemy_card(
        &self,
        title: Title,
        catalog: &Arc<Catalog>,
        line: &Line,
        marked: Option<u32>,
        (width, picture): (f32, f32),
        cx: &Context<Self>,
    ) -> AnyElement {
        let Line::Enemy {
            group,
            pinned,
            id,
            name,
            key,
            hint,
        } = line
        else {
            return div().into_any_element();
        };
        let (id, pinned) = (*id, *pinned);
        let Some(enemy) = catalog.encounter(id) else {
            return div().into_any_element();
        };
        let accent = self.ui.appearance.accent();
        let has_ai = catalog.has_ai(enemy);
        let notes = self.notes_about(title, enemy.chr, key);
        let below = [
            hint.clone(),
            (notes > 0).then(|| format!("{notes} ✎")),
            (!has_ai).then(|| "No AI script".to_owned()),
        ];
        let below: Vec<String> = below.into_iter().flatten().collect();
        let pin = pin_button(
            title,
            format!("pin-card-{group}-{id}"),
            pinned,
            key.clone(),
            accent,
            cx,
        );
        column()
            .id(SharedString::from(format!("card-{group}-{id}")))
            .group("card")
            .relative()
            .w(dp(width))
            .h(dp(picture + TEXT))
            .rounded_md()
            .overflow_hidden()
            .bg(rgb(SURFACE))
            .cursor_pointer()
            .tooltip(enemy_tooltip(enemy, has_ai))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.inspector_action(EncounterAction::Select(id).of(title), window, cx)
            }))
            .child(
                self.portrait(catalog, enemy)
                    .w(dp(width))
                    .h(dp(picture))
                    .when(!has_ai, |s| s.opacity(0.55)),
            )
            .child(
                column()
                    .h(dp(TEXT))
                    .px(dp(10.))
                    .justify_center()
                    .when(marked == Some(id), |s| s.bg(rgb(HOVER)))
                    .group_hover("card", |s| s.bg(rgb(HOVER)))
                    .child(
                        div()
                            .truncate()
                            .text_size(dp(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(name.clone()),
                    )
                    .when(!below.is_empty(), |s| {
                        s.child(muted(below.join(" · ")).text_size(dp(11.)).truncate())
                    }),
            )
            .child(
                div()
                    .absolute()
                    .top(dp(4.))
                    .right(dp(4.))
                    .when(!pinned, |s| {
                        s.opacity(0.).group_hover("card", |s| s.opacity(1.))
                    })
                    .child(pin),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{CARD, EDGE, GAP, LEAST, Line, Shelf, cards, shelves};

    #[test]
    fn cards_fill_the_width() {
        assert_eq!(cards(0.).0, 1);
        assert_eq!(cards(LEAST).0, 2);
        for width in [600., 999., 1380., 2500.] {
            let (count, card) = cards(width);
            let used = count as f32 * card + (count - 1) as f32 * GAP + 2. * EDGE;
            assert!((used - width).abs() < 0.1 && card >= CARD);
        }
    }

    #[test]
    fn each_group_starts_a_new_shelf() {
        let group = || Line::Group {
            label: "Bosses",
            count: 1,
        };
        let enemy = |id| Line::Enemy {
            group: "Bosses",
            pinned: false,
            id,
            name: String::new(),
            key: String::new(),
            hint: None,
        };
        let lines = [
            group(),
            enemy(1),
            enemy(2),
            enemy(3),
            group(),
            enemy(4),
            enemy(5),
        ];
        assert_eq!(
            shelves(&lines, 2),
            [
                Shelf::Heading(0),
                Shelf::Cards(1..3),
                Shelf::Cards(3..4),
                Shelf::Heading(4),
                Shelf::Cards(5..7),
            ]
        );
    }
}
