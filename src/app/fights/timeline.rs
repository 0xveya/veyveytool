//! What the boss and the player did in one recorded moment, over time.
use super::*;
use attacks::seconds;
use gpui::component::ElementExt as _;

/// How wide the names of the lanes are, how high a lane is, and a bar in it.
const LANES: f32 = 58.;
const LANE: f32 = 21.;
const BAR: f32 = 17.;

/// What there is on a timeline, all counted from when the attack began.
#[derive(Default)]
pub(super) struct Clock {
    /// From when until when each part can hit.
    pub parts: Vec<(Ticks, Ticks)>,
    /// When the opening begins, if that isn't right after the last part.
    pub opens: Option<Ticks>,
    /// How long it was.
    pub opening: Option<Ticks>,
    pub you: Vec<Did>,
}

/// Something the player does on a timeline.
pub(super) struct Did {
    pub name: String,
    pub from: Ticks,
    pub until: Ticks,
    pub is_attack: bool,
}

impl Desktop {
    /// The parts of the attack, the opening after them, and what the player does.
    pub(super) fn timeline(&mut self, id: &'static str, clock: &Clock) -> Div {
        /// How wide a second needs to be for its number, and a letter of a name.
        const SECOND: f32 = 30.;
        const LETTER: f32 = 6.2;
        const AXIS: f32 = 14.;
        let bounds = self.ui.bounds.entry(id.into()).or_default().clone();
        let &Clock {
            ref parts,
            opens,
            opening,
            ref you,
        } = clock;
        let width = scale::units(bounds.get().size.width) - LANES;
        let time = |ticks: Ticks| ticks as f32 / 1e7;
        let end = parts.iter().map(|part| part.1).max().unwrap_or(0);
        let end = opens.unwrap_or(end);
        let ends = you.iter().map(|did| did.until);
        let last = ends.chain([end + opening.unwrap_or(0)]).max();
        let scale = (width - 8.) / time(last.unwrap_or(end));
        let scale = scale.clamp(1., 150.);
        let x = |ticks: Ticks| LANES + time(ticks) * scale;
        let bar = |lane: usize, from: Ticks, until: Ticks, color: u32| {
            div()
                .absolute()
                .top(dp(lane as f32 * LANE + 2.))
                .h(dp(BAR))
                .left(dp(x(from)))
                .w(dp((x(until) - x(from)).max(3.)))
                .rounded(dp(3.))
                .bg(rgba((color << 8) | 0x55))
                .border_1()
                .border_color(rgba((color << 8) | 0xb0))
                .text_size(dp(11.))
                .line_height(dp(BAR - 2.))
                .whitespace_nowrap()
        };
        let line = |at: Ticks, from: f32| {
            div()
                .absolute()
                .left(dp(x(at)))
                .top(dp(from * LANE))
                .h(dp((3. - from) * LANE))
                .w(px(1.))
        };
        let lanes = [
            ("Boss", BOSS.get()),
            ("Opening", GOOD.get()),
            ("You", YOU.get()),
        ];
        let names = lanes.into_iter().enumerate().map(|(lane, (name, color))| {
            label(name)
                .absolute()
                .left_0()
                .top(dp(lane as f32 * LANE))
                .text_size(dp(11.5))
                .line_height(dp(LANE))
                .text_color(rgb(color))
        });
        let every = (SECOND / scale).ceil() as usize;
        let ticks = (0..=((width / scale).max(0.) as usize)).map(|second| {
            let left = LANES + second as f32 * scale;
            div()
                .absolute()
                .left(dp(left))
                .top_0()
                .bottom_0()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .h(dp(3. * LANE))
                        .w(px(1.))
                        .bg(DIVIDER.rgb()),
                )
                .children(
                    (second % every == 0 && left < LANES + width - 14.).then(|| {
                        div()
                            .absolute()
                            .bottom_0()
                            .left(dp(3.))
                            .text_size(dp(11.))
                            .line_height(dp(AXIS))
                            .text_color(FAINT.rgb())
                            .whitespace_nowrap()
                            .child(format!("{second} s"))
                    }),
                )
        });
        let boss = parts.iter().enumerate().map(|(place, &(at, until))| {
            let wide = |from: Ticks, until: Ticks| time(until.saturating_sub(from)) * scale;
            let number = div().child((place + 1).to_string());
            // Beside a bar too narrow for it, as long as no other part is there.
            let before = place.checked_sub(1).map_or(0, |place| parts[place].1);
            let number = if wide(at, until) >= 11. {
                Some(number)
            } else if wide(before, at) >= 20. {
                Some(number.absolute().right_full().pr(dp(2.)))
            } else if parts
                .get(place + 1)
                .is_none_or(|next| wide(until, next.0) >= 20.)
            {
                Some(number.absolute().left_full().pl(dp(2.)))
            } else {
                None
            };
            bar(0, at, until, BOSS.get()).text_center().children(number)
        });
        let opening = opening.map(|opening| {
            let is_wide = time(opening) * scale > 44.;
            let length = bar(1, end, end + opening, GOOD.get())
                .pl(dp(5.))
                .overflow_hidden()
                .children(is_wide.then(|| seconds(opening)));
            [length, line(end + opening, 1.).bg(GOOD.alpha(0x90))]
        });
        let you = you.iter().enumerate().map(|(place, did)| {
            let color = if did.is_attack {
                YOU.get()
            } else {
                MUTED.get()
            };
            let name = SharedString::from(did.name.clone());
            let about = name.clone();
            // Its beginning alone could be any of them.
            let wide = time(did.until.saturating_sub(did.from)) * scale;
            let fits = did.is_attack || name.chars().count() as f32 * LETTER + 8. <= wide;
            bar(2, did.from, did.until, color)
                .pl(dp(5.))
                .overflow_hidden()
                .children(fits.then_some(name))
                .id((id, place))
                .tooltip(move |window, cx| {
                    gpui::component::tooltip::Tooltip::new(about.clone()).build(window, cx)
                })
        });
        div()
            .w_full()
            .h(dp(3. * LANE + AXIS))
            .relative()
            .overflow_hidden()
            .on_prepaint(move |now, window, _| {
                if bounds.replace(now).size.width != now.size.width {
                    window.request_animation_frame();
                }
            })
            .children(names)
            .when(width > 0., |s| {
                s.children(ticks)
                    .child(line(end, 0.).bg(POPUP_HOVER.rgb()))
                    .children(boss)
                    .children(opening.into_iter().flatten())
                    .children(you)
            })
    }
}
