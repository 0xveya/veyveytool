//! What a word of the script does in the game, played beside the mouse.
use super::super::*;
use veyveytool_inspector::fight::chart::{Action as Does, Chart, Page};
use veyveytool_inspector::fight::{Outcome, outline};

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

/// The function a number is given to, `HasSpecialEffectId` in
/// `x:HasSpecialEffectId(TARGET_SELF, 16200)`.
fn call_around(line: &str, offset: usize) -> Option<&str> {
    let before = line.get(..offset)?;
    let mut depth = 0;
    let open = before.char_indices().rev().find(|(_, c)| {
        match c {
            ')' => depth += 1,
            '(' if depth > 0 => depth -= 1,
            '(' => return true,
            _ => {}
        }
        false
    })?;
    let name = &before[..open.0];
    let start = name.rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_');
    Some(&name[start.map_or(0, |at| at + 1)..])
}

fn act(chart: &Chart, act: u32) -> Option<Meaning> {
    let animations = &chart.acts.get(&act)?.animations;
    (!animations.is_empty()).then(|| Meaning {
        name: format!("Act {act}"),
        animations: animations.iter().copied().map(u64::from).collect(),
    })
}

impl Meaning {
    pub(super) fn of(
        line: &str,
        offset: usize,
        page: Option<&Page>,
        chart: Option<&Chart>,
        data: &EnemyData,
    ) -> Option<Self> {
        let word = word_at(line, offset)?;
        let has = |id: u64| {
            let tae = data.tae.as_ref();
            tae.is_some_and(|tae| tae.animations.iter().any(|animation| animation.id == id))
        };
        if let Ok(number) = word.parse::<u64>() {
            let call = call_around(line, offset).unwrap_or_default();
            if call.contains("SpecialEffect") {
                let effect = number as i64;
                let started = data.started_effects().into_iter();
                let animations: Vec<u64> = started
                    .filter(|(_, effects)| effects.contains(&effect))
                    .map(|(id, _)| id)
                    .filter(|id| *id < 1_000_000)
                    .collect();
                return (!animations.is_empty()).then(|| Self {
                    name: format!("Special effect {number}"),
                    animations,
                });
            }
            // Small numbers are distances, times and weights.
            if number >= 200 && has(number) {
                return Some(Self {
                    name: number.to_string(),
                    animations: vec![number],
                });
            }
        }
        if let Some(number) = veyveytool_inspector::fight::act_number(word) {
            return act(chart?, number);
        }
        let step = |page: &Page| {
            let mut steps = page.blocks.values().flat_map(|block| &block.steps);
            let step = steps.find(|step| step.text.trim() == line.trim());
            step.map(|step| step.action.clone())
        };
        let action = step(page?)?;
        if let Does::Weight { act: number, .. }
        | Does::Cooldown { act: number, .. }
        | Does::Register { act: number, .. }
        | Does::Act(number) = action
        {
            return act(chart?, number);
        }
        let does = outline::does(&action)?;
        let name = does.describe();
        let outcome = Outcome {
            chance: 1.,
            steps: vec![does],
        };
        let animations = data.plays(&outcome);
        (!animations.is_empty()).then_some(Self { name, animations })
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
    use super::{call_around, word_at};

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

    #[test]
    fn a_number_knows_the_call_it_is_in() {
        let line = "if f(1) and x:HasSpecialEffectId(g(2), 16200) then";
        let call = |part: &str| call_around(line, line.find(part).unwrap());
        assert_eq!(call("16200"), Some("HasSpecialEffectId"));
        assert_eq!(call("2)"), Some("g"));
        assert_eq!(call("if"), None);
    }
}
