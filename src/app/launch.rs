//! Starting the app: what's read before the window opens, the window itself,
//! and what runs behind it.
use super::saver::Stored;
use super::*;
use std::sync::mpsc::{self, Receiver};
use tokio::sync::watch;
use veyveytool_core::{ds1_practice::WindowGeometry, home::Home, note_settings::NoteSettings};

/// Preferences the first frame needs.
pub(super) struct Preferences {
    pub(super) pins: Sidebar,
    pub(super) pages: veyveytool_core::arrangement::Arrangements,
    pub(super) looks: veyveytool_core::looks::Looks,
    pub(super) bindings: Bindings,
    pub(super) themes: veyveytool_core::themes::Themes,
    pub(super) scale: Scale,
    pub(super) notes: NoteSettings,
    pub(super) home: Home,
    #[cfg(feature = "lua")]
    pub(super) lua: lua::Scripts,
    /// Why some of them are the defaults, or nothing.
    pub(super) problems: String,
}

impl Preferences {
    fn load() -> Self {
        #[cfg(feature = "lua")]
        let lua = lua::Scripts::start();
        let mut errors = veyveytool_core::config::set_aside_damaged();
        #[cfg(feature = "lua")]
        errors.extend(lua.problems.iter().cloned());
        let pins = Sidebar::load().unwrap_or_else(|error| {
            errors.push(format!("Load pins: {error:#}"));
            Sidebar::default()
        });
        let pages = veyveytool_core::arrangement::Arrangements::load().unwrap_or_else(|error| {
            errors.push(format!("Load pages: {error:#}"));
            Default::default()
        });
        let looks = veyveytool_core::looks::load().unwrap_or_else(|error| {
            errors.push(format!("Load looks: {error:#}"));
            Default::default()
        });
        let bindings = Bindings::load().unwrap_or_else(|error| {
            errors.push(format!("Load shortcuts: {error:#}"));
            Bindings::default()
        });
        let (theme, scale) = veyveytool_core::appearance::load().unwrap_or_else(|error| {
            errors.push(format!("Load appearance: {error:#}"));
            Default::default()
        });
        let (themes, problems) = veyveytool_core::themes::Themes::load(&theme);
        errors.extend(problems);
        let notes = NoteSettings::load().unwrap_or_else(|error| {
            errors.push(format!("Load how notes are written: {error:#}"));
            Default::default()
        });
        let home = Home::load().unwrap_or_else(|error| {
            errors.push(format!("Load Home: {error:#}"));
            Default::default()
        });
        Self {
            pins,
            pages,
            looks,
            bindings,
            themes,
            scale,
            notes,
            home,
            #[cfg(feature = "lua")]
            lua,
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
    let preferences = Preferences::load();
    let (client, snapshots) = service::start(game)?;
    let (theme, size) = (preferences.themes.current().clone(), preferences.scale);
    let geometry = match game {
        Game::DarkSouls1 => WindowGeometry::load().unwrap_or_default(),
        _ => WindowGeometry::default(),
    };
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
            colors::apply(&theme, cx);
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
        if !self.mock {
            updates::schedule_checks(window, cx);
        }
        #[cfg(feature = "inspector")]
        release_memory(cx);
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
            inspector::redraw_parts_with(cx);
        }
        #[cfg(not(feature = "inspector"))]
        let _ = self.enemy;

        // Keys still work once what had the focus is gone, like a note that was
        // closed.
        cx.on_focus_lost(window, |this, window, cx| {
            window.focus(&this.ui.focus, cx);
        })
        .detach();
        #[cfg(feature = "overlay")]
        Desktop::observe_panel_window(cx.weak_entity(), window);
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.save_settings_shown();
                #[cfg(feature = "lua")]
                this.read_lua(cx);
                this.read_themes(cx);
                this.find_taken_hotkeys(cx);
                cx.notify();
            } else {
                this.forget_modifiers(cx);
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
        desktop.read_hit_settings();
        desktop.read_look();
        desktop.read_overlay();
        desktop.read_sending();
        desktop.listen_for_own_hotkeys(cx);
        Desktop::listen_for_notes(cx);
        #[cfg(feature = "lua")]
        {
            Desktop::follow_lua(cx);
            if let Some(problem) = desktop.unknown_theme() {
                desktop.set_status(problem.clone(), true);
                desktop.lua.problems.push(problem);
            }
            desktop.tell_lua(cx);
        }
        desktop.open_storage(self.stored, cx);
        fights::keep_time(cx);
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
        if let Ok(stored) = stored.try_recv() {
            self.storage_opened(stored, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let stored = cx
                .background_executor()
                .spawn(async move { stored.recv().unwrap_or_else(|_| saver::load_stored()) })
                .await;
            let _ = this.update(cx, |this, cx| this.storage_opened(stored, cx));
        })
        .detach();
    }
}

/// Reading game files leaves memory behind that is only useful for the next
/// ones. Gives it back once nothing was read for a few seconds.
#[cfg(feature = "inspector")]
fn release_memory(cx: &App) {
    let executor = cx.background_executor().clone();
    cx.background_spawn(async move {
        loop {
            executor.timer(std::time::Duration::from_secs(4)).await;
            veyveytool_arena::release_idle();
        }
    })
    .detach();
}
