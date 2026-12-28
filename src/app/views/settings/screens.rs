//! How the fights look.
use super::*;
use crate::app::inspector::{Look, Setting};

impl Desktop {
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
        SettingsSection::new("Bosses & AI")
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
            )
            .view()
            .into_any_element()
    }
}
