//! The setup window: one [`Page`] at a time below a mascot that acts it out.
mod confetti;
mod mascot;
mod widgets;

use anyhow::{Context as _, Result};
use gpui_kit::prelude::*;
use gpui_kit::{self as gpui, *};
use mascot::{Mood, Pose};
use std::cell::RefCell;
use std::ops::ControlFlow;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use veyveytool_installer::{Choices, Setup, Step};

// The app's colors.
const BG: u32 = 0x09090b;
const SURFACE: u32 = 0x1d1c22;
const HOVER: u32 = 0x1a191e;
const BORDER_STRONG: u32 = 0x45434d;
const TEXT: u32 = 0xf4f1f5;
const MUTED: u32 = 0xb7b3c0;
const ACCENT: u32 = 0xf69ac0;

const SIZE: (f32, f32) = (440., 540.);
/// How long the parts of a page take to appear.
const ENTER: Duration = Duration::from_millis(420);
const FILL: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq)]
enum Job {
    Install,
    Uninstall,
}

/// A step of setup. What comes between choosing and installing, or after it,
/// gets its own variant.
enum Page {
    Start { installed: bool },
    ConfirmUninstall,
    Working { job: Job, step: Option<Step> },
    Installed { version: String },
    Uninstalled,
    Failed { job: Job, message: SharedString },
}

impl Page {
    fn mood(&self) -> Mood {
        match self {
            Self::Start { .. } => Mood::Idle,
            Self::ConfirmUninstall => Mood::Worried,
            Self::Working { .. } => Mood::Hopping,
            Self::Installed { .. } => Mood::Cheering,
            Self::Uninstalled => Mood::Asleep,
            Self::Failed { .. } => Mood::Dizzy,
        }
    }
}

struct SetupWindow {
    setup: Arc<Setup>,
    choices: Choices,
    page: Page,
    /// Counts pages, so each one plays its entrance.
    turn: usize,
    page_since: Instant,
    opened: Instant,
    /// The mascot when the page changed, and in the last frame.
    pose_before: Pose,
    pose: Pose,
    /// Filled share of the progress bar, following the real one smoothly.
    filled: f32,
    last_frame: Instant,
    icon: Arc<Image>,
    main_button: FocusHandle,
    cancel: Arc<AtomicBool>,
}

/// Opens the window and returns when it is closed.
pub fn run(setup: Arc<Setup>, choices: Choices, uninstall: bool) -> Result<()> {
    let failure = Rc::new(RefCell::new(None));
    let report = failure.clone();
    gpui::application().run(move |cx| {
        gpui::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let opened = gpui::open_window(options(cx), cx, move |window, cx| {
            cx.new(|cx| SetupWindow::new(setup, choices, uninstall, window, cx))
        });
        match opened {
            Ok(_) => cx.activate(true),
            Err(error) => {
                *report.borrow_mut() = Some(error);
                cx.quit();
            }
        }
    });
    let failure = failure.borrow_mut().take();
    failure.map_or(Ok(()), |error| Err(error).context("Can't open the window"))
}

fn options(cx: &App) -> WindowOptions {
    let size = size(px(SIZE.0), px(SIZE.1));
    WindowOptions {
        app_id: Some("veyveytool-setup".into()),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size, cx))),
        window_min_size: Some(size),
        is_resizable: false,
        titlebar: Some(TitlebarOptions {
            title: Some("veyveytool setup".into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

impl SetupWindow {
    fn new(
        setup: Arc<Setup>,
        choices: Choices,
        uninstall: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let installed = setup.is_installed();
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |this, _| this.close_requested())
                .unwrap_or(true)
        });
        let main_button = cx.focus_handle();
        window.focus(&main_button, cx);
        let now = Instant::now();
        Self {
            setup,
            choices,
            page: if uninstall && installed {
                Page::ConfirmUninstall
            } else {
                Page::Start { installed }
            },
            turn: 0,
            page_since: now,
            opened: now,
            pose_before: Pose::default(),
            pose: Pose::default(),
            filled: 0.,
            last_frame: now,
            icon: Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!("../../../assets/app-icon-256.png").to_vec(),
            )),
            main_button,
            cancel: Arc::default(),
        }
    }

    /// Whether the window may close now. While working it first cancels, and
    /// the end of the work closes it.
    fn close_requested(&mut self) -> bool {
        self.cancel.store(true, Ordering::Relaxed);
        !matches!(self.page, Page::Working { .. })
    }

    fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        self.turn += 1;
        self.page_since = Instant::now();
        self.pose_before = self.pose;
        window.focus(&self.main_button, cx);
        cx.notify();
    }

    fn start(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        self.filled = 0.;
        self.cancel = Arc::default();
        self.show(Page::Working { job, step: None }, window, cx);

        let (sender, steps) = async_channel::unbounded();
        let (setup, choices, cancel) = (self.setup.clone(), self.choices, self.cancel.clone());
        let work = cx.background_executor().spawn(async move {
            match job {
                Job::Install => setup.install(choices, &mut |step| {
                    let _ = sender.send_blocking(step);
                    if cancel.load(Ordering::Relaxed) {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                }),
                Job::Uninstall => setup.uninstall().map(|()| String::new()),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(latest) = steps.recv().await {
                this.update(cx, |this, cx| {
                    if let Page::Working { step, .. } = &mut this.page {
                        *step = Some(latest);
                        cx.notify();
                    }
                })?;
            }
            let result = work.await;
            if job == Job::Install && result.is_ok() {
                // Lets the bar fill up before it turns into a button.
                cx.background_executor().timer(FILL).await;
            }
            this.update_in(cx, |this, window, cx| {
                this.finished(job, result, window, cx);
            })
        })
        .detach_and_log_err(cx);
    }

    fn finished(
        &mut self,
        job: Job,
        result: Result<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.cancel.load(Ordering::Relaxed) {
            cx.quit();
            return;
        }
        let page = match (result, job) {
            (Ok(version), Job::Install) => Page::Installed { version },
            (Ok(_), Job::Uninstall) => Page::Uninstalled,
            (Err(error), job) => Page::Failed {
                job,
                message: format!("{error:#}").into(),
            },
        };
        self.show(page, window, cx);
    }

    fn open_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.setup.open() {
            Ok(()) => cx.quit(),
            Err(error) => {
                let message = format!("{error:#}").into();
                let job = Job::Install;
                self.show(Page::Failed { job, message }, window, cx);
            }
        }
    }

    /// Moves the mascot and the progress bar on to this frame.
    fn advance(&mut self, window: &Window, cx: &App) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        let target = self.progress();
        if cx.reduce_motion() {
            self.filled = target;
            self.pose = self.page.mood().rest();
            return;
        }
        self.filled += (target - self.filled) * (1. - (-elapsed * 9.).exp());
        self.pose = self.page.mood().pose(
            self.page_since.elapsed().as_secs_f32(),
            self.opened.elapsed().as_secs_f32(),
            self.pose_before,
        );
        window.request_animation_frame();
    }

    /// How much of the work is done, from 0 to 1.
    fn progress(&self) -> f32 {
        /// What the download takes of the bar.
        const DOWNLOAD: f64 = 0.95;
        match &self.page {
            Page::Working {
                step: Some(Step::Downloading { bytes, total, .. }),
                ..
            } if *total > 0 => (*bytes as f64 / *total as f64 * DOWNLOAD).min(DOWNLOAD) as f32,
            Page::Working {
                step: Some(Step::Installing { .. }),
                ..
            } => 1.,
            _ => 0.,
        }
    }

    fn title(&self) -> SharedString {
        match &self.page {
            Page::Start { .. } => "veyveytool".into(),
            Page::ConfirmUninstall => "Uninstall veyveytool?".into(),
            Page::Working { job, step } => match (job, step) {
                (Job::Uninstall, _) => "Uninstalling".into(),
                (_, None) => "Connecting".into(),
                (_, Some(Step::Downloading { version, .. })) => {
                    format!("Downloading {version}").into()
                }
                (_, Some(Step::Installing { version })) => format!("Installing {version}").into(),
            },
            Page::Installed { version } => format!("veyveytool {version} is ready").into(),
            Page::Uninstalled => "veyveytool is uninstalled".into(),
            Page::Failed { job, .. } => match job {
                Job::Install => "Couldn't install veyveytool".into(),
                Job::Uninstall => "Couldn't uninstall veyveytool".into(),
            },
        }
    }

    /// What stands between the title and the buttons.
    fn details(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let line = |text: SharedString| {
            div()
                .text_size(px(13.))
                .text_color(rgb(MUTED))
                .text_center()
                .child(text)
        };
        match &self.page {
            Page::Start { installed: false } if self.setup.layout().desktop_shortcut.is_some() => {
                Some(
                    widgets::checkbox(
                        "desktop-shortcut",
                        "Desktop shortcut",
                        self.choices.desktop_shortcut,
                        cx.listener(|this, checked: &bool, _, cx| {
                            this.choices.desktop_shortcut = *checked;
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
                )
            }
            Page::Working {
                step: Some(Step::Downloading { bytes, total, .. }),
                ..
            } if *total > 0 => Some(line(megabytes(*bytes, *total).into()).into_any_element()),
            Page::Failed { message, .. } => Some(
                line(message.clone())
                    .id("message")
                    .max_h(px(96.))
                    .overflow_y_scroll()
                    .into_any_element(),
            ),
            _ => None,
        }
    }

    fn buttons(&self, cx: &Context<Self>) -> Div {
        type Handler = fn(&mut SetupWindow, &mut Window, &mut Context<SetupWindow>);
        let install: Handler = |this, window, cx| this.start(Job::Install, window, cx);
        let uninstall: Handler = |this, window, cx| this.start(Job::Uninstall, window, cx);
        let close: Handler = |_, _, cx| cx.quit();
        let main = |label: &'static str, tip: Option<SharedString>, run: Handler| {
            widgets::main_button(label, &self.main_button, tip)
                .on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
                .into_any_element()
        };
        let quiet = |label: &'static str, tip: Option<SharedString>, run: Handler| {
            widgets::quiet_button(label, tip)
                .on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)))
                .into_any_element()
        };
        let folder = || Some(self.setup.layout().folder().display().to_string().into());
        let (first, second) = match &self.page {
            Page::Start { installed: false } => (main("Install", folder(), install), None),
            Page::Start { installed: true } => (
                main("Update", folder(), install),
                Some(quiet("Uninstall", None, |this, window, cx| {
                    this.show(Page::ConfirmUninstall, window, cx);
                })),
            ),
            Page::ConfirmUninstall => (
                main(
                    "Uninstall",
                    Some("Settings and saves stay".into()),
                    uninstall,
                ),
                Some(quiet("Cancel", None, |this, window, cx| {
                    this.show(Page::Start { installed: true }, window, cx);
                })),
            ),
            Page::Working { .. } => (widgets::progress_bar(self.filled).into_any_element(), None),
            Page::Installed { .. } => (
                main("Open veyveytool", None, |this, window, cx| {
                    this.open_app(window, cx);
                }),
                Some(quiet("Close", None, close)),
            ),
            Page::Uninstalled => (main("Close", None, close), None),
            Page::Failed { job, .. } => {
                let retry = match job {
                    Job::Install => install,
                    Job::Uninstall => uninstall,
                };
                (
                    main("Try again", None, retry),
                    Some(quiet("Close", None, close)),
                )
            }
        };
        // The button and the progress bar grow out of each other.
        let (from, to) = match self.page {
            Page::Working { .. } => (widgets::BUTTON_HEIGHT, widgets::BAR_HEIGHT),
            _ if self.turn == 0 => (widgets::BUTTON_HEIGHT, widgets::BUTTON_HEIGHT),
            _ => (widgets::BAR_HEIGHT, widgets::BUTTON_HEIGHT),
        };
        let slot = div()
            .h(px(widgets::BUTTON_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .child(
                div()
                    .w_full()
                    .rounded(px(12.))
                    .overflow_hidden()
                    .child(first)
                    .with_animation(
                        ("slot", self.turn),
                        Animation::new(ENTER).with_easing(ease_out_quint()),
                        move |slot, at| slot.h(px(from + (to - from) * at)),
                    ),
            );
        let below = div().h(px(36.)).w_full().flex().justify_center();
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(slot)
            .child(below.children(second.map(|button| self.enter("second", 2, button))))
    }

    /// Fades and slides a part of the page in, later the further down it is.
    fn enter(&self, id: &'static str, place: usize, part: impl IntoElement) -> impl IntoElement {
        let delay = 0.12 * place as f32;
        let ease = ease_out_quint();
        div().child(part).with_animation(
            (id, self.turn),
            Animation::new(ENTER + Duration::from_millis(90 * place as u64)),
            move |part, at| {
                let at = ease(((at - delay) / (1. - delay)).clamp(0., 1.));
                part.opacity(at).top(px(14. * (1. - at)))
            },
        )
    }
}

impl Render for SetupWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.advance(window, cx);
        let since = self.page_since.elapsed().as_secs_f32();
        let clock = self.opened.elapsed().as_secs_f32();
        let mood = self.page.mood();
        // The words change without the page while it works.
        let title = div()
            .text_size(px(22.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_center()
            .child(self.title());
        let details = self
            .details(cx)
            .map(|details| self.enter("details", 1, details).into_any_element());
        div()
            .id("setup")
            .tab_group()
            .relative()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(14.))
            .overflow_hidden()
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "tab" {
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                }
            }))
            .when(!cx.reduce_motion(), |page| {
                page.child(confetti::layer(mood, since, clock))
            })
            .child(mascot::stage(self.icon.clone(), self.pose, mood))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(SIZE.1 - mascot::STAGE_HEIGHT))
                    .px(px(40.))
                    .pb(px(22.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(self.enter("title", 0, title))
                    .child(
                        div()
                            .flex_1()
                            .w_full()
                            .pt(px(12.))
                            .flex()
                            .justify_center()
                            .children(details),
                    )
                    .child(self.buttons(cx)),
            )
    }
}

fn megabytes(bytes: u64, total: u64) -> String {
    let megabytes = |bytes: u64| bytes as f64 / 1e6;
    format!(
        "{:.1} of {:.1} MB",
        megabytes(bytes.min(total)),
        megabytes(total)
    )
}

#[cfg(test)]
mod tests {
    use super::megabytes;

    #[test]
    fn sizes_have_one_decimal() {
        assert_eq!(megabytes(0, 96_040_000), "0.0 of 96.0 MB");
        assert_eq!(megabytes(41_260_000, 96_040_000), "41.3 of 96.0 MB");
    }
}
