//! Tools: menus of the game, flasks, the startup spawn and DS1's practice
//! preferences.
use super::{
    pieces::{Piece, line_height},
    *,
};
use veyveytool_core::looks::{Look, Switch};

/// What the switch of a startup spawn says and does.
struct SpawnWords {
    text: String,
    tip: String,
    is_on: bool,
    can_toggle: bool,
    is_unavailable: bool,
    action: Action,
}

impl Desktop {
    /// The startup spawn as a switch of a page.
    fn startup_spawn_line(&self, look: &Look, game: Game, cx: &mut Context<Self>) -> Div {
        // Beside its name there's a button, which only these have room for.
        if matches!(look.switch, Switch::Tile | Switch::Right) {
            return self.startup_spawn_row(game, true, cx);
        }
        let spawn = self.startup_spawn_words(game);
        let id = veyveytool_core::route::game_id(game);
        self.switch_line(
            look,
            Piece::switch(
                format!("startup-spawn-{id}"),
                spawn.text,
                spawn.is_on,
                spawn.can_toggle,
            ),
            spawn.tip,
            spawn.action,
            cx,
        )
    }

    fn startup_spawn_words(&self, game: Game) -> SpawnWords {
        use veyveytool_core::startup_spawn::{self as startup, Change};
        let entry = self.snapshot.startup_spawn.get(game);
        let noun = startup::a_noun(game);
        let reason = startup::unsupported_reason(game);
        let text = match entry.item.and_then(|id| startup::item_name(game, id)) {
            Some(name) => format!("Spawn {name} on new game"),
            None => format!("Spawn {noun} on new game"),
        };
        // A spawn that is on can always be switched off, even where it could
        // no longer fire; switching on needs an item and a new-game signal.
        let can_toggle = entry.enabled || (reason.is_none() && entry.item.is_some());
        let is_unavailable = reason.is_some();
        let tip = match (reason, entry.item) {
            (Some(reason), _) => reason,
            (None, None) => format!("Choose {noun} in Items, then switch on its new-game spawn"),
            (None, Some(_)) => "Spawns once when a new character first loads. Stays enabled across restarts until switched off. Choose the item in Practice → Items.".into(),
        };
        SpawnWords {
            text,
            tip,
            is_on: entry.enabled,
            can_toggle,
            is_unavailable,
            action: Action::StartupSpawn(game, Change::Enabled(!entry.enabled)),
        }
    }

    /// The startup spawn switch for one game: the label names the chosen
    /// item, the hover button copies the CLI command, and the switch is the
    /// one place that turns the spawn on or off.
    /// In a list that has dividers of its own if not `divided`.
    pub(in crate::app) fn startup_spawn_row(
        &self,
        game: Game,
        divided: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        use veyveytool_core::startup_spawn as startup;
        let SpawnWords {
            text,
            tip,
            is_on,
            can_toggle,
            is_unavailable: unavailable,
            action,
        } = self.startup_spawn_words(game);
        let copy = self
            .button(
                format!(
                    "startup-spawn-copy-{}",
                    veyveytool_core::route::game_id(game)
                ),
                "",
                Action::Go(Destination::Copy(search::cli(
                    game,
                    startup::COMMAND,
                    Some(if is_on { "off" } else { "on" }),
                ))),
                true,
                cx,
            )
            .ghost()
            .xsmall()
            .icon(icon("terminal").size(dp(16.)))
            .tab_stop(false)
            .accessibility_label(format!("Copy {text} CLI command"))
            .tooltip("Copy CLI command");
        let switch = scale::switch(SharedString::from(format!(
            "startup-spawn-{}",
            veyveytool_core::route::game_id(game)
        )))
        .accessibility_label(text.clone())
        .tooltip(tip)
        .checked(is_on)
        .disabled(!can_toggle)
        .on_click(cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)));
        column()
            .group("control-row")
            .justify_center()
            .when(divided, |row| row.min_h(dp(ROW_HEIGHT)).py(dp(6.)))
            .child(
                row()
                    .gap_2()
                    .child(
                        row()
                            .flex_1()
                            .min_w(dp(72.))
                            .gap_2()
                            .child(label(text).truncate())
                            .child(
                                div()
                                    .opacity(0.)
                                    .group_hover("control-row", |s| s.opacity(1.))
                                    .child(copy),
                            ),
                    )
                    .child(switch),
            )
            .when(unavailable, |s| {
                s.child(muted("Startup spawn unavailable").text_size(dp(12.)))
            })
    }

    pub(super) fn tools_view(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = self.look_of(context);
        let utility = veyveytool_core::utility::Utility::new(context.game);
        let wide = (look.columns > 0).then(|| f32::from(look.width) + 24.);
        let mut view = column()
            .gap(dp(f32::from(look.space)))
            .px_3()
            .py_1()
            .when_some(wide, |s, wide| s.max_w(dp(wide)));
        for (group, options) in utility.groups.into_iter().enumerate() {
            let selected = self
                .ui
                .tools
                .get(&format!("{:?}-{group}", context.game))
                .copied();
            let text = f32::from(look.text);
            view = view.child(
                row()
                    .min_h(dp(line_height(&look)))
                    .flex_wrap()
                    .gap_x_3()
                    .gap_y_1()
                    .child(
                        label(options.tool.label())
                            .flex_1()
                            .min_w(dp(64.))
                            .text_size(dp(text)),
                    )
                    .child(
                        row()
                            .flex_1()
                            .min_w(dp(176.))
                            .max_w(dp(340.))
                            .gap_1()
                            .child(div().flex_1().min_w(dp(96.)).child(self.select(
                                (context, Selection::Tool(group)),
                                options.choices.into_iter().map(|c| c.1).collect(),
                                selected,
                                options.tool.label(),
                                window,
                                cx,
                            )))
                            .child(self.press(
                                &look,
                                format!("tool-{group}"),
                                "Open",
                                Action::Tool(options.tool, selected.unwrap_or(0)),
                                self.ready()
                                    && self.snapshot.game == Some(context.game)
                                    && selected.is_some(),
                                cx,
                            )),
                    ),
            );
        }
        if context.game == Game::EldenRing {
            view = view.child(self.flask_row(&look, cx));
        }
        if veyveytool_core::startup_spawn::unsupported_reason(context.game).is_none()
            || self.snapshot.startup_spawn.get(context.game).enabled
        {
            view = view.child(muted("Startup spawn").text_size(dp(12.)).pt_3());
            view = view.child(self.startup_spawn_line(&look, context.game, cx));
        }
        if context.game == Game::DarkSouls1 {
            view = view.child(self.skin_rows(&look, context, window, cx));
            view = self.append_ds1_practice(&look, view, cx);
        }
        let view = self.measured(context, ControlPane::Tools, view);
        div()
            .id("tools-scroll")
            .flex_1()
            .overflow_y_scroll()
            .child(view)
            .into_any_element()
    }

    fn flask_row(&self, look: &Look, cx: &Context<Self>) -> Div {
        use veyveytool_core::game::eldenring::flask::Action as Flask;
        let ready = self.ready()
            && self.snapshot.game == Some(Game::EldenRing)
            && self.snapshot.player_loaded;
        let mut flasks = row().flex_wrap().gap_1();
        for (action, text, tip) in [
            (
                Flask::Upgrade,
                "Upgrade",
                "Use a Sacred Tear to restore more HP and FP",
            ),
            (
                Flask::AddCharge,
                "Add charge",
                "Use Golden Seeds to add a Crimson charge",
            ),
            (
                Flask::Allot,
                "Allot",
                "Split charges between Crimson and Cerulean flasks in game",
            ),
        ] {
            flasks = flasks.child(
                self.press(
                    look,
                    format!("flask-{action:?}"),
                    text,
                    Action::ErFlask(action),
                    ready,
                    cx,
                )
                .tooltip(tip),
            );
        }

        row()
            .min_h(dp(line_height(look)))
            .flex_wrap()
            .gap_2()
            .child(
                label("Flasks")
                    .flex_1()
                    .min_w(dp(64.))
                    .text_size(dp(f32::from(look.text))),
            )
            .child(flasks)
    }

    fn append_ds1_practice(&self, look: &Look, mut view: Div, cx: &Context<Self>) -> Div {
        use veyveytool_core::ds1_practice::{Action as Practice, Meter, Preference};
        if self.snapshot.ds1_temporal_aa == Some(true) {
            view = view.child(muted("Temporal AA enabled").id("temporal-aa-status").tooltip(|window, cx| {
                crate::app::widgets::tip("Temporal AA can hide debug drawing. Change AA in the game's graphics settings if needed.", window, cx)
            }));
        }
        view = view.child(muted("Practice preferences").text_size(dp(12.)).pt_3());
        for preference in Preference::ALL
            .into_iter()
            .chain(Meter::ALL.map(Preference::Meter))
        {
            view = view.child(self.preference_row(look, preference, cx));
        }
        view.child(self.press(
            look,
            "ds1-shortcut-settings",
            "Configure global shortcuts and Niri windows",
            Action::Go(Destination::Settings("DS1 shortcuts")),
            true,
            cx,
        ))
        .child(self.press(
            look,
            "speed-toggle",
            "Toggle desired animation speed",
            Action::Ds1Practice(Practice::ToggleSpeed),
            self.ready(),
            cx,
        ))
        .child(
            row()
                .gap_2()
                .child(self.press(
                    look,
                    "speed-down",
                    "Speed −0.25",
                    Action::Ds1Practice(Practice::AdjustSpeed(false)),
                    self.ready(),
                    cx,
                ))
                .child(self.press(
                    look,
                    "speed-up",
                    "Speed +0.25",
                    Action::Ds1Practice(Practice::AdjustSpeed(true)),
                    self.ready(),
                    cx,
                )),
        )
    }

    fn preference_row(
        &self,
        look: &Look,
        preference: veyveytool_core::ds1_practice::Preference,
        cx: &Context<Self>,
    ) -> Div {
        use veyveytool_core::ds1_practice::{Action as Practice, Preference};
        self.switch_line(
            look,
            Piece::switch(
                format!("practice-{preference:?}"),
                preference.label(),
                preference.enabled(&self.snapshot.ds1_settings),
                self.snapshot.game == Some(Game::DarkSouls1),
            ),
            match preference {
                Preference::HealOverTime => {
                    "Healing: 3.3% max HP every 64 ms. Reapplied after load."
                }
                _ => "Enabled flags are reapplied after load",
            },
            Action::Ds1Practice(Practice::Toggle(preference)),
            cx,
        )
    }
}
