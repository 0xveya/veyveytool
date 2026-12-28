//! A boss to pick, with everything there is for it beside it.
use super::*;
use crate::app::{home::Listed, map, saves};

/// How wide a boss is in the grid, at least.
const TILE_WIDTH: f32 = 148.;
const PICTURE: f32 = 96.;
const DETAILS: f32 = 340.;

impl Desktop {
    /// How a boss looks, if the game's files are there.
    pub(super) fn home_boss_picture(
        &mut self,
        game: Game,
        key: &str,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        #[cfg(feature = "inspector")]
        {
            self.ensure_bosses(game, cx);
            self.boss_portrait(game, key)
        }
        #[cfg(not(feature = "inspector"))]
        {
            let _ = (game, key, cx);
            None
        }
    }

    pub(super) fn home_bosses(
        &mut self,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let game = self.context().game;
        #[cfg(feature = "inspector")]
        self.ensure_bosses(game, cx);
        let is_wide = room >= WIDE;
        let filter = self.home.boss_filter.clone();
        let search = self
            .input(
                self.context(),
                Field::HomeBosses,
                filter.clone(),
                "Find a boss",
                window,
                cx,
            )
            .prefix(icon("search").size(dp(16.)).text_color(MUTED.rgb()))
            .cleanable(true);
        let listed = self.listed_bosses(game);
        let chosen = (listed.as_ref()).and_then(|listed| self.chosen_boss(game, listed));
        let details = chosen
            .as_ref()
            .map(|boss| self.home_boss_details(game, boss, room, cx));
        let grid = match &listed {
            None => column().p_2().child(muted("Reading the game's files…")),
            Some(listed) if listed.is_empty() => {
                column().p_2().child(muted(if filter.is_empty() {
                    "No bosses"
                } else {
                    "No matches"
                }))
            }
            Some(listed) => {
                let chosen = chosen.as_ref().map(|boss| boss.name.as_str());
                let space = room - if is_wide { DETAILS } else { 0. } - 32.;
                let columns = ((space + 8.) / (TILE_WIDTH + 8.)).floor().max(2.);
                let width = (space - 8. * (columns - 1.)) / columns - 0.5;
                let tiles = (listed.iter())
                    .map(|boss| self.home_boss_tile(game, boss, chosen, width, cx))
                    .collect::<Vec<_>>();
                div().flex().flex_wrap().gap_2().children(tiles)
            }
        };
        let search = row().w(dp(SEARCH_WIDTH)).max_w_full().child(search);
        if !is_wide {
            let page = column()
                .p_4()
                .gap_4()
                .child(search)
                .children(details)
                .child(grid);
            return self.home_scroll("home-bosses", page).into_any_element();
        }
        let grid = self.home_scroll("home-bosses", div().px_4().pb_4().child(grid));
        let details =
            details.map(|details| self.home_scroll("home-boss", div().p_4().child(details)));
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(
                column()
                    .flex_1()
                    .child(div().px_4().pb_3().child(search))
                    .child(grid),
            )
            .child(
                column()
                    .w(dp(DETAILS))
                    .flex_shrink_0()
                    .border_l_1()
                    .border_color(BORDER.rgb())
                    .children(details),
            )
            .into_any_element()
    }

    fn home_boss_tile(
        &mut self,
        game: Game,
        boss: &Listed,
        chosen: Option<&str>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_chosen = chosen == Some(boss.name.as_str());
        let picture = (boss.key.as_ref()).and_then(|key| self.home_boss_picture(game, key, cx));
        let name = boss.name.clone();
        column()
            .id(SharedString::from(format!("home-boss-{name}")))
            .relative()
            .w(dp(width))
            .rounded_lg()
            .overflow_hidden()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(name.clone())
            .bg(if is_chosen {
                ACCENT.alpha(0x26)
            } else {
                TILE.rgb()
            })
            .when(!is_chosen, |s| s.hover(|s| s.bg(HOVER.rgb())))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                let action = if event.click_count() > 1 {
                    HomeAction::PractiseBoss(game, name.clone())
                } else {
                    HomeAction::Boss(game, name.clone())
                };
                this.action(Action::Home(action), window, cx);
            }))
            .children(picture.map(|picture| {
                picture
                    .rounded_none()
                    .rounded_t_lg()
                    .w_full()
                    .h(dp(PICTURE))
            }))
            .child(
                row()
                    .h(dp(44.))
                    .px_2p5()
                    .gap_1()
                    .child(
                        label(boss.name.clone())
                            .flex_1()
                            .text_size(dp(13.))
                            .line_height(dp(16.))
                            .line_clamp(2),
                    )
                    .children(boss.is_pinned.then(|| {
                        icon("pin")
                            .size(dp(14.))
                            .flex_shrink_0()
                            .text_color(ACCENT.rgb())
                    })),
            )
            .into_any_element()
    }

    /// Everything there is for one boss.
    fn home_boss_details(
        &mut self,
        game: Game,
        boss: &Listed,
        room: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_wide = room >= WIDE;
        self.read_record(game, &boss.name, cx);
        let picture = (boss.key.as_ref()).and_then(|key| self.home_boss_picture(game, key, cx));
        #[cfg(feature = "inspector")]
        let (pin, notes) = match &boss.key {
            Some(key) => (self.pin_boss(game, key), self.boss_notes(game, key)),
            None => (None, Vec::new()),
        };
        #[cfg(not(feature = "inspector"))]
        let (pin, notes): (Option<Action>, Vec<(NoteKey, String)>) = (None, Vec::new());
        let pin = pin.map(|action| {
            let tip = if boss.is_pinned {
                "Unpin"
            } else {
                "Pin to the top"
            };
            self.icon_button("home-pin-boss", "pin", tip, action, true, cx)
                .small()
                .selected(boss.is_pinned)
        });
        let practise = HomeAction::PractiseBoss(game, boss.name.clone());
        let practise = self
            .button(
                "home-practise",
                "Practise",
                Action::Home(practise),
                true,
                cx,
            )
            .primary()
            .large()
            .w_full()
            .icon(icon("play"));
        let spot = self.boss_spot(game, &boss.name);
        let open = |id: String, glyph: &'static str, text: String, action, enabled: bool| {
            self.button(id, "", action, enabled, cx)
                .ghost()
                .when(is_wide, |button| button.w_full().justify_start())
                .accessibility_label(text.clone())
                .child(
                    row()
                        .when(is_wide, |s| s.w_full())
                        .gap_3()
                        .child(icon(glyph).flex_shrink_0())
                        .child(label(text).truncate()),
                )
        };
        let mut ways = Vec::new();
        if let Some(key) = &boss.key {
            let thing = veyveytool_core::home::Thing::Boss {
                game: veyveytool_core::route::game_id(game).to_owned(),
                key: key.clone(),
                name: boss.name.clone(),
            };
            let action = Action::Home(HomeAction::Open(thing));
            ways.push(open(
                "home-boss-chart".into(),
                "flow",
                "Fight chart".into(),
                action,
                true,
            ));
        }
        if let Some(spot) = &spot {
            let warp = Action::Map(map::MapAction::Warp(game, spot.index));
            let is_ready = self.ready();
            ways.push(
                open(
                    "home-boss-warp".into(),
                    "travel",
                    "Warp there".into(),
                    warp,
                    is_ready,
                )
                .when(!is_ready, |button| button.tooltip("Attach the game first")),
            );
            let map = map::MapAction::Select(game, Some(spot.index), true);
            ways.push(open(
                "home-boss-map".into(),
                "map",
                "On the map".into(),
                Action::Map(map),
                true,
            ));
        }
        let saves: Vec<_> = (self.saves_before(game, &boss.name).into_iter())
            .enumerate()
            .map(|(at, (entry, name))| {
                let load = Action::Saves(saves::SavesAction::Load(entry));
                open(
                    format!("home-boss-save-{at}"),
                    "saves",
                    name,
                    load,
                    self.saves.has_file(),
                )
            })
            .collect();
        let notes: Vec<_> = (notes.into_iter().enumerate())
            .map(|(at, (key, title))| {
                let note = Action::OpenNote(key, None);
                open(format!("home-boss-note-{at}"), "edit", title, note, true)
            })
            .collect();
        let splits: Vec<_> = (spot.iter())
            .flat_map(|spot| self.splits_at_place(game, &spot.id, &boss.name))
            .enumerate()
            .map(|(at, (text, action))| {
                // The split is mostly called like the boss, so the run is enough.
                let run = text.rsplit(" · ").next().unwrap_or(&text).to_owned();
                open(format!("home-boss-split-{at}"), "hits", run, action, true)
            })
            .collect();
        let group = |name: &'static str, rows: Vec<Button>| {
            (!rows.is_empty()).then(|| {
                column()
                    .gap_0p5()
                    .child(heading(name).pb_1())
                    .children(rows)
            })
        };
        let record = self.boss_record(game, &boss.name).map(home_record);
        let title = row()
            .gap_2()
            .child(
                label(boss.name.clone())
                    .flex_1()
                    .text_size(dp(20.))
                    .line_height(dp(26.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .children(pin);
        let picture = picture.map(|picture| picture.rounded_lg());
        let page = column().gap_4();
        let page = if is_wide {
            page.children(picture.map(|picture| picture.w_full().h(dp(220.))))
                .child(title)
                .child(practise)
                .children(record)
                .child(column().gap_0p5().children(ways))
        } else {
            // Low enough to leave room for the others below it.
            let width = (room * 0.3).clamp(120., 200.);
            let head = div()
                .flex()
                .gap_4()
                .children(picture.map(|s| s.w(dp(width)).h(dp(width * 0.75))))
                .child(
                    column()
                        .flex_1()
                        .gap_3()
                        .child(title)
                        .child(practise)
                        .children(record),
                );
            page.child(head)
                .child(row().flex_wrap().gap_1().children(ways))
        };
        page.children(group("Saves", saves))
            .children(group("Notes", notes))
            .children(group("In your runs", splits))
    }
}

/// How the recorded fights went.
fn home_record(record: &state::Record) -> Div {
    let fact = |value: String, name: &'static str| {
        column()
            .flex_1()
            .child(
                label(value)
                    .text_size(dp(20.))
                    .line_height(dp(26.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(muted(name).text_size(dp(12.)))
    };
    row()
        .gap_3()
        .child(fact(record.attempts.to_string(), "Fights"))
        .child(fact(record.kills.to_string(), "Won"))
        .children(match (record.fewest_hits, record.least_left) {
            (Some(hits), _) => Some(fact(hits.to_string(), "Fewest hits")),
            (None, Some(left)) => Some(fact(format!("{:.0}%", left * 100.), "Least health left")),
            (None, None) => None,
        })
}
