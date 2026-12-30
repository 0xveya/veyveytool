//! The program around the window: its state, what happens to it, and the loop
//! that waits for more.
use crate::SharedString;
use crate::element::{AnyView, ClickEvent, Div, IntoElement, KeyDownEvent, Render, View};
use crate::frame::{Frame, Tip};
use crate::task::{Answer, BackgroundExecutor, Task, Tasks};
use crate::text::Text;
use anyhow::{Context as _, Result};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Instant;
use veyveytool_pane_canvas::{Bounds, Canvas, Pixels, Point, Rect, Size, point, px, size};
use veyveytool_pane_system::{
    Access, Desktop as _, Event, Keystroke, Native, Next, Options, PathOptions, Waker,
};

/// The program and its window, borrowed together.
struct Shell {
    app: App,
    window: Option<Window>,
}

type ClosedHandler = Box<dyn Fn(&mut App, ())>;

/// What belongs to the program rather than its window.
pub struct App {
    pub(crate) tasks: Rc<Tasks>,
    waker: Waker,
    shell: Weak<RefCell<Shell>>,
    pub(crate) native: Option<Rc<Native>>,
    /// Until the loop takes it over.
    opened: Option<Window>,
    on_closed: Vec<ClosedHandler>,
    is_dirty: bool,
    quits: bool,
    reduces_motion: bool,
    focus_handles: u64,
}

pub struct Application(());

pub fn application() -> Application {
    Application(())
}

/// There is nothing to set up; GPUI wants to be asked.
pub fn init(_: &mut App) {}

impl Application {
    /// Calls `start` and returns when the program should end.
    pub fn run(self, start: impl FnOnce(&mut App)) {
        let waker = Waker::default();
        let tasks = Rc::new(Tasks::new(waker.clone()));
        let shell = Rc::new_cyclic(|shell| {
            RefCell::new(Shell {
                app: App {
                    tasks: tasks.clone(),
                    waker,
                    shell: shell.clone(),
                    native: None,
                    opened: None,
                    on_closed: Vec::new(),
                    is_dirty: true,
                    quits: false,
                    reduces_motion: false,
                    focus_handles: 0,
                },
                window: None,
            })
        });
        start(&mut shell.borrow_mut().app);
        let native = {
            let shell = &mut *shell.borrow_mut();
            shell.window = shell.app.opened.take();
            shell.app.native.clone()
        };
        let Some(native) = native else { return };
        let step = {
            let (shell, native) = (shell.clone(), native.clone());
            // Both of them hold on to this otherwise.
            move || step(&shell, &tasks, &native)
        };
        native.run(step);
        // The window goes before the connection to the desktop does.
        let window = shell.borrow_mut().window.take();
        drop(window);
    }
}

/// Does everything there is to do now.
fn step(shell: &RefCell<Shell>, tasks: &Tasks, native: &Native) -> Next {
    tasks.poll();
    while let Some(event) = native.next_event() {
        shell.borrow_mut().handle(event);
        tasks.poll();
    }
    let Shell { app, window } = &mut *shell.borrow_mut();
    if app.quits {
        return Next::Quit;
    }
    let Some(window) = window else {
        return Next::Quit;
    };
    let now = Instant::now();
    if window.tip.as_ref().is_some_and(|tip| tip.is_due(now)) {
        app.is_dirty = true;
    }
    if (app.is_dirty || window.wants_frame.get()) && native.is_ready() {
        app.is_dirty = false;
        window.wants_frame.set(false);
        window.draw(app);
        native.show(&window.canvas, &window.changed);
        native.point(window.has_pointer);
        native.describe(|| window.frame.describe(window.title.clone(), window.focus));
    }
    // While it may not draw yet, the desktop says when it may.
    let next = window.tip.as_ref().and_then(Tip::due);
    Next::Wait(next)
}

impl Shell {
    fn handle(&mut self, event: Event) {
        let Self { app, window } = self;
        let Some(window) = window else { return };
        match event {
            Event::Close => {
                let should_close = window.should_close.take();
                let closes = should_close.as_ref().is_none_or(|ask| ask(window, app));
                window.should_close = should_close;
                if closes {
                    self.window = None;
                    let on_closed = std::mem::take(&mut app.on_closed);
                    on_closed.iter().for_each(|closed| closed(app, ()));
                }
            }
            Event::Changed => app.is_dirty = true,
            Event::ReduceMotion(reduces) => {
                app.is_dirty |= app.reduces_motion != reduces;
                app.reduces_motion = reduces;
            }
            Event::Pointer(at) => {
                let at = at.map(|(x, y)| point(px(x), px(y)));
                window.move_pointer(at, app);
            }
            Event::Press => window.press(app),
            Event::Release => window.release(app),
            Event::Scroll(by) => window.scroll(by, app),
            Event::KeyDown(stroke) => window.key_down(stroke, app),
            Event::KeyUp(stroke) => window.key_up(stroke, app),
            Event::Access(Access::Focus(key)) => {
                if let Some(focus) = window.frame.focus_of(key) {
                    window.focus_on(focus, app);
                }
            }
            Event::Access(Access::Click(key)) => window.click(key, app),
        }
    }
}

impl App {
    /// Something with a state, like the content of a window.
    #[expect(clippy::new_ret_no_self, reason = "GPUI calls it that")]
    pub fn new<T: 'static>(&mut self, build: impl FnOnce(&mut Context<T>) -> T) -> Entity<T> {
        Entity(Rc::new_cyclic(|this| {
            let this = WeakEntity(this.clone());
            RefCell::new(build(&mut Context { app: self, this }))
        }))
    }

    pub fn on_window_closed(&mut self, closed: impl Fn(&mut Self, ()) + 'static) -> Subscription {
        self.on_closed.push(Box::new(closed));
        Subscription(())
    }

    /// The desktop shows new windows in front by itself.
    pub fn activate(&mut self, _ignoring_other_apps: bool) {
        if let Some(native) = &self.native {
            native.activate();
        }
    }

    pub fn quit(&mut self) {
        self.quits = true;
        self.waker.wake();
    }

    /// Whether the desktop is set to move as little as possible.
    pub fn reduce_motion(&self) -> bool {
        self.reduces_motion
    }

    pub fn focus_handle(&mut self) -> FocusHandle {
        self.focus_handles += 1;
        FocusHandle(self.focus_handles)
    }

    pub fn background_executor(&self) -> BackgroundExecutor {
        BackgroundExecutor
    }

    /// Asks for files or folders in the system's own dialog. The answer is
    /// `None` if it was closed without choosing.
    pub fn prompt_for_paths(&self, options: PathPromptOptions) -> Task<PathAnswer> {
        let answer = Answer::new();
        match &self.native {
            Some(native) => {
                let options = PathOptions {
                    directories: options.directories,
                    multiple: options.multiple,
                    prompt: options.prompt.map(|prompt| prompt.0),
                };
                let to = answer.clone();
                native.ask_for_paths(&options, Box::new(move |paths| to.give(Ok(paths))));
            }
            None => answer.give(Err(NoWindow)),
        }
        Task::answered(answer)
    }

    pub(crate) fn redraw(&mut self) {
        self.is_dirty = true;
    }
}

pub(crate) type PathAnswer = Result<Result<Option<Vec<PathBuf>>>, NoWindow>;

/// There is no window to show a dialog for.
#[derive(Debug)]
pub struct NoWindow;

/// Handlers stay until the program ends.
pub struct Subscription(());

impl Subscription {
    pub fn detach(self) {}
}

/// Which element gets the keyboard.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FocusHandle(pub(crate) u64);

/// What to ask for in the system's dialog.
#[derive(Clone, Debug)]
pub struct PathPromptOptions {
    pub files: bool,
    pub directories: bool,
    pub multiple: bool,
    /// What the button says that chooses.
    pub prompt: Option<SharedString>,
}

pub enum WindowBounds {
    Windowed(Bounds<Pixels>),
}

#[derive(Default)]
pub struct TitlebarOptions {
    pub title: Option<SharedString>,
    /// Whether the window draws over it, which this one can't.
    pub appears_transparent: bool,
}

pub struct WindowOptions {
    /// What the desktop knows the program by.
    pub app_id: Option<String>,
    pub window_bounds: Option<WindowBounds>,
    pub window_min_size: Option<Size<Pixels>>,
    pub is_resizable: bool,
    pub titlebar: Option<TitlebarOptions>,
    /// Whether it gets the keyboard, which new windows do.
    pub focus: bool,
}

impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            app_id: None,
            window_bounds: None,
            window_min_size: None,
            is_resizable: true,
            titlebar: None,
            focus: true,
        }
    }
}

/// Opens the program's window with what `build` returns in it.
pub fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> Result<()> {
    let title = options.titlebar.and_then(|titlebar| titlebar.title);
    let title = title.unwrap_or_default();
    let pixels = |size: Size<Pixels>| (size.width.into(), size.height.into());
    let wanted = match options.window_bounds {
        Some(WindowBounds::Windowed(bounds)) => pixels(bounds.size),
        None => (800., 600.),
    };
    let native = Options {
        title: title.0.clone(),
        app_id: options.app_id.unwrap_or_default(),
        size: wanted,
        least: options.window_min_size.map(pixels),
    };
    let native = Rc::new(Native::open(&native, cx.waker.clone())?);
    cx.native = Some(native.clone());
    let mut window = Window {
        native,
        title,
        root: None,
        canvas: Canvas::new(0, 0),
        changed: Vec::new(),
        text: Text::new(),
        frame: Frame::default(),
        wants_frame: Cell::new(true),
        mouse: point(px(0.), px(0.)),
        is_pointed_at: false,
        by_keyboard: false,
        has_pointer: false,
        focus: None,
        focus_changes: 0,
        pressed: None,
        key_pressed: None,
        tip: None,
        should_close: None,
    };
    let root = build(&mut window, cx);
    window.root = Some(root.into());
    cx.opened = Some(window);
    Ok(())
}

type CloseHandler = Box<dyn Fn(&mut Window, &mut App) -> bool>;

/// The window and what is going on in it.
pub struct Window {
    pub(crate) native: Rc<Native>,
    title: SharedString,
    pub(crate) root: Option<AnyView>,
    pub(crate) canvas: Canvas,
    /// Where the last frame differs from the one before.
    pub(crate) changed: Vec<Rect>,
    pub(crate) text: Text,
    /// What was drawn last.
    pub(crate) frame: Frame,
    pub(crate) wants_frame: Cell<bool>,
    pub(crate) mouse: Point<Pixels>,
    pub(crate) is_pointed_at: bool,
    /// Whether the keyboard was used last. Nothing shows being pointed at then,
    /// and what is focused does.
    pub(crate) by_keyboard: bool,
    pub(crate) has_pointer: bool,
    pub(crate) focus: Option<u64>,
    /// How often the focus moved.
    focus_changes: u64,
    /// The element the mouse button went down on.
    pub(crate) pressed: Option<u64>,
    /// The same for Enter and Space, and `focus_changes` at that time.
    key_pressed: Option<(u64, u64)>,
    pub(crate) tip: Option<Tip>,
    should_close: Option<CloseHandler>,
}

impl Window {
    pub fn viewport_size(&self) -> Size<Pixels> {
        let ((width, height), scale) = (self.native.size(), self.native.scale());
        let length = |pixels: usize| px(pixels as f32 / scale);
        size(length(width), length(height))
    }

    pub fn mouse_position(&self) -> Point<Pixels> {
        self.mouse
    }

    /// Draws again as soon as the display shows this frame.
    pub fn request_animation_frame(&self) {
        self.wants_frame.set(true);
    }

    /// `ask` is called when someone closes the window and says whether it may.
    pub fn on_window_should_close(
        &mut self,
        _: &App,
        ask: impl Fn(&mut Self, &mut App) -> bool + 'static,
    ) {
        self.should_close = Some(Box::new(ask));
    }

    pub fn focus(&mut self, handle: &FocusHandle, cx: &mut App) {
        self.focus_on(handle.0, cx);
    }

    fn focus_on(&mut self, focus: u64, cx: &mut App) {
        if self.focus != Some(focus) {
            self.focus = Some(focus);
            self.focus_changes += 1;
            cx.redraw();
        }
    }

    pub fn focus_next(&mut self, cx: &mut App) {
        self.move_focus(true, cx);
    }

    pub fn focus_prev(&mut self, cx: &mut App) {
        self.move_focus(false, cx);
    }

    fn move_focus(&mut self, forward: bool, cx: &mut App) {
        let stops: Vec<_> = self.frame.stops().collect();
        let now = stops.iter().rposition(|stop| Some(*stop) == self.focus);
        let next = match (now, forward) {
            (Some(now), true) => (now + 1) % stops.len(),
            (None, true) => 0,
            (Some(0) | None, false) => stops.len().wrapping_sub(1),
            (Some(now), false) => now - 1,
        };
        if let Some(next) = stops.get(next) {
            self.focus_on(*next, cx);
        }
    }

    fn set_by_keyboard(&mut self, by_keyboard: bool, cx: &mut App) {
        if self.by_keyboard != by_keyboard {
            self.by_keyboard = by_keyboard;
            cx.redraw();
        }
    }

    fn move_pointer(&mut self, at: Option<Point<Pixels>>, cx: &mut App) {
        self.is_pointed_at = at.is_some();
        if let Some(at) = at {
            self.mouse = at;
            self.set_by_keyboard(false, cx);
        }
        self.point_at(cx);
        self.follow_tip(cx);
    }

    /// Finds out what the mouse is on.
    fn point_at(&mut self, cx: &mut App) {
        let mouse = self.is_pointed_at.then_some(self.mouse);
        if self.frame.point_at(mouse, self.native.scale()) {
            cx.redraw();
        }
    }

    fn press(&mut self, cx: &mut App) {
        self.set_by_keyboard(false, cx);
        self.point_at(cx);
        self.tip = None;
        let focus = self.frame.pointed_at().find_map(|target| target.focus);
        if let Some(focus) = focus {
            self.focus_on(focus, cx);
        }
        let mut targets = self.frame.pointed_at();
        let pressed = targets.find(|target| target.on_click.is_some());
        self.pressed = pressed.map(|target| target.key);
        cx.redraw();
    }

    fn release(&mut self, cx: &mut App) {
        let Some(pressed) = self.pressed.take() else {
            return;
        };
        cx.redraw();
        self.point_at(cx);
        if self.frame.pointed_at().any(|target| target.key == pressed) {
            self.click(pressed, cx);
        }
    }

    fn click(&mut self, key: u64, cx: &mut App) {
        let target = self.frame.target(key);
        if let Some(on_click) = target.and_then(|target| target.on_click.clone()) {
            on_click(&ClickEvent, self, cx);
        }
    }

    fn scroll(&mut self, by: f32, cx: &mut App) {
        self.tip = None;
        self.point_at(cx);
        let mut targets = self.frame.pointed_at();
        let Some(list) = targets.find_map(|target| target.scroll.as_ref()) else {
            return;
        };
        let mut list = list.0.borrow_mut();
        let offset = (list.offset.0 + by).clamp(-list.longest.0, 0.);
        if offset != list.offset.0 {
            list.offset = px(offset);
            cx.redraw();
        }
    }

    fn key_down(&mut self, keystroke: Keystroke, cx: &mut App) {
        self.set_by_keyboard(true, cx);
        let clicks = matches!(keystroke.key, "enter" | "space");
        let is_plain = !keystroke.modifiers.shift && !keystroke.modifiers.other;
        self.key_pressed = (self.focus)
            .filter(|_| clicks && is_plain)
            .map(|focus| (focus, self.focus_changes));
        let event = KeyDownEvent { keystroke };
        for on_key_down in self.frame.key_handlers() {
            on_key_down(&event, self, cx);
        }
    }

    fn key_up(&mut self, keystroke: Keystroke, cx: &mut App) {
        let pressed = self.key_pressed.take();
        let is_plain = !keystroke.modifiers.shift && !keystroke.modifiers.other;
        if !matches!(keystroke.key, "enter" | "space") || !is_plain {
            return;
        }
        if let Some(focus) = self.focus
            && pressed == Some((focus, self.focus_changes))
            && let Some(key) = self.frame.key_of(focus)
        {
            self.click(key, cx);
        }
    }

    fn follow_tip(&mut self, cx: &mut App) {
        let tip = self.frame.tooltip();
        if tip != self.tip.as_ref().map(|tip| tip.key) {
            if self.tip.take().is_some_and(|tip| tip.is_shown()) {
                cx.redraw();
            }
            self.tip = tip.map(Tip::new);
        }
    }
}

/// Something with a state that several places know.
pub struct Entity<T>(Rc<RefCell<T>>);

impl<T: Render> From<Entity<T>> for AnyView {
    fn from(entity: Entity<T>) -> Self {
        Self(Rc::new(entity))
    }
}

impl<T: Render> View for Entity<T> {
    fn draw(&self, window: &mut Window, cx: &mut App) -> Div {
        let this = WeakEntity(Rc::downgrade(&self.0));
        let mut cx = Context { app: cx, this };
        let mut state = self.0.borrow_mut();
        state.render(window, &mut cx).into_any_element()
    }
}

/// An [`Entity`] that may be gone.
pub struct WeakEntity<T>(Weak<RefCell<T>>);

impl<T> Clone for WeakEntity<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

/// Where the [`App`] can be reached from.
pub trait AppContext {
    fn with_app<R>(&mut self, then: impl FnOnce(&mut App) -> R) -> Result<R>;
}

impl AppContext for App {
    fn with_app<R>(&mut self, then: impl FnOnce(&mut App) -> R) -> Result<R> {
        Ok(then(self))
    }
}

impl AppContext for AsyncWindowContext {
    fn with_app<R>(&mut self, then: impl FnOnce(&mut App) -> R) -> Result<R> {
        let shell = self.0.upgrade().context(GONE)?;
        let mut shell = shell.borrow_mut();
        Ok(then(&mut shell.app))
    }
}

const GONE: &str = "The window is closed";

impl<T: 'static> WeakEntity<T> {
    pub fn update<R>(
        &self,
        cx: &mut impl AppContext,
        then: impl FnOnce(&mut T, &mut Context<T>) -> R,
    ) -> Result<R> {
        let entity = self.0.upgrade().context(GONE)?;
        let this = self.clone();
        cx.with_app(|app| then(&mut entity.borrow_mut(), &mut Context { app, this }))
    }

    pub fn update_in<R>(
        &self,
        cx: &mut AsyncWindowContext,
        then: impl FnOnce(&mut T, &mut Window, &mut Context<T>) -> R,
    ) -> Result<R> {
        let entity = self.0.upgrade().context(GONE)?;
        let shell = cx.0.upgrade().context(GONE)?;
        let Shell { app, window } = &mut *shell.borrow_mut();
        let window = window.as_mut().context(GONE)?;
        let this = self.clone();
        let result = then(&mut entity.borrow_mut(), window, &mut Context { app, this });
        Ok(result)
    }
}

/// What a task on the window's thread reaches the program through.
pub struct AsyncWindowContext(Weak<RefCell<Shell>>);

impl AsyncWindowContext {
    pub fn background_executor(&self) -> BackgroundExecutor {
        BackgroundExecutor
    }
}

/// The program as one [`Entity`] sees it.
pub struct Context<'a, T> {
    app: &'a mut App,
    this: WeakEntity<T>,
}

impl<T> std::ops::Deref for Context<'_, T> {
    type Target = App;

    fn deref(&self) -> &App {
        self.app
    }
}

impl<T> std::ops::DerefMut for Context<'_, T> {
    fn deref_mut(&mut self) -> &mut App {
        self.app
    }
}

impl<T: 'static> Context<'_, T> {
    pub fn weak_entity(&self) -> WeakEntity<T> {
        self.this.clone()
    }

    /// Says that it looks different now.
    pub fn notify(&mut self) {
        self.app.redraw();
    }

    /// A handler that gets the entity too.
    pub fn listener<E: ?Sized, F>(
        &self,
        handler: F,
    ) -> impl Fn(&E, &mut Window, &mut App) + use<T, E, F>
    where
        F: Fn(&mut T, &E, &mut Window, &mut Context<T>) + 'static,
    {
        let this = self.weak_entity();
        move |event, window, cx| {
            let _ = this.update(cx, |this, cx| handler(this, event, window, cx));
        }
    }

    /// Runs `work` on the window's thread, whenever it has something to do.
    pub fn spawn_in<R: 'static>(
        &self,
        _: &Window,
        work: impl AsyncFnOnce(WeakEntity<T>, &mut AsyncWindowContext) -> R + 'static,
    ) -> Task<R> {
        let this = self.weak_entity();
        let mut cx = AsyncWindowContext(self.app.shell.clone());
        Task::local(async move { work(this, &mut cx).await })
    }
}
