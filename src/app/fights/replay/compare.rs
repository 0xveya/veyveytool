//! A replayed try in which an attack hit the player, beside those in which it missed them.
use super::*;
use crate::app::fights::map::Map;
use std::sync::Weak;
use veyveytool_core::fights::attacks::single::{Try, What};
use veyveytool_fights::gaps::Near;

/// The tries that one is compared with, one of which is shown.
pub(super) struct Compared {
    of: Of,
    /// Those that began the way it did, the most alike first.
    others: Vec<Other>,
    place: usize,
}

/// What they were found for.
struct Of {
    which: Recorded,
    lists: Weak<Vec<Attacks>>,
    /// The number of fights in which it was known where the player went.
    fights: usize,
}

impl PartialEq for Of {
    fn eq(&self, other: &Self) -> bool {
        (self.which, self.fights) == (other.which, other.fights) && self.lists.ptr_eq(&other.lists)
    }
}

/// How an attack didn't hit.
fn missed(near: Option<Near>) -> String {
    match near {
        Some(Near::Missed(metres)) if metres < 0.995 => {
            // No distance is known better than that, and none is nothing.
            format!("Missed you by {:.0} cm", (metres * 100.).max(1.))
        }
        Some(Near::Missed(metres)) => format!("Missed you by {metres:.1} m"),
        Some(Near::WentThrough) => "Went through you".into(),
        Some(Near::Unclear) => "Missed you, distance unclear".into(),
        None => "Missed you".into(),
    }
}

/// A try in which the attack missed the player.
#[derive(Clone)]
pub(in crate::app::fights) struct Other {
    pub fight: i64,
    pub zero: Ticks,
    /// When the boss did something else, in seconds of the attack's animation.
    pub until: f32,
    near: Option<Near>,
    /// What the player did, and from when to when in seconds of the animation.
    pub(super) moves: Vec<(What, f32, f32)>,
}

impl Replay {
    /// The try that the shown one is compared with, with when the attack's animation is at 0 in
    /// the replay.
    pub(in crate::app::fights) fn other(&self) -> Option<(&Other, f32)> {
        let recap = &self.shown()?.recap;
        let compared = self.compared.as_ref()?;
        let (shown, _) = self.read.as_ref()?;
        let other = compared.others.get(compared.place);
        let other = other.filter(|_| compared.of.which == *shown);
        Some((other?, seconds(recap.from, recap.zero)))
    }

    pub(in crate::app::fights) fn step_other(&mut self, by: isize) {
        if let Some(compared) = &mut self.compared {
            let next = compared.place.saturating_add_signed(by);
            compared.place = next.min(compared.others.len().saturating_sub(1));
        }
    }
}

/// The tries of `attack` to compare one with, the most alike first: those in which the player
/// did the same until the blow that hit, and of them those in which both went nearly the same
/// way until then.
fn others<'a>(attack: &'a Single, hit: &Try, map: &Map) -> Vec<(&'a Try, Option<Near>)> {
    let Some((track, at)) = map.track(hit.fight, hit.zero).zip(hit.landed) else {
        return Vec::new();
    };
    let until = track
        .hit(at)
        .map_or_else(|| hit.seconds(at), |(time, _)| time);
    let rivals = attack.rivals(hit).into_iter().filter_map(|rival| {
        let one = &attack.tries[rival.place];
        let other = map.track(one.fight, one.zero)?;
        // A wall can be in the way here.
        if !track.fits(other, |place| map.was_near(place)) {
            return None;
        }
        Some((rival, one, track.apart(other, until)?))
    });
    let mut rivals: Vec<_> = rivals.collect();
    rivals.sort_by(|(one, _, near), (other, _, far)| {
        (other.is_same.cmp(&one.is_same)).then(near.total_cmp(far))
    });
    let others = rivals.into_iter().map(|(rival, one, _)| (one, rival.near));
    others.collect()
}

impl FightsState {
    /// Finds what the shown try can be compared with, unless that is known. Called while the
    /// page is drawn.
    pub(in crate::app::fights) fn compare(&mut self) {
        let Some(replay) = &self.film.replay else {
            return;
        };
        let (Some((which, Ok(_))), Some(lists)) = (&replay.read, &self.lists) else {
            return;
        };
        let of = Of {
            which: *which,
            lists: Arc::downgrade(lists),
            fights: self.film.map.fights(),
        };
        if replay.compared.as_ref().is_some_and(|last| last.of == of) {
            return;
        }
        let (Some(attack), Some(book)) = (self.single(), &self.book) else {
            return;
        };
        let is_it = |one: &&Try| {
            (one.fight, one.place, one.nth) == (of.which.fight, of.which.place, of.which.nth)
        };
        let hit = attack.tries.iter().find(is_it);
        let found = hit.map_or_else(Vec::new, |hit| others(attack, hit, &self.film.map));
        let found = found.into_iter().map(|(one, near)| {
            let moves = recap::moves_in(book, one).into_iter();
            let moves = moves.map(|did| (did.what, one.seconds(did.from), one.seconds(did.until)));
            Other {
                fight: one.fight,
                zero: one.zero,
                until: one.seconds(one.until),
                near,
                moves: moves.collect(),
            }
        });
        let compared = Compared {
            of,
            others: found.collect(),
            place: 0,
        };
        if let Some(replay) = &mut self.film.replay {
            replay.compared = Some(compared);
        }
    }
}

impl Desktop {
    /// How close the attack came in the try that is compared, with what goes to another one, on
    /// a map of this width.
    pub(in crate::app::fights) fn compared_steps(
        &self,
        width: f32,
        cx: &Context<Self>,
    ) -> Option<Div> {
        /// A narrower one only has room for small letters.
        const WIDE: f32 = 190.;
        let replay = self.fights.film.replay.as_ref()?;
        let (other, _) = replay.other()?;
        let compared = replay.compared.as_ref()?;
        let (place, count) = (compared.place, compared.others.len());
        let number = self.fights.recorded(other.fight)?.number;
        let about = format!("Fight {number} at {}", clock(other.zero));
        let step = |id: &'static str, name: &'static str, by, enabled| {
            let action = Action::Fights(Edit::Film(film::Change::Compare(by)));
            let button = self.icon_button(id, "chevron", name, action, enabled, cx);
            (count > 1).then(|| button.small())
        };
        let back = icon("chevron").rotate(gpui::radians(std::f32::consts::PI));
        let near = other.near.filter(|near| *near != Near::Unclear);
        let name = label(missed(near))
            .id("film-other")
            .text_size(dp(if width < WIDE { 11. } else { 13. }))
            .text_color(GOOD.rgb())
            .whitespace_nowrap()
            .tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx));
        let closer = step("film-closer", "More alike", -1, place > 0);
        let further = step("film-further", "Less alike", 1, place + 1 < count);
        let closer = closer.map(|button| button.icon(back));
        let gap = dp(if width < WIDE { 0. } else { 4. });
        let steps = row().gap(gap).children(closer);
        Some(steps.child(name).children(further))
    }
}

#[cfg(test)]
mod tests {
    use super::{Near, missed};

    #[test]
    fn a_miss_says_how_close_it_was() {
        let by = |metres| missed(Some(Near::Missed(metres)));
        assert_eq!(by(0.123), "Missed you by 12 cm");
        assert_eq!(by(0.002), "Missed you by 1 cm");
        assert_eq!(by(0.997), "Missed you by 1.0 m");
        assert_eq!(missed(Some(Near::WentThrough)), "Went through you");
        assert_eq!(missed(None), "Missed you");
    }
}
