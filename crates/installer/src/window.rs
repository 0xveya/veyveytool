//! The setup window: one [`Page`] at a time below a mascot that acts it out.
mod confetti;
mod mascot;
mod motion;
mod offers;
mod page;
mod parts;
mod widgets;
mod work;

use anyhow::{Context as _, Result};
use gpui_kit::prelude::*;
use gpui_kit::{self as gpui, *};
use mascot::Mascot;
use motion::{Spring, ease};
use page::{Job, Page};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use veyveytool_installer::{Choices, Setup, import::Chosen};

/// A color of the app, whose own setup page has them from the theme.
#[derive(Clone, Copy)]
struct Shade(u32);

impl Shade {
    fn get(self) -> u32 {
        self.0
    }

    fn rgb(self) -> Rgba {
        rgb(self.0)
    }
}

const BG: Shade = Shade(0x09090b);
const SURFACE: Shade = Shade(0x1d1c22);
const HOVER: Shade = Shade(0x1a191e);
const BORDER_STRONG: Shade = Shade(0x45434d);
const TEXT: Shade = Shade(0xf4f1f5);
const MUTED: Shade = Shade(0xb7b3c0);
const ACCENT: Shade = Shade(0xf69ac0);

const SIZE: (f32, f32) = (440., 540.);
/// Seconds the parts of a page take to go, and those of the next to come.
const LEAVE: f32 = 0.16;
const ENTER: f32 = 0.5;

fn mix(from: f32, to: f32, at: f32) -> f32 {
    from + (to - from) * at
}

/// The title and the one it replaced.
struct Title {
    text: SharedString,
    before: SharedString,
    since: Instant,
}

struct SetupWindow {
    setup: Arc<Setup>,
    choices: Choices,
    /// What the last installation installed.
    version: String,
    import: Chosen,
    page: Page,
    /// The page before, drawn while it fades.
    leaving: Option<Page>,
    page_since: Instant,
    title: Title,
    opened: Instant,
    last_frame: Instant,
    mascot: Mascot,
    /// Size of the mascot's stage.
    stage: Spring,
    /// Filled share of the progress bar.
    filled: Spring,
    /// From the button at 0 to the progress bar at 1.
    thin: Spring,
    /// How visible the drifting confetti is.
    drift: Spring,
    icon: Arc<RenderImage>,
    /// Where the list of offers is scrolled to.
    scroll: ScrollHandle,
    /// Where that was in the last frame, and since when.
    scrolled: (Point<Pixels>, Instant),
    main_button: FocusHandle,
    cancel: Arc<AtomicBool>,
}

/// Setup draws one PNG. Going through GPUI's image loader would also link
/// the decoders for animated images, SVG and the other formats the app opens.
fn icon() -> Arc<RenderImage> {
    use image::{DynamicImage, Frame, codecs::png::PngDecoder};
    let bytes = veyveytool_installer::icon_png();
    let decoder = PngDecoder::new(std::io::Cursor::new(bytes)).expect("embedded icon");
    let mut image = DynamicImage::from_decoder(decoder)
        .expect("embedded icon")
        .into_rgba8();
    // GPUI takes BGRA.
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new([Frame::new(image)]))
}

impl mascot::Picture for Arc<RenderImage> {
    fn picture(&self, radius: Pixels, grayscale: bool) -> impl Styled + IntoElement {
        let icon = self.clone();
        let image = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let _ = window.paint_image(bounds, bounds, radius.into(), icon, 0, grayscale);
            },
        );
        // A canvas doesn't apply opacity itself.
        div().child(image.size_full())
    }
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
        let page = if uninstall && installed {
            Page::ConfirmUninstall
        } else {
            Page::Start { installed }
        };
        Self {
            setup,
            choices,
            version: String::new(),
            import: Chosen::default(),
            leaving: None,
            page_since: now,
            title: Title {
                text: page.title(),
                before: SharedString::default(),
                since: now,
            },
            opened: now,
            last_frame: now,
            mascot: Mascot::new(page.mood()),
            stage: Spring::new(1., 11., 0.8),
            filled: Spring::new(0., 13., 1.),
            thin: Spring::new(0., 17., 0.75),
            drift: Spring::new(0., 3., 1.),
            icon: icon(),
            scroll: ScrollHandle::new(),
            scrolled: (Point::default(), now),
            main_button,
            cancel: Arc::default(),
            page,
        }
    }

    /// Whether the window may close now. An installation is cancelled first,
    /// and its end closes the window; the app imports on without setup.
    fn close_requested(&mut self) -> bool {
        self.cancel.store(true, Ordering::Relaxed);
        let importing = matches!(
            self.page,
            Page::Working {
                job: Job::Import,
                ..
            }
        );
        importing || !self.page.is_working()
    }

    fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.leaving = Some(std::mem::replace(&mut self.page, page));
        self.page_since = Instant::now();
        window.focus(&self.main_button, cx);
        cx.notify();
    }

    fn installed(&self, imported: Option<SharedString>) -> Page {
        let version = self.version.clone();
        Page::Installed { version, imported }
    }

    /// Moves everything on to this frame.
    fn advance(&mut self, window: &Window, cx: &App) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;
        // The title also changes while a page works.
        let text = self.page.title();
        if text != self.title.text {
            let before = std::mem::replace(&mut self.title.text, text);
            (self.title.before, self.title.since) = (before, now);
        }
        if self.scroll.offset() != self.scrolled.0 {
            self.scrolled = (self.scroll.offset(), now);
        }
        let mood = self.page.mood();
        let calm = matches!(self.page, Page::Uninstalled | Page::Failed { .. });
        let working = self.page.is_working();
        // The bar stays as it is while it turns back into a button.
        let done = if working {
            self.page.done()
        } else {
            self.filled.at
        };
        let springs = [
            (&mut self.stage, self.page.stage()),
            (&mut self.filled, done),
            (&mut self.thin, if working { 1. } else { 0. }),
            (&mut self.drift, if calm { 0. } else { 1. }),
        ];
        if cx.reduce_motion() {
            springs.into_iter().for_each(|(spring, to)| spring.rest(to));
            self.mascot.rest(mood);
            self.leaving = None;
            return;
        }
        for (spring, to) in springs {
            spring.follow(to, elapsed);
        }
        let width = f32::from(window.viewport_size().width).max(1.);
        let mouse = f32::from(window.mouse_position().x) / width * 2. - 1.;
        self.mascot.advance(mood, elapsed, mouse);
        if self.page_since.elapsed().as_secs_f32() > LEAVE {
            self.leaving = None;
        }
        window.request_animation_frame();
    }

    /// How visible the scrollbar is: from the start of the list and while it
    /// moves, then it fades.
    fn scrollbar(&self, cx: &App) -> f32 {
        if cx.reduce_motion() {
            return 1.;
        }
        let since = self.scrolled.1.max(self.page_since);
        1. - ease(since.elapsed().as_secs_f32(), 1.2, 0.5)
    }

    /// How far a part that came `since` has appeared, later the further down
    /// its `place` is.
    fn appeared(since: Instant, place: usize, cx: &App) -> f32 {
        if cx.reduce_motion() {
            return 1.;
        }
        let delay = 0.1 + 0.06 * place as f32;
        ease(since.elapsed().as_secs_f32(), delay, ENTER)
    }

    /// How far what was there before is gone.
    fn left(since: Instant, cx: &App) -> f32 {
        if cx.reduce_motion() {
            return 1.;
        }
        (since.elapsed().as_secs_f32() / LEAVE).min(1.)
    }

    fn title(&self, cx: &App) -> Div {
        let Title {
            text,
            before,
            since,
        } = &self.title;
        let line = |text: &SharedString| div().w_full().text_center().child(text.clone());
        let left = Self::left(*since, cx);
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(32.))
            .text_size(px(22.))
            .font_weight(FontWeight::SEMIBOLD)
            .when(left < 1., |title| title.child(leave(line(before), left)))
            .child(enter(line(text), Self::appeared(*since, 0, cx)))
    }

    /// Both layers fill the same place, the one that comes and the one that
    /// goes.
    fn details_layers(&self, cx: &Context<Self>) -> Div {
        let row = |details| div().size_full().flex().justify_center().child(details);
        let leaving = self.leaving.as_ref();
        let old = leaving.and_then(|page| self.details(page, cx));
        let new = self.details(&self.page, cx);
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .mt(px(10.))
            .mb(px(10.))
            .children(
                old.map(|old| {
                    leave(row(old), Self::left(self.page_since, cx)).id("leaving-details")
                }),
            )
            .children(
                new.map(|new| {
                    enter(row(new), Self::appeared(self.page_since, 1, cx)).id("details")
                }),
            )
    }

    /// The button turns into the progress bar and back: the slot changes its
    /// height while one shows through the other.
    fn slot(&self, cx: &Context<Self>) -> Div {
        let left = Self::left(self.page_since, cx);
        let layer = |part, opacity: f32| {
            let layer = div().absolute().top_0().left_0().size_full();
            layer.opacity(opacity).child(part)
        };
        let current = self.main_part(&self.page, true, cx);
        let old = (self.leaving.as_ref()).map(|page| {
            div()
                .id("leaving-main")
                .size_full()
                .child(self.main_part(page, false, cx))
        });
        let height = mix(widgets::BUTTON_HEIGHT, widgets::BAR_HEIGHT, self.thin.at);
        let slot = div().relative().w_full().h(px(height));
        let slot = match old {
            None => slot.child(layer(current, 1.)),
            Some(old) if self.page.is_working() => slot
                .child(layer(current, 1.))
                .child(layer(old.into_any_element(), 1. - left)),
            Some(old) => slot
                .child(layer(old.into_any_element(), 1.))
                .child(layer(current, left)),
        };
        div()
            .flex_none()
            .h(px(widgets::BUTTON_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .child(slot)
    }

    fn quiet_layers(&self, cx: &Context<Self>) -> Div {
        let row = |button| div().w_full().flex().justify_center().child(button);
        let leaving = self.leaving.as_ref();
        let old = leaving.and_then(|page| Self::quiet_part(page, cx));
        let new = Self::quiet_part(&self.page, cx);
        div()
            .relative()
            .flex_none()
            .mt(px(10.))
            .h(px(36.))
            .w_full()
            .children(
                old.map(|old| leave(row(old), Self::left(self.page_since, cx)).id("leaving-quiet")),
            )
            .children(
                new.map(|new| enter(row(new), Self::appeared(self.page_since, 2, cx)).id("quiet")),
            )
    }
}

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

impl Render for SetupWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.advance(window, cx);
        let since = self.page_since.elapsed().as_secs_f32();
        let clock = self.opened.elapsed().as_secs_f32();
        let stage_height = mascot::STAGE_HEIGHT * self.stage.at;
        let poke = div()
            .id("mascot")
            .absolute()
            .top(px(stage_height * 0.3))
            .left(px((SIZE.0 - stage_height * 0.5) / 2.))
            .size(px(stage_height * 0.5))
            .on_click(cx.listener(|this, _, _, _| this.mascot.poke()));
        let page = div()
            .relative()
            .flex_none()
            .w(px(SIZE.0))
            .h(px(SIZE.1))
            .when(!cx.reduce_motion(), |page| {
                page.child(confetti::layer(
                    self.page.mood(),
                    (self.drift.at, self.stage.at),
                    since,
                    clock,
                ))
            })
            .child(self.mascot.stage(&self.icon, self.stage.at))
            .child(poke)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .top(px(stage_height))
                    .px(px(40.))
                    .pb(px(22.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(self.title(cx))
                    .child(self.details_layers(cx))
                    .child(self.slot(cx))
                    .child(self.quiet_layers(cx)),
            )
            // A button that is fading does nothing anymore.
            .when(self.leaving.is_some(), |page| {
                page.child(div().absolute().inset_0().occlude())
            });
        // Some desktops give the window another size; the page keeps its own.
        div()
            .id("setup")
            .tab_group()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(BG.rgb())
            .text_color(TEXT.rgb())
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
            .child(page)
    }
}
