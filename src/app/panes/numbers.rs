//! The numbers of a page, with whatever a look sets them with.
use super::*;
use gpui::component::{
    ActiveTheme as _,
    slider::{Slider, SliderEvent, SliderState, SliderValue},
};
use veyveytool_core::{
    looks::{self, Look},
    ranges::{self, Range},
};

/// A command with what's shown and typed for it.
pub(super) struct Number<'a> {
    /// The page it's from.
    pub(super) context: FeatureContext,
    pub(super) index: usize,
    pub(super) command: &'a Command,
    pub(super) name: SharedString,
    pub(super) color: Option<u32>,
    pub(super) icon: Option<AnyElement>,
    pub(super) value: &'a str,
    pub(super) draft: String,
    pub(super) ready: bool,
}

/// The slider of a number, for as long as its range stays the same.
pub(in crate::app) struct Dial {
    state: Entity<SliderState>,
    range: Range,
    _subscription: Subscription,
}

/// A number that was set by hand. The game says what it is a moment later.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::app) struct Wanted {
    context: FeatureContext,
    index: usize,
    value: f32,
    is_sent: bool,
}

/// Numbers beside each other are this wide at least, for their name and field.
const LEAST: f32 = 230.;
/// Long names need this much beside a slider or field.
const COMFORTABLE: f32 = 340.;
/// Between numbers beside each other.
const GAP: f32 = 24.;

/// How many numbers share a line, and how wide each is.
pub(super) fn lines(look: &Look, width: f32) -> (usize, f32) {
    let least = f32::from(look.width).max(LEAST);
    let fixed = usize::from(look.columns);
    let columns = match (look.numbers_beside, fixed) {
        (false, 0) => return (1, width),
        (false, _) => 1,
        (true, 0) => (((width + GAP) / (least + GAP)).floor() as usize).clamp(1, 4),
        (true, fixed) => {
            // As many as were asked for, if they fit.
            let fit = ((width + GAP) / (LEAST + GAP)).floor().max(1.) as usize;
            fixed.min(fit)
        }
    };
    let share = (width - GAP * (columns as f32 - 1.)) / columns as f32;
    let most = if fixed > 0 {
        least.max(COMFORTABLE)
    } else {
        f32::INFINITY
    };
    (columns, share.min(most).floor())
}

/// How tall the line of a number is.
fn line_of(look: &Look) -> f32 {
    let height = f32::from(look.height);
    // Tiles have an edge, which lines of numbers do without.
    if pieces::is_bare(look) {
        height
    } else {
        height - 4.
    }
}

/// What a number is called as it comes, on its own page.
fn plain_name(context: FeatureContext, command: &Command) -> String {
    let name = command.to_string();
    // On the target's page they are all the target's.
    match name.strip_prefix("Target ") {
        Some(name) if context.section == Section::Target => name.to_owned(),
        _ => name,
    }
}

/// Numbers below or beside each other, each `wide` as [`lines`] says.
pub(super) fn beside(look: &Look, columns: usize, wide: f32, numbers: Vec<Div>) -> Div {
    if columns == 1 {
        return column()
            .when(look.columns > 0, |s| s.max_w(dp(wide)))
            .children(numbers);
    }
    (div().flex().flex_wrap().gap_x(dp(GAP))).children(numbers)
}

/// How wide a number is that takes the room of `span`.
pub(super) fn spanned(wide: f32, columns: usize, span: u8) -> f32 {
    let span = usize::from(span).clamp(1, columns) as f32;
    wide * span + GAP * (span - 1.)
}

impl Desktop {
    /// A number of the game that is only drawn.
    pub(super) fn number_drawn(&self, look: &Look, number: Number, width: f32, cx: &App) -> Div {
        let Number { command, value, .. } = number;
        let range = self.range_of(
            number.context,
            command,
            &plain_name(number.context, command),
        );
        let share = |range: Range| {
            let value = value.parse().unwrap_or(range.least);
            ((value - range.least) / (range.most - range.least)).clamp(0., 1.)
        };
        let drawn = Drawn {
            name: number.name,
            value: if value.is_empty() { "–" } else { value }.to_owned().into(),
            share: range.map(share),
            is_stat: matches!(command, Command::Stat(_)),
            color: number.color,
            icon: number.icon,
        };
        let height = line_of(look);
        (self::drawn(look, drawn, width, cx)).py(dp(((height - 28.) / 2.).clamp(1.5, 4.)))
    }

    /// Every line reads the same way: name [copy] … control.
    pub(super) fn number_view(
        &mut self,
        look: &Look,
        mut number: Number,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Number {
            context,
            index,
            command,
            color,
            ..
        } = number;
        let shown = number.name.clone();
        let icon = number.icon.take();
        let name = plain_name(context, command);
        let copy = self.control_copy_button(context, index, command, &name, cx);
        let height = line_of(look);
        let air = ((height - 28.) / 2.).clamp(1.5, 4.);
        let mut line = div()
            .group("control-row")
            .relative()
            .flex_shrink_0()
            .min_h(dp(height))
            .py(dp(air))
            .flex()
            .flex_col()
            .justify_center();
        if let Some(color) = self.landing_color(context, Some(index)) {
            line = line.child(
                div()
                    .absolute()
                    .inset_0()
                    .border_2()
                    .rounded_md()
                    .border_color(color),
            );
        }
        let title = row()
            .flex_1()
            .min_w(dp(72.))
            .gap_2()
            .text_size(dp(f32::from(look.text)))
            .when_some(color, |title, color| title.text_color(rgb(color)))
            .children(icon)
            .child(label(shown).truncate())
            .children(copy);
        let control = self.number_control(look, number, &name, width, window, cx);
        line.child(
            row()
                .flex_wrap()
                .gap_x_3()
                .gap_y_1()
                .child(title)
                .child(control),
        )
    }

    /// How far a number goes, which can depend on what's in the game.
    fn range_of(&self, context: FeatureContext, command: &Command, name: &str) -> Option<Range> {
        if context.section == Section::Target && name == "Health" {
            let health = self.snapshot.target.as_ref()?.health.as_ref()?;
            return (health.max > 0.).then(|| Range::up_to(health.max));
        }
        ranges::of(command, name)
    }

    fn number_control(
        &mut self,
        look: &Look,
        number: Number,
        name: &str,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Number {
            context,
            index,
            command,
            value,
            ready,
            ..
        } = number;
        let wanted = (self.practice.wanted)
            .filter(|wanted| (wanted.context, wanted.index) == (context, index))
            .map(|wanted| wanted.value);
        let now = wanted.or_else(|| value.parse::<f32>().ok());
        let range = self.range_of(context, command, name);
        let (has_slider, has_field) = match (look.number, range) {
            (looks::Number::Slider, Some(_)) => (true, false),
            (looks::Number::FieldSlider, Some(_)) => (true, true),
            _ => (false, true),
        };
        let slider = range.filter(|_| has_slider).map(|range| {
            let slider =
                self.number_slider((context, index), (range, now), ready, name, window, cx);
            let room = if has_field {
                width - 190.
            } else {
                width - 170.
            };
            slider.w(dp((room * 0.75).clamp(72., 260.)))
        });
        let shown = now.map_or_else(|| "–".to_owned(), Range::text);
        let line = row().ml_auto().gap_2().flex_shrink_0().children(slider);
        if !has_field {
            return line.child(
                label(shown)
                    .w(dp(44.))
                    .text_right()
                    .text_size(dp(f32::from(look.text)))
                    .when(!ready, |s| s.text_color(MUTED.rgb())),
            );
        }
        // As far as − and + go here, if they are wanted.
        let step = match look.number {
            looks::Number::Stepper => ranges::step(command, name),
            _ if has_slider => None,
            _ => matches!(command, Command::Stat(_)).then_some(1.),
        };
        let wide = match (step, has_slider) {
            (Some(_), _) => 64.,
            (None, true) => 72.,
            (None, false) => (width - 112.).clamp(96., 168.),
        };
        let least = range.map_or(0., |range| range.least.min(0.));
        let most = range.map_or(f32::INFINITY, |range| range.most);
        let button = |id: &str, glyph: &'static str, amount: f32, what: &str| {
            let next = now.map(|now| (now + amount).clamp(least, most));
            let (action, is_ready) = match (command, next) {
                (Command::Stat(_), _) => (Action::Increment(context, index, amount as i32), ready),
                (_, Some(next)) => {
                    let action = Action::SetNumber(context, index, next);
                    (action, ready && Some(next) != now)
                }
                (_, None) => (Action::SetNumber(context, index, least), false),
            };
            self.button(
                format!("{id}-{:?}-{index}", context.section),
                "",
                action,
                is_ready,
                cx,
            )
            .small()
            .icon(icon(glyph).size(dp(14.)))
            .accessibility_label(format!("{what} {name}"))
        };
        let steps = step.map(|step| {
            (
                button("dec", "remove", -step, "Decrease"),
                button("inc", "add", step, "Increase"),
            )
        });
        let (less, more) = steps.unzip();
        let is_centered = less.is_some() || has_slider;
        let field = self.number_field(number, name, wanted, is_centered, window, cx);
        let is_off = |value: &str| value.eq_ignore_ascii_case("off");
        let off = matches!(command, Command::Option(_)) && (!is_off(value));
        let off = off.then(|| {
            let action = Action::Control(context, index, true);
            self.button(
                format!("off-{:?}-{index}", context.section),
                "Off",
                action,
                ready,
                cx,
            )
            .small()
        });
        line.child(
            row()
                .gap_1()
                .flex_shrink_0()
                .children(less)
                .child(field.w(dp(wide)))
                .children(more)
                .children(off),
        )
    }

    /// The live value is the placeholder, so the field shows what is in the
    /// game until a replacement is typed. Enter applies it, and a check button
    /// inside the field, so that the line never reserves or shifts space.
    fn number_field(
        &mut self,
        number: Number,
        name: &str,
        wanted: Option<f32>,
        is_centered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Number {
            context,
            index,
            command,
            value,
            draft,
            ready,
            ..
        } = number;
        let is_dirty = !draft.trim().is_empty();
        let word = veyveytool_core::connection::input_label(command);
        let input = self
            .input(context, Field::Control(index), draft, word, window, cx)
            .disabled(!ready);
        let hint: SharedString = match wanted {
            Some(wanted) => Range::text(wanted).into(),
            None if value.is_empty() => word.into(),
            None => value.to_owned().into(),
        };
        let key = self.field_key(context, Field::Control(index), window);
        if let Some(entry) = self.ui.inputs.get_mut(&key)
            && entry.placeholder != hint
        {
            entry.placeholder = hint.clone();
            entry
                .state
                .update(cx, |state, cx| state.set_placeholder(hint, window, cx));
        }
        let apply = (is_dirty && ready).then(|| {
            self.button(
                format!("apply-{:?}-{index}", context.section),
                "",
                Action::Control(context, index, false),
                true,
                cx,
            )
            .ghost()
            .xsmall()
            .icon(icon("check").size(dp(14.)).text_color(ACCENT.rgb()))
            .accessibility_label(format!("Apply {name}"))
            .tooltip("Apply · Enter")
        });
        let input = input
            .small()
            .when(is_centered, |input| input.text_center())
            .when_some(apply, |input, apply| input.suffix(apply));
        div().child(input)
    }

    fn number_slider(
        &mut self,
        (context, index): (FeatureContext, usize),
        (range, now): (Range, Option<f32>),
        ready: bool,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = (context, index, window.window_handle().window_id());
        let value = now.unwrap_or(range.least);
        let is_known = (self.ui.dials.get(&key)).is_some_and(|dial| dial.range == range);
        if !is_known {
            let state = cx.new(|_| {
                SliderState::new()
                    .min(range.least)
                    .max(range.most)
                    .step(range.step)
                    .default_value(value)
            });
            let subscription = cx.subscribe(&state, move |this, _, event, cx| {
                if let SliderEvent::Change(SliderValue::Single(value)) = event {
                    this.set_number(context, index, *value);
                    cx.notify();
                }
            });
            let dial = Dial {
                state,
                range,
                _subscription: subscription,
            };
            self.ui.dials.insert(key, dial);
        }
        let state = &self.ui.dials[&key].state;
        if state.read(cx).value() != SliderValue::Single(value) {
            state.update(cx, |state, cx| state.set_value(value, window, cx));
        }
        let slider = Slider::new(state)
            .accessibility_label(name.to_owned())
            .disabled(!ready || now.is_none());
        div().flex_shrink_0().child(slider)
    }

    /// Makes an attribute higher or lower.
    pub(in crate::app) fn increment(&mut self, context: FeatureContext, index: usize, amount: i32) {
        if self.snapshot.game == Some(context.game) {
            self.request(Request::Increment {
                section: context.section,
                index,
                amount,
            });
        }
    }

    /// Sets a number to what a slider or button says.
    pub(in crate::app) fn set_number(&mut self, context: FeatureContext, index: usize, value: f32) {
        if self.snapshot.game != Some(context.game) {
            return;
        }
        // What was typed there isn't meant any more.
        if let Some(draft) = self.workspace.ensure(context).inputs.get_mut(index) {
            draft.clear();
        }
        self.practice.wanted = Some(Wanted {
            context,
            index,
            value,
            is_sent: false,
        });
        self.send_wanted();
    }

    /// Sends the number that was set while the last one was on its way. Those
    /// in between don't matter.
    pub(in crate::app) fn send_wanted(&mut self) {
        let Some(wanted) = &mut self.practice.wanted else {
            return;
        };
        if self.practice.pending.is_some() {
            return;
        }
        if wanted.is_sent || self.snapshot.connection.is_none() {
            self.practice.wanted = None;
            return;
        }
        wanted.is_sent = true;
        let request = Request::Control {
            section: wanted.context.section,
            index: wanted.index,
            input: Range::text(wanted.value),
            clear: false,
        };
        self.request(request);
    }
}

/// A number that is only drawn.
pub(super) struct Drawn {
    pub(super) name: SharedString,
    pub(super) value: SharedString,
    /// How far along its range it is, if it has one.
    pub(super) share: Option<f32>,
    pub(super) is_stat: bool,
    pub(super) color: Option<u32>,
    pub(super) icon: Option<AnyElement>,
}

/// A line like those of the numbers, which only shows how they look.
pub(super) fn drawn(look: &Look, number: Drawn, width: f32, cx: &App) -> Div {
    let Drawn {
        name,
        value,
        share,
        is_stat,
        color,
        icon: own_icon,
    } = number;
    let text = f32::from(look.text);
    let value = || label(value.clone()).text_size(dp(text));
    let (has_slider, has_field) = match look.number {
        looks::Number::Slider if share.is_some() => (true, false),
        looks::Number::FieldSlider if share.is_some() => (true, true),
        _ => (false, true),
    };
    let share = share.unwrap_or(0.);
    let has_steps = !has_slider && (is_stat || look.number == looks::Number::Stepper);
    let room = if has_field {
        width - 190.
    } else {
        width - 170.
    };
    let slider = has_slider.then(|| {
        let track = div().h(dp(6.)).w_full().rounded_full();
        div()
            .relative()
            .flex()
            .items_center()
            .w(dp((room * 0.75).clamp(72., 260.)))
            .h(dp(16.))
            .child(track.bg(ACCENT.alpha(0x33)))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .h(dp(6.))
                    .w(relative(share))
                    .rounded_full()
                    .bg(ACCENT.rgb()),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(share))
                    .ml(dp(-8.))
                    .size(dp(16.))
                    .rounded_full()
                    .border_1()
                    .border_color(ACCENT.rgb())
                    .bg(cx.theme().slider_thumb),
            )
    });
    let step = |glyph| {
        div()
            .size(dp(24.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(dp(6.))
            .bg(POPUP.rgb())
            .child(icon(glyph).size(dp(14.)))
    };
    let wide = match (has_steps, has_slider) {
        (true, _) => 64.,
        (false, true) => 72.,
        (false, false) => (width - 112.).clamp(96., 168.),
    };
    let field = row()
        .w(dp(wide))
        .h(dp(24.))
        .px_2()
        .rounded(dp(6.))
        .border_1()
        .border_color(BORDER.rgb())
        .text_color(MUTED.rgb())
        .when(has_steps || has_slider, |field| field.justify_center())
        .child(value());
    row()
        .min_h(dp(line_of(look)))
        .gap_3()
        .child(
            row()
                .flex_1()
                .gap_2()
                .text_size(dp(text))
                .when_some(color, |title, color| title.text_color(rgb(color)))
                .children(own_icon)
                .child(label(name).truncate()),
        )
        .child(
            row()
                .flex_shrink_0()
                .gap_2()
                .children(slider)
                .when(!has_field, |line| {
                    line.child(value().w(dp(44.)).text_right())
                })
                .when(has_field, |line| {
                    line.child(
                        row()
                            .gap_1()
                            .when(has_steps, |line| line.child(step("remove")))
                            .child(field)
                            .when(has_steps, |line| line.child(step("add"))),
                    )
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::{GAP, LEAST, Look, lines};
    use veyveytool_core::looks::GIVEN;

    #[test]
    fn numbers_always_have_the_room_they_need() {
        for (name, look) in GIVEN {
            for width in (LEAST as usize..2400).step_by(13) {
                let (columns, wide) = lines(&look, width as f32);
                let line = wide * columns as f32 + GAP * (columns as f32 - 1.);
                assert!(line <= width as f32, "{name}, {width}: {line}");
                assert!(wide >= LEAST.floor(), "{name}, {width}: {wide}");
            }
        }
    }

    #[test]
    fn numbers_line_up_with_a_fixed_column() {
        let look = Look {
            columns: 1,
            width: 420,
            ..Look::default()
        };
        assert_eq!(lines(&look, 1400.), (1, 420.));
        assert_eq!(lines(&Look::default(), 1400.), (1, 1400.));
        let look = Look {
            numbers_beside: true,
            columns: 3,
            ..look
        };
        assert_eq!(lines(&look, 600.).0, 2);
    }
}
