//! What isn't on the page that is being edited, to put it there.
use super::*;
use gpui::component::scroll::ScrollableElement as _;

const WIDTH: f32 = 248.;
/// In a narrow window it's below the page.
const HEIGHT: f32 = 220.;
const ROW: f32 = 30.;
/// Where it's below the page it shows as many next to each other as fit.
const CELL: f32 = 180.;

/// A line of the list.
#[derive(Clone)]
enum Line {
    Title(SharedString),
    /// A pane or group of the page, and what shows it.
    Part(SharedString, Action),
    Item(SharedString, Item),
}

impl Desktop {
    pub(in crate::app) fn search_drawer(&mut self, query: String) {
        self.panes.edit.query = query;
    }

    /// What isn't on the page and has a name with what's searched for.
    fn drawer_lines(&mut self, context: FeatureContext) -> Vec<Line> {
        let query = self.panes.edit.query.trim().to_lowercase();
        let finds = |name: &str| name.to_lowercase().contains(&query);
        let (_, beside) = self.edited_page();
        let groups = self.page_groups(context, beside, false);
        let mut lines = Vec::new();
        let mut add = |title: SharedString, part: Vec<Line>| {
            if !part.is_empty() {
                lines.push(Line::Title(title));
                lines.extend(part);
            }
        };
        let parts = self.hidden_parts(context).into_iter();
        let parts = parts.filter(|(name, _)| finds(name));
        add(
            "Hidden".into(),
            parts.map(|(name, show)| Line::Part(name, show)).collect(),
        );
        let absent = controls::absent_from(context, &groups);
        for section in std::iter::once(context.section)
            .chain(PAGES.into_iter().filter(|page| *page != context.section))
        {
            let of_page = (absent.iter())
                .filter(|known| known.section == section)
                .map(|known| (known.name_on(section), known))
                .filter(|(name, _)| finds(name) || finds(section.label()))
                .map(|(name, known)| {
                    let id = known.id_on(context.section).to_owned();
                    Line::Item(name.clone().into(), Item::Control(id))
                });
            let title = if section == context.section {
                "Taken off"
            } else {
                section.label()
            };
            add(title.into(), of_page.collect());
        }
        lines
    }

    /// The page that is being edited with the list beside or below it.
    pub(in crate::app) fn with_drawer(
        &mut self,
        context: FeatureContext,
        page: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.panes.arranging || !self.has_drawer(context) {
            return page;
        }
        let is_below = window.viewport_size().width < dp(1000.);
        let columns = if is_below {
            let beside_sidebar = window.viewport_size().width / dp(1.) - 220.;
            (beside_sidebar / CELL).clamp(1., 4.) as usize
        } else {
            1
        };
        let lines: Rc<[Vec<Line>]> = in_rows(self.drawer_lines(context), columns).into();
        let query = self.panes.edit.query.clone();
        let search = self.input(context, Field::Drawer, query, "Find a control", window, cx);
        let bounds = self.panes.edit.drawer.clone();
        let is_target = (self.panes.edit.drag.as_ref())
            .is_some_and(|drag| drag.is_active && bounds.get().contains(&drag.position));
        let primitives = row()
            .gap_1()
            .child(
                self.drawer_item("Heading", Item::Heading("Heading".into()), cx)
                    .flex_1(),
            )
            .child(self.drawer_item("Space", Item::Space, cx).flex_1());
        let scroll = self.ui.lists.entry("drawer".into()).or_default().clone();
        let count = lines.len();
        let list = uniform_list(
            "drawer-list",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let shown = lines.get(range).unwrap_or_default();
                (shown.iter())
                    .map(|line| {
                        let cells =
                            (line.iter()).map(|line| this.drawer_line(line, cx).flex_1().min_w_0());
                        let empty = columns - line.len().min(columns);
                        let is_title = matches!(line[..], [Line::Title(_)]);
                        row()
                            .w_full()
                            .gap_1()
                            .children(cells)
                            .when(!is_title, |line| {
                                line.children((0..empty).map(|_| div().flex_1()))
                            })
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .track_scroll(&scroll)
        .size_full();
        let drawer = column()
            .flex_shrink_0()
            .gap_2()
            .p_3()
            .rounded_lg()
            .bg(SURFACE.rgb())
            .map(|drawer| match is_below {
                true => drawer.w_full().h(dp(HEIGHT)),
                false => drawer.w(dp(WIDTH)).h_full(),
            })
            // What's let go of here is taken off the page.
            .when(is_target, |drawer| drawer.bg(landing(ACCENT.get())))
            .child(
                (search.small().flex_shrink_0())
                    .prefix(icon("search").size(dp(16.)).text_color(MUTED.rgb()))
                    .cleanable(true),
            )
            .child(primitives)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .children((count == 0).then(|| muted("No matches").absolute().top_1()))
                    .vertical_scrollbar(&scroll),
            )
            .on_prepaint(move |area, _, _| bounds.set(area));
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .gap_3()
            .when(is_below, |s| s.flex_col())
            .child(column().flex_1().min_w_0().min_h_0().child(page))
            .child(drawer)
            .into_any_element()
    }

    fn drawer_line(&self, line: &Line, cx: &Context<Self>) -> Div {
        match line {
            Line::Title(title) => row().h(dp(ROW)).px_2().child(
                muted(title.clone())
                    .text_size(dp(12.))
                    .font_weight(FontWeight::SEMIBOLD),
            ),
            Line::Part(name, show) => {
                let id = SharedString::from(format!("drawer-show-{name}"));
                let button = self.button(id, "", show.clone(), true, cx).ghost();
                div().h(dp(ROW)).child(
                    button
                        .w_full()
                        .h(dp(ROW - 2.))
                        .px_2()
                        .accessibility_label(format!("Show {name}"))
                        .child(drawer_name(name.clone())),
                )
            }
            Line::Item(name, item) => {
                let item = self.drawer_item(name.clone(), item.clone(), cx);
                div().h(dp(ROW)).child(item)
            }
        }
    }

    /// Something to drag onto the page. A click puts it where it fits.
    fn drawer_item(
        &self,
        name: impl Into<SharedString>,
        item: Item,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let name = name.into();
        let id = String::from(item.clone());
        let taken = (name.clone(), item.clone());
        div()
            .id(SharedString::from(format!("drawer-{id}")))
            .h(dp(ROW - 2.))
            .px_2()
            .flex()
            .items_center()
            .rounded(dp(6.))
            .cursor_grab()
            .tab_index(0)
            .border_1()
            .border_color(gpui::transparent_black())
            .hover(|line| line.bg(HOVER.rgb()))
            .focus_visible(|line| line.border_color(ACCENT.rgb()))
            .aria_label(format!("Add {name}"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let (name, item) = taken.clone();
                    this.begin_item_drag(From::Drawer(item), name, event.position, cx);
                    cx.stop_propagation();
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let is_enter = ["enter", "space"].contains(&event.keystroke.key.as_str());
                if is_enter && !event.keystroke.modifiers.modified() {
                    this.add_item(item.clone(), window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(drawer_name(name))
    }

    /// What is over a page while it's edited.
    pub(in crate::app) fn edit_layers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let options = self.part_options(window, cx);
        options.into_iter().chain(self.item_ghost()).collect()
    }
}

/// Titles on a line of their own, the rest next to each other.
fn in_rows(lines: Vec<Line>, columns: usize) -> Vec<Vec<Line>> {
    let mut rows: Vec<Vec<Line>> = Vec::new();
    for line in lines {
        let is_title = |line: &Line| matches!(line, Line::Title(_));
        match rows.last_mut() {
            Some(row) if row.len() < columns && !is_title(&line) && !is_title(&row[0]) => {
                row.push(line);
            }
            _ => rows.push(vec![line]),
        }
    }
    rows
}

fn drawer_name(name: SharedString) -> Div {
    row()
        .w_full()
        .gap_2()
        .child(
            icon("add")
                .size(dp(14.))
                .flex_shrink_0()
                .text_color(MUTED.rgb()),
        )
        .child(label(name).text_size(dp(13.)).truncate())
}
