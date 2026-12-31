//! Installed games as cover tiles on Home, using Steam's local cover art (no
//! baked-in artwork). Hover/focus reveals Start; right-click opens the same
//! compact launch popover.

use super::{LaunchAction, PopoverAnchor};
use crate::app::*;
use gpui::component::{Selectable, popover::Popover, spinner::Spinner};
use veyveytool_core::{
    launch::{LaunchGame, Phase},
    route::game_id,
};

const TILE_WIDTH: f32 = 228.;
const COVER_HEIGHT: f32 = 108.;

#[derive(IntoElement)]
struct TileTrigger {
    inner: Stateful<Div>,
    selected: bool,
}

impl TileTrigger {
    fn new(inner: Stateful<Div>) -> Self {
        Self {
            inner,
            selected: false,
        }
    }
}

impl Selectable for TileTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for TileTrigger {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        self.inner
            .when(self.selected, |d| d.border_color(ACCENT.rgb()))
    }
}

impl Desktop {
    /// Installed games grid for Home (returns `None` if no launchable games are
    /// discovered).
    pub(in crate::app) fn home_installed_games(
        &mut self,
        room: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let installed: Vec<LaunchGame> = LaunchGame::ALL
            .into_iter()
            .filter(|&g| self.can_launch(g))
            .collect();
        if installed.is_empty() {
            return None;
        }
        let usable = (room - 48.).max(TILE_WIDTH);
        let cols = ((usable + 12.) / (TILE_WIDTH + 12.))
            .floor()
            .clamp(1., installed.len() as f32);
        let width = ((usable - 12. * (cols - 1.)) / cols).min(280.);

        let tiles: Vec<AnyElement> = installed
            .into_iter()
            .map(|game| self.home_game_tile(game, width, window, cx))
            .collect();

        Some(
            column()
                .w_full()
                .max_w(dp(1160.))
                .gap_3()
                .child(
                    muted("Games")
                        .text_size(dp(12.))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(div().flex().flex_wrap().gap_3().children(tiles)),
        )
    }

    fn home_game_last_run(&self, game: LaunchGame) -> Option<String> {
        let pg = game.practice_game()?;
        let gid = game_id(pg);
        // Prefer the most recently used run for this game.
        for key in &self.hits.kept.recent {
            if let Some(run) = self.saves.runs.get(key)
                && run.is_in(gid)
            {
                return Some(run.name.clone());
            }
        }
        self.saves.runs.of(gid).next().map(|run| run.name.clone())
    }

    fn home_game_tile(
        &mut self,
        game: LaunchGame,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let launch = &self.snapshot.launch;
        let cover_path = launch
            .discovery
            .steam
            .games
            .get(&game)
            .and_then(|d| d.cover_art.clone());
        let is_attached =
            self.snapshot.connection.is_some() && game.practice_game() == Some(self.context().game);
        let is_this = launch.game == Some(game);
        let is_busy = is_this && launch.phase.is_busy();
        let is_running = !is_attached
            && !is_busy
            && (launch.running_games.contains(&game)
                || (is_this && launch.phase == Phase::Running));
        let last_run = self.home_game_last_run(game);
        let active_mod = launch.mods.config.active_for(game).map(|s| s.name.clone());
        let subtitle = match (active_mod, last_run) {
            (Some(m), Some(r)) => Some(format!("{m} · {r}")),
            (Some(m), None) => Some(m),
            (None, Some(r)) => Some(r),
            (None, None) => None,
        };
        let group: SharedString = format!("home-game-tile-{}", game.id()).into();

        let cover: AnyElement = if let Some(path) = cover_path {
            img(path)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        } else {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(BG.rgb())
                .child(icon("gamepad").size(dp(28.)).text_color(MUTED.rgb()))
                .into_any_element()
        };

        let overlay_action: AnyElement = if is_attached {
            row()
                .gap_1p5()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(SURFACE.alpha(0xe6))
                .child(div().size(dp(7.)).rounded_full().bg(GOOD.rgb()))
                .child(label("Attached").text_size(dp(12.)))
                .into_any_element()
        } else if is_busy {
            Button::new(SharedString::from(format!("tile-cancel-{}", game.id())))
                .primary()
                .small()
                .tooltip("Cancel starting")
                .child(
                    row()
                        .gap_1p5()
                        .child(Spinner::new().xsmall())
                        .child("Starting…"),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action(Action::Launch(LaunchAction::Stop(game)), window, cx);
                }))
                .into_any_element()
        } else if is_running {
            let pg = game.practice_game();
            Button::new(SharedString::from(format!("tile-attach-{}", game.id())))
                .primary()
                .small()
                .icon(icon("refresh"))
                .label("Attach")
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(pg) = pg
                        && this.context().game != pg
                    {
                        this.workspace.location.context.game = pg;
                        this.request(Request::Game(pg));
                    }
                    this.action(Action::AttachRunning, window, cx);
                }))
                .into_any_element()
        } else {
            div()
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .child(
                    self.button(
                        format!("tile-start-{}", game.id()),
                        "Start",
                        Action::Launch(LaunchAction::Start {
                            game,
                            ignore_missing: false,
                        }),
                        true,
                        cx,
                    )
                    .primary()
                    .small()
                    .icon(icon("play")),
                )
                .into_any_element()
        };

        let pg = game.practice_game();
        let tile = column()
            .id(SharedString::from(format!("home-game-{}", game.id())))
            .group(group)
            .w(dp(width))
            .rounded_lg()
            .overflow_hidden()
            .bg(SURFACE.rgb())
            .border_1()
            .border_color(if is_attached {
                GOOD.alpha(0x88)
            } else {
                BORDER.rgb()
            })
            .cursor_pointer()
            .hover(|s| s.border_color(BORDER_STRONG.rgb()))
            .on_click(cx.listener(move |this, _, window, cx| {
                if is_busy {
                    this.action(Action::Launch(LaunchAction::Stop(game)), window, cx);
                } else if is_running {
                    if let Some(pg) = pg
                        && this.context().game != pg
                    {
                        this.workspace.location.context.game = pg;
                        this.request(Request::Game(pg));
                    }
                    this.action(Action::AttachRunning, window, cx);
                } else if is_attached {
                    this.workspace.location.tab = Tab::Practice;
                    this.workspaces.open = None;
                } else {
                    this.action(
                        Action::Launch(LaunchAction::Start {
                            game,
                            ignore_missing: false,
                        }),
                        window,
                        cx,
                    );
                }
            }))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(dp(COVER_HEIGHT))
                    .overflow_hidden()
                    .child(cover)
                    .child(div().absolute().bottom_2().right_2().child(overlay_action)),
            )
            .child(
                column()
                    .px_3()
                    .py_2()
                    .gap_0p5()
                    .child(
                        label(game.label())
                            .font_weight(FontWeight::MEDIUM)
                            .truncate(),
                    )
                    .children(subtitle.map(|sub| muted(sub).text_size(dp(12.)).truncate())),
            );

        let anchor = PopoverAnchor::HomeTile(game);
        let popover_open = self.game_launch.is_popover_open(anchor, game);
        let content = popover_open.then(|| self.launch_popover_content(game, true, window, cx));
        let desktop = cx.entity();

        Popover::new(SharedString::from(format!("home-game-pop-{}", game.id())))
            .anchor(Anchor::TopLeft)
            .mouse_button(MouseButton::Right)
            .trigger(TileTrigger::new(tile))
            .trigger_style(StyleRefinement::default().flex_shrink_0())
            .open(popover_open)
            .on_open_change(move |open, window, cx| {
                let open = *open;
                desktop.update(cx, |this, cx| {
                    this.action(
                        Action::Launch(LaunchAction::SetPopover { anchor, game, open }),
                        window,
                        cx,
                    );
                });
            })
            .p_0()
            .children(content)
            .into_any_element()
    }
}
