//! The list of what can be brought along, in setup and in the app's own
//! import: what each of them brings, replaces and leaves behind.
use super::{MUTED, TEXT, widgets};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::time::Duration;

/// One of them, and what was chosen about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub title: SharedString,
    pub detail: SharedString,
    pub brings: Vec<SharedString>,
    /// What is set already in another way.
    pub replaces: Vec<SharedString>,
    pub left: Vec<SharedString>,
    pub is_ticked: bool,
    /// Whether what is set already may change.
    pub may_replace: bool,
    /// Whether all of it is listed.
    pub is_open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Tick(bool),
    MayReplace(bool),
    Open(bool),
}

impl Row {
    pub fn change(&mut self, change: Change) {
        match change {
            Change::Tick(is_ticked) => self.is_ticked = is_ticked,
            Change::MayReplace(may) => self.may_replace = may,
            Change::Open(is_open) => self.is_open = is_open,
        }
    }

    /// Under a heading each, if there is anything to list.
    fn lists(&self) -> impl Iterator<Item = (Option<&'static str>, &[SharedString])> {
        let lists = [
            (None, &*self.brings),
            (Some("Set already"), &*self.replaces),
            (Some("Stays behind"), &*self.left),
        ];
        lists.into_iter().filter(|(_, lines)| !lines.is_empty())
    }
}

/// `change` gets what is clicked in it.
pub fn row(
    index: usize,
    row: &Row,
    change: impl Fn(Change, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Div {
    let on = |to: fn(bool) -> Change| {
        let change = change.clone();
        move |is: &bool, window: &mut Window, cx: &mut App| change(to(*is), window, cx)
    };
    let tick = widgets::checkbox(
        ("offer", index),
        row.title.clone(),
        Some(row.detail.clone()),
        row.is_ticked,
        on(Change::Tick),
    );
    let has_more = row.lists().next().is_some();
    let more = has_more.then(|| {
        let (open, is_open) = (on(Change::Open), row.is_open);
        widgets::fold(("offer-more", index), row.title.clone(), is_open)
            .on_click(move |_, window, cx| open(&!is_open, window, cx))
    });
    let replace = (row.is_ticked && !row.replaces.is_empty()).then(|| {
        let label = format!("Replace {} already set", row.replaces.len());
        widgets::checkbox(
            ("offer-replace", index),
            label.into(),
            None,
            row.may_replace,
            on(Change::MayReplace),
        )
    });
    let lists = row.is_open.then(|| {
        let lists = row.lists().map(|(heading, lines)| {
            let heading = heading.map(|heading| div().text_color(TEXT.rgb()).child(heading));
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(heading)
                .children(lines.iter().cloned())
        });
        let lists = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pl(px(39.))
            .pr(px(10.))
            .pb(px(8.))
            .text_size(px(12.))
            .text_color(MUTED.rgb())
            .children(lists);
        if cx.reduce_motion() {
            return lists.into_any_element();
        }
        let appear = Animation::new(Duration::from_millis(180));
        lists
            .with_animation(("offer-lists", index), appear, |lists, at| {
                lists.opacity(at).mt(px(-6. * (1. - at)))
            })
            .into_any_element()
    });
    div()
        .flex_none()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .child(div().flex_1().min_w_0().child(tick))
                .children(more),
        )
        .children(replace.map(|replace| div().pl(px(29.)).child(replace)))
        .children(lists)
}

/// Below the list: what else to look at, and why the last of it was no use.
pub fn choose(
    problem: Option<SharedString>,
    choose: impl Fn(bool, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    let button = |label, is_folder| {
        let choose = choose.clone();
        widgets::quiet_button(label, None)
            .on_click(move |_, window, cx| choose(is_folder, window, cx))
    };
    let problem = problem.map(|problem| {
        let line = div().w_full().text_center().text_size(px(12.));
        line.text_color(rgb(0xff8a9a)).child(problem)
    });
    div()
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(4.))
        .pt(px(4.))
        .children(problem)
        .child(
            div()
                .flex()
                .gap(px(6.))
                .child(button("Choose a file…", false))
                .child(button("Choose a folder…", true)),
        )
}

/// How the system's dialog is asked for one.
pub fn dialog(is_folder: bool) -> PathPromptOptions {
    PathPromptOptions {
        files: !is_folder,
        directories: is_folder,
        multiple: false,
        prompt: Some("Import".into()),
    }
}
