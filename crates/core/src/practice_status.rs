//! What changes how a game plays, and the list or code of it that can stay in the
//! game, also once veyveytool is closed.
use crate::{
    catalog, connection,
    domain::Section,
    game_hud::{Hud, Huds},
    game_overlay,
    route::game_id,
};
use veyveytool_games::Game;
use veyveytool_overlay_host::overlay::Frame;
use veyveytool_panel::{Along, Line, Panel, Piece, Place};
use veyveytool_status_code::Status;

/// What the controls of a section say, in the order of the catalog.
type Values = Vec<(Section, Vec<Option<String>>)>;

/// Whether a control changes how the game plays. Most switches for events are
/// the story's own progress, the options for attaching aren't on yet, the
/// hook that finds the target is always there, and rune arcs are the game's.
fn counts(section: Section, key: &str) -> bool {
    match section {
        _ if matches!(key, "save-target-hook" | "rune-arc") => false,
        Section::Player | Section::Target | Section::Utility => true,
        Section::Events => matches!(
            key,
            "disable-events" | "rykard-no-mega" | "lion-phase-lock" | "lion-miniboss-phase-lock"
        ),
        _ => false,
    }
}

fn is_on(key: &str, value: &str) -> bool {
    match key {
        "animation-speed" | "game-speed" | "target-speed" => {
            value.parse::<f32>().is_ok_and(|v| v != 1.)
        }
        "collision-draw-mode" => value != "0",
        "fps-cap" => value
            .parse::<f32>()
            .is_ok_and(|v| v > 0. && (v - 60.).abs() > 0.5),
        _ => value == "On",
    }
}

/// A line for each switch that's on and each value that isn't the game's own,
/// which the status then has as well.
pub fn switches(game: Game, values: &Values, status: &mut Status) -> Vec<Line> {
    let mut lines = Vec::new();
    for (section, values) in values {
        for (command, value) in catalog::controls(game, *section).iter().zip(values) {
            if let (Some(key), Some(value)) = (command.key(), value)
                && counts(*section, key)
                && is_on(key, value)
                && status.enable(key)
            {
                let value = if value == "On" { "" } else { value };
                lines.push(if *section == Section::Target {
                    Line::new(format!("Target · {command}"), value)
                } else {
                    Line::new(command.to_string(), value)
                });
            }
        }
    }
    lines
}

/// The list, the code or both, if one of them is wanted. The code alone is in
/// the corner where the games show nothing, the list above the souls.
pub fn piece(hud: &Hud, read: impl FnOnce() -> (Vec<Line>, String)) -> Option<Piece> {
    if !hud.list && !hud.code {
        return None;
    }
    let (mut lines, mut code) = read();
    let (right, bottom) = if hud.list { (16., 150.) } else { (4., 4.) };
    if !hud.list {
        lines.clear();
    }
    if !hud.code {
        code.clear();
    }
    Some(Piece {
        name: "What is on",
        place: Place::new(Along::end(right), Along::end(bottom)),
        lines,
        footer: code,
        is_kept: true,
    })
}

/// What is still on in the attached game.
fn left_on(game: Game) -> (Vec<Line>, String) {
    // Some switches only say what they were at the last look.
    (veyveytool_games::lifecycle(game).update)();
    let values = Section::ALL
        .into_iter()
        .filter(|section| section.available(game) && *section != Section::AttachOptions)
        .map(|section| {
            let controls = catalog::controls(game, section).iter();
            (section, controls.map(connection::read_value).collect())
        })
        .collect();
    let mut status = Status::default();
    let lines = switches(game, &values, &mut status);
    let code = (!lines.is_empty()).then(|| status.encode(game_id(game)));
    (lines, code.flatten().unwrap_or_default())
}

/// Leaves the list or code of what is still on in the attached game, if it's
/// wanted there. It stays when nobody is there to draw it any more.
pub(crate) fn leave(game: Game) {
    let hud = Huds::load().unwrap_or_default().of(game);
    let piece = piece(&hud, || left_on(game)).filter(|piece| !piece.is_empty());
    game_overlay::leave(
        game,
        piece.map(|piece| {
            move |display| {
                let mut panel = Panel::<()>::new(display);
                panel.arrange_as(hud.places);
                panel.show_pieces(vec![piece]);
                let mut frame = Frame::new();
                let colors = (&veyveytool_theme::Theme::default().palette()).into();
                panel.draw(&mut frame, &colors, false);
                frame
            }
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Command;

    #[test]
    fn nothing_is_shown_or_read_until_it_is_wanted() {
        let read = || (vec![Line::new("No Death", "")], "V1-code".to_owned());
        assert_eq!(piece(&Hud::default(), || unreachable!()), None);
        let shown = |list, code| {
            let hud = Hud {
                list,
                code,
                ..Default::default()
            };
            let piece = piece(&hud, read).unwrap();
            (piece.lines.len(), piece.footer)
        };
        assert_eq!(shown(false, true), (0, "V1-code".to_owned()));
        assert_eq!(shown(true, false), (1, String::new()));
        assert_eq!(shown(true, true), (1, "V1-code".to_owned()));
    }

    /// A new switch needs a number in the code, or it would be on unseen.
    #[test]
    fn every_switch_has_a_place_in_the_code() {
        for game in crate::custom::GAMES {
            for section in Section::ALL {
                for command in catalog::controls(game, section) {
                    if let (Command::Toggle(_), Some(key)) = (command, command.key())
                        && counts(section, key)
                    {
                        assert!(Status::default().enable(key), "{game}: {key}");
                    }
                }
            }
        }
    }
}
