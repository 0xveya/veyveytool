//! Which controls belong together, and what each is called next to its group's
//! name. One list for all games: a game shows the groups it has something for.
use crate::domain::Section;
use veyveytool_games::Command;

/// A control's full name, and its name within the group.
type Named = (&'static str, &'static str);

pub struct Group {
    pub title: &'static str,
    controls: &'static [Named],
}

const fn group(title: &'static str, controls: &'static [Named]) -> Group {
    Group { title, controls }
}

const GROUPS: &[Group] = &[
    group(
        "Survive",
        &[
            ("No Death", "No Death"),
            ("No Damage", "No Damage"),
            ("No Hit", "No Hit"),
            ("Infinite Poise", "Infinite Poise"),
            ("No Gravity", "No Gravity"),
            ("No Hollowing", "No Hollowing"),
        ],
    ),
    group(
        "Infinite",
        &[
            ("Infinite Stamina", "Stamina"),
            ("Infinite FP", "FP"),
            ("Infinite Casts", "Casts"),
            ("Infinite Consumables", "Consumables"),
            ("Infinite Arrows", "Arrows"),
            ("Infinite Durability", "Durability"),
        ],
    ),
    group("Stealth", &[("Hidden", "Hidden"), ("Silent", "Silent")]),
    group(
        "Damage",
        &[("One Shot", "One Shot"), ("Rune Arc", "Rune Arc")],
    ),
    group(
        "On death",
        &[
            ("No Soul Loss", "No Soul Loss"),
            ("No Rune Loss On Death", "No Rune Loss"),
            ("No Rune Arc Loss", "No Rune Arc Loss"),
            ("No Time Pass On Death", "No Time Pass"),
        ],
    ),
    group(
        "Torrent",
        &[
            ("Torrent Anywhere", "Anywhere"),
            ("Torrent No Death", "No Death"),
        ],
    ),
    group(
        "Souls",
        &[
            ("No Soul Gain", "No Gain"),
            ("No Soul Memory Gain", "No Soul Memory"),
        ],
    ),
    group(
        "Runes",
        &[
            ("No Rune Gain", "No Rune Gain"),
            ("Set RFBS On Load", "RFBS On Load"),
        ],
    ),
    group(
        "Everyone",
        &[
            ("All No Death", "No Death"),
            ("All No Dead", "No Death"),
            ("All No Damage", "No Damage"),
            ("All No Hit", "No Hit"),
            ("All No Attack", "No Attack"),
            ("All No Move", "No Move"),
            ("All Disable AI", "No AI"),
            ("Disable AI", "No AI"),
            ("All No Update", "Freeze"),
        ],
    ),
    group(
        "Enemies",
        &[
            ("Negate Enemy Hits", "Negate Hits"),
            ("Heal Enemies On Hit", "Heal On Hit"),
            ("Stop Four Kings", "Stop Four Kings"),
        ],
    ),
    group(
        "Movement",
        &[
            ("No Clip", "No Clip"),
            ("Disable Roll", "No Roll"),
            ("No Roll", "No Roll"),
            ("Disable Jump", "No Jump"),
            ("Disable Backstep", "No Backstep"),
            ("No Baby Jumps", "No Baby Jumps"),
        ],
    ),
    group(
        "Travel",
        &[
            ("Show All Maps", "All Maps"),
            ("Show All Graces", "All Graces"),
            ("Map In Combat", "Map In Combat"),
            ("Travel In Dungeons", "From Dungeons"),
            ("Warp Home Pose", "Warp Home Pose"),
        ],
    ),
    group(
        "Items",
        &[
            ("Guaranteed Drop", "Guaranteed Drop"),
            ("Guaranteed Bkh Drop", "Guaranteed BKH"),
            ("Full Shop Lineup", "Full Shops"),
            ("Access Full Shops", "Full Shops"),
        ],
    ),
    group(
        "Game",
        &[
            ("Fast Quitout", "Fast Quitout"),
            ("Fast Dialogue", "Fast Dialogue"),
            ("No Menu Delay", "No Menu Delay"),
            ("Freeze World", "Freeze World"),
            ("Effects FPS Fix", "Effects FPS Fix"),
            ("Stutter Fix", "Stutter Fix"),
            ("Disable Achievements", "No Achievements"),
            ("Disable Double Click", "No Double Click"),
            ("Mute Music", "Mute Music"),
            ("Disable Logos", "Skip Logos"),
            ("Skip Credits", "Skip Credits"),
            ("Disable Area Welcome Message", "No Area Message"),
            ("No Map Acquired Popups", "No Map Popups"),
            ("Disable Camera Follow", "No Camera Follow"),
            ("Death Cam", "Death Cam"),
            ("Filter Override", "Filter Override"),
        ],
    ),
    group(
        "Draw",
        &[
            ("Draw Hitboxes", "Hitboxes"),
            ("Draw Poise Bars", "Poise Bars"),
            ("Draw Player Sound", "Player Sound"),
            ("Draw Sound View", "Sound View"),
            ("Draw Low Hit", "Low Hit"),
            ("Draw High Hit", "High Hit"),
            ("Draw Ragdolls", "Ragdolls"),
            ("Draw Navigation Route", "Navigation Route"),
            ("Draw Events", "Events"),
            ("Draw Map Tiles", "Map Tiles"),
            ("Draw Map Tiles (Detail)", "Map Tiles (Detail)"),
            ("Show Tiles On Map", "Tiles On Map"),
            ("Draw Debug Minimap", "Debug Minimap"),
        ],
    ),
    group(
        "Targeting view",
        &[
            ("Targeting View (All Enemies)", "All Enemies"),
            ("Reduced Targeting View", "Reduced"),
        ],
    ),
    group(
        "Hide",
        &[
            ("Hide Characters", "Characters"),
            ("Hide Map", "Map"),
            ("Hide Objects", "Objects"),
            ("Hide Effects", "Effects"),
            ("Hide Melina", "Melina"),
        ],
    ),
    // What a boss or a place has comes together, whatever kind it is.
    group(
        "Divine Beast Dancing Lion",
        &[
            ("Lion: Lightning Phase", "Lightning"),
            ("Lion: Frost Phase", "Frost"),
            ("Lion: Wind Phase", "Wind"),
            ("Lion: Lock Phase", "Lock Phase"),
        ],
    ),
    group(
        "Dancing Lion, miniboss",
        &[
            ("Lion Miniboss: Deathblight Phase", "Deathblight"),
            ("Lion Miniboss: Frost Phase", "Frost"),
            ("Lion Miniboss: Wind Phase", "Wind"),
            ("Lion Miniboss: Lock Phase", "Lock Phase"),
        ],
    ),
    group("Rykard", &[("Rykard: No Mega Attack", "No Mega Attack")]),
    group("Elden Beast", &[("Fight Elden Beast", "Fight")]),
    group("Fortissax", &[("Fight Fortissax", "Fight")]),
    group("Metyr", &[("Unlock Metyr", "Unlock")]),
    group("Shadow of the Erdtree", &[("DLC Clear", "Cleared")]),
    group("Darkeater Midir", &[("Unlock Midir", "Unlock")]),
    group("Kalameet", &[("Unlock Kalameet", "Unlock")]),
    group(
        "Ivory King",
        &[
            ("Skip Ivory King Gauntlet", "Skip Gauntlet"),
            ("Disable Loyce Knights", "No Loyce Knights"),
        ],
    ),
    group(
        "Loyce Knights freed",
        &[
            ("Loyce Knight Freed (Outer Wall)", "Outer Wall"),
            ("Loyce Knight Freed (Abandoned Dwelling)", "Dwelling"),
            ("Loyce Knight Freed (Lower Garrison)", "Lower Garrison"),
        ],
    ),
    group(
        "Dark Chasm lit",
        &[
            ("Dark Chasm Lit (Shaded Woods)", "Shaded Woods"),
            ("Dark Chasm Lit (Drangleic Castle)", "Drangleic"),
            ("Dark Chasm Lit (Black Gulch)", "Black Gulch"),
        ],
    ),
    group(
        "Belfry Gargoyles gate",
        &[
            ("Open Belfry Gargoyles Gate", "Open"),
            ("Close Belfry Gargoyles Gate", "Close"),
        ],
    ),
    group(
        "Ring the bell",
        &[
            ("Ring Gargoyle Bell", "Gargoyles"),
            ("Ring Quelaag Bell", "Quelaag"),
        ],
    ),
    group(
        "Bring to Firelink",
        &[
            ("Griggs To Firelink", "Griggs"),
            ("Logan To Firelink", "Logan"),
            ("Laurentius To Firelink", "Laurentius"),
        ],
    ),
    group(
        "Last bosses unlocked",
        &[
            ("Nashandra Unlocked", "Nashandra"),
            ("Aldia Unlocked", "Aldia"),
        ],
    ),
    group(
        "World",
        &[
            ("Open Sens Gate", "Open Sen's Gate"),
            ("Place Lordvessel", "Place Lordvessel"),
            ("Drain New Londo", "Drain New Londo"),
            ("King's Ring Acquired", "Has King's Ring"),
            ("Flexile Ship Docked", "Ship Docked"),
            ("Mytha Poison Drained", "No Mytha Poison"),
            ("Brume Tower Activated", "Brume Tower On"),
            ("Aava Visible", "Aava Visible"),
            ("Alsana's Seal Undone", "Seal Undone"),
            ("Night Time", "Night"),
            ("Blood Moon", "Blood Moon"),
        ],
    ),
    group(
        "Events",
        &[
            ("Start Event Logger", "Log Events"),
            ("Disable Events", "Disable Events"),
        ],
    ),
    // Buttons that aren't about one thing stand first, without a heading.
    group(
        "",
        &[
            ("Heal", "Heal"),
            ("Rest", "Rest"),
            ("Ember", "Ember"),
            ("RFBS", "RFBS"),
            ("Rtsr", "RTSR"),
            ("Restore Casts", "Restore Casts"),
            ("Restore Humanity", "Restore Humanity"),
            ("Give Souls", "Give Souls"),
            ("Die", "Die"),
            ("Quitout", "Quitout"),
            ("Force Save", "Save Game"),
            ("Trigger New Game", "New Game Plus"),
            ("Unlock Bonfire Warps", "Unlock Bonfire Warps"),
        ],
    ),
    group(
        "Position",
        &[
            ("Save Position", "Save 1"),
            ("Restore Position", "Go To 1"),
            ("Save Position2", "Save 2"),
            ("Restore Position2", "Go To 2"),
        ],
    ),
    group(
        "Break weapon",
        &[
            ("Break Right Hand1", "Right 1"),
            ("Break Right Hand2", "Right 2"),
            ("Break Left Hand1", "Left 1"),
            ("Break Left Hand2", "Left 2"),
        ],
    ),
];

/// The target has names of the player's, with another meaning.
const TARGET: &[Group] = &[
    group(
        "Defense",
        &[
            ("No Damage", "No Damage"),
            ("No Death", "No Death"),
            ("No Hit", "No Hit"),
            ("No Heal", "No Heal"),
            ("No Stagger", "No Stagger"),
        ],
    ),
    group(
        "Behavior",
        &[
            ("No Attack", "No Attack"),
            ("No Move", "No Move"),
            ("Repeat Last Action", "Repeat Last"),
            ("Disable AI", "No AI"),
            ("Disable AI Except Target", "No AI For Others"),
        ],
    ),
    group(
        "Show",
        &[
            ("Targeting View", "Targeting View"),
            ("Save Target Hook", "Keep Target"),
        ],
    ),
    group(
        "",
        &[
            ("Heal", "Heal"),
            ("Next Phase", "Next Phase"),
            ("Reset Position", "Reset Position"),
            ("Kill", "Kill"),
            ("Kill All But Target", "Kill Others"),
        ],
    ),
];

/// A control in its group: its place in the list given, and its name there.
pub struct Placed {
    pub index: usize,
    pub name: String,
}

/// What a control without a heading is called, which says all there is to say.
pub(crate) fn plain_name(name: &str) -> Option<&'static str> {
    let plain = GROUPS.iter().find(|group| group.title.is_empty())?;
    let mut names = plain.controls.iter();
    names
        .find(|(full, _)| *full == name)
        .map(|(_, short)| *short)
}

/// `controls` (with their places) in groups, in the order they are shown.
/// Those no group knows come last, under their own names.
pub fn grouped<'a>(
    section: Section,
    controls: impl IntoIterator<Item = (usize, &'a Command)>,
) -> Vec<(&'static str, Vec<Placed>)> {
    let groups = if section == Section::Target {
        TARGET
    } else {
        GROUPS
    };
    let mut left: Vec<(usize, String)> = (controls.into_iter())
        .map(|(index, command)| {
            let name = command.to_string();
            let name = match name.strip_prefix("Target ") {
                Some(name) if section == Section::Target => name.to_owned(),
                _ => name,
            };
            (index, name)
        })
        .collect();
    let mut shown = Vec::new();
    for group in groups {
        let placed: Vec<_> = (group.controls.iter())
            .filter_map(|(full, short)| {
                let at = left.iter().position(|(_, name)| name == full)?;
                Some(Placed {
                    index: left.remove(at).0,
                    name: (*short).into(),
                })
            })
            .collect();
        if !placed.is_empty() {
            shown.push((group.title, placed));
        }
    }
    if !left.is_empty() {
        let rest = left
            .into_iter()
            .map(|(index, name)| Placed { index, name })
            .collect();
        shown.push(("More", rest));
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::{Command, GROUPS, Section, TARGET, grouped};
    use crate::{catalog, custom::GAMES};

    const SECTIONS: [Section; 5] = [
        Section::Player,
        Section::Target,
        Section::Utility,
        Section::Events,
        Section::AttachOptions,
    ];

    #[test]
    fn every_switch_and_button_of_every_game_has_a_group() {
        for game in GAMES {
            for section in SECTIONS {
                let controls = (catalog::controls(game, section).iter().enumerate())
                    .filter(|(_, command)| matches!(command, Command::Toggle(_) | Command::Unit(_)))
                    .collect::<Vec<_>>();
                let groups = grouped(section, controls.iter().copied());
                let more: Vec<_> = (groups.iter())
                    .filter(|(title, _)| *title == "More")
                    .flat_map(|(_, placed)| placed.iter().map(|control| &control.name))
                    .collect();
                assert!(more.is_empty(), "{game} {section:?}: {more:?}");
                let mut places: Vec<_> = (groups.iter())
                    .flat_map(|(_, placed)| placed.iter().map(|control| control.index))
                    .collect();
                places.sort_unstable();
                assert!(
                    places
                        .into_iter()
                        .eq(controls.iter().map(|(index, _)| *index))
                );
                for (title, placed) in &groups {
                    let mut names: Vec<_> = placed.iter().map(|control| &control.name).collect();
                    names.sort();
                    names.dedup();
                    assert_eq!(names.len(), placed.len(), "{game} {title}: a name twice");
                }
            }
        }
    }

    #[test]
    fn a_control_is_in_one_group() {
        for groups in [GROUPS, TARGET] {
            let mut names: Vec<_> = (groups.iter())
                .flat_map(|group| group.controls.iter().map(|(full, _)| *full))
                .collect();
            let count = names.len();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), count);
        }
    }
}
