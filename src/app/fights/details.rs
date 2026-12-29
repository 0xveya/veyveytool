//! What was chosen of the boss's attacks.
use super::*;
use veyveytool_fights::share::Share;

/// "Hit you 20 of 99  20%".
pub(super) fn hit_view(hit: Share) -> Div {
    let numbers = match hit.share() {
        Some(share) => {
            format!("{} of {}  {}", hit.some, hit.all, attempts::percent(share))
        }
        None => format!("{} of {}", hit.some, hit.all),
    };
    row()
        .flex_shrink_0()
        .gap(dp(6.))
        .text_size(dp(13.))
        .child(muted("Hit you"))
        .child(label(numbers).font_weight(FontWeight::SEMIBOLD))
}

impl Desktop {
    pub(super) fn attack_details(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.fights.film.hide();
        match self.fights.combos {
            true => self.combos_view(context, FightsPane::Details, window, cx),
            false => self.single_details(context, window, cx),
        }
    }

    /// Shows the attack in Bosses & AI.
    pub(super) fn inspect_button(
        &self,
        context: FeatureContext,
        BossAct { param, act }: BossAct,
        attacks: &[i32],
        cx: &Context<Self>,
    ) -> Option<Button> {
        #[cfg(feature = "inspector")]
        {
            let wanted = self.wanted_boss(context, self.fights.book.as_deref()?)?;
            let action = self.boss_link(wanted, param, act, attacks)?;
            let tooltip = "Show in Bosses & AI";
            let action = Action::Inspector(action);
            let button = self.icon_button("fights-inspect", "flow", tooltip, action, true, cx);
            Some(button.xsmall())
        }
        #[cfg(not(feature = "inspector"))]
        {
            let _ = (context, param, act, attacks, cx);
            None
        }
    }
}
