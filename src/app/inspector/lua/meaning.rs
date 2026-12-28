//! What a word of the script does in the game, played beside the mouse.
use super::super::*;
use std::ops::Range;
use veyveytool_inspector::fight::chart::{Action as Does, Chart, Page};
use veyveytool_inspector::fight::{Outcome, outline};
use veyveytool_inspector::luadec::lua::Kind;

/// What is under the mouse, and the animations that show it.
#[derive(Debug, PartialEq)]
pub(super) struct Meaning {
    pub name: String,
    pub animations: Vec<u64>,
}

/// The number or name at `offset`.
fn word_at(line: &str, offset: usize) -> Option<&str> {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let after = line.get(offset..)?;
    let before = line.get(..offset)?;
    let end = offset + after.find(|c| !part(c)).unwrap_or(after.len());
    let start = before.rfind(|c| !part(c)).map_or(0, |at| at + 1);
    line.get(start..end).filter(|word| !word.is_empty())
}

fn act(chart: &Chart, act: u32) -> Option<Meaning> {
    let animations = &chart.acts.get(&act)?.animations;
    (!animations.is_empty()).then(|| Meaning {
        name: format!("Act {act}"),
        animations: animations.iter().copied().map(u64::from).collect(),
    })
}

/// A place in the script.
pub(super) struct Spot<'a> {
    pub line: &'a str,
    pub offset: usize,
    /// What the script uses it for.
    pub mark: Option<&'a Kind>,
    /// The instructions of the line.
    pub code: &'a Range<usize>,
}

fn effect(data: &EnemyData, effect: i32) -> Option<Meaning> {
    let started = data.started_effects().into_iter();
    let animations: Vec<u64> = started
        .filter(|(_, effects)| effects.contains(&i64::from(effect)))
        .map(|(id, _)| id)
        .filter(|id| *id < 1_000_000)
        .collect();
    (!animations.is_empty()).then(|| Meaning {
        name: format!("Special effect {effect}"),
        animations,
    })
}

/// What a line that queues a goal makes the enemy do. It is the step of the
/// chart from the same code with the same goal and numbers.
fn goal(data: &EnemyData, page: &Page, spot: &Spot<'_>) -> Option<Meaning> {
    let blocks = page.blocks.values();
    let blocks = blocks.filter(|b| b.start < spot.code.end && spot.code.start < b.end);
    let steps = blocks.flat_map(|block| &block.steps);
    let numbers = |args: &[String]| args.iter().filter(|arg| spot.line.contains(*arg)).count();
    let alike = steps.filter_map(|step| match &step.action {
        Does::Goal { goal, args, .. } if spot.line.contains(goal.as_str()) => {
            Some((numbers(args), &step.action))
        }
        Does::Approach { function, .. } if spot.line.contains(function.as_str()) => {
            Some((0, &step.action))
        }
        _ => None,
    });
    let (_, action) = alike.max_by_key(|(numbers, _)| *numbers)?;
    let does = outline::does(action)?;
    let name = does.describe();
    let outcome = Outcome {
        chance: 1.,
        steps: vec![does],
    };
    let animations = data.plays(&outcome);
    (!animations.is_empty()).then_some(Meaning { name, animations })
}

impl Meaning {
    pub(super) fn of(
        spot: &Spot<'_>,
        page: Option<&Page>,
        chart: Option<&Chart>,
        data: &EnemyData,
    ) -> Option<Self> {
        let animation = |id: u64| {
            let tae = data.tae.as_ref()?;
            let mut known = tae.animations.iter();
            known.any(|animation| animation.id == id).then(|| Self {
                name: id.to_string(),
                animations: vec![id],
            })
        };
        let named = |name: &str| {
            let number = veyveytool_inspector::fight::act_number(name)?;
            act(chart?, number)
        };
        match spot.mark {
            Some(Kind::Act(number) | Kind::Weight { act: number, .. }) => {
                return act(chart?, *number);
            }
            Some(Kind::Animation(id) | Kind::Cooldown { animation: id, .. }) => {
                return animation(u64::from(*id));
            }
            Some(Kind::SpEffect(id)) => return effect(data, *id),
            Some(Kind::Function(index)) => {
                return named(&chart?.pages.get(*index)?.function);
            }
            Some(Kind::Goal(_)) => return goal(data, page?, spot),
            Some(_) => return None,
            None => {}
        }
        let word = word_at(spot.line, spot.offset)?;
        // Small numbers are distances, times and weights.
        let number = word.parse().ok().filter(|number| *number >= 200);
        (number.and_then(animation))
            .or_else(|| named(word))
            .or_else(|| goal(data, page?, spot))
    }
}

/// How many more animations are shown under the one that plays.
#[cfg(feature = "viewer3d")]
const MORE: usize = 4;

pub(super) struct Tip {
    meaning: Meaning,
    #[cfg(feature = "viewer3d")]
    of: (Title, Arc<EnemyData>, Entity<Desktop>),
}

impl Tip {
    pub(super) fn show(
        meaning: Meaning,
        title: Title,
        data: &Arc<EnemyData>,
        desktop: &Entity<Desktop>,
        cx: &mut App,
    ) -> AnyView {
        #[cfg(feature = "viewer3d")]
        desktop.update(cx, |desktop, cx| desktop.ensure_thumbnails(cx));
        #[cfg(not(feature = "viewer3d"))]
        let _ = (title, data, desktop);
        cx.new(|_| Self {
            meaning,
            #[cfg(feature = "viewer3d")]
            of: (title, data.clone(), desktop.clone()),
        })
        .into()
    }
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let animations = &self.meaning.animations;
        let numbers = (animations.iter().take(6))
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let more = animations.len().saturating_sub(6);
        let numbers = match more {
            0 => numbers,
            more => format!("{numbers} +{more}"),
        };
        let words = row()
            .gap_2()
            .justify_between()
            .child(self.meaning.name.clone())
            .children((numbers != self.meaning.name).then(|| muted(numbers)));
        let tip = column()
            .m_2()
            .p_2()
            .gap_2()
            .w(dp(264.))
            .rounded_lg()
            .bg(SURFACE.rgb())
            .border_1()
            .border_color(DIVIDER.rgb())
            .text_size(dp(12.))
            .text_color(TEXT.rgb());
        #[cfg(feature = "viewer3d")]
        let tip = {
            let (title, data, desktop) = &self.of;
            let desktop = desktop.read(_cx);
            let rest = (animations.iter().skip(1).take(MORE)).map(|id| {
                desktop
                    .act_preview(*title, data, &[*id], "")
                    .w(dp(57.))
                    .h(dp(43.))
            });
            let rest: Vec<_> = rest.collect();
            tip.child(
                desktop
                    .playing(*title, data, animations)
                    .w(dp(246.))
                    .h(dp(170.)),
            )
            .when(!rest.is_empty(), |tip| {
                tip.child(row().gap_1p5().children(rest))
            })
        };
        tip.child(words)
    }
}

#[cfg(test)]
mod tests {
    use super::word_at;

    #[test]
    fn the_word_under_the_mouse_is_found() {
        let line = "    arg1:AddSubGoal(GOAL_COMMON_ComboRepeat, 10, 3003, TARGET_ENE_0)";
        let at = |part: &str| word_at(line, line.find(part).unwrap() + 1);
        assert_eq!(at("3003"), Some("3003"));
        assert_eq!(at("GOAL_COMMON"), Some("GOAL_COMMON_ComboRepeat"));
        assert_eq!(word_at(line, 1), None);
        assert_eq!(word_at("Act13", 5), Some("Act13"));
        assert_eq!(word_at("é 1", 1), None);
    }
}
