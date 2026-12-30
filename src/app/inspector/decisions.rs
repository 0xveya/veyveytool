//! A script page as it is written: which questions it asks one after another,
//! and what each answer makes the enemy do.
mod layout;
use super::*;
use gpui::component::menu::ContextMenuExt as _;
use layout::{Fold, Kind, Layout, Node, Style, Words};
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use tree::TreeView;
use veyveytool_inspector::fight::Outcome;
use veyveytool_inspector::fight::chart::{self, Chart, Step};
use veyveytool_inspector::fight::outline;

/// How the fight is shown.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub(crate) enum Look {
    /// By where you are around it.
    #[default]
    Places,
    /// The same from top to bottom, with pictures.
    Tree,
    Blocks,
    List,
    /// The script beside its blocks.
    Lua,
}

impl Look {
    /// By where you are, not as the script goes.
    pub(super) fn is_by_place(self) -> bool {
        matches!(self, Self::Places | Self::Tree)
    }

    pub(in crate::app) const ALL: [(Self, &'static str); 5] = [
        (Self::Places, "Places"),
        (Self::Tree, "Tree"),
        (Self::Blocks, "Blocks"),
        (Self::List, "List"),
        (Self::Lua, "Lua"),
    ];
}

#[derive(Default)]
pub(super) struct State {
    charts: HashMap<String, Arc<Chart>>,
    layouts: HashMap<String, Rc<Layout>>,
    /// Steps that are shown one by one: script, page and first block.
    open: HashSet<(String, usize, usize)>,
    link: Option<Link>,
}

/// A block and its lines, lit up beside each other.
#[derive(Clone, PartialEq)]
pub(super) struct Link {
    /// The key of the script.
    source: String,
    page: usize,
    block: usize,
    /// Where the other half of it still has to be shown.
    show: Option<Half>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Half {
    Chart,
    Lua,
}

impl State {
    pub(super) fn clear(&mut self) {
        self.charts.clear();
        self.layouts.clear();
        self.link = None;
    }
}

/// A page on screen.
struct PageView<'a> {
    tree: &'a TreeView<'a>,
    chart: &'a Arc<Chart>,
    page: usize,
}

impl PageView<'_> {
    fn step(&self, block: usize, step: usize) -> Option<&Step> {
        let block = self.chart.pages[self.page].blocks.get(&block)?;
        block.steps.get(step)
    }

    /// The page of the states that a step runs.
    fn group_of(&self, step: &Step) -> Option<usize> {
        let chart::Action::Goal { goal, .. } = &step.action else {
            return None;
        };
        if !self.chart.pages[self.page].has_states() {
            return None;
        }
        let mut pages = self.chart.pages.iter();
        pages.position(|page| page.function == *goal)
    }
}

/// How many different attacks a page of states chooses from.
fn attacks_of(chart: &Chart, page: &chart::Page) -> usize {
    let steps = page.blocks.values().flat_map(|block| &block.steps);
    let attacks = steps.filter_map(|step| match &step.action {
        chart::Action::Goal { animation, .. } => *animation,
        chart::Action::Act(act) => chart.acts.get(act)?.animations.first().copied(),
        _ => None,
    });
    attacks.collect::<HashSet<_>>().len()
}

/// The groups of states that choose attacks with how many, the ones with the
/// most first.
fn choosing(chart: &Chart) -> Vec<(usize, usize)> {
    let pages = chart.pages.iter().enumerate();
    let states = pages.filter(|(_, page)| page.has_states());
    let mut pages: Vec<(usize, usize)> = states
        .map(|(index, page)| (index, attacks_of(chart, page)))
        .filter(|(_, attacks)| *attacks > 0)
        .collect();
    pages.sort_by_key(|(_, attacks)| std::cmp::Reverse(*attacks));
    pages
}

/// The page to start with: where the enemy decides what it does.
fn first_page(chart: &Chart) -> usize {
    let most = choosing(chart).first().map(|(page, _)| *page);
    most.or(chart.neutral).unwrap_or_default()
}

fn yes_or_no(answer: bool) -> u32 {
    if answer { GOOD.get() } else { BAD.get() }
}

/// Every "special effect 16200" with the attacks that start it behind it,
/// unless someone else has it.
fn with_attacks(text: &str, starts: &BTreeMap<i64, Vec<u32>>) -> String {
    /// More than these are only counted.
    const SHOWN: usize = 2;
    const EFFECT: &str = "special effect ";
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(EFFECT) {
        let after = &rest[at + EFFECT.len()..];
        let end = after.find(|c: char| !c.is_ascii_digit());
        let (effect, after) = after.split_at(end.unwrap_or(after.len()));
        let whose = rest[..at].trim_end().rsplit(' ').next();
        let is_own = !whose.is_some_and(|whose| {
            whose.eq_ignore_ascii_case("player") || whose.starts_with("TARGET_")
        });
        out.push_str(&rest[..rest.len() - after.len()]);
        rest = after;
        let attacks = effect.parse().ok().and_then(|effect| starts.get(&effect));
        let Some(attacks) = attacks.filter(|attacks| is_own && !attacks.is_empty()) else {
            continue;
        };
        let shown: Vec<String> = attacks.iter().take(SHOWN).map(u32::to_string).collect();
        let more = match attacks.len().saturating_sub(SHOWN) {
            0 => String::new(),
            more => format!(" +{more}"),
        };
        out.push_str(&format!(" ({}{more})", shown.join(", ")));
    }
    out + rest
}

/// The script a goal goes on in, like the forms of Soul of Cinder.
fn script_of(data: &EnemyData, action: &chart::Action) -> Option<usize> {
    match action {
        chart::Action::Goal { goal, .. } => data.goal_scripts.get(goal).copied(),
        _ => None,
    }
}

/// The question of a block as the script has it.
fn as_written(
    data: &EnemyData,
    chart: &Chart,
    (script, page, block): (usize, usize, usize),
) -> String {
    let Some(block) = chart.pages[page].blocks.get(&block) else {
        return String::new();
    };
    if !chart.pages[page].has_states() {
        let lua = data.scripts[script].text(Some(page));
        let mut lines = lua.lines.iter().rev();
        let asks = lines.find(|l| l.code.start < block.end && block.start < l.code.end);
        if let Some(line) = asks {
            return lua.text[line.span.clone()].trim().to_owned();
        }
    }
    match &block.exit {
        chart::Exit::Branch { tests, .. } => {
            let tests = tests.iter().map(|(_, test)| test.as_str());
            tests.collect::<Vec<_>>().join("\n")
        }
        _ => String::new(),
    }
}

/// Lines that start with an effect without a name get their capital letter
/// back. Others can start with a name of the script.
fn capitals(text: &str) -> String {
    let line = |line: &str| match line.strip_prefix("special effect") {
        Some(rest) => format!("Special effect{rest}"),
        None => line.to_owned(),
    };
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// The lines between the nodes, a color for each answer.
fn lines(layout: Rc<Layout>, scale: f32) -> impl IntoElement {
    canvas(
        |bounds, _, _| bounds,
        move |bounds, _, window, _| {
            let at = |[x, y]: [f32; 2]| bounds.origin + point(px(x * scale), px(y * scale));
            for answer in [None, Some(false), Some(true)] {
                let color = answer.map_or(BORDER_STRONG.get(), yes_or_no);
                let mut path = PathBuilder::stroke(px((1.5 * scale).max(0.75)));
                let mut heads = PathBuilder::fill();
                for line in layout.lines.iter().filter(|line| line.answer == answer) {
                    let mut points = line.points.iter().copied();
                    let Some(first) = points.next() else { continue };
                    path.move_to(at(first));
                    let mut last = [first; 2];
                    for next in points {
                        path.line_to(at(next));
                        last = [last[1], next];
                    }
                    if !line.arrow {
                        continue;
                    }
                    let [[from, _], [x, y]] = last;
                    let head = if from < x - 0.5 {
                        [[x, y], [x - 7., y - 4.], [x - 7., y + 4.]]
                    } else {
                        [[x, y], [x - 4., y - 7.], [x + 4., y - 7.]]
                    };
                    heads.move_to(at(head[0]));
                    heads.line_to(at(head[1]));
                    heads.line_to(at(head[2]));
                    heads.close();
                }
                for path in [path.build(), heads.build()].into_iter().flatten() {
                    window.paint_path(path, rgb(color));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

impl Desktop {
    /// Lights up a block and its lines, and shows the `other` half of them.
    pub(super) fn link_block(
        &mut self,
        source: String,
        (page, block): (usize, usize),
        other: Half,
        cx: &mut Context<Self>,
    ) {
        self.inspector.decisions.link = Some(Link {
            source,
            page,
            block,
            show: Some(other),
        });
        cx.notify();
    }

    /// The page and block that are lit up, and whether this `half` of them
    /// still has to be shown. It counts as shown from now on.
    pub(super) fn linked_block(
        &mut self,
        script: ScriptRef<'_>,
        half: Half,
    ) -> Option<((usize, usize), bool)> {
        let source = self.inspector.source_key(script);
        let link = self.inspector.decisions.link.as_mut()?;
        if link.source != source {
            return None;
        }
        let shows = link.show.take_if(|show| *show == half).is_some();
        Some(((link.page, link.block), shows))
    }

    pub(super) fn chart_of(&mut self, script: ScriptRef<'_>) -> Arc<Chart> {
        let key = self.inspector.source_key(script);
        let charts = &mut self.inspector.decisions.charts;
        if let Some(chart) = charts.get(&key) {
            return chart.clone();
        }
        let chart = script.data.states_chart(script.get()).unwrap_or_else(|| {
            let mut chart = Chart::from_lua(&script.get().functions);
            chart.tie_signals(&script.data.started_effects());
            chart
        });
        let chart = Arc::new(chart);
        charts.insert(key, chart.clone());
        chart
    }

    /// What a step plays, and what it is called. `None` if it only gets a line
    /// of text.
    fn step_does(&self, view: &PageView<'_>, step: &Step) -> Option<(String, Vec<u64>)> {
        let script = view.tree.script;
        if let Some(group) = view.group_of(step) {
            let chart::Action::Goal { animation, .. } = &step.action else {
                return None;
            };
            let Some(animation) = animation else {
                let function = &script.get().functions[group];
                let words = outline::says(step);
                let args = words.find(" (").map_or("", |at| &words[at..]);
                let name = self.state_group(script, group, &function.name);
                return Some((format!("Run {name}{args}"), Vec::new()));
            };
            let mut acts = view.chart.acts.iter();
            let act = acts.find(|(_, act)| act.animations.first() == Some(animation));
            let plays = vec![u64::from(*animation)];
            let name = match act {
                Some((act, _)) if view.tree.tree.acts.contains_key(act) => {
                    self.words_beside_act(script, view.tree.tree, &view.tree.key, *act)
                }
                Some((act, _)) => {
                    let number = |animation: &u64| script.get().number_beside(*act, *animation);
                    self.attack_words_as(script.title, script.data, &plays, number)
                }
                None => self.attack_words(script.title, script.data, &plays),
            };
            let act = act.map_or_else(String::new, |(act, _)| format!("A{act} "));
            return Some((act + &name, plays));
        }
        let does = outline::does(&step.action)?;
        let words = does.describe();
        let outcome = Outcome {
            chance: 1.,
            steps: vec![does],
        };
        Some((words, view.tree.pictures.of(script.data, &outcome)))
    }

    /// A condition with the names its numbers were given, and the attacks that
    /// start the effects without a name.
    fn facts_text(&self, view: &PageView<'_>, text: &str) -> String {
        // Names stand for "special effect 12" as it is within a sentence.
        let text = text.replace("Special effect", "special effect");
        let (book, scope) = (&self.inspector.labels.book, &view.tree.scope);
        let named = book.render_own(scope, &text).text;
        let told = with_attacks(&named, &view.tree.tree.starts);
        capitals(&book.render_listed(scope, &told).text)
    }

    fn page_layout(&mut self, view: &PageView<'_>, style: Style, width: f32) -> Rc<Layout> {
        let script = view.tree.script;
        let source = self.inspector.source_key(script);
        let key = format!(
            "{source}/{}/{style:?}/{width}/{}",
            view.page, self.acts.changes
        );
        if let Some(layout) = self.inspector.decisions.layouts.get(&key) {
            return layout.clone();
        }
        let words = Words {
            act: &|act| {
                let name = self.words_beside_act(script, view.tree.tree, &view.tree.key, act);
                (format!("A{act} {name}"), true)
            },
            does: &|step| {
                let (words, plays) = self.step_does(view, step)?;
                Some((words, !plays.is_empty()))
            },
            text: &|text| self.facts_text(view, text),
            open: &|block| {
                let open = &self.inspector.decisions.open;
                open.contains(&(source.clone(), view.page, block))
            },
        };
        let page = &view.chart.pages[view.page];
        let layout = Rc::new(Layout::new(page, style, width, words));
        let layouts = &mut self.inspector.decisions.layouts;
        if layouts.len() > 64 {
            layouts.clear();
        }
        layouts.insert(key, layout.clone());
        layout
    }

    fn page_tile(
        &self,
        view: &PageView<'_>,
        (index, node): (usize, &Node),
        scale: f32,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let script = view.tree.script;
        let look = (tiles::Look::Chip, scale);
        if let Kind::Act { act, value } = &node.kind {
            let id = format!("page-{index}");
            return Some(self.tree_act_tile(view.tree, id, (*act, None), value.clone(), look, cx));
        }
        let Kind::Does(step) = node.kind else {
            return None;
        };
        let step = view.step(node.block, step)?;
        let (label, plays) = self.step_does(view, step)?;
        let playing = self.inspector.encounters[script.title].playback.animation;
        let first = plays.first().copied();
        let tile = tiles::Tile {
            id: format!("page-does-{index}"),
            look: tiles::Look::Chip,
            fallback: label.clone(),
            label,
            number: String::new(),
            since: None,
            chance: None,
            value: None,
            preview: plays.clone(),
            chain: plays,
            ambiguous: false,
            selected: first.is_some() && first == playing,
            follows: false,
            select: if let Some(script) = script_of(script.data, &step.action) {
                EncounterAction::Script(script)
            } else if let Some(first) = first {
                EncounterAction::Attack(first)
            } else if let Some(group) = view.group_of(step) {
                EncounterAction::Page(group)
            } else {
                EncounterAction::FocusAct(None)
            },
            name: None,
            scale,
        };
        Some(self.act_tile(script.title, script.data, tile, cx))
    }

    /// Steps that only remember something, as one line that opens.
    fn page_fold(
        &self,
        view: &PageView<'_>,
        base: Stateful<Div>,
        (fold, scale): (&Fold, f32),
        cx: &Context<Self>,
    ) -> AnyElement {
        let text = fold.text.clone();
        let at = (
            self.inspector.source_key(view.tree.script),
            view.page,
            fold.blocks[0],
        );
        base.flex()
            .items_center()
            .gap(px(4. * scale))
            .rounded(px(6. * scale))
            .px(px(4. * scale))
            .text_color(MUTED.rgb())
            .cursor_pointer()
            .hover(|s| s.bg(HOVER.rgb()).text_color(TEXT.rgb()))
            .child(
                icon(match fold.open {
                    true => "expand",
                    false => "chevron",
                })
                .size(px(14. * scale)),
            )
            .child(format!("{} steps", fold.steps))
            .when(!fold.open, |d| {
                d.tooltip(move |window, cx| crate::app::widgets::tip(text.clone(), window, cx))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, _, cx| {
                let decisions = &mut this.inspector.decisions;
                if !decisions.open.remove(&at) {
                    decisions.open.insert(at.clone());
                }
                decisions.layouts.clear();
                cx.notify();
            }))
            .into_any_element()
    }

    fn page_node(
        &self,
        view: &PageView<'_>,
        (index, node): (usize, &Node),
        (layout, key): (&Rc<Layout>, &str),
        scale: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (x, y, w, h) = node.rect;
        let base = div()
            .absolute()
            .left(px(x * scale))
            .top(px(y * scale))
            .w(px(w * scale))
            .h(px(h * scale))
            .text_size(px(12. * scale))
            .line_height(px(17. * scale));
        // Beside the Lua, a click shows its lines.
        let page = view.page;
        let link = (self.inspector.look == Look::Lua).then(|| {
            let source = self.inspector.source_key(view.tree.script);
            let at = (page, node.block);
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.link_block(source.clone(), at, Half::Lua, cx);
            })
        });
        let raw_menu = |raw: &str| {
            let scope = view.tree.scope.clone();
            self.symbol_menu(scope, raw.to_owned(), cx)
        };
        match &node.kind {
            Kind::Act { .. } | Kind::Does(_) => base
                .id(SharedString::from(format!("page-chip-{index}")))
                // The tile keeps its clicks to itself.
                .when_some(link, |d, link| {
                    d.capture_any_mouse_down(move |e, window, cx| {
                        if e.button == MouseButton::Left {
                            link(&ClickEvent::default(), window, cx);
                        }
                    })
                })
                .children(self.page_tile(view, (index, node), scale, cx))
                .into_any_element(),
            Kind::Ask { text, raw, word } => {
                let data = view.tree.script.data.clone();
                let question = (view.tree.script.index, page, node.block);
                let chart = view.chart.clone();
                base.id(SharedString::from(format!("page-ask-{index}")))
                    .when_some(link, |d, link| d.cursor_pointer().on_click(link))
                    .flex()
                    .items_center()
                    .gap(px(6. * scale))
                    .rounded(px(8. * scale))
                    .bg(CHECK.rgb())
                    .px(px(10. * scale))
                    .text_size(px(13. * scale))
                    .line_height(px(tree::LINE_HEIGHT * scale))
                    .children(
                        word.map(|word| div().flex_shrink_0().text_color(MUTED.rgb()).child(word)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .font_weight(FontWeight::MEDIUM)
                            .child(text.clone()),
                    )
                    .tooltip(move |window, cx| {
                        crate::app::widgets::tip(as_written(&data, &chart, question), window, cx)
                    })
                    .context_menu(raw_menu(raw))
                    .into_any_element()
            }
            Kind::Answer(answer) => base
                .line_height(px(13. * scale))
                .text_size(px(11. * scale))
                .text_color(rgb(yes_or_no(*answer)))
                .child(if *answer { "yes" } else { "no" })
                .into_any_element(),
            Kind::Else => base
                .text_size(px(13. * scale))
                .text_color(MUTED.rgb())
                .child("else")
                .into_any_element(),
            Kind::Note { text, raw } => base
                .id(SharedString::from(format!("page-note-{index}")))
                .text_color(MUTED.rgb())
                .child(div().truncate().child(text.clone()))
                .context_menu(raw_menu(raw))
                .into_any_element(),
            Kind::Fold(fold) => {
                let base = base.id(SharedString::from(format!("page-fold-{index}")));
                self.page_fold(view, base, (fold, scale), cx)
            }
            Kind::State(state) => base
                .id(SharedString::from(format!("page-state-{index}")))
                .text_size(px(15. * scale))
                .line_height(px(node.rect.3 * scale))
                .font_weight(FontWeight::SEMIBOLD)
                .child(self.named_text(&view.tree.scope, &format!("State {state}")))
                .context_menu(raw_menu(&format!("State {state}")))
                .into_any_element(),
            Kind::Go { state, back } => {
                let mut nodes = layout.nodes.iter();
                let to = nodes.find(|to| matches!(to.kind, Kind::State(s) if s == *state));
                let to = to.map(|to| to.rect);
                let key = key.to_owned();
                let name = self.named_text(&view.tree.scope, &format!("State {state}"));
                let words = match back {
                    true => format!("↑ Back to {name}"),
                    false => format!("→ {name}"),
                };
                base.id(SharedString::from(format!("page-go-{index}")))
                    .flex()
                    .items_center()
                    .text_color(MUTED.rgb())
                    .cursor_pointer()
                    .hover(|s| s.text_color(TEXT.rgb()))
                    .child(div().truncate().child(words))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some((x, y, w, _)) = to {
                            // Higher than any pane, so that it is put at the top.
                            this.graph_reveal(&key, (x, y, w, 1e6));
                            cx.notify();
                        }
                    }))
                    .context_menu(raw_menu(&format!("State {state}")))
                    .into_any_element()
            }
            Kind::End => base
                .rounded(px(2. * scale))
                .bg(BORDER_STRONG.rgb())
                .into_any_element(),
        }
    }

    fn page_chart(
        &mut self,
        view: &PageView<'_>,
        style: Style,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let script = view.tree.script;
        // A graph whose key starts with "tree/" is as wide as its pane.
        let kind = match style {
            Style::Blocks => "blocks",
            Style::List => "tree/list",
        };
        let key = format!(
            "{kind}/{}/{}/{:?}",
            self.inspector.source_key(script),
            view.page,
            window.window_handle().window_id()
        );
        let width = match style {
            Style::Blocks => 0.,
            Style::List => (self.graph_width(&key) - 24.).max(420.).round(),
        };
        let layout = self.page_layout(view, style, width);
        let linked = (self.linked_block(script, Half::Chart))
            .filter(|((page, _), _)| *page == view.page && self.inspector.look == Look::Lua);
        let lit = |node: &&Node| {
            let has_code = !matches!(
                node.kind,
                Kind::Answer(_) | Kind::Else | Kind::End | Kind::State(_) | Kind::Go { .. }
            );
            let page = &view.chart.pages[view.page];
            let state = |block| page.blocks.get(&block).map(|block| block.start);
            let holds = |block| match &node.kind {
                Kind::Fold(fold) => !fold.open && fold.blocks.contains(&block),
                // The code only says which state it is from.
                _ if page.has_states() => state(block) == state(node.block),
                _ => block == node.block,
            };
            has_code && linked.is_some_and(|((_, block), _)| holds(block))
        };
        if let Some((_, true)) = linked
            && let Some(node) = layout.nodes.iter().find(lit)
        {
            self.graph_reveal(&key, node.rect);
        }
        let camera = self.graph_camera(key.clone(), layout.size, cx);
        let scale = camera.scale;
        let [w, h] = layout.size.map(|side| px(side * scale));
        let nodes = (layout.nodes.iter().enumerate())
            .filter(|(_, node)| self.graph_visible(&camera, node.rect))
            .map(|node| self.page_node(view, node, (&layout, &key), scale, cx))
            .collect::<Vec<_>>();
        let content = div()
            .relative()
            .w(w)
            .h(h)
            .child(lines(layout.clone(), scale))
            .children(layout.nodes.iter().filter(lit).map(|node| {
                // A little bigger than the node that is drawn over it.
                let (x, y, w, h) = node.rect;
                div()
                    .absolute()
                    .left(px(x * scale - 3.))
                    .top(px(y * scale - 3.))
                    .w(px(w * scale + 6.))
                    .h(px(h * scale + 6.))
                    .rounded(px(10. * scale))
                    .bg(rgba((ACCENT.get() << 8) | 0x60))
            }))
            .children(nodes)
            .into_any_element();
        self.graph_surface(camera, layout.size, content, cx)
    }

    /// The pages of the script: what it does by itself, how it reacts, and the
    /// selected act.
    fn page_tabs(&self, view: &PageView<'_>, cx: &Context<Self>) -> Div {
        let script = view.tree.script;
        let title = script.title;
        let chart = view.chart;
        let act = view.tree.focus.and_then(|act| {
            let page = chart.acts.get(&act)?.page?;
            Some((page, format!("Act {act}")))
        });
        let states = script.is_state_machine();
        let is_code = self.inspector.look == Look::Lua;
        let whole = is_code && self.inspector.encounters[title].ai.whole;
        let name = |index: usize| {
            let function = &chart.pages[index].function;
            match states {
                true => self.state_group(script, index, function),
                false => function.clone(),
            }
        };
        let mut tabs: Vec<(usize, String)> = Vec::new();
        let choosing = if states { choosing(chart) } else { Vec::new() };
        if states {
            tabs.extend(choosing.iter().map(|(page, _)| (*page, name(*page))));
        } else {
            tabs.extend(chart.neutral.map(|page| (page, "Activate".to_owned())));
            tabs.extend(chart.interrupt.map(|page| (page, "Interrupt".to_owned())));
            tabs.extend(act);
        }
        if !tabs.iter().any(|(page, _)| *page == view.page) {
            tabs.push((view.page, name(view.page)));
        }
        let all = (0..chart.pages.len())
            .filter(|index| states || script.get().functions[*index].depth > 0)
            .map(|index| {
                let action = EncounterAction::Page(index).of(title);
                Choice::new(name(index), Action::Inspector(action))
                    .checked(!whole && index == view.page)
            });
        let button = Button::new("page-all").label(match states {
            true => "State groups",
            false => "Functions",
        });
        row()
            .flex_shrink_0()
            .flex_wrap()
            .gap_1()
            .px_2()
            .py_1()
            .children(tabs.into_iter().map(|(page, text)| {
                let action = EncounterAction::Page(page).of(title);
                let attacks = choosing.iter().find(|(chooses, _)| *chooses == page);
                self.chip(
                    format!("page-tab-{page}"),
                    text,
                    action,
                    !whole && page == view.page,
                    cx,
                )
                .when_some(attacks, |chip, (_, attacks)| {
                    chip.tooltip(match attacks {
                        1 => "1 attack".to_owned(),
                        attacks => format!("{attacks} attacks"),
                    })
                })
            }))
            .child(Self::choose_with(
                button.small().ghost(),
                Anchor::TopLeft,
                all.collect(),
                cx,
            ))
            .when(is_code, |tabs| {
                let action = EncounterAction::WholeScript.of(title);
                tabs.child(self.chip("page-whole", "Whole script", action, whole, cx))
            })
            .when(whole, |tabs| tabs.child(self.script_tools(script, cx)))
    }

    /// The script in the order it is written, in the look that is chosen.
    pub(super) fn decisions_view(
        &mut self,
        context: FeatureContext,
        script: ScriptRef<'_>,
        look: Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        let Some((tree, key)) = self.fight_tree(context, script, cx) else {
            return column()
                .p_4()
                .child(muted("Reading the fight…"))
                .into_any_element();
        };
        let chart = self.chart_of(script);
        let focus = self.focused_act(script.title, &tree);
        let ai = &self.inspector.encounters[script.title].ai;
        let page = (ai.function)
            .unwrap_or_else(|| first_page(&chart))
            .min(chart.pages.len().saturating_sub(1));
        if chart.pages.is_empty() {
            return column()
                .p_4()
                .child(muted("No functions"))
                .into_any_element();
        }
        let tree = TreeView::new(script, &tree, key, focus, self.inspector.pictures);
        let view = PageView {
            tree: &tree,
            chart: &chart,
            page,
        };
        let style = match look {
            Look::List => Style::List,
            _ => Style::Blocks,
        };
        if look == Look::Lua && self.inspector.encounters[script.title].ai.whole {
            let text = self.lua_view(script, None, cx);
            return column()
                .size_full()
                .child(self.page_tabs(&view, cx))
                .child(div().flex_1().min_h_0().child(text))
                .into_any_element();
        }
        let drawn = self.page_chart(&view, style, window, cx);
        let source = (look == Look::Lua).then(|| self.lua_view(script, Some(page), cx));
        column()
            .size_full()
            .child(self.page_tabs(&view, cx))
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .children(source.map(|source| {
                        div()
                            .w(relative(0.45))
                            .h_full()
                            .flex_shrink_0()
                            .border_r_1()
                            .border_color(DIVIDER.rgb())
                            .child(source)
                    }))
                    .child(div().flex_1().min_w_0().h_full().child(drawn)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{capitals, choosing, with_attacks};
    use veyveytool_inspector::fight::chart::{Action, Block, Chart, Exit, Id, Page, Step};

    #[test]
    fn groups_with_the_most_attacks_come_first() {
        let page = |index: usize, attacks: &[u32]| {
            let step = |attack: &u32| Step {
                text: String::new(),
                action: Action::Goal {
                    goal: "StateGroup_2147483620".into(),
                    animation: Some(*attack),
                    args: Vec::new(),
                },
            };
            let block = Block {
                id: Id {
                    page: index,
                    block: 0,
                },
                start: 0,
                end: 1,
                steps: attacks.iter().map(step).collect(),
                exit: Exit::Return,
            };
            Page {
                function: format!("StateGroup_{index}"),
                line: 0,
                entry: 0,
                blocks: [(0, block)].into(),
            }
        };
        let chart = Chart {
            pages: vec![
                page(0, &[]),
                page(1, &[10, 10, 10]),
                page(2, &[10, 11]),
                page(3, &[12]),
            ],
            ..Chart::default()
        };
        assert_eq!(choosing(&chart), [(2, 2), (1, 1), (3, 1)]);
    }

    #[test]
    fn effects_say_which_attacks_start_them() {
        let starts = [
            (16200, vec![3024]),
            (5025, vec![3000, 3001, 3003]),
            (9, vec![]),
        ]
        .into();
        let text = |text| capitals(&with_attacks(text, &starts));
        assert_eq!(
            text("No special effect 16200\nOR\nspecial effect 5025"),
            "No special effect 16200 (3024)\nOR\nSpecial effect 5025 (3000, 3001 +1)"
        );
        assert_eq!(text("special effect 9"), "Special effect 9");
        assert_eq!(
            text("Player special effect 16200 OR special effect 16200"),
            "Player special effect 16200 OR special effect 16200 (3024)"
        );
        assert_eq!(text("special effect 8 starts"), "Special effect 8 starts");
        assert_eq!(text("Max distance: 5"), "Max distance: 5");
    }
}
