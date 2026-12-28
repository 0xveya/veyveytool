//! Which of their looks Home and the fights have.
use super::*;
use crate::app::home::HomeAction;
#[cfg(feature = "inspector")]
use crate::app::inspector::{Look, Setting};
use veyveytool_core::home::Screen;

impl Desktop {
    pub(super) fn home_settings(&self, cx: &Context<Self>) -> AnyElement {
        let shown = self.home.settings.screen;
        let screens = Screen::ALL.map(|screen| {
            let action = Action::Home(HomeAction::Show(screen));
            (screen.label(), screen == shown, action)
        });
        let choice = self.setting_choice("home-screen", "Home", screens.into(), cx);
        (SettingsSection::new("Home").setting("Shows", choice))
            .view()
            .into_any_element()
    }

    #[cfg(feature = "inspector")]
    pub(super) fn fight_settings(&self, cx: &Context<Self>) -> AnyElement {
        let shown = self.inspector.look;
        let looks = Look::ALL
            .map(|(look, name)| (name, look == shown, Action::FightLook(Setting::Look(look))));
        let look = self.setting_choice("fight-look", "Flowchart", looks.into(), cx);
        let pictures = self.inspector.pictures;
        let switch = |id, name, on, setting| {
            self.setting_switch(id, name, on, Action::FightLook(setting), cx)
        };
        let (moves, play) = ("Turns, strafes and steps", "Play pictures under the mouse");
        let section = SettingsSection::new("Bosses & AI")
            .setting("Flowchart", look)
            .setting(
                moves,
                switch(
                    "fight-moves",
                    moves,
                    pictures.moves,
                    Setting::Moves(!pictures.moves),
                ),
            )
            .setting(
                play,
                switch(
                    "fight-play",
                    play,
                    pictures.play,
                    Setting::Play(!pictures.play),
                ),
            );
        self.effect_settings(section, cx).view().into_any_element()
    }
}
