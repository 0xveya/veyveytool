//! Tools: menus of the game, flasks, the startup spawn and DS1's practice
//! preferences.
use super::*;

impl Desktop {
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
        use veyveytool_core::startup_spawn::{self as startup, Change};
        let entry = self.snapshot.startup_spawn.get(game);
        let noun = startup::a_noun(game);
        let reason = startup::unsupported_reason(game);
        let text = match entry.item.and_then(|id| startup::item_name(game, id)) {
            Some(name) => format!("Spawn {name} on new game"),
            None => format!("Spawn {noun} on new game"),
        };
        let hint = match (&reason, entry.item) {
            (Some(reason), _) => Some(reason.clone()),
            (None, None) => Some(format!(
                "Choose {noun} in Items, then switch on its new-game spawn"
            )),
            (None, Some(_)) => None,
        };
        // A spawn that is on can always be switched off, even where it could
        // no longer fire; switching on needs an item and a new-game signal.
        let can_toggle = entry.enabled || (reason.is_none() && entry.item.is_some());
        let unavailable = reason.is_some();
        let action = Action::StartupSpawn(game, Change::Enabled(!entry.enabled));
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
                    Some(if entry.enabled { "off" } else { "on" }),
                ))),
                true,
                cx,
            )
            .ghost()
            .xsmall()
            .icon(icon("terminal").size(px(16.)))
            .tab_stop(false)
            .accessibility_label(format!("Copy {text} CLI command"))
            .tooltip("Copy CLI command");
        let switch = Switch::new(SharedString::from(format!(
            "startup-spawn-{}",
            veyveytool_core::route::game_id(game)
        )))
        .small()
        .accessibility_label(text.clone())
        .tooltip(hint.unwrap_or_else(|| "Spawns once when a new character first loads. Stays enabled across restarts until switched off. Choose the item in Practice → Items.".into()))
        .checked(entry.enabled)
        .disabled(!can_toggle)
        .on_click(cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)));
        column()
            .group("control-row")
            .justify_center()
            .when(divided, |row| {
                row.min_h(px(ROW_HEIGHT))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
            })
            .child(
                row()
                    .gap_2()
                    .child(
                        row()
                            .flex_1()
                            .min_w(px(72.))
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
                s.child(muted("Startup spawn unavailable").text_size(px(12.)))
            })
    }

    pub(super) fn tools_view(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let utility = veyveytool_core::utility::Utility::new(context.game);
        let mut view = column().gap_2().px_3().py_1();
        for (group, options) in utility.groups.into_iter().enumerate() {
            let selected = self
                .ui
                .tools
                .get(&format!("{:?}-{group}", context.game))
                .copied();
            view = view.child(
                row()
                    .min_h(px(ROW_HEIGHT))
                    .flex_wrap()
                    .gap_x_3()
                    .gap_y_1()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .child(label(options.tool.label()).flex_1().min_w(px(64.)))
                    .child(
                        row()
                            .flex_1()
                            .min_w(px(176.))
                            .max_w(px(340.))
                            .gap_1()
                            .child(div().flex_1().min_w(px(96.)).child(self.select(
                                (context, Selection::Tool(group)),
                                options.choices.into_iter().map(|c| c.1).collect(),
                                selected,
                                options.tool.label(),
                                window,
                                cx,
                            )))
                            .child(self.button(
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
            view = view.child(self.flask_row(cx));
        }
        if veyveytool_core::startup_spawn::unsupported_reason(context.game).is_none()
            || self.snapshot.startup_spawn.get(context.game).enabled
        {
            view = view.child(muted("Startup spawn").text_size(px(12.)).pt_3());
            view = view.child(self.startup_spawn_row(context.game, true, cx));
        }
        if context.game == Game::DarkSouls1 {
            view = view.child(self.skin_rows(context, window, cx));
            view = self.append_ds1_practice(view, cx);
        }
        div()
            .id("tools-scroll")
            .flex_1()
            .overflow_y_scroll()
            .child(view)
            .into_any_element()
    }

    fn flask_row(&self, cx: &Context<Self>) -> Div {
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
                self.button(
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
            .min_h(px(ROW_HEIGHT))
            .flex_wrap()
            .gap_2()
            .child(label("Flasks").flex_1().min_w(px(64.)))
            .child(flasks)
    }

    fn append_ds1_practice(&self, mut view: Div, cx: &Context<Self>) -> Div {
        use veyveytool_core::ds1_practice::{Action as Practice, Meter, Preference};
        if self.snapshot.ds1_temporal_aa == Some(true) {
            view = view.child(muted("Temporal AA enabled").id("temporal-aa-status").tooltip(|window, cx| {
                gpui::component::tooltip::Tooltip::new("Temporal AA can hide debug drawing. Change AA in the game's graphics settings if needed.").build(window, cx)
            }));
        }
        view = view.child(muted("Practice preferences").text_size(px(12.)).pt_3());
        for preference in Preference::ALL
            .into_iter()
            .chain(Meter::ALL.map(Preference::Meter))
        {
            view = view.child(self.preference_row(preference, cx));
        }
        view.child(self.button(
            "ds1-shortcut-settings",
            "Configure global shortcuts and Niri windows",
            Action::Go(Destination::Settings("DS1 shortcuts")),
            true,
            cx,
        ))
        .child(self.button(
            "speed-toggle",
            "Toggle desired animation speed",
            Action::Ds1Practice(Practice::ToggleSpeed),
            self.ready(),
            cx,
        ))
        .child(
            row()
                .gap_2()
                .child(self.button(
                    "speed-down",
                    "Speed −0.25",
                    Action::Ds1Practice(Practice::AdjustSpeed(false)),
                    self.ready(),
                    cx,
                ))
                .child(self.button(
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
        preference: veyveytool_core::ds1_practice::Preference,
        cx: &Context<Self>,
    ) -> Div {
        use veyveytool_core::ds1_practice::{Action as Practice, Preference};
        let action = Action::Ds1Practice(Practice::Toggle(preference));

        row()
            .min_h(px(ROW_HEIGHT))
            .gap_2()
            .border_b_1()
            .border_color(rgb(DIVIDER))
            .child(label(preference.label()).flex_1())
            .child(
                Switch::new(SharedString::from(format!("practice-{preference:?}")))
                    .small()
                    .accessibility_label(preference.label())
                    .tooltip(match preference {
                        Preference::HealOverTime => {
                            "Healing: 3.3% max HP every 64 ms. Reapplied after load."
                        }
                        _ => "Enabled flags are reapplied after load",
                    })
                    .checked(preference.enabled(&self.snapshot.ds1_settings))
                    .disabled(self.snapshot.game != Some(Game::DarkSouls1))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(action.clone(), window, cx)
                    })),
            )
    }
}
