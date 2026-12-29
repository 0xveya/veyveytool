//! What the player did about each part of an attack, and how that went.
use super::*;
use gpui::component::{ElementExt as _, tooltip::Tooltip};
use strats::{Moment, Spot};
use veyveytool_core::fights::attacks::{Attack, Part, Try, Way};
use veyveytool_fights::{attacks::Swing, gaps::Near, player::Doing};

/// The columns: what the player did, then one for each part.
const NAMES: f32 = 92.;
const PART: f32 = 86.;
/// Where there is this much room, the tries are beside the table.
const WIDE: f32 = 680.;
/// Tries this close together in the chart are drawn over each other.
const SLOT: f32 = 10.;
/// The height of the chart above and below its middle, and of its axis.
const HITS: f32 = 26.;
const MISSES: f32 = 34.;
const AXIS: f32 = 16.;
/// Whatever began earlier than this many frames before isn't told apart.
const LONGEST: f32 = 90.;
/// Frames in a second of the game.
const FRAMES: f32 = 60.;

/// One cell of the table: something the player did about a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cell {
    pub doing: Doing,
    /// The place of the part among those that are shown.
    pub part: usize,
}

/// The table of an attack: a row for everything the player did, the most common
/// first, with a cell for every part where they did it.
struct Table {
    rows: Vec<(Doing, Vec<Option<Way>>)>,
}

impl Table {
    fn new(parts: &[Part]) -> Self {
        let mut rows: Vec<(Doing, Vec<Option<Way>>)> = Vec::new();
        for (place, part) in parts.iter().enumerate() {
            for way in part.ways() {
                let row = rows.iter().position(|(doing, _)| *doing == way.doing);
                let row = row.unwrap_or_else(|| {
                    rows.push((way.doing, vec![None; parts.len()]));
                    rows.len() - 1
                });
                rows[row].1[place] = Some(way);
            }
        }
        let tries = |ways: &[Option<Way>]| ways.iter().flatten().map(|way| way.tries.len()).sum();
        rows.sort_by_key(|(doing, ways)| (std::cmp::Reverse::<usize>(tries(ways)), *doing));
        Self { rows }
    }

    fn way(&self, cell: Cell) -> Option<&Way> {
        let (_, ways) = self.rows.iter().find(|(doing, _)| *doing == cell.doing)?;
        ways.get(cell.part)?.as_ref()
    }

    /// The cell to begin with: what hit the player most often.
    fn first(&self) -> Option<Cell> {
        let cells = self.rows.iter().flat_map(|(doing, ways)| {
            ways.iter().enumerate().filter_map(|(part, way)| {
                let doing = *doing;
                Some((Cell { doing, part }, way.as_ref()?.hit))
            })
        });
        let most = cells.min_by_key(|(_, hit)| std::cmp::Reverse((hit.some, hit.all)));
        most.map(|(cell, _)| cell)
    }

    /// The next cell in a direction, past those that are empty.
    fn step(&self, from: Cell, key: &str) -> Option<Cell> {
        let row = self
            .rows
            .iter()
            .position(|(doing, _)| *doing == from.doing)?;
        let (doing, ways) = &self.rows[row];
        let filled = |part: &usize| ways[*part].is_some();
        let across = |part| Cell {
            doing: *doing,
            part,
        };
        let holds = |row: &usize| self.rows[*row].1[from.part].is_some();
        let down = |row: usize| Cell {
            doing: self.rows[row].0,
            part: from.part,
        };
        match key {
            "left" => (0..from.part).rev().find(filled).map(across),
            "right" => (from.part + 1..ways.len()).find(filled).map(across),
            "up" => (0..row).rev().find(holds).map(down),
            "down" => (row + 1..self.rows.len()).find(holds).map(down),
            _ => None,
        }
    }
}

/// What the chart of tries is along.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Along {
    /// Frames from when the dodge began until the part got to the player.
    Frames,
    /// Metres between the player and the boss.
    Metres,
}

/// The ends of the chart and the steps between its marks.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Axis {
    along: Along,
    /// At the left and the right end. Earlier dodges are further left.
    left: f32,
    right: f32,
    step: f32,
}

impl Axis {
    fn new(doing: Doing, tries: &[Try]) -> Self {
        let along = match doing.is_timed() {
            true => Along::Frames,
            false => Along::Metres,
        };
        let values = || tries.iter().filter_map(|one| value(one, along));
        let most = values().fold(0., f32::max);
        let least = values().fold(0., f32::min);
        match along {
            Along::Frames => {
                let most = most.clamp(20., LONGEST);
                let step = [5., 10., 20.]
                    .into_iter()
                    .find(|step| (most - least) / step <= 6.)
                    .unwrap_or(30.);
                Self {
                    along,
                    left: (most / step).ceil() * step,
                    right: (least / step).floor() * step,
                    step,
                }
            }
            Along::Metres => {
                let step = [1., 2., 5., 10.]
                    .into_iter()
                    .find(|step| most / step <= 6.)
                    .unwrap_or(20.);
                Self {
                    along,
                    left: 0.,
                    right: ((most / step).ceil() * step).max(4.),
                    step,
                }
            }
        }
    }

    /// Where a value is, from 0 at the left to 1 at the right.
    fn place(self, value: f32) -> f32 {
        ((value - self.left) / (self.right - self.left)).clamp(0., 1.)
    }

    fn marks(self) -> impl Iterator<Item = (f32, String)> {
        let (from, to) = (self.left.min(self.right), self.left.max(self.right));
        let count = ((to - from) / self.step).round() as usize;
        (0..=count).map(move |i| {
            let value = from + i as f32 * self.step;
            let text = match self.along {
                Along::Metres => format!("{value:.0} m"),
                Along::Frames if value >= LONGEST => format!("{value:.0}+ frames"),
                Along::Frames if value == self.left => format!("{value:.0} frames"),
                Along::Frames => format!("{value:.0}"),
            };
            (value, text)
        })
    }
}

fn value(one: &Try, along: Along) -> Option<f32> {
    match along {
        Along::Frames => Some(one.lead * FRAMES),
        Along::Metres => one.distance,
    }
}

/// "12 frames before" or "2.1 m away".
fn value_name(one: &Try, along: Along) -> Option<String> {
    let value = value(one, along)?;
    Some(match along {
        Along::Metres => format!("{value:.1} m away"),
        Along::Frames => {
            let frames = value.round();
            let when = if frames < 0. { "after" } else { "before" };
            let many = if frames.abs() == 1. {
                "frame"
            } else {
                "frames"
            };
            format!("{:.0} {many} {when}", frames.abs())
        }
    })
}

/// How a try went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Hit,
    Missed,
    /// It would have missed without the dodge, too.
    NotNeeded,
}

impl Outcome {
    fn of(one: &Try) -> Self {
        match (one.hit, one.for_nothing) {
            (true, _) => Self::Hit,
            (false, true) => Self::NotNeeded,
            (false, false) => Self::Missed,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Hit => "Hit you",
            Self::Missed => "Missed you",
            Self::NotNeeded => "Not needed",
        }
    }

    fn color(self) -> Rgba {
        match self {
            Self::Hit => BAD.rgb(),
            Self::Missed => GOOD.rgb(),
            Self::NotNeeded => MUTED.rgb(),
        }
    }
}

/// A cross for a hit and a dot for anything else, in the middle of a square.
fn mark(outcome: Outcome) -> Div {
    let hit = outcome == Outcome::Hit;
    let size = if hit { 11. } else { 7. };
    div()
        .size(dp(13.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .child(match hit {
            true => icon("close")
                .size(dp(size))
                .text_color(outcome.color())
                .into_any_element(),
            false => div()
                .size(dp(size))
                .rounded_full()
                .bg(outcome.color())
                .into_any_element(),
        })
}

/// "Swing 2 of 5".
fn swing_name(swing: Swing) -> String {
    format!("Swing {} of {}", swing.nth, swing.of)
}

/// How a try went, with how close it came: "Missed you by 12 cm".
fn result_of(one: &Try) -> String {
    match one.hit {
        true => Outcome::Hit.name().into(),
        false => missed(one.near),
    }
}

/// How an attack didn't hit.
pub(super) fn missed(near: Option<Near>) -> String {
    let result = Outcome::Missed.name();
    match near {
        Some(Near::Missed(metres)) if metres < 0.995 => {
            // No distance is known better than that, and none is nothing.
            format!("{result} by {:.0} cm", (metres * 100.).max(1.))
        }
        Some(Near::Missed(metres)) => format!("{result} by {metres:.1} m"),
        Some(Near::WentThrough) => "Went through you".into(),
        Some(Near::Unclear) => format!("{result}, distance unclear"),
        None => result.into(),
    }
}

impl FightsState {
    /// The table of the parts that are shown, if what the player did is known.
    fn dodge_table(&self) -> Option<(Table, Cell, Vec<PartId>)> {
        let attack = self.attack()?;
        let (parts, _) = attack.threats(self.shown_uses(attack));
        let table = Table::new(&parts);
        let chosen = self.cell.and_then(|(doing, id)| {
            let part = parts.iter().position(|part| part.id == id)?;
            Some(Cell { doing, part })
        });
        let chosen = chosen.filter(|cell| table.way(*cell).is_some());
        let cell = chosen.or_else(|| table.first())?;
        Some((table, cell, parts.iter().map(|part| part.id).collect()))
    }

    /// Goes to the next cell in a direction. Says whether there is a table.
    pub(super) fn step_cell(&mut self, key: &str) -> bool {
        let Some((table, cell, parts)) = self.dodge_table() else {
            return false;
        };
        if let Some(next) = table.step(cell, key) {
            self.cell = Some((next.doing, parts[next.part]));
            self.tried = None;
        }
        true
    }

    /// The try to say more about: the chosen one, one of the opened fight, or the
    /// last one that hit.
    fn shown_try<'a>(&self, attack: &Attack, tries: &'a [Try]) -> Option<&'a Try> {
        let opened = self.shown_at();
        let is_opened = |one: &&Try| Some(attack.uses[one.used].entry) == opened;
        let entries = self.book.as_ref().map_or(&[][..], |book| &book.entries);
        let is_chosen = |one: &&Try| {
            let used = &attack.uses[one.used];
            let entry = entries.get(used.entry);
            entry.map(|entry| (entry.id, used.place)) == self.tried
        };
        let chosen = self.tried.and_then(|_| tries.iter().find(is_chosen));
        let of_opened = || tries.iter().rfind(is_opened);
        let hit = || tries.iter().rfind(|one| one.hit);
        chosen
            .or_else(of_opened)
            .or_else(hit)
            .or_else(|| tries.last())
    }
}

impl Desktop {
    /// The table with the tries of its chosen cell below. `None` when it isn't
    /// known what the player did.
    pub(super) fn dodges_view(
        &mut self,
        context: FeatureContext,
        param: u32,
        attack: &Attack,
        (parts, other): (&[Part], usize),
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (table, cell, _) = self.fights.dodge_table()?;
        let way = table.way(cell)?.clone();
        let tries = self.tries_view(attack, cell, parts.len(), &way, cx);
        let caption = |text: String| muted(text).text_size(dp(12.));
        let line = |name: Div, cells: Vec<AnyElement>| {
            row()
                .w_full()
                .flex_shrink_0()
                .pr_3()
                .text_size(dp(13.))
                .child(name.w(dp(NAMES)).pl_3().flex_shrink_0())
                .children(cells)
        };
        let heads = parts.iter().enumerate().map(|(place, part)| {
            let picture = self.part_picture(context, param, part);
            row()
                .flex_1()
                .min_w(dp(PART))
                .pl(dp(7.))
                .gap(dp(6.))
                .overflow_hidden()
                .children(picture.map(|picture| picture.w(dp(36.)).h(dp(27.))))
                .child(
                    column()
                        .line_height(dp(15.))
                        .child(label((place + 1).to_string()).font_weight(FontWeight::SEMIBOLD))
                        .child(muted(attacks::seconds(part.at)).text_size(dp(11.))),
                )
                .into_any_element()
        });
        let head = line(caption("Part".into()), heads.collect())
            .py(dp(4.))
            .border_b_1()
            .border_color(BORDER.rgb());
        let accent = ACCENT.get();
        let rows = table.rows.iter().map(|(doing, ways)| {
            let cells = ways.iter().enumerate().map(|(part, way)| {
                let here = Cell {
                    doing: *doing,
                    part,
                };
                let choose = Edit::Cell(*doing, parts[part].id);
                let frame = div()
                    .id(SharedString::from(format!("way-{doing:?}-{part}")))
                    .flex_1()
                    .min_w(dp(PART))
                    .h_full()
                    .flex()
                    .items_center()
                    .pl(dp(7.));
                let Some(way) = way else {
                    return frame
                        .text_color(POPUP_HOVER.rgb())
                        .child("–")
                        .into_any_element();
                };
                let on = here == cell;
                let mut about = vec![doing.name().to_owned(), format!("part {}", part + 1)];
                if way.hit.all > 0 {
                    about.push(format!("hit you {} of {}", way.hit.some, way.hit.all));
                }
                let spared = not_needed_name(way);
                about.extend(spared.clone());
                frame
                    .role(Role::RadioButton)
                    .aria_label(about.join(", "))
                    .aria_selected(on)
                    .pl(dp(6.))
                    .rounded_md()
                    .cursor_pointer()
                    .border_1()
                    .border_color(transparent_black())
                    .when(on, |s| {
                        s.bg(rgba((accent << 8) | 0x24)).border_color(rgb(accent))
                    })
                    .when(!on, |s| s.hover(|s| s.bg(HOVER.rgb())))
                    .child(way_view(way))
                    .when_some(spared, |s, spared| {
                        s.tooltip(move |window, cx| Tooltip::new(spared.clone()).build(window, cx))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(Action::Fights(choose.clone()), window, cx);
                    }))
                    .into_any_element()
            });
            line(label(doing.name()).truncate(), cells.collect()).h(dp(27.))
        });
        let far: Vec<AnyElement> = parts
            .iter()
            .map(|part| {
                let text = match part.far {
                    0 => "–".into(),
                    far => far.to_string(),
                };
                caption(text)
                    .flex_1()
                    .min_w(dp(PART))
                    .pl(dp(7.))
                    .into_any_element()
            })
            .collect();
        let is_far = parts.iter().any(|part| part.far > 0);
        let far = is_far.then(|| line(caption("Out of reach".into()), far).h(dp(24.)));
        let others = (other > 0).then(|| {
            let hits = caption(other.to_string()).pl(dp(7.)).into_any_element();
            line(caption("Other hits".into()), vec![hits]).h(dp(24.))
        });
        let width = NAMES + PART * parts.len() as f32 + 12.;
        let bounds = self
            .ui
            .bounds
            .entry("fights-dodges".into())
            .or_default()
            .clone();
        let wide = scale::units(bounds.get().size.width) >= WIDE;
        Some(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .when(!wide, |s| s.flex_col())
                .on_prepaint(move |now, window, _| {
                    if bounds.replace(now).size.width != now.size.width {
                        window.request_animation_frame();
                    }
                })
                .child(
                    div()
                        .id("fights-dodges")
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .flex()
                        .overflow_x_scroll()
                        .child(
                            column()
                                .flex_1()
                                .h_full()
                                .min_w(dp(width))
                                .child(head)
                                .child(
                                    div()
                                        .id("fights-details")
                                        .role(Role::Table)
                                        .aria_label("What you did about each part")
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .children(rows.collect::<Vec<_>>())
                                        .children(far)
                                        .children(others),
                                ),
                        ),
                )
                .child(match wide {
                    true => tries.flex_1().min_w_0(),
                    false => tries.border_t_1().border_color(BORDER.rgb()),
                })
                .into_any_element(),
        )
    }

    /// Everything that is known about the tries of one cell.
    fn tries_view(
        &mut self,
        attack: &Attack,
        cell: Cell,
        parts: usize,
        way: &Way,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = match parts {
            1 => String::new(),
            _ => format!(", part {}", cell.part + 1),
        };
        let likely = way.hit.likely().map(|_| attacks::likely_name(way.hit));
        let key = |outcome: Outcome, name: String| {
            row()
                .gap(dp(4.))
                .child(mark(outcome))
                .child(muted(name).text_size(dp(12.)))
        };
        let all_keys = [Outcome::Hit, Outcome::Missed].map(|one| key(one, one.name().into()));
        let not_needed = not_needed_name(way).map(|name| key(Outcome::NotNeeded, name));
        let head = row()
            .flex_shrink_0()
            .flex_wrap()
            .gap_x_3()
            .text_size(dp(13.))
            .child(
                row()
                    .child(label(cell.doing.name()).font_weight(FontWeight::SEMIBOLD))
                    .child(name),
            )
            .children((way.hit.all > 0).then(|| {
                row()
                    .gap(dp(6.))
                    .child(
                        label(format!("{} of {}", way.hit.some, way.hit.all))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(muted(likely.unwrap_or_else(|| "too few to tell".into())))
            }))
            .child(div().flex_1())
            .children(all_keys)
            .children(not_needed);
        let shown = self.fights.shown_try(attack, &way.tries).copied();
        column()
            .flex_shrink_0()
            .px_3()
            .pt_2()
            .pb_2()
            .gap_2()
            .child(head)
            .child(self.tries_chart(attack, cell.doing, &way.tries, shown, cx))
            .children(shown.and_then(|one| {
                let part = (parts > 1).then_some(cell.part + 1);
                self.try_line(attack, (cell.doing, part), &one, cx)
            }))
    }

    /// Every try by how early the dodge began or how far away the player was.
    /// Those that hit are above the line.
    fn tries_chart(
        &mut self,
        attack: &Attack,
        doing: Doing,
        tries: &[Try],
        shown: Option<Try>,
        cx: &mut Context<Self>,
    ) -> Div {
        const SIDE: f32 = 16.;
        /// What the text at the left end takes up.
        const FIRST: f32 = 64.;
        let axis = Axis::new(doing, tries);
        let bounds = self
            .ui
            .bounds
            .entry("fights-tries".into())
            .or_default()
            .clone();
        // Unknown before the first draw.
        let room = scale::units(bounds.get().size.width) - 2. * SIDE;
        if room <= 0. {
            cx.notify();
        }
        let left = |value: f32| SIDE + axis.place(value) * room.max(1.);
        let marks = axis.marks().map(|(value, text)| {
            let from_left = axis.place(value) * room;
            let has_room = from_left <= 0. || from_left >= FIRST;
            div()
                .absolute()
                .left(dp(left(value)))
                .top_0()
                .bottom_0()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom(dp(AXIS))
                        .w(px(1.))
                        .bg(DIVIDER.rgb()),
                )
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .map(|s| match axis.place(value) {
                            0. => s.left(dp(-SIDE / 2.)),
                            _ => s.left(dp(-30.)).w(dp(60.)).text_center(),
                        })
                        .text_size(dp(11.))
                        .line_height(dp(AXIS))
                        .text_color(FAINT.rgb())
                        .whitespace_nowrap()
                        .children(has_room.then_some(text)),
                )
        });
        let opened = self.fights.shown_at();
        let spots = spots(tries, axis, room);
        // The chosen one is drawn over the others.
        let (mut points, mut top) = (Vec::new(), None);
        for (one, spot) in tries.iter().zip(spots) {
            let Some((slot, height)) = spot else {
                continue;
            };
            let on = shown.is_some_and(|shown| shown.used == one.used);
            let here = opened.is_none_or(|opened| attack.uses[one.used].entry == opened);
            let y = match one.hit {
                true => HITS - 14. - height * (HITS - 14.),
                false => HITS + 1. + height * (MISSES - 14.),
            };
            let point = self
                .try_mark(attack, axis.along, one, on, cx)
                .left(dp(SIDE + slot - 7.))
                .top(dp(y))
                .when(!here, |s| s.opacity(0.28));
            match on {
                true => top = Some(point),
                false => points.push(point),
            }
        }
        div()
            .w_full()
            .h(dp(HITS + MISSES + AXIS))
            .relative()
            .rounded_md()
            .bg(SURFACE.rgb())
            .on_prepaint(move |now, _, _| bounds.set(now))
            .children(marks.collect::<Vec<_>>())
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(dp(HITS))
                    .h(px(1.))
                    .bg(BORDER.rgb()),
            )
            .children(points)
            .children(top)
    }

    /// One try in the chart.
    fn try_mark(
        &self,
        attack: &Attack,
        along: Along,
        one: &Try,
        on: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let used = &attack.uses[one.used];
        let entries = self.fights.book.as_ref().map(|book| &book.entries);
        let entry = entries.and_then(|entries| entries.get(used.entry));
        let choose = entry.map(|entry| Edit::Try(entry.id, used.place));
        let mut about = vec![result_of(one)];
        about.extend(one.for_nothing.then(|| "not needed".to_owned()));
        about.extend(one.swing.map(swing_name));
        about.extend(value_name(one, along));
        about.extend(one.did.name.map(str::to_owned));
        if let Some(entry) = entry {
            about.push(format!(
                "#{} at {}",
                entry.number,
                clock(entry.played(one.at))
            ));
        }
        let about = SharedString::from(about.join(" · "));
        div()
            .id(("try", one.used))
            .role(Role::RadioButton)
            .aria_label(about.clone())
            .aria_selected(on)
            .absolute()
            .cursor_pointer()
            .rounded_full()
            .when(on, |s| {
                s.bg(POPUP_HOVER.rgb()).border_1().border_color(TEXT.rgb())
            })
            .when(!on, |s| s.border_1().border_color(transparent_black()))
            .child(mark(Outcome::of(one)))
            .tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(choose) = choose.clone() {
                    this.action(Action::Fights(choose), window, cx);
                }
            }))
    }

    /// One try in words, with the fight that it is from.
    fn try_line(
        &self,
        attack: &Attack,
        (doing, part): (Doing, Option<usize>),
        one: &Try,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let used = attack.uses.get(one.used)?;
        let entry = self.fights.book.as_ref()?.entries.get(used.entry)?;
        let (id, place) = (entry.id, used.place);
        let moment = Moment {
            fight: id,
            place,
            punish: None,
        };
        let did = one.did.name.unwrap_or(doing.name());
        let part = part.map_or(String::new(), |part| format!(" part {part}"));
        let star = format!("{did}, {{act}}{part}");
        let star = self.star(&self.saved(), (Spot::Try, moment), star, cx);
        let along = Axis::new(doing, &[]).along;
        let accent = ACCENT.get();
        let outcome = Outcome::of(one);
        let landed = (used.landed > 0).then(|| {
            row()
                .gap(dp(5.))
                .child(muted("You landed"))
                .child(label(used.landed.to_string()).font_weight(FontWeight::SEMIBOLD))
        });
        Some(
            row()
                .flex_shrink_0()
                .flex_wrap()
                .gap_x_3()
                .text_size(dp(13.))
                .child(
                    div()
                        .id("fights-try-fight")
                        .role(Role::Link)
                        .cursor_pointer()
                        .text_color(rgb(accent))
                        .hover(|s| s.underline())
                        .child(format!(
                            "{}, {}",
                            fight_name(entry),
                            clock(entry.played(one.at))
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.action(Action::Fights(Edit::OpenAt(id, place)), window, cx);
                        })),
                )
                .child(
                    row()
                        .gap(dp(4.))
                        .child(mark(outcome))
                        .child(label(result_of(one)).text_color(outcome.color())),
                )
                .children(one.for_nothing.then(|| muted("not needed")))
                .children(one.swing.map(swing_name).map(label))
                .children(value_name(one, along).map(muted))
                .children(one.did.name.map(label))
                .children(landed)
                .child(row().flex_1().justify_end().children(star)),
        )
    }
}

/// "Practice #42".
pub(super) fn fight_name(entry: &Entry) -> String {
    let mode = match entry.mode {
        Mode::Practice => "Practice",
        Mode::Attempt => "Attempt",
    };
    format!("{mode} #{}", entry.number)
}

/// "4 not needed".
fn not_needed_name(way: &Way) -> Option<String> {
    (way.for_nothing > 0).then(|| format!("{} not needed", way.for_nothing))
}

/// "9 of 50" over a bar.
fn way_view(way: &Way) -> Div {
    if way.hit.all == 0 {
        return div().children(not_needed_name(way).map(muted));
    }
    let few = way.hit.share().is_none();
    let never = way.hit.some == 0;
    column()
        .gap(dp(3.))
        .child(
            row()
                .gap(dp(4.))
                .line_height(dp(16.))
                .when(few, |s| s.text_color(MUTED.rgb()))
                .when(never && !few, |s| s.text_color(GOOD.rgb()))
                .child(label(way.hit.some.to_string()).font_weight(FontWeight::SEMIBOLD))
                .child(format!("of {}", way.hit.all)),
        )
        .children(way.hit.share().map(|share| {
            div()
                .h(dp(2.))
                .w(dp(44.))
                .rounded_full()
                .bg(POPUP_HOVER.rgb())
                .child(
                    div()
                        .h_full()
                        .w(relative(share))
                        .rounded_full()
                        .bg(BAD.rgb()),
                )
        }))
}

/// Where each try is in a chart as wide as `room`: from its left end, and how far
/// from the line in the middle, from 0 to 1. Those that would cover each other
/// share a slot and are spread over the height.
fn spots(tries: &[Try], axis: Axis, room: f32) -> Vec<Option<(f32, f32)>> {
    let slot = |one: &Try| {
        let value = value(one, axis.along)?;
        Some((one.hit, (axis.place(value) * room / SLOT).round() as usize))
    };
    let mut full: HashMap<(bool, usize), usize> = HashMap::new();
    for key in tries.iter().filter_map(slot) {
        *full.entry(key).or_default() += 1;
    }
    let mut used: HashMap<(bool, usize), usize> = HashMap::new();
    tries
        .iter()
        .map(|one| {
            let key = slot(one)?;
            let turn = used.entry(key).or_default();
            // Two or three don't have to be at both ends.
            let steps = (full[&key] - 1).max(3) as f32;
            let height = *turn as f32 / steps;
            *turn += 1;
            Some((key.1 as f32 * SLOT, height))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Along, Axis, Cell, Table, result_of};
    use veyveytool_core::fights::attacks::{Part, PartId, Try};
    use veyveytool_fights::{
        gaps::Near,
        player::{Did, Doing},
    };

    fn attempt(doing: Doing, hit: bool, lead: f32) -> Try {
        Try {
            swing: None,
            used: 0,
            at: 0,
            hit,
            did: Did {
                at: 0,
                doing,
                name: None,
                animation: 0,
                in_air: false,
            },
            lead,
            distance: Some(lead.abs()),
            near: None,
            for_nothing: false,
        }
    }

    fn part(tries: Vec<Try>) -> Part {
        Part {
            id: PartId {
                attack: 3000,
                nth: 0,
                part: 0,
            },
            animation: 3000,
            at: 0,
            until: 0,
            known: true,
            hit: Default::default(),
            far: 0,
            tries,
        }
    }

    #[test]
    fn the_table_begins_at_what_hits_most_and_keys_skip_empty_cells() {
        let miss = |doing| attempt(doing, false, 0.);
        let hit = |doing| attempt(doing, true, 0.);
        let table = Table::new(&[
            part(vec![miss(Doing::Rolling); 5]),
            part(vec![hit(Doing::Jumping), miss(Doing::Walking)]),
            part(vec![hit(Doing::Rolling), hit(Doing::Rolling)]),
        ]);
        let cell = |doing, part| Cell { doing, part };
        let first = table.first().unwrap();
        assert_eq!(first, cell(Doing::Rolling, 2));
        assert_eq!(table.step(first, "left"), Some(cell(Doing::Rolling, 0)));
        assert_eq!(table.step(first, "down"), None);
        let jumped = cell(Doing::Jumping, 1);
        assert_eq!(table.step(jumped, "down"), Some(cell(Doing::Walking, 1)));
    }

    #[test]
    fn a_miss_says_how_close_it_was() {
        let missed = |near| {
            let missed = attempt(Doing::Walking, false, 0.);
            result_of(&Try { near, ..missed })
        };
        let by = |metres| missed(Some(Near::Missed(metres)));
        assert_eq!(by(0.123), "Missed you by 12 cm");
        assert_eq!(by(0.002), "Missed you by 1 cm");
        assert_eq!(by(0.997), "Missed you by 1.0 m");
        assert_eq!(missed(Some(Near::WentThrough)), "Went through you");
        assert_eq!(missed(None), "Missed you");
    }

    #[test]
    fn every_try_fits_between_the_ends_of_the_chart() {
        for doing in [Doing::Rolling, Doing::Walking] {
            for leads in [&[0.][..], &[0.1, -0.25], &[1.4], &[12., 0.3], &[45.]] {
                let tries: Vec<Try> = leads.iter().map(|at| attempt(doing, true, *at)).collect();
                let axis = Axis::new(doing, &tries);
                let marks: Vec<f32> = axis.marks().map(|(value, _)| value).collect();
                assert!((2..=8).contains(&marks.len()), "{leads:?}: {marks:?}");
                let ends = [axis.left, axis.right].map(|end| axis.place(end));
                assert_eq!(ends, [0., 1.]);
                for one in &tries {
                    let value = super::value(one, axis.along).unwrap();
                    let before = axis.left.max(axis.right);
                    // Only dodges can begin too early to be told apart.
                    assert!(value <= before || axis.along == Along::Frames);
                    assert!(value >= axis.left.min(axis.right));
                }
            }
        }
    }
}
