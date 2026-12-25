//! How the splits look: the panel to change it, which stays open beside them.
use super::*;
use gpui::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use panes::Tile;
use std::collections::BTreeMap;
use veyveytool_core::hits::load_look;
use veyveytool_hits::{Areas, Color, Column, Look, Paint, Total};
use widgets::card_title;

/// Two tiles fit beside each other.
const TILE: f32 = (view::DETAILS - 41.) / 2.;

/// The color pickers, kept between frames so that they stay open.
#[derive(Default)]
pub(super) struct Pickers(BTreeMap<Paint, (Entity<ColorPickerState>, Subscription)>);

#[derive(Clone, Copy, Debug)]
pub(in crate::app) enum LookEdit {
    Open(bool),
    Stripes,
    Areas(Areas),
    Numbers,
    /// This much higher rows or bigger text.
    Row(i8),
    Text(i8),
    Column(Column),
    /// To the place of the other one.
    MoveColumn(Column, Column),
    Total(Total),
    /// Back to the theme's color.
    Plain(Paint),
    Reset,
}

/// A column that's dragged to another place.
#[derive(Clone)]
struct DraggedColumn(Column);

impl Render for DraggedColumn {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        (lifted().px_3().py_2()).child(label(self.0.name()))
    }
}

/// The color for something, the theme's unless another one was chosen.
pub(super) fn paint(look: &Look, paint: Paint, accent: u32) -> Rgba {
    if let Some(color) = look.color(paint) {
        return rgb(color);
    }
    match paint {
        Paint::Row => rgb(BG),
        Paint::Stripe => rgb(SURFACE),
        Paint::Current => blend(rgb(BG), rgb(accent), 0.14),
        Paint::Clean | Paint::Fewer => rgb(0x4f_c98a),
        Paint::Hit | Paint::More => rgb(0xff_7a70),
    }
}

fn blend(under: Rgba, over: Rgba, much: f32) -> Rgba {
    let mix = |a: f32, b: f32| a + (b - a) * much;
    Rgba {
        r: mix(under.r, over.r),
        g: mix(under.g, over.g),
        b: mix(under.b, over.b),
        a: 1.,
    }
}

fn to_color(color: Hsla) -> Color {
    let color = Rgba::from(color);
    let [red, green, blue] =
        [color.r, color.g, color.b].map(|channel| (channel * 255.).round() as u8);
    Color(u32::from_be_bytes([0, red, green, blue]))
}

impl Desktop {
    pub(in crate::app) fn read_look(&mut self) {
        match load_look() {
            Ok(look) => self.hits.look = look,
            Err(error) => self.set_status(format!("Read how hits look: {error:#}"), true),
        }
    }

    fn look_changed(&mut self, cx: &mut Context<Self>) {
        self.schedule_save(saver::SaveTarget::HitLook, cx);
        cx.notify();
    }

    pub(super) fn edit_look(&mut self, edit: LookEdit, cx: &mut Context<Self>) {
        let look = &mut self.hits.look;
        let by = |now: u8, by: i8, range: std::ops::RangeInclusive<u8>| {
            now.saturating_add_signed(by)
                .clamp(*range.start(), *range.end())
        };
        match edit {
            LookEdit::Open(is_open) => {
                self.hits.tuning = is_open;
                return;
            }
            LookEdit::Stripes => look.stripes = !look.stripes,
            LookEdit::Areas(areas) => look.areas = areas,
            LookEdit::Numbers => look.numbers = !look.numbers,
            LookEdit::Row(more) => look.row = by(look.row, more, Look::ROW),
            LookEdit::Text(more) => look.text = by(look.text, more, Look::TEXT),
            LookEdit::Column(column) => look.toggle_column(column),
            LookEdit::MoveColumn(column, to) => look.move_column(column, to),
            LookEdit::Total(total) => look.toggle_total(total),
            LookEdit::Plain(paint) => {
                look.colors.remove(&paint);
            }
            LookEdit::Reset => *look = Look::default(),
        }
        self.look_changed(cx);
    }

    fn color_picker(
        &mut self,
        what: Paint,
        name: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ColorPicker {
        let shown = paint(&self.hits.look, what, self.ui.appearance.accent());
        let (state, _) = self.hits.pickers.0.entry(what).or_insert_with(|| {
            let state = cx.new(|cx| ColorPickerState::new(window, cx));
            let subscription = cx.subscribe(&state, move |this, _, event, cx| {
                if let ColorPickerEvent::Change(Some(color)) = event {
                    this.hits.look.colors.insert(what, to_color(*color));
                    this.look_changed(cx);
                }
            });
            (state, subscription)
        });
        let picker = state.read(cx);
        let is_shown =
            (picker.value()).is_some_and(|value| to_color(value) == to_color(shown.into()));
        // Except under the user's hands.
        if !picker.is_open() && !is_shown {
            state.update(cx, |state, cx| state.set_value(shown, window, cx));
        }
        ColorPicker::new(state)
            .small()
            .anchor(Anchor::TopRight)
            .accessibility_label(name)
    }

    pub(super) fn look_panel(
        &mut self,
        below: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let act = |edit| Action::Hits(HitsAction::Look(edit));
        let look = self.hits.look.clone();
        let title = |text: &'static str| self.group_title(text, 0);
        let line = |name: &'static str| {
            row()
                .min_h(dp(32.))
                .gap_2()
                .child(label(name).flex_1().truncate())
        };
        let tile = |id: &'static str, name: &'static str, is_on: bool, edit| {
            let button = self.tile_button(id, name, Tile::Switch(is_on), act(edit), true, cx);
            div()
                .id(SharedString::from(format!("{id}-tile")))
                .w(dp(TILE))
                .child(button.h(dp(34.)))
        };
        let tiles = || div().flex().flex_wrap().gap_2();
        let stepper = |id: &'static str,
                       name,
                       value: u8,
                       range: std::ops::RangeInclusive<u8>,
                       by,
                       edit: fn(i8) -> LookEdit| {
            line(name)
                .child(
                    self.icon_button(
                        format!("{id}-less"),
                        "remove",
                        "Smaller",
                        act(edit(-by)),
                        value > *range.start(),
                        cx,
                    )
                    .small(),
                )
                .child(label(value.to_string()).w(dp(24.)).text_center())
                .child(
                    self.icon_button(
                        format!("{id}-more"),
                        "add",
                        "Bigger",
                        act(edit(by)),
                        value < *range.end(),
                        cx,
                    )
                    .small(),
                )
        };
        let areas = [
            ("In a column", Areas::Column),
            ("As headings", Areas::Headings),
            ("Off", Areas::Off),
        ]
        .map(|(name, areas)| (name, look.areas == areas, act(LookEdit::Areas(areas))));
        let areas = self.setting_choice("look-areas", "Areas", areas.into(), cx);
        let rows = column()
            .gap_2()
            .child(title("Rows"))
            .child(
                tiles()
                    .child(tile(
                        "look-stripes",
                        "Alternating",
                        look.stripes,
                        LookEdit::Stripes,
                    ))
                    .child(tile(
                        "look-numbers",
                        "Numbers",
                        look.numbers,
                        LookEdit::Numbers,
                    )),
            )
            .child(
                column()
                    .child(line("Areas").child(areas))
                    .child(stepper(
                        "look-row",
                        "Height",
                        look.row,
                        Look::ROW,
                        2,
                        LookEdit::Row,
                    ))
                    .child(stepper(
                        "look-text",
                        "Text size",
                        look.text,
                        Look::TEXT,
                        1,
                        LookEdit::Text,
                    )),
            );

        // In the order they have in the table.
        let accent = self.ui.appearance.accent();
        let hidden = Column::ALL.map(|(column, _)| column);
        let hidden = (hidden.into_iter()).filter(|column| !look.columns.contains(column));
        let columns = tiles().children(look.columns.iter().copied().chain(hidden).map(|shown| {
            let is_on = look.columns.contains(&shown);
            tile(shown.name(), shown.name(), is_on, LookEdit::Column(shown))
                .rounded(dp(8.))
                .on_drag(DraggedColumn(shown), |dragged, _, _, cx| {
                    let dragged = dragged.clone();
                    cx.new(|_| dragged)
                })
                .drag_over::<DraggedColumn>(move |style, _, _, _| style.bg(landing(accent)))
                .on_drop(cx.listener(move |this, dragged: &DraggedColumn, _, cx| {
                    if dragged.0 != shown {
                        this.edit_look(LookEdit::MoveColumn(dragged.0, shown), cx);
                    }
                }))
        }));
        let columns = column().gap_2().child(title("Columns")).child(columns);

        let totals = tiles().children(Total::ALL.map(|(total, name)| {
            let id: &'static str = match total {
                Total::Hits => "look-top-hits",
                Total::Difference => "look-top-difference",
                Total::BestSoFar => "look-top-so-far",
                Total::BestRun => "look-top-best",
                Total::Attempt => "look-top-attempt",
                Total::Splits => "look-top-splits",
                Total::Time => "look-top-time",
            };
            tile(
                id,
                name,
                look.totals.contains(&total),
                LookEdit::Total(total),
            )
        }));
        let totals = column().gap_2().child(title("At the top")).child(totals);

        let mut colors = column().child(title("Colors"));
        for (what, name) in Paint::ALL {
            let is_own = look.color(what).is_some();
            let plain = is_own.then(|| {
                self.icon_button(
                    format!("look-plain-{name}"),
                    "undo",
                    "Default color",
                    act(LookEdit::Plain(what)),
                    true,
                    cx,
                )
                .small()
            });
            let picker = self.color_picker(what, name, window, cx);
            colors = colors.child(
                line(name).children(plain).child(
                    div()
                        .rounded(dp(6.))
                        .border_1()
                        .border_color(rgb(BORDER_STRONG))
                        .child(picker),
                ),
            );
        }
        let head = row()
            .gap_1()
            .child(card_title("Look").flex_1())
            .child(
                self.icon_button(
                    "look-reset",
                    "undo",
                    "Reset the look",
                    act(LookEdit::Reset),
                    look != Look::default(),
                    cx,
                )
                .small(),
            )
            .child(
                self.icon_button(
                    "look-close",
                    "close",
                    "Close",
                    act(LookEdit::Open(false)),
                    true,
                    cx,
                )
                .small(),
            );
        column()
            .id("hit-look")
            .flex_shrink_0()
            .overflow_y_scroll()
            .p_4()
            .gap_5()
            .border_color(rgb(BORDER))
            .map(|panel| {
                if below {
                    panel.w_full().max_h(dp(320.)).border_t_1()
                } else {
                    panel.w(dp(view::DETAILS)).h_full().border_l_1()
                }
            })
            .child(head)
            .child(rows)
            .child(columns)
            .child(totals)
            .child(colors)
            .into_any_element()
    }
}
