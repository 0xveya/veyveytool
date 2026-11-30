use super::*;
use gpui::component::{
    IndexPath,
    select::{SearchableVec, Select, SelectEvent, SelectState},
};

#[derive(Clone, Copy, Debug)]
pub(super) enum Selection {
    Game,
    Category,
    Modifier,
    Affinity,
    Tool(usize),
    Covenant,
}
pub(super) struct SelectEntry {
    state: Entity<SelectState<SearchableVec<String>>>,
    choices: Vec<String>,
    selected: Option<usize>,
    _subscription: Subscription,
}
impl Desktop {
    pub(super) fn heading(&self, text: &str, size: f32) -> Div {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_2()
            .border_color(
                self.landing_color(self.context(), None)
                    .unwrap_or_else(|| rgba(0)),
            )
            .child(
                label(text.to_owned())
                    .text_size(px(size))
                    .font_weight(FontWeight::SEMIBOLD),
            )
    }
    pub(super) fn select(
        &mut self,
        target: (FeatureContext, Selection),
        choices: Vec<String>,
        selected: Option<usize>,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Picker {
        let (context, kind) = target;
        let key = format!(
            "{:?}-{:?}-{kind:?}-{:?}",
            context.game,
            context.section,
            window.window_handle().window_id()
        );
        let rebuild = self.selects.get(&key).is_none_or(|s| s.choices != choices);
        if rebuild {
            let state = cx.new(|cx| {
                SelectState::new(
                    SearchableVec::new(choices.clone()),
                    selected.map(IndexPath::new),
                    window,
                    cx,
                )
                .searchable(true)
            });
            let options = choices.clone();
            let subscription =
                cx.subscribe_in(&state, window, move |this, _, event, window, cx| {
                    let SelectEvent::Confirm(value) = event;
                    let index = value
                        .as_ref()
                        .and_then(|value| options.iter().position(|o| o == value));
                    match kind {
                        Selection::Game => {
                            if let Some(game) = index.and_then(|i| GAMES.get(i).copied()) {
                                this.action(Action::Go(Destination::Game(game)), window, cx);
                            }
                        }
                        Selection::Category => {
                            let f = this.workspace.ensure(context);
                            f.category = value.clone();
                            f.refilter();
                        }
                        Selection::Modifier => {
                            let f = this.workspace.ensure(context);
                            f.modifier = index;
                            f.affinity = None;
                        }
                        Selection::Affinity => this.workspace.ensure(context).affinity = index,
                        Selection::Tool(group) => {
                            if let Some(index) = index {
                                this.tools
                                    .insert(format!("{:?}-{group}", context.game), index);
                            }
                        }
                        Selection::Covenant => {
                            if let Some(index) = index {
                                this.action(Action::Covenant(index as u8), window, cx);
                            }
                        }
                    }
                    cx.notify();
                    cx.refresh_windows();
                });
            self.selects.insert(
                key.clone(),
                SelectEntry {
                    state,
                    choices,
                    selected,
                    _subscription: subscription,
                },
            );
        }
        let entry = self.selects.get_mut(&key).expect("select inserted");
        if entry.selected != selected {
            entry.state.update(cx, |s, cx| {
                s.set_selected_index(selected.map(IndexPath::new), window, cx)
            });
            entry.selected = selected;
        }
        Picker {
            select: Select::new(&entry.state)
                .placeholder(placeholder)
                .accessibility_label(placeholder)
                .small(),
            disabled: false,
            cleanable: false,
        }
    }
}

#[derive(gpui::IntoElement)]
pub(super) struct Picker {
    select: Select<SearchableVec<String>>,
    disabled: bool,
    cleanable: bool,
}
impl Picker {
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.cleanable = cleanable;
        self
    }
}
impl RenderOnce for Picker {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div().w_full().h(px(32.)).flex_shrink_0().child(
            self.select
                .disabled(self.disabled)
                .cleanable(self.cleanable),
        )
    }
}
