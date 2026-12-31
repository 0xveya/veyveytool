//! Attack pictures: what the chart, the follow-ups and the list of all
//! attacks are made of.
use super::fight::percent;
use super::*;
use gpui::component::menu::ContextMenuExt as _;
use veyveytool_inspector::{blows::Kind, tae};

pub(super) const WIDTH: f32 = 120.;
const PICTURE: f32 = 94.;
const CAPTION: f32 = 27.;
const ODDS: f32 = 3.;
pub(super) const HEIGHT: f32 = PICTURE + ODDS + CAPTION;
const SMALL_WIDTH: f32 = 145.;
const SMALL_HEIGHT: f32 = 48.;
/// How tall a line of the chart is, and how wide its picture.
pub(super) const CHIP: f32 = 34.;

/// How an attack is drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Look {
    /// A small picture beside the name.
    Small,
    /// A line of the chart: a tiny picture, the name and the odds. As wide as
    /// what it is in.
    Chip,
    Picture,
}

impl Look {
    pub(super) fn size(self) -> [f32; 2] {
        match self {
            Self::Small => [SMALL_WIDTH, SMALL_HEIGHT],
            Self::Chip => [CHIP, CHIP],
            Self::Picture => [WIDTH, HEIGHT],
        }
    }
}

/// What is special about an attack, shown as a dot on its picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mark {
    Grab,
    Parry,
    Projectile,
    HyperArmor,
    Invincible,
}

impl Mark {
    pub(super) const ALL: [Self; 5] = [
        Self::Grab,
        Self::Parry,
        Self::Projectile,
        Self::HyperArmor,
        Self::Invincible,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Grab => "Grab",
            Self::Parry => "Parry",
            Self::Projectile => "Projectile",
            Self::HyperArmor => "Hyper armor",
            Self::Invincible => "Invincible",
        }
    }

    pub(super) fn color(self) -> u32 {
        ink(match self {
            Self::Grab => 0xf472b6,
            Self::Parry => 0xfacc15,
            Self::Projectile => 0xfb923c,
            Self::HyperArmor => 0x60a5fa,
            Self::Invincible => 0x4ade80,
        })
    }

    fn of(event: &tae::Event, flavor: Flavor) -> Option<Self> {
        match tae::category(event, flavor) {
            Category::Hitbox => tae::is_grab(event, flavor).then_some(Self::Grab),
            Category::Parry => Some(Self::Parry),
            Category::Projectile => Some(Self::Projectile),
            Category::SuperArmor => tae::is_hyper_armor(event, flavor).then_some(Self::HyperArmor),
            Category::Invincible => Some(Self::Invincible),
            _ => None,
        }
    }

    /// The marks of an attack's animations, each once.
    pub(super) fn all_of(data: &EnemyData, animations: &[u64]) -> Vec<Self> {
        let Some(tae) = &data.tae else {
            return Vec::new();
        };
        let mut found: Vec<Self> = (tae.animations.iter())
            .filter(|animation| animations.contains(&animation.id))
            .flat_map(|animation| &animation.events)
            .filter_map(|event| Self::of(event, tae.flavor))
            .collect();
        // Some grabs are plain hits to the animation.
        let hits = animations.iter().filter_map(|id| data.blows.get(id));
        if hits.flatten().any(|blow| blow.kind == Kind::Grab) {
            found.push(Self::Grab);
        }
        let mut marks = Self::ALL.to_vec();
        marks.retain(|mark| found.contains(mark));
        marks
    }

    pub(super) fn dot(self, size: Pixels) -> Div {
        div()
            .flex_shrink_0()
            .size(size)
            .rounded_full()
            .bg(rgb(self.color()))
    }
}

/// What the dots mean, in a tooltip if there's no room for words.
pub(super) fn legend(words: bool) -> Div {
    row()
        .gap_3()
        .px_3()
        .py_1p5()
        .rounded_lg()
        .bg(SURFACE.rgb())
        .children(Mark::ALL.map(|mark| {
            row()
                .id(mark.label())
                .gap_1p5()
                .child(mark.dot(dp(8.)))
                .map(|row| {
                    if words {
                        return row.child(muted(mark.label()).text_size(dp(11.)));
                    }
                    row.tooltip(move |window, cx| {
                        crate::app::widgets::tip(mark.label(), window, cx)
                    })
                })
        }))
}

/// The first of several attacks and how many there are after it, where all of
/// them are wider than `room`.
fn shorter(name: String, room: f32) -> String {
    if tree::text_width(&name, 12.) <= room {
        return name;
    }
    let (listed, counted) = (name.rsplit_once(" +"))
        .and_then(|(listed, count)| Some((listed, count.parse::<usize>().ok()?)))
        .unwrap_or((&name, 0));
    let mut attacks = listed.split(" → ").flat_map(|way| way.split(" / "));
    let first = attacks.next().unwrap_or_default();
    match attacks.count() + counted {
        0 => name,
        more => format!("{first} +{more}"),
    }
}

/// The odds as a bar and a number, with the name before it and how often it was
/// seen.
fn caption(name: String, seen: Option<usize>, chance: Option<f64>, scale: f32) -> Div {
    let odds = chance.unwrap_or_default().clamp(0., 1.) as f32;
    column()
        .flex_shrink_0()
        .child(
            div()
                .h(px(ODDS * scale))
                .bg(BORDER.rgb())
                .child(div().h_full().w(relative(odds)).bg(ATTACK.rgb())),
        )
        .child(
            row()
                .h(px(CAPTION * scale))
                .px(px(6. * scale))
                .gap(px(4. * scale))
                .items_center()
                .justify_between()
                .bg(SURFACE.rgb())
                .text_size(px(12. * scale))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .children(seen.map(|count| {
                    div()
                        .flex_shrink_0()
                        .text_color(MUTED.rgb())
                        .child(format!("{count}×"))
                }))
                .children(chance.map(|chance| {
                    div()
                        .flex_shrink_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ATTACK.rgb())
                        .child(percent(chance))
                })),
        )
}

/// The name beside a small picture, and under it the number and the odds.
fn small_words(tile: &Tile, scale: f32) -> Div {
    let line = || {
        row()
            .w_full()
            .items_center()
            .gap(px(4. * scale))
            .line_height(px(15. * scale))
    };
    column()
        .flex_1()
        .min_w_0()
        .h_full()
        .justify_center()
        .pl(px(7. * scale))
        .pr(px(6. * scale))
        .child(
            div()
                .w_full()
                .text_size(px(12. * scale))
                .line_height(px(14. * scale))
                .line_clamp(2)
                .child(tile.label.clone()),
        )
        .child(
            line()
                .text_size(px(11. * scale))
                .text_color(MUTED.rgb())
                .child(div().min_w_0().truncate().child(tile.number.clone()))
                .child(div().flex_1())
                .children(tile.chance.map(|chance| {
                    div()
                        .flex_shrink_0()
                        .text_size(px(12. * scale))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ATTACK.rgb())
                        .child(percent(chance))
                })),
        )
}

/// The number and name in a line of the chart, and its odds at the end.
fn chip_words(tile: &Tile, scale: f32) -> Div {
    let number = match tile.number.strip_prefix("Act ") {
        Some(act) => format!("A{act}"),
        None => tile.number.clone(),
    };
    row()
        .flex_1()
        .min_w_0()
        .px(px(8. * scale))
        .gap(px(5. * scale))
        .text_size(px(12. * scale))
        .line_height(px(16. * scale))
        .when(!number.is_empty(), |line| {
            line.child(label(number).text_color(MUTED.rgb()).flex_shrink_0())
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(tile.label.clone()),
        )
        .children(tile.since.clone().map(|since| {
            div()
                .flex_shrink_0()
                .text_size(px(11. * scale))
                .text_color(WARNING.rgb())
                .child(since)
        }))
        // A weight only says something beside the others, so it doesn't look
        // like odds.
        .children((tile.value.clone()).map(|value| {
            let color = MUTED.rgb();
            div().flex_shrink_0().text_color(color).child(value)
        }))
        .children(
            (tile.chance.filter(|_| tile.value.is_none())).map(|chance| {
                div()
                    .flex_shrink_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ATTACK.rgb())
                    .child(percent(chance))
            }),
        )
}

pub(super) struct Tile {
    pub id: String,
    pub look: Look,
    /// What it is, in words.
    pub label: String,
    /// The number the script knows it by.
    pub number: String,
    /// When in the fight it starts to come.
    pub since: Option<String>,
    pub chance: Option<f64>,
    /// The script's own number for it, in place of the odds.
    pub value: Option<String>,
    pub chain: Vec<u64>,
    pub preview: Vec<u64>,
    pub fallback: String,
    pub ambiguous: bool,
    pub selected: bool,
    pub follows: bool,
    pub select: EncounterAction,
    pub name: Option<(String, u32)>,
    pub scale: f32,
}

pub(super) fn fallback(outcomes: &[veyveytool_inspector::fight::Outcome]) -> String {
    outcomes
        .iter()
        .flat_map(|outcome| &outcome.steps)
        .find(|step| !step.is_bookkeeping())
        .map(veyveytool_inspector::fight::Step::preview_label)
        .unwrap_or_else(|| "Wait".into())
}

impl Desktop {
    /// What a right click on it offers.
    fn tile_menu(
        &self,
        title: Title,
        tile: &Tile,
        stats: Option<Action>,
    ) -> Vec<(&'static str, Action)> {
        let act = tile.name.as_ref().map(|(_, act)| *act);
        let mut items = Vec::new();
        #[cfg(feature = "viewer3d")]
        if !tile.chain.is_empty() {
            let (text, action) = match act.filter(|_| tile.ambiguous) {
                Some(act) => (
                    "Copy GIF · choose an outcome",
                    EncounterAction::ChooseGif(act),
                ),
                None => ("Copy GIF", EncounterAction::CopyGif(tile.chain.clone())),
            };
            items.push((text, Action::Inspector(action.of(title))));
        }
        #[cfg(not(feature = "viewer3d"))]
        let _ = act
            .filter(|_| tile.ambiguous)
            .map(EncounterAction::ChooseGif);
        if let Some((key, act)) = &tile.name {
            let name = EncounterAction::NameAct(key.clone(), *act);
            items.push(("Name", Action::Inspector(name.of(title))));
        }
        if let Some(act) = act.filter(|_| self.can_repeat(title)) {
            items.push(("Repeat in game", Action::RepeatAct(Some(act))));
        }
        items.extend(stats.map(|stats| ("Show in Boss stats", stats)));
        items
    }

    pub(super) fn act_tile(
        &self,
        title: Title,
        data: &Arc<EnemyData>,
        tile: Tile,
        cx: &Context<Self>,
    ) -> AnyElement {
        let scale = tile.scale;
        let animation = tile.preview.first().copied();
        let tooltip = animation
            .map(|animation| {
                let mut text = format!(
                    "{} · a{animation}",
                    self.attack_label(title, data, animation)
                );
                // Its label has only the ends of these numbers.
                if title == Title::DarkSouls2Scholar && tile.name.is_some() {
                    let more = tile.chain.iter().filter(|other| **other != animation);
                    more.for_each(|other| text.push_str(&format!(" → a{other}")));
                }
                text
            })
            .unwrap_or_else(|| tile.fallback.clone());
        let tooltip = match &tile.name {
            Some((key, act)) => {
                let name = game_of(title).and_then(|game| self.act_name(game, key, *act));
                match name.unwrap_or(&tile.label) {
                    name if tooltip.starts_with(name) => tooltip,
                    name => format!("{name}\n{tooltip}"),
                }
            }
            None => tooltip,
        };
        let hits = (tile.chain.iter().chain(&tile.preview).copied())
            .find_map(|id| Some((id, data.blows.get(&id)?.first()?.at)));
        let tooltip = match hits {
            Some((id, at)) if Some(id) == animation => format!("{tooltip} · hits after {at:.1} s"),
            _ => tooltip,
        };
        let act = tile.name.as_ref().map(|(_, act)| *act);
        let (seen, stats) = act.and_then(|act| self.act_stats(title, data, act)).unzip();
        let seen = seen.filter(|count| *count > 0);
        let tooltip = match seen {
            Some(1) => format!("{tooltip}\nSeen once"),
            Some(count) => format!("{tooltip}\nSeen {count} times"),
            None => tooltip,
        };
        let select = tile.select.clone();
        let marks = Mark::all_of(
            data,
            if tile.chain.is_empty() {
                &tile.preview
            } else {
                &tile.chain
            },
        );
        let menu_items = self.tile_menu(title, &tile, stats);
        let desktop = cx.entity();
        // Only where it is known how the enemy's attacks hit.
        let harmless = !data.blows.is_empty()
            && !(tile.chain.iter().chain(&tile.preview)).any(|id| data.blows.contains_key(id))
            && tile.number.contains(|c: char| c.is_ascii_digit());
        let chip = tile.look == Look::Chip;
        let small = chip || tile.look == Look::Small;
        let [width, height] = tile.look.size().map(|side| px(side * scale));
        // What only moves has no picture worth showing small.
        let moves = tile.chain.is_empty() && tile.preview.is_empty();
        let (picture_width, picture_height) = match (small, moves) {
            (true, true) => (px(0.), height),
            (true, false) => (height, height),
            (false, _) => (width, px(PICTURE * scale)),
        };
        // There is no room for words in a small one.
        let fallback = if small { "" } else { &tile.fallback };
        #[cfg(feature = "viewer3d")]
        let preview = self
            .act_preview(title, data, &tile.preview, fallback)
            .id(SharedString::from(format!("{}-preview", tile.id)))
            .w(picture_width)
            .h(picture_height);
        #[cfg(not(feature = "viewer3d"))]
        let preview = {
            div()
                .id(SharedString::from(format!("{}-preview", tile.id)))
                .relative()
                .flex_shrink_0()
                .overflow_hidden()
                .w(picture_width)
                .h(picture_height)
                .flex()
                .items_center()
                .justify_center()
                .child(muted(fallback.to_owned()).text_size(px(12.)))
        };
        let grabs = marks.contains(&Mark::Grab);
        let dot = px(if small { 6. } else { 9. } * scale);
        let edge = px(match tile.look {
            Look::Chip => 3.,
            Look::Small => 4.,
            Look::Picture => 6.,
        } * scale);
        let preview = preview.child(
            row()
                .absolute()
                .top(edge)
                .left(edge)
                .gap(px(3. * scale))
                .children(marks.into_iter().map(|mark| mark.dot(dot))),
        );
        let preview = preview
            .when(small, |d| d.bg(gpui::transparent_black()))
            .children((tile.since.clone()).filter(|_| !chip).map(|since| {
                div()
                    .absolute()
                    .bottom(px(2. * scale))
                    .left(px(2. * scale))
                    .px(px(3. * scale))
                    .rounded(px(3. * scale))
                    .bg(rgba(0x0000_00b0))
                    .text_size(px(9.5 * scale))
                    .line_height(px(13. * scale))
                    .text_color(rgb(0xe0b030))
                    .child(since)
            }));
        let words = if chip {
            chip_words(&tile, scale)
        } else if small {
            small_words(&tile, scale)
        } else {
            // Beside the odds there is no room for how often it was seen.
            let seen = seen.filter(|_| tile.chance.is_none());
            let odds = if tile.chance.is_some() { 30. } else { 0. };
            let name = shorter(tile.label.clone(), WIDTH - 12. - odds);
            caption(name, seen, tile.chance, scale)
        };
        let back = match (grabs, moves && small) {
            (true, _) => GRAB_BACK.get(),
            (_, true) => MOVE_BACK.get(),
            _ if small && harmless => MOVE_BACK.get(),
            _ => SURFACE.get(),
        };
        div()
            .id(SharedString::from(tile.id.clone()))
            .relative()
            .flex_shrink_0()
            .map(|d| {
                if chip {
                    d.size_full()
                } else {
                    d.w(width).h(height)
                }
            })
            .rounded(px(8. * scale))
            .overflow_hidden()
            .bg(rgb(back))
            .hover(|s| s.bg(HOVER.rgb()))
            .cursor_pointer()
            .when(small, |d| d.flex().items_center())
            .when_some(animation, |d, id| {
                crate::app::notes::DragLink(format!("attack:c{:04}:{id}", data.enemy.chr)).attach(d)
            })
            .tooltip(move |window, cx| crate::app::widgets::tip(tooltip.clone(), window, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    if animation.is_none() {
                        this.grab_graph(e);
                    }
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.inspector_action(select.clone().of(title), window, cx);
            }))
            .child(preview)
            .child(words)
            // Over the picture, so that selecting it moves nothing.
            .when(tile.selected || tile.follows, |d| {
                let color = if tile.selected {
                    ACCENT.get()
                } else {
                    GOOD.get()
                };
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(8. * scale))
                        .border(px(2. * scale))
                        .border_color(rgb(color)),
                )
            })
            .context_menu(move |menu, _, _| {
                let items = menu_items
                    .iter()
                    .map(|(text, action)| Self::menu_action(&desktop, *text, action.clone()));
                items.fold(menu, |menu, item| menu.item(item))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{EnemyData, Flavor, Kind, Mark, shorter, tae};
    use veyveytool_inspector::blows::Blow;

    #[test]
    fn long_combos_are_counted() {
        let short = |name: &str| shorter(name.to_owned(), 70.);
        assert_eq!(short("A6 3014"), "A6 3014");
        assert_eq!(short("A3 3008 → 3009 → 3010"), "A3 3008 +2");
        assert_eq!(short("A3 3008 → 3009 → 3010 +4"), "A3 3008 +6");
        assert_eq!(short("A47 6002 / 6003"), "A47 6002 +1");
        // A name someone gave it stays.
        assert_eq!(short("Two slashes and a jump"), "Two slashes and a jump");
    }

    #[test]
    fn marks_come_once_and_in_a_fixed_order() {
        let event = |kind, param: i32| tae::Event {
            kind,
            start: 0.,
            end: 1.,
            params: param.to_le_bytes().as_slice().into(),
            place: 0,
        };
        let animation = |id, events| tae::Animation {
            id,
            motion: id,
            events,
        };
        let throw = Blow {
            at: 0.,
            kind: Kind::Grab,
        };
        let data = EnemyData {
            goal_scripts: Default::default(),
            enemy: veyveytool_inspector::Enemy {
                id: 1,
                chr: 1,
                npc_param: None,
                think_param: None,
                behavior_variation: None,
                names: vec![],
                alias: None,
                boss: true,
                battle_ids: vec![],
            },
            scripts: vec![],
            tae: Some(tae::Tae {
                id: 0,
                flavor: Flavor::Sekiro,
                animations: vec![
                    animation(3000, vec![event(2, 1), event(0, 5), event(2, 2)]),
                    animation(3001, vec![event(304, 1), event(0, 45)]),
                ],
            }),
            animations_from: None,
            parts: None,
            effects: vec![],
            radius: None,
            blows: [(3002, vec![throw])].into(),
            notes: vec![],
        };
        let marks = |animations: &[u64]| Mark::all_of(&data, animations);
        assert_eq!(marks(&[3000]), [Mark::Parry, Mark::Projectile]);
        assert_eq!(marks(&[3001]), [Mark::Grab], "ending hyper armor is none");
        assert_eq!(
            marks(&[3001, 3000]),
            [Mark::Grab, Mark::Parry, Mark::Projectile]
        );
        assert_eq!(marks(&[3002]), [Mark::Grab], "only its damage says so");
        assert!(marks(&[4000]).is_empty());
    }
}
