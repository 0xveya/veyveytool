//! Portable, checksummed records of active practice tools.
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as BASE64};

pub const PREFIX: &str = "V1-";
const GAMES: &[&str] = &[
    "dark-souls-1",
    "dark-souls-2",
    "dark-souls-3",
    "bloodborne",
    "elden-ring",
];

// Wire IDs are indices. Append only, including when a command goes away.
const COMMANDS: &[&str] = &[
    "access-full-shops",
    "all-disable-ai",
    "all-no-arrow-consume",
    "all-no-attack",
    "all-no-damage",
    "all-no-dead",
    "all-no-death",
    "all-no-hit",
    "all-no-magic-qty-consume",
    "all-no-move",
    "all-no-mp-consume",
    "all-no-update",
    "all-targeting-view",
    "death-cam",
    "disable-achievements",
    "disable-ai",
    "disable-ai-except-target",
    "disable-area-welcome-message",
    "disable-backstep",
    "disable-camera-follow",
    "disable-double-click",
    "disable-events",
    "disable-jump",
    "disable-logos",
    "disable-roll",
    "draw-debug-minimap",
    "draw-events",
    "draw-high-hit",
    "draw-hitboxes",
    "draw-low-hit",
    "draw-map-tiles",
    "draw-map-tiles-detail",
    "draw-navigation-route",
    "draw-player-sound",
    "draw-poise-bars",
    "draw-ragdolls",
    "draw-sound-view",
    "enable-player-reload",
    "fast-quitout",
    "filter-override",
    "freeze-world",
    "full-shop-lineup",
    "guaranteed-bkh-drop",
    "guaranteed-drop",
    "heal-enemies-on-hit",
    "hidden",
    "hide-characters",
    "hide-effects",
    "hide-map",
    "hide-objects",
    "infinite-arrows",
    "infinite-casts",
    "infinite-consumables",
    "infinite-durability",
    "infinite-fp",
    "infinite-poise",
    "infinite-stamina",
    "lion-miniboss-phase-lock",
    "lion-phase-lock",
    "map-in-combat",
    "mute-music",
    "negate-enemy-hits",
    "no-baby-jumps",
    "no-clip",
    "no-damage",
    "no-death",
    "no-gravity",
    "no-hit",
    "no-hollowing",
    "no-map-popups",
    "no-roll",
    "no-rune-arc-loss",
    "no-rune-gain",
    "no-rune-loss-on-death",
    "no-soul-gain",
    "no-soul-loss",
    "no-soul-memory-gain",
    "no-time-pass-on-death",
    "one-shot",
    "player-exterminate",
    "reduced-targeting-view",
    "rune-arc",
    "rykard-no-mega",
    "set-rfbs-on-load",
    "show-all-graces",
    "show-all-maps",
    "show-map-tiles",
    "silent",
    "skip-credits",
    "start-event-logger",
    "stop-four-kings",
    "stutter-fix",
    "target-disable-ai",
    "target-no-attack",
    "target-no-damage",
    "target-no-death",
    "target-no-heal",
    "target-no-hit",
    "target-no-move",
    "target-no-stagger",
    "target-only-ai",
    "target-repeat-last-action",
    "target-targeting-view",
    "torrent-anywhere",
    "torrent-no-death",
    "travel-in-dungeons",
    "warp-home-pose",
    "animation-speed",
    "game-speed",
    "target-speed",
    "fps-cap",
    "collision-draw-mode",
    "free-camera",
    "camera-stealth",
    "camera-hud-hidden",
    "camera-player-hidden",
    "camera-noclip",
    "camera-pause",
    "camera-sun",
    "camera-speed",
    "heal-over-time",
    "visible-dark-areas",
    "record-fights",
    "count-hits",
    "effects-fps-fix",
    "fast-dialogue",
    "no-menu-delay",
    "hide-melina",
];
const VIEWERS: &[&str] = &[
    "Boss stats",
    "Poise viewer",
    "Target activity",
    "Resistances",
    "AI viewer",
    "Enemy viewer",
    "Event log",
    "Camera",
    "Fights",
    "Map",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Visibility {
    Viewed,
    Background,
    Minimized,
}

impl Visibility {
    pub fn label(self) -> &'static str {
        match self {
            Self::Viewed => "viewed",
            Self::Background => "background",
            Self::Minimized => "minimized",
        }
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Status {
    flags: [u8; 32],
}

impl Status {
    pub fn enable(&mut self, command: &str) -> bool {
        let Some(id) = COMMANDS.iter().position(|key| *key == command) else {
            return false;
        };
        self.insert(id);
        true
    }

    /// Keep the most visible instance when two windows show the same viewer.
    pub fn viewer(&mut self, name: &str, state: Visibility) {
        let Some(index) = VIEWERS.iter().position(|key| *key == name) else {
            return;
        };
        let first = 192 + index * 3;
        let id = first + state as usize;
        if !(first..id).any(|other| self.has(other)) {
            for other in id + 1..first + 3 {
                self.flags[other / 8] &= !(1 << (other % 8));
            }
            self.insert(id);
        }
    }

    fn has(&self, id: usize) -> bool {
        self.flags[id / 8] & (1 << (id % 8)) != 0
    }
    fn insert(&mut self, id: usize) {
        self.flags[id / 8] |= 1 << (id % 8);
    }

    pub fn entries(&self) -> impl Iterator<Item = (&'static str, Option<Visibility>)> + '_ {
        let viewers = VIEWERS.iter().enumerate().filter_map(|(i, name)| {
            [
                Visibility::Viewed,
                Visibility::Background,
                Visibility::Minimized,
            ]
            .into_iter()
            .find(|state| self.has(192 + i * 3 + *state as usize))
            .map(|state| (*name, Some(state)))
        });
        viewers.chain(
            COMMANDS
                .iter()
                .enumerate()
                .filter_map(|(i, key)| self.has(i).then_some((*key, None))),
        )
    }

    pub fn encode(&self, game: &str) -> Option<String> {
        let id = GAMES.iter().position(|name| *name == game)? as u8;
        let mut bytes = vec![id];
        for i in 0..256 {
            if self.has(i) {
                bytes.push(i as u8);
            }
        }
        if bytes.len() > 33 {
            bytes.clear();
            bytes.push(id | 128);
            bytes.extend(self.flags);
        }
        bytes.extend(crc32fast::hash(&bytes).to_le_bytes());
        Some(format!("{PREFIX}{}", BASE64.encode(bytes)))
    }
}

/// Letters that look the same in a screenshot.
const ALIKE: [&str; 2] = ["Il1", "O0"];
/// More ways to read a code aren't tried. The checksum tells them apart.
const MOST_WAYS: usize = 1 << 14;

/// Reads a code, also when someone who copied it by eye took one letter for
/// another that looks the same.
pub fn decode(code: &str) -> Result<(&'static str, Status), &'static str> {
    let code = code
        .trim()
        .strip_prefix(PREFIX)
        .ok_or("Unsupported status version")?;
    let read = decode_exactly(code);
    if read.is_ok() || code.len() > 50 {
        return read;
    }
    let alike = |c: char| ALIKE.into_iter().find(|group| group.contains(c));
    let unsure: Vec<_> = (code.char_indices())
        .filter_map(|(at, c)| Some((at, alike(c)?)))
        .collect();
    let ways = (unsure.iter()).try_fold(1usize, |ways, (_, group)| {
        (ways.checked_mul(group.len())).filter(|ways| *ways <= MOST_WAYS)
    });
    let mut other = code.to_owned();
    for mut way in 0..ways.unwrap_or(0) {
        for (at, group) in &unsure {
            let nth = way % group.len();
            other.replace_range(*at..at + 1, &group[nth..=nth]);
            way /= group.len();
        }
        if let Ok(read) = decode_exactly(&other) {
            return Ok(read);
        }
    }
    read
}

fn decode_exactly(code: &str) -> Result<(&'static str, Status), &'static str> {
    if !(7..=50).contains(&code.len()) {
        return Err("Invalid status length");
    }
    let bytes = BASE64
        .decode(code)
        .map_err(|_| "Invalid status characters")?;
    let (data, check) = bytes.split_at(bytes.len() - 4);
    if crc32fast::hash(data).to_le_bytes() != check {
        return Err("Status checksum mismatch");
    }
    let game = *GAMES.get((data[0] & 127) as usize).ok_or("Unknown game")?;
    let mut status = Status::default();
    if data[0] & 128 != 0 {
        status.flags = data[1..].try_into().map_err(|_| "Invalid status flags")?;
    } else {
        for &id in &data[1..] {
            status.insert(id as usize);
        }
    }
    let count = status
        .flags
        .iter()
        .map(|b| b.count_ones() as usize)
        .sum::<usize>();
    if status.entries().count() != count {
        return Err("Unknown or conflicting status flags");
    }
    Ok((game, status))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_ids_and_visibility() {
        let mut s = Status::default();
        assert!(s.enable("no-death"));
        s.viewer("Poise viewer", Visibility::Minimized);
        s.viewer("Poise viewer", Visibility::Viewed);
        s.viewer("Poise viewer", Visibility::Background);
        let code = s.encode("elden-ring").unwrap();
        assert_eq!(code, "V1-BEHDgJxHEw");
        assert_eq!(decode(&code), Ok(("elden-ring", s)));
        assert!(decode(&code.replace("V1-B", "V1-A")).is_err());
    }
    #[test]
    fn letters_that_look_the_same_are_told_apart() {
        let read = decode("V1-ADhBe8DDxsmI8BQu").unwrap();
        assert_eq!(decode("V1-ADhBe8DDxsml8BQu").unwrap(), read);
        assert_eq!(decode("V1-ADhBe8DDxsm18BQu").unwrap(), read);
        assert!(decode("V1-ADhBe8DDxsmJ8BQu").is_err());
        // Too many to try, and nothing that ends in the middle of a letter.
        assert!(decode(&format!("V1-{}", "I".repeat(50))).is_err());
        assert!(decode("V1-IIIIIIIé").is_err());
    }
    #[test]
    fn dense_codes_are_bounded() {
        assert!(COMMANDS.len() <= 192 && VIEWERS.len() * 3 <= 64);
        let mut s = Status::default();
        for key in COMMANDS {
            assert!(s.enable(key));
        }
        assert_eq!(s.entries().count(), COMMANDS.len());
        for game in GAMES {
            let code = s.encode(game).unwrap();
            assert_eq!(code.len(), 53);
            assert_eq!(decode(&code).unwrap().1, s);
        }
    }
}
