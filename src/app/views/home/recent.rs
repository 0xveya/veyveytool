//! What was used last, to go on with it.
use super::*;
use veyveytool_core::home::{Thing, Used, ago};

/// How many of a kind are listed.
const LISTED: usize = 5;
/// What some of them are called, one of them, and which they are.
type Kind = (&'static str, &'static str, fn(&Thing) -> bool);
const KINDS: [Kind; 5] = [
    ("Bosses", "Boss", |thing| {
        matches!(thing, Thing::Boss { .. })
    }),
    ("Runs", "Run", |thing| matches!(thing, Thing::Run(_))),
    ("Saves", "Save", |thing| matches!(thing, Thing::Save(_))),
    ("Workspaces", "Workspace", |thing| {
        matches!(thing, Thing::Workspace(_))
    }),
    ("Notes", "Note", |thing| matches!(thing, Thing::Note(_))),
];

impl Desktop {
    pub(super) fn home_recent(&mut self, room: f32, cx: &mut Context<Self>) -> AnyElement {
        let things = self.to_carry_on();
        if things.is_empty() {
            let open = |id: &'static str, text: &'static str, screen| {
                let show = Action::Home(HomeAction::Show(screen));
                self.button(id, text, show, true, cx)
            };
            return nothing(
                "Nothing to go on with yet",
                [
                    open("home-to-bosses", "Pick a boss", Screen::Bosses).primary(),
                    open("home-to-runs", "Pick a run", Screen::Runs),
                ],
            )
            .into_any_element();
        }
        let is_wide = room >= WIDE;
        let hero = self.home_carry_on(&things, room, cx);
        let now = state::now_ms();
        // What's above isn't listed again.
        let is_other = |used: &&Used| !things.contains(&used.thing);
        let used: Vec<Used> = self.home.recent.iter().filter(is_other).cloned().collect();
        let mut lists = Vec::new();
        for (name, _, is_kind) in KINDS {
            let rows: Vec<_> = (used.iter())
                .filter(|used| is_kind(&used.thing))
                .filter_map(|used| self.home_used_row(used, now, cx))
                .take(LISTED)
                .collect();
            if !rows.is_empty() {
                lists.push(
                    column()
                        .flex_grow(1.)
                        .flex_basis(dp(220.))
                        .max_w(dp(if is_wide { 520. } else { 2000. }))
                        .gap_0p5()
                        .child(heading(name).px_2().pb_1())
                        .children(rows),
                );
            }
        }
        let page = column().p_4().gap_6().child(hero).child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap_6()
                .children(lists),
        );
        self.home_scroll("home-recent", page).into_any_element()
    }

    /// The last things together, with one button for all of them.
    fn home_carry_on(&mut self, things: &[Thing], room: f32, cx: &mut Context<Self>) -> Div {
        /// From this width on, the picture is beside the rest.
        const BESIDE: f32 = 440.;
        let is_wide = room >= BESIDE;
        let boss = things.iter().find_map(|thing| match thing {
            Thing::Boss { game, key, name } => {
                Some((state::game_by_id(game)?, key.clone(), name.clone()))
            }
            _ => None,
        });
        #[cfg(feature = "inspector")]
        if let Some(game) = things.iter().find_map(|thing| self.game_of(thing)) {
            self.ensure_bosses(game, cx);
        }
        // Without one, the boss that is next in the run.
        let next = || {
            things.iter().find_map(|thing| {
                let Thing::Run(key) = thing else {
                    return None;
                };
                let run = self.saves.runs.get(key)?;
                let (at, game) = self.split_now(run);
                let boss = self.boss_of_split(game?, &run.splits.get(at)?.name)?;
                Some((game?, boss.key?, boss.name))
            })
        };
        let boss = boss.or_else(next);
        let picture = boss.and_then(|(game, key, _)| self.home_boss_picture(game, &key, cx));
        let mut things: Vec<_> = things.iter().collect();
        things.sort_by_key(|thing| KINDS.iter().position(|(.., is_kind)| is_kind(thing)));
        let lines = things.iter().filter_map(|thing| {
            let kind = KINDS.iter().find(|(.., is_kind)| is_kind(thing))?;
            let name = self.name_of(thing)?;
            let thing_action = Action::Home(HomeAction::Open((*thing).clone()));
            Some(
                row()
                    .id(SharedString::from(format!(
                        "home-part-{name}-{}",
                        state::thing_icon(thing)
                    )))
                    .h(dp(34.))
                    .px_2()
                    .gap_3()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(HOVER.rgb()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(thing_action.clone(), window, cx);
                    }))
                    .child(icon(state::thing_icon(thing)).text_color(MUTED.rgb()))
                    .child(label(name).truncate())
                    .child(muted(kind.1).text_size(dp(12.)).flex_shrink_0()),
            )
        });
        let lines: Vec<_> = lines.collect();
        let game = things.iter().find_map(|thing| self.game_of(thing));
        let go = self
            .button(
                "home-carry-on",
                "Carry on",
                Action::Home(HomeAction::CarryOn),
                true,
                cx,
            )
            .primary()
            .large()
            .icon(icon("play"));
        div()
            .flex()
            .when(!is_wide, |s| s.flex_col())
            .rounded_lg()
            .overflow_hidden()
            .bg(SURFACE.rgb())
            .children(picture.map(|picture| {
                let picture = picture.rounded_none();
                if is_wide {
                    // As high as what's beside it.
                    picture
                        .rounded_l_lg()
                        .w(dp((room * 0.4).min(400.)))
                        .h_auto()
                        .min_h(dp(240.))
                } else {
                    picture.rounded_t_lg().w_full().h(dp(200.))
                }
            }))
            .child(
                column()
                    .flex_1()
                    .p_5()
                    .gap_3()
                    .child(
                        label(game.map_or_else(|| "Carry on".into(), |game| game.to_string()))
                            .text_size(dp(24.))
                            .line_height(dp(30.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(column().mx(dp(-8.)).children(lines))
                    .child(div().flex_1())
                    .child(row().child(go)),
            )
    }

    fn home_used_row(&self, used: &Used, now: u64, cx: &Context<Self>) -> Option<AnyElement> {
        let name = self.name_of(&used.thing)?;
        let detail = self.detail_of(&used.thing);
        let when = ago(used.at_ms, now);
        let detail = if detail.is_empty() {
            when
        } else {
            format!("{detail} · {when}")
        };
        let glyph = state::thing_icon(&used.thing);
        let open = Action::Home(HomeAction::Open(used.thing.clone()));
        Some(
            row()
                .id(SharedString::from(format!(
                    "home-used-{glyph}-{}-{name}",
                    used.at_ms
                )))
                .px_2()
                .py_1p5()
                .gap_3()
                .rounded_md()
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(name.clone())
                .hover(|s| s.bg(HOVER.rgb()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action(open.clone(), window, cx);
                }))
                .child(icon(glyph).flex_shrink_0().text_color(MUTED.rgb()))
                .child(
                    column()
                        .flex_1()
                        .child(label(name).truncate())
                        .child(muted(detail).text_size(dp(12.)).truncate()),
                )
                .into_any_element(),
        )
    }
}
