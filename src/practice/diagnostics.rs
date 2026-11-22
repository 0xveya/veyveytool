use super::Message;
use gubtool_bindings::{Game, attached, bloodborne, darksouls2, darksouls3, eldenring};
use iced::{
    Element, Fill,
    widget::{button, column, row, text},
};

#[derive(Default)]
pub struct Diagnostics {
    rows: Vec<(&'static str, String)>,
}

impl Diagnostics {
    pub fn refresh(&mut self, game: Game) {
        let loaded = match game {
            Game::DarkSouls2 => darksouls2::is_player_loaded(),
            Game::DarkSouls3 => darksouls3::is_player_loaded(),
            Game::Bloodborne => bloodborne::is_player_loaded(),
            Game::EldenRing => eldenring::is_player_loaded(),
        };
        self.rows = vec![
            ("Process", attached::comm().unwrap_or_default().to_owned()),
            (
                "PID",
                attached::pid()
                    .map(|pid| pid.to_string())
                    .unwrap_or_default(),
            ),
            (
                "Executable",
                attached::path()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default(),
            ),
            ("Module base", format!("{:#x}", attached::module_base())),
            (
                "Address size",
                if attached::is_32() {
                    "32-bit"
                } else {
                    "64-bit"
                }
                .into(),
            ),
            ("Uptime", format!("{:.1} s", attached::uptime())),
            ("Player loaded", if loaded { "Yes" } else { "No" }.into()),
        ];
        if let Ok(Some(port)) = attached::port() {
            self.rows.push(("Worker port", port.to_string()));
        }
    }

    pub fn view(&self, connected: bool) -> Element<'_, Message> {
        let mut view = column![].spacing(12);
        if connected {
            for (label, value) in &self.rows {
                view = view.push(
                    row![text(*label).size(14).width(126), text(value).width(Fill)].spacing(10),
                );
            }
        } else {
            view = view.push(text("Attach to a game to see its process diagnostics.").size(14));
        }
        view.push(button("Open Gubtool terminal tools").on_press(Message::OpenTerminal))
            .into()
    }
}
