//! Starting the app: what's read before the window opens, the window itself,
//! and what runs behind it.
use super::*;
use std::sync::mpsc::{self, Receiver};
use tokio::sync::watch;
use veyveytool_core::ds1_practice::WindowGeometry;

type Stored = anyhow::Result<saver::Stored>;

/// Preferences the first frame needs.
pub(super) struct Preferences {
    pub(super) pins: Sidebar,
    pub(super) bindings: Bindings,
    pub(super) appearance: Appearance,
    pub(super) scale: Scale,
    /// Why some of them are the defaults, or nothing.
    pub(super) problems: String,
}

impl Preferences {
    fn load() -> Self {
        let mut errors = Vec::new();
        let pins = Sidebar::load().unwrap_or_else(|error| {
            errors.push(format!("Load pins: {error:#}"));
            Sidebar::default()
        });
        let bindings = Bindings::load().unwrap_or_else(|error| {
            errors.push(format!("Load shortcuts: {error:#}"));
            Bindings::default()
        });
        let appearance = Appearance::load().unwrap_or_else(|error| {
            errors.push(format!("Load appearance: {error:#}"));
            Appearance::default()
        });
        // The same file, so the message above covers it.
        let scale = Scale::load().unwrap_or_default();
        Self {
            pins,
            bindings,
            appearance,
            scale,
            problems: errors.join("; "),
        }
    }
}

/// What the main window starts with.
struct Launch {
    workspace: Workspace,
    preferences: Preferences,
    client: Client,
    snapshots: watch::Receiver<Snapshot>,
    stored: Receiver<Stored>,
    mock: bool,
    enemy: Option<String>,
}

pub fn run(
    tab: Tab,
    game: Option<Game>,
    section: Option<Section>,
    mock: bool,
    enemy: Option<String>,
) -> anyhow::Result<()> {
    let stored = load_stored();
    let mock = mock || std::env::var_os("VEYVEYTOOL_MOCK").is_some_and(|v| v != "0");
    let game = game.unwrap_or(Game::EldenRing);
    let (client, snapshots) = service::start(game)?;
    let preferences = Preferences::load();
    let (appearance, size) = (preferences.appearance, preferences.scale);
    let geometry = (game == Game::DarkSouls1)
        .then(WindowGeometry::load)
        .transpose()?
        .unwrap_or_default();
    let launch = Launch {
        workspace: Workspace::new(tab, game, section.unwrap_or_default()),
        preferences,
        client,
        snapshots,
        stored,
        mock,
        enemy,
    };
    let failure = std::rc::Rc::new(std::cell::RefCell::new(None));
    let report = failure.clone();
    gpui::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            set_theme(appearance, cx);
            scale::apply(size, cx);
            let result = gpui::open_window(window_options(&geometry, cx), cx, move |window, cx| {
                cx.new(|cx| launch.desktop(window, cx))
            });
            // Detached panes come back once stored layouts have loaded
            // (`storage_opened`).
            if let Err(error) = result {
                *report.borrow_mut() = Some(error.context("Open workspace"));
                cx.quit();
            }
        });
    if let Some(error) = failure.borrow_mut().take() {
        return Err(error);
    }
    Ok(())
}

/// Begin opening SQLite storage and loading user stores immediately on a
/// dedicated thread so all database I/O finishes in parallel with GPUI
/// platform and GPU/window initialization (ready before frame #0).
fn load_stored() -> Receiver<Stored> {
    let (sender, stored) = mpsc::sync_channel(1);
    let _ = std::thread::Builder::new()
        .name("veyveytool-startup".into())
        .spawn(move || {
            let _ = sender.send(saver::load_stored());
        });
    stored
}

fn window_options(geometry: &WindowGeometry, cx: &App) -> WindowOptions {
    let (width, height) = geometry.dimensions();
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    WindowOptions {
        app_id: Some("veyveytool".into()),
        window_bounds: Some(if geometry.maximized {
            WindowBounds::Maximized(bounds)
        } else {
            WindowBounds::Windowed(bounds)
        }),
        window_min_size: Some(size(px(680.), px(440.))),
        titlebar: Some(TitlebarOptions {
            title: Some("veyveytool".into()),
            ..Default::default()
        }),
        // GPUI caps unfocused and low-power windows at 30 fps; the 3D
        // view plays beside the game, and frames only run while
        // something animates.
        inactive_frame_interval: None,
        low_power_frame_interval: None,
        ..Default::default()
    }
}

impl Launch {
    /// The app in its window, with everything that runs behind it started.
    fn desktop(self, window: &mut Window, cx: &mut Context<Desktop>) -> Desktop {
        let game = self.workspace.location.context.game;
        save_before_close(window, cx);
        let _ = updates::launch_path();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        load_names(cx);
        if !self.mock {
            updates::schedule_checks(window, cx);
        }
        follow_service(self.snapshots, cx);
        let mut desktop = Desktop::new(
            self.workspace,
            self.client,
            self.preferences,
            focus,
            window.window_handle(),
        );
        #[cfg(feature = "inspector")]
        {
            desktop.inspector.enemies.pending = self.enemy;
        }
        #[cfg(not(feature = "inspector"))]
        let _ = self.enemy;

        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.save_settings_shown();
                cx.notify();
            }
        })
        .detach();
        desktop.restart_hotkey_listener(cx);
        if self.mock {
            let state = mock::Mock::new();
            state.apply(&mut desktop.snapshot, game);
            desktop.mock = Some(state);
            desktop.feedback.status =
                "Mock mode: simulated attachment, no game memory is touched".into();
        }
        desktop.listen_for_save_hotkeys(cx);
        desktop.open_storage(self.stored, cx);
        desktop
    }
}

fn save_before_close(window: &mut Window, cx: &mut Context<Desktop>) {
    let close = cx.weak_entity();
    window.on_window_should_close(cx, move |window, cx| {
        let _ = close.update(cx, |this, _cx| {
            this.persist_before_close(window);
        });
        // Waits for pending note and workspace saves; quits when they land.
        close
            .update(cx, |this, cx| this.close_requested(cx))
            .unwrap_or(true)
    });
}

/// Seed/load DB-backed readable names in the background (the bundled Smithbox
/// tables are already active immediately).
fn load_names(cx: &mut Context<Desktop>) {
    cx.spawn(async move |this, cx| {
        let result = cx
            .background_executor()
            .spawn(async move { saver::load_names_background() })
            .await;
        let _ = this.update(cx, |this, cx| {
            if let Err(error) = result {
                this.set_status(format!("Readable names: {error:#}"), true);
            }
            cx.notify();
        });
    })
    .detach();
}

fn follow_service(mut snapshots: watch::Receiver<Snapshot>, cx: &mut Context<Desktop>) {
    cx.spawn(async move |this, cx| {
        while snapshots.changed().await.is_ok() {
            let snapshot = snapshots.borrow_and_update().clone();
            if this
                .update(cx, |this, cx| this.receive(snapshot, cx))
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

impl Desktop {
    /// Take the stores at once if they finished loading while the window
    /// opened (zero blank frames); otherwise await them off the UI thread.
    fn open_storage(&mut self, stored: Receiver<Stored>, cx: &mut Context<Self>) {
        if let Ok(result) = stored.try_recv() {
            self.storage_opened(result, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { stored.recv().unwrap_or_else(|_| saver::load_stored()) })
                .await;
            let _ = this.update(cx, |this, cx| this.storage_opened(result, cx));
        })
        .detach();
    }
}
