//! A script page as it is written: which questions it asks one after another,
//! and what each answer makes the enemy do.
mod layout;
use super::*;
use gpui::component::menu::ContextMenuExt as _;
use layout::{Kind, Layout, Node, Style, Words};
use std::collections::BTreeMap;
use std::rc::Rc;
use tree::TreeView;
use veyveytool_inspector::fight::Outcome;
use veyveytool_inspector::fight::chart::{self, Chart, Step};
use veyveytool_inspector::fight::outline;

/// How the fight is shown.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(in crate::app) enum Look {
    /// By where you are around it.
    #[default]
    Places,
    Blocks,
    List,
    /// The script beside its blocks.
    Lua,
}

impl Look {
    pub(super) const ALL: [(Self, &'static str); 4] = [
        (Self::Places, "Places"),
        (Self::Blocks, "Blocks"),
        (Self::List, "List"),
        (Self::Lua, "Lua"),
    ];
}

#[derive(Default)]
pub(super) struct State {
    charts: HashMap<String, Arc<Chart>>,
    layouts: HashMap<String, Rc<Layout>>,
}

impl State {
    pub(super) fn clear(&mut self) {
        self.charts.clear();
        self.layouts.clear();
    }
}

/// A page on screen.
struct PageView<'a> {
    tree: &'a TreeView<'a>,
    chart: &'a Chart,
    page: usize,
}

impl PageView<'_> {
    fn step(&self, block: usize, step: usize) -> Option<&Step> {
        let block = self.chart.pages[self.page].blocks.get(&block)?;
        block.steps.get(step)
    }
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

/// The script a goal goes on in, like the forms of Soul of Cinder:
/// `GOAL_LastBoss_Gwyn_Battle` is in `LastBoss_Gwyn_battle.lua`.
fn script_of(data: &EnemyData, action: &chart::Action) -> Option<usize> {
    let chart::Action::Goal { goal, .. } = action else {
        return None;
    };
    let goal = goal.strip_prefix("GOAL_").unwrap_or(goal);
    let mut scripts = data.scripts.iter();
    scripts.position(|script| is_file_of(&script.file, goal))
}

fn is_file_of(file: &str, goal: &str) -> bool {
    let name = file.strip_suffix(".lua");
    name.is_some_and(|name| name.eq_ignore_ascii_case(goal))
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
    pub(super) fn chart_of(&mut self, script: ScriptRef<'_>) -> Arc<Chart> {
        let key = self.inspector.source_key(script);
        let charts = &mut self.inspector.decisions.charts;
        if let Some(chart) = charts.get(&key) {
            return chart.clone();
        }
        let mut chart = Chart::from_lua(&script.get().functions);
        chart.tie_signals(&script.data.started_effects());
        let chart = Arc::new(chart);
        charts.insert(key, chart.clone());
        chart
    }

    /// What a step plays, and what it is called.
    fn step_does(&self, script: ScriptRef<'_>, step: &Step) -> (String, Vec<u64>) {
        let Some(does) = outline::does(&step.action) else {
            return Default::default();
        };
        let words = does.describe();
        let outcome = Outcome {
            chance: 1.,
            steps: vec![does],
        };
        (words, script.data.plays(&outcome))
    }

    /// A condition with the names its numbers were given, and the attacks that
    /// start the effects without a name.
    fn facts_text(&self, view: &PageView<'_>, text: &str) -> String {
        // Names stand for "special effect 12" as it is within a sentence.
        let text = text.replace("Special effect", "special effect");
        let named = self.named_text(&view.tree.scope, &text);
        capitals(&with_attacks(&named, &view.tree.tree.starts))
    }

    fn page_layout(&mut self, view: &PageView<'_>, style: Style, width: f32) -> Rc<Layout> {
        let script = view.tree.script;
        let key = format!(
            "{}/{}/{style:?}/{width}/{}",
            self.inspector.source_key(script),
            view.page,
            self.acts.changes
        );
        if let Some(layout) = self.inspector.decisions.layouts.get(&key) {
            return layout.clone();
        }
        let words = Words {
            act: &|act| {
                let name = self.act_words(script, view.tree.tree, &view.tree.key, act);
                (format!("A{act} {name}"), true)
            },
            does: &|step| {
                let (words, plays) = self.step_does(script, step);
                (words, !plays.is_empty())
            },
            text: &|text| self.facts_text(view, text),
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
        let (label, plays) = self.step_does(script, step);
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
            select: match (first, script_of(script.data, &step.action)) {
                (_, Some(script)) => EncounterAction::Script(script),
                (Some(first), None) => EncounterAction::Attack(first),
                (None, None) => EncounterAction::FocusAct(None),
            },
            name: None,
            scale,
        };
        Some(self.act_tile(script.title, script.data, tile, cx))
    }

    fn page_node(
        &self,
        view: &PageView<'_>,
        (index, node): (usize, &Node),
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
        let raw_menu = |raw: &str| {
            let scope = view.tree.scope.clone();
            self.symbol_menu(scope, raw.to_owned(), cx)
        };
        match &node.kind {
            Kind::Act { .. } | Kind::Does(_) => base
                .children(self.page_tile(view, (index, node), scale, cx))
                .into_any_element(),
            Kind::Ask { text, raw, word } => {
                let tooltip = self.lua_condition(view, node.block);
                base.id(SharedString::from(format!("page-ask-{index}")))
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
                        crate::app::widgets::tip(tooltip.clone(), window, cx)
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
            Kind::End => base
                .rounded(px(2. * scale))
                .bg(BORDER_STRONG.rgb())
                .into_any_element(),
        }
    }

    /// The question of a block as the script has it.
    fn lua_condition(&self, view: &PageView<'_>, block: usize) -> String {
        use veyveytool_inspector::fight::chart::Exit;
        let block = view.chart.pages[view.page].blocks.get(&block);
        match block.map(|block| &block.exit) {
            Some(Exit::Branch { tests, .. }) => {
                let tests = tests.iter().map(|(_, test)| test.as_str());
                tests.collect::<Vec<_>>().join("\n")
            }
            _ => String::new(),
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
        let camera = self.graph_camera(key, layout.size, cx);
        let scale = camera.scale;
        let [w, h] = layout.size.map(|side| px(side * scale));
        let nodes = (layout.nodes.iter().enumerate())
            .filter(|(_, node)| self.graph_visible(&camera, node.rect))
            .map(|node| self.page_node(view, node, scale, cx))
            .collect::<Vec<_>>();
        let content = div()
            .relative()
            .w(w)
            .h(h)
            .child(lines(layout.clone(), scale))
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
        let mut tabs: Vec<(usize, String)> = Vec::new();
        tabs.extend(chart.neutral.map(|page| (page, "Activate".to_owned())));
        tabs.extend(chart.interrupt.map(|page| (page, "Interrupt".to_owned())));
        tabs.extend(act);
        if !tabs.iter().any(|(page, _)| *page == view.page) {
            tabs.push((view.page, chart.pages[view.page].function.clone()));
        }
        let all = (chart.pages.iter().enumerate())
            .filter(|(index, _)| script.get().functions[*index].depth > 0)
            .map(|(index, page)| {
                let action = EncounterAction::Page(index).of(title);
                let name = page.function.clone();
                Choice::new(name, Action::Inspector(action)).checked(index == view.page)
            });
        let button = Button::new("page-all").label("Functions");
        row()
            .flex_shrink_0()
            .gap_1()
            .px_2()
            .py_1()
            .children(tabs.into_iter().map(|(page, text)| {
                let action = EncounterAction::Page(page).of(title);
                self.chip(
                    format!("page-tab-{page}"),
                    text,
                    action,
                    page == view.page,
                    cx,
                )
            }))
            .child(Self::choose_with(
                button.small().ghost(),
                Anchor::TopLeft,
                all.collect(),
                cx,
            ))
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
            .or(chart.neutral)
            .unwrap_or_default()
            .min(chart.pages.len().saturating_sub(1));
        if chart.pages.is_empty() {
            return column()
                .p_4()
                .child(muted("No functions"))
                .into_any_element();
        }
        let tree = TreeView::new(script, &tree, key, focus);
        let view = PageView {
            tree: &tree,
            chart: &chart,
            page,
        };
        let style = match look {
            Look::List => Style::List,
            _ => Style::Blocks,
        };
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
    use super::{capitals, with_attacks};

    #[test]
    fn a_goal_is_found_in_the_file_of_its_name() {
        assert!(super::is_file_of(
            "LastBoss_Gwyn_battle.lua",
            "LastBoss_Gwyn_Battle"
        ));
        assert!(!super::is_file_of(
            "528000_battle.lua",
            "LastBoss_Gwyn_Battle"
        ));
        assert!(!super::is_file_of("ai_c5300.esd", "ai_c5300"));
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
