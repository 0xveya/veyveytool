//! How the pages look and move: like setup's, over the app.
use super::motion::ease;
use super::*;

/// Seconds the parts of a page take to go, and those of the next to come.
pub(super) const LEAVE: f32 = 0.16;
const ENTER: f32 = 0.5;

type Handler = fn(&mut Wizard, &mut Window, &mut Context<Wizard>);

const CLOSE: Handler = |this, window, cx| this.leave(None, window, cx);
const IMPORT: Handler = |this, _, cx| this.import(cx);
const FILE: Handler = |this, window, cx| this.choose(false, window, cx);
const FOLDER: Handler = |this, window, cx| this.choose(true, window, cx);
const OPEN: Handler = |this, window, cx| {
    let desktop = this.desktop.clone();
    this.leave(Some(Action::Go(Destination::Tab(this.opens))), window, cx);
    if this.opens == Tab::Settings {
        let page = Action::SettingsPage(super::views::SettingsPage::Hotkeys);
        let _ = desktop.update(cx, |desktop, cx| desktop.action(page, window, cx));
    }
};

/// Fades a part in while it slides up to its place.
fn enter(part: Div, at: f32) -> Div {
    let part = part.absolute().left_0().top(px(14. * (1. - at)));
    part.opacity(at)
}

/// Fades a part out while it slides on up.
fn leave(part: Div, at: f32) -> Div {
    let part = part.absolute().left_0().top(px(-10. * at * at));
    part.opacity(1. - at)
}

impl Wizard {
    /// What the main button of a page does; none while it works.
    fn first(&self, page: Page) -> Option<(&'static str, Handler)> {
        Some(match page {
            Page::Searching | Page::Working => return None,
            Page::Offers if self.is_any_ticked() => ("Import", IMPORT),
            Page::Offers => ("Close", CLOSE),
            Page::Nothing => ("Choose a file…", FILE),
            Page::Done if self.opens == Tab::Saves => ("Open Saves", OPEN),
            Page::Done if self.opens == Tab::Settings => ("Open Hotkeys", OPEN),
            Page::Done => ("Open Hits", OPEN),
            Page::Failed => ("Try again", IMPORT),
        })
    }

    /// The quiet buttons below it.
    fn others(&self, page: Page) -> Vec<(&'static str, Handler)> {
        match page {
            Page::Offers if self.is_any_ticked() => vec![("Not now", CLOSE)],
            Page::Searching | Page::Working | Page::Offers => Vec::new(),
            Page::Nothing => vec![("Choose a folder…", FOLDER), ("Close", CLOSE)],
            Page::Done | Page::Failed => vec![("Close", CLOSE)],
        }
    }

    /// How far a part has appeared, later the further down its `place` is.
    fn appeared(&self, place: usize, cx: &App) -> f32 {
        if cx.reduce_motion() {
            return 1.;
        }
        let delay = 0.1 + 0.06 * place as f32;
        ease(self.page_since.elapsed().as_secs_f32(), delay, ENTER)
    }

    /// How far what was there before is gone.
    fn left(&self) -> f32 {
        (self.page_since.elapsed().as_secs_f32() / LEAVE).min(1.)
    }

    /// The part of this page as it comes, over the one of the last as it goes.
    fn layers(
        &self,
        place: usize,
        part: impl Fn(Page) -> Option<AnyElement>,
        cx: &App,
    ) -> [Option<Stateful<Div>>; 2] {
        let row = |part| div().size_full().flex().justify_center().child(part);
        let old = self.leaving.and_then(&part);
        let new = part(self.page);
        [
            old.map(|old| leave(row(old), self.left()).id(("leaving", place))),
            new.map(|new| enter(row(new), self.appeared(place, cx)).id(("part", place))),
        ]
    }

    fn details(&self, page: Page, cx: &Context<Self>) -> Option<AnyElement> {
        let lines = |lines: &[String]| {
            div()
                .id("lines")
                .size_full()
                .overflow_y_scroll()
                .text_size(px(13.))
                .text_color(MUTED.rgb())
                .text_center()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(lines.iter().cloned())
                .into_any_element()
        };
        match page {
            Page::Nothing => self.problem.clone().map(|problem| lines(&[problem.into()])),
            Page::Searching | Page::Working => None,
            Page::Offers => {
                let this = cx.weak_entity();
                let rows = self.offers.iter().enumerate().map(|(index, offer)| {
                    let this = this.clone();
                    let change = move |change, _: &mut Window, cx: &mut App| {
                        let _ = this.update(cx, |this, cx| {
                            this.offers[index].row.change(change);
                            cx.notify();
                        });
                    };
                    offers::row(index, &offer.row, change, cx)
                });
                let choose = {
                    let this = this.clone();
                    move |is_folder, window: &mut Window, cx: &mut App| {
                        let _ = this.update(cx, |this, cx| this.choose(is_folder, window, cx));
                    }
                };
                let rows = rows.chain([offers::choose(self.problem.clone(), choose)]);
                Some(widgets::scrolling(&self.scroll, 1., rows).into_any_element())
            }
            Page::Done => Some(lines(&self.imported.messages)),
            Page::Failed => Some(lines(&self.imported.errors)),
        }
    }

    fn main_part(&self, page: Page, cx: &Context<Self>) -> AnyElement {
        let Some((label, run)) = self.first(page) else {
            return widgets::progress_bar(self.filled.at).into_any_element();
        };
        let focus = (page == self.page).then_some(&self.main_button);
        widgets::main_button(label, focus, None)
            .on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
            .into_any_element()
    }

    /// The button turns into the progress bar and back.
    fn slot(&self, cx: &Context<Self>) -> Div {
        let height = mix(widgets::BUTTON_HEIGHT, widgets::BAR_HEIGHT, self.thin.at);
        let layer = |id: &'static str, part, opacity: f32| {
            let layer = div().id(id).absolute().top_0().left_0().size_full();
            layer.opacity(opacity).child(part)
        };
        let old = self.leaving.map(|page| {
            let gone = if self.page.is_working() {
                self.left()
            } else {
                0.
            };
            layer("leaving-main", self.main_part(page, cx), 1. - gone)
        });
        let shown = match old.is_some() && !self.page.is_working() {
            true => self.left(),
            false => 1.,
        };
        let new = layer("main", self.main_part(self.page, cx), shown);
        let slot = div().relative().w_full().h(px(height));
        div()
            .flex_none()
            .h(px(widgets::BUTTON_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .child(match self.page.is_working() {
                true => slot.child(new).children(old),
                false => slot.children(old).child(new),
            })
    }

    fn page(&self, cx: &Context<Self>) -> Div {
        let title = |page: Page| {
            let title = div().w_full().text_center().child(page.title());
            Some(title.into_any_element())
        };
        let quiet = |page| {
            let buttons: Vec<_> = (self.others(page).into_iter())
                .map(|(label, run)| {
                    widgets::quiet_button(label, None)
                        .on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
                })
                .collect();
            let row = div().flex().gap(px(6.));
            (!buttons.is_empty()).then(|| row.children(buttons).into_any_element())
        };
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .top(px(mascot::STAGE_HEIGHT * self.stage.at))
            .px(px(40.))
            .pb(px(22.))
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w_full()
                    .h(px(32.))
                    .text_size(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .children(self.layers(0, title, cx).into_iter().flatten()),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .my(px(10.))
                    .children(
                        self.layers(1, |page| self.details(page, cx), cx)
                            .into_iter()
                            .flatten(),
                    ),
            )
            .child(self.slot(cx))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .mt(px(10.))
                    .h(px(36.))
                    .w_full()
                    .children(self.layers(2, quiet, cx).into_iter().flatten()),
            )
    }
}

impl Render for Wizard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.advance(window, cx);
        if std::mem::take(&mut self.refocus) {
            window.focus(&self.main_button, cx);
        }
        let stage = mascot::STAGE_HEIGHT * self.stage.at;
        let poke = div()
            .id("mascot")
            .absolute()
            .top(px(stage * 0.3))
            .left(px((SIZE.0 - stage * 0.5) / 2.))
            .size(px(stage * 0.5))
            .on_click(cx.listener(|this, _, _, _| this.mascot.poke()));
        let confetti = (!cx.reduce_motion()).then(|| {
            confetti::layer(
                self.page.mood(),
                (self.drift.at, self.stage.at),
                self.page_since.elapsed().as_secs_f32(),
                self.opened.elapsed().as_secs_f32(),
            )
        });
        let panel = div()
            .id("wizard")
            .tab_group()
            .relative()
            .flex_none()
            .w(px(SIZE.0))
            .h(px(SIZE.1))
            .rounded(px(16.))
            .overflow_hidden()
            .bg(BG.rgb())
            .shadow_lg()
            .text_size(px(14.))
            .text_color(TEXT.rgb())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(confetti)
            .child(self.mascot.stage(&self.icon, self.stage.at))
            .child(poke)
            .child(self.page(cx))
            // A button that is fading does nothing anymore.
            .when(self.leaving.is_some(), |panel| {
                panel.child(div().absolute().inset_0().occlude())
            });
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x000000aa))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.leave(None, window, cx)),
            )
            .child(panel)
    }
}
