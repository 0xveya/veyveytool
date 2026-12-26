//! What stands below the title of each page. A page that is leaving is drawn
//! too while it fades, so everything here takes the page to draw.
use super::page::{Job, Page};
use super::{MUTED, SetupWindow, offers, widgets};
use gpui_kit::prelude::*;
use gpui_kit::*;

type Handler = fn(&mut SetupWindow, &mut Window, &mut Context<SetupWindow>);

/// A button of a page: its label, its tooltip and what it does.
struct Action {
    label: &'static str,
    tip: Option<SharedString>,
    run: Handler,
}

impl Action {
    fn new(label: &'static str, run: Handler) -> Self {
        let tip = None;
        Self { label, tip, run }
    }

    fn tip(self, tip: impl Into<SharedString>) -> Self {
        let tip = Some(tip.into());
        Self { tip, ..self }
    }
}

const INSTALL: Handler = |this, window, cx| match this.setup.occupied() {
    Some(file) if !this.choices.replace => {
        let file = file.display().to_string().into();
        this.show(Page::ConfirmReplace { file }, window, cx);
    }
    _ => this.start(Job::Install, window, cx),
};
const REPLACE: Handler = |this, window, cx| {
    this.choices.replace = true;
    this.start(Job::Install, window, cx);
};
const SEARCH: Handler = |this, window, cx| this.start(Job::Search, window, cx);
const IMPORT: Handler = |this, window, cx| this.start(Job::Import, window, cx);
const UNINSTALL: Handler = |this, window, cx| this.start(Job::Uninstall, window, cx);
const CLOSE: Handler = |_, _, cx| cx.quit();
const OPEN: Handler = |this, window, cx| this.start(Job::Open, window, cx);
const SKIP_IMPORT: Handler = |this, window, cx| {
    let page = this.installed(None);
    this.show(page, window, cx);
};

impl SetupWindow {
    /// What the main button of a page does; none while it works.
    fn first(&self, page: &Page) -> Option<Action> {
        let folder = || self.setup.layout().folder().display().to_string();
        Some(match page {
            Page::Start { installed: false } => Action::new("Install", INSTALL).tip(folder()),
            Page::Start { installed: true } => Action::new("Update", INSTALL).tip(folder()),
            Page::ConfirmReplace { .. } => Action::new("Replace", REPLACE).tip(folder()),
            Page::ConfirmUninstall => {
                Action::new("Uninstall", UNINSTALL).tip("Settings and saves stay")
            }
            Page::Working { .. } => return None,
            Page::Offers { choices, .. } if choices.iter().any(|choice| choice.row.is_ticked) => {
                Action::new("Import", Self::import_ticked)
            }
            Page::Offers { .. } => Action::new("Continue", SKIP_IMPORT),
            Page::Installed { .. } => Action::new("Open veyveytool", OPEN),
            Page::Uninstalled => Action::new("Close", CLOSE),
            Page::Failed { job, .. } => {
                let again = match job {
                    Job::Install => INSTALL,
                    Job::Search => SEARCH,
                    Job::Import => IMPORT,
                    Job::Open => OPEN,
                    Job::Uninstall => UNINSTALL,
                };
                Action::new("Try again", again)
            }
        })
    }

    /// The quiet buttons below it.
    fn others(page: &Page) -> Vec<Action> {
        let others = match page {
            Page::Start { installed: true } => Action::new("Uninstall", |this, window, cx| {
                this.show(Page::ConfirmUninstall, window, cx);
            }),
            Page::ConfirmReplace { .. } => Action::new("Cancel", |this, window, cx| {
                this.show(Page::Start { installed: false }, window, cx);
            }),
            Page::ConfirmUninstall => Action::new("Cancel", |this, window, cx| {
                this.show(Page::Start { installed: true }, window, cx);
            }),
            Page::Offers { choices, .. } if choices.is_empty() => return Vec::new(),
            Page::Offers { .. }
            | Page::Failed {
                job: Job::Search | Job::Import,
                ..
            } => Action::new("Skip", SKIP_IMPORT).tip("Later under Settings → General"),
            Page::Installed { imported: None, .. } => {
                return vec![Action::new("Import…", SEARCH), Action::new("Close", CLOSE)];
            }
            Page::Installed { .. } | Page::Failed { .. } => Action::new("Close", CLOSE),
            Page::Start { .. } | Page::Working { .. } | Page::Uninstalled => return Vec::new(),
        };
        vec![others]
    }

    /// The main button of a page, or the progress bar while it works.
    pub fn main_part(&self, page: &Page, current: bool, cx: &Context<Self>) -> AnyElement {
        let Some(Action { label, tip, run }) = self.first(page) else {
            return widgets::progress_bar(self.filled.at).into_any_element();
        };
        widgets::main_button(label, current.then_some(&self.main_button), tip)
            .on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
            .into_any_element()
    }

    pub fn quiet_part(page: &Page, cx: &Context<Self>) -> Option<AnyElement> {
        let buttons: Vec<_> = (Self::others(page).into_iter())
            .map(|Action { label, tip, run }| {
                widgets::quiet_button(label, tip)
                    .on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
            })
            .collect();
        let row = div().flex().gap(px(6.));
        (!buttons.is_empty()).then(|| row.children(buttons).into_any_element())
    }

    /// What stands between the title and the buttons.
    pub fn details(&self, page: &Page, cx: &Context<Self>) -> Option<AnyElement> {
        let line = |text: SharedString| {
            div()
                .id("line")
                .w_full()
                .max_h_full()
                .overflow_y_scroll()
                .text_size(px(13.))
                .text_color(MUTED.rgb())
                .text_center()
                .child(text)
                .into_any_element()
        };
        match page {
            Page::Start { installed: false } if self.setup.layout().desktop_shortcut.is_some() => {
                Some(
                    widgets::checkbox(
                        "desktop-shortcut",
                        "Desktop shortcut".into(),
                        None,
                        self.choices.desktop_shortcut,
                        cx.listener(|this, checked: &bool, _, cx| {
                            this.choices.desktop_shortcut = *checked;
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
                )
            }
            Page::Working { .. } => page.amount(self.filled.at).map(|text| line(text.into())),
            Page::Offers { choices, problem } => {
                let this = cx.weak_entity();
                let rows = choices.iter().enumerate().map(|(index, choice)| {
                    let this = this.clone();
                    let change = move |change, _: &mut Window, cx: &mut App| {
                        let _ = this.update(cx, |this, cx| {
                            if let Page::Offers { choices, .. } = &mut this.page {
                                choices[index].row.change(change);
                                cx.notify();
                            }
                        });
                    };
                    offers::row(index, &choice.row, change, cx)
                });
                let choose = {
                    let this = this.clone();
                    move |is_folder, window: &mut Window, cx: &mut App| {
                        let _ = this.update(cx, |this, cx| this.choose(is_folder, window, cx));
                    }
                };
                let rows = rows.chain([offers::choose(problem.clone(), choose)]);
                Some(widgets::scrolling(&self.scroll, self.scrollbar(cx), rows).into_any_element())
            }
            Page::Installed { imported, .. } => imported.clone().map(line),
            Page::Failed { message: text, .. } | Page::ConfirmReplace { file: text } => {
                Some(line(text.clone()))
            }
            Page::Start { .. } | Page::ConfirmUninstall | Page::Uninstalled => None,
        }
    }
}
