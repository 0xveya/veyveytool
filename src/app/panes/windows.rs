use super::*;

/// The header of a pane and the air around what is in it.
const PANE_HEADER: f32 = 48.;

impl Desktop {
    /// The detached pane shown in `window`, if it is a pane window.
    pub(in crate::app) fn detached_in(&self, window: &Window) -> Option<(FeatureContext, Pane)> {
        let id = window.window_handle().window_id();
        self.panes
            .detached
            .iter()
            .find(|d| d.handle.window_id() == id)
            .map(|d| (d.context, d.pane))
    }

    pub(in crate::app) fn pop_out(
        &mut self,
        context: FeatureContext,
        pane: Pane,
        cx: &mut Context<Self>,
    ) {
        // As tall as what is in it, once that was drawn.
        let drawn = matches!(pane, Pane::Control(_))
            .then(|| self.ui.contents.get(&(context, pane)))
            .flatten()
            .map(|measured| measured.get().0)
            .filter(|drawn| drawn.height > px(0.));
        let size = drawn.map_or(size(px(480.), px(420.)), |drawn| {
            size(
                drawn.width.clamp(px(280.), px(480.)),
                (drawn.height + px(PANE_HEADER) * scale::factor()).min(px(640.)),
            )
        });
        self.open_pane(context, pane, (size, None), cx);
    }

    pub(super) fn open_pane(
        &mut self,
        context: FeatureContext,
        pane: Pane,
        placement: (Size<Pixels>, Option<Point<Pixels>>),
        cx: &mut Context<Self>,
    ) {
        let (size, position) = placement;
        if self
            .panes
            .detached
            .iter()
            .any(|d| d.context == context && d.pane == pane)
        {
            return;
        }
        let desktop = cx.entity();
        let close = desktop.downgrade();
        cx.spawn(async move |parent, cx| {
            let result = cx.update(|cx| {
                let kind = gpui::WindowKind::Normal;
                #[cfg(target_os = "linux")]
                let kind = if context.game == Game::DarkSouls1
                    && pane == Pane::Control(ControlPane::Target(TargetPanel::Resistances))
                    && std::env::var_os("WAYLAND_DISPLAY").is_some()
                    && std::env::var_os("NIRI_SOCKET").is_some()
                {
                    use gpui::layer_shell::{
                        Anchor, KeyboardInteractivity, Layer, LayerShellOptions,
                    };
                    gpui::WindowKind::LayerShell(LayerShellOptions {
                        namespace: "veyveytool-ds1-resistances".into(),
                        layer: Layer::Overlay,
                        anchor: Anchor::TOP | Anchor::RIGHT,
                        margin: Some((px(16.), px(16.), px(0.), px(0.))),
                        keyboard_interactivity: KeyboardInteractivity::None,
                        ..Default::default()
                    })
                } else {
                    kind
                };
                gpui::open_window(
                    WindowOptions {
                        kind,
                        app_id: Some("veyveytool".into()),
                        window_bounds: Some(WindowBounds::Windowed(
                            position
                                .map(|origin| Bounds { origin, size })
                                .unwrap_or_else(|| Bounds::centered(None, size, cx)),
                        )),
                        window_min_size: Some({
                            let [width, height] = WindowRecord::LEAST;
                            gpui::size(px(width), px(height))
                        }),
                        titlebar: Some(TitlebarOptions {
                            title: Some(
                                format!("{} · {} · veyveytool", context.game, pane.label()).into(),
                            ),
                            ..Default::default()
                        }),
                        inactive_frame_interval: None,
                        low_power_frame_interval: None,
                        ..Default::default()
                    },
                    cx,
                    move |window, cx| {
                        window.on_window_should_close(cx, move |_, cx| {
                            let _ = close.update(cx, |this, cx| {
                                this.return_pane(context, pane, cx);
                                cx.notify();
                                cx.refresh_windows();
                            });
                            true
                        });
                        cx.new(|cx| {
                            let bounds = cx.observe_window_bounds(
                                window,
                                |this: &mut PaneWindow, window, cx| {
                                    this.desktop.update(cx, |desktop, cx| {
                                        if let Some(detached) =
                                            desktop.panes.detached.iter_mut().find(|d| {
                                                d.context == this.context && d.pane == this.pane
                                            })
                                        {
                                            detached.size = window.viewport_size();
                                            // Native Wayland compositors own absolute placement.
                                            detached.position = None;
                                        }
                                        desktop.schedule_window_save(cx);
                                        cx.notify();
                                    });
                                },
                            );
                            #[cfg(feature = "overlay")]
                            Desktop::observe_panel_window(desktop.downgrade(), window);
                            let active = cx.observe_window_activation(
                                window,
                                |this: &mut PaneWindow, window, cx| {
                                    if !window.is_window_active() {
                                        this.desktop.update(cx, Desktop::forget_modifiers);
                                    }
                                },
                            );
                            // It takes keys from the start, and when what had the
                            // focus is gone.
                            let focus = desktop.read(cx).ui.focus.clone();
                            window.focus(&focus, cx);
                            let lost = cx.on_focus_lost(window, move |_, window, cx| {
                                window.focus(&focus, cx);
                            });
                            PaneWindow {
                                desktop,
                                context,
                                pane,
                                _subscriptions: [bounds, active, lost],
                            }
                        })
                    },
                )
            });
            let _ = parent.update(cx, |this, cx| {
                match result {
                    Ok((handle, _)) => {
                        this.workspace.ensure(context).detach(pane);
                        this.panes.detached.push(Detached {
                            context,
                            pane,
                            handle,
                            size,
                            position,
                        });
                        this.save_now(super::super::saver::SaveTarget::Session, cx);
                    }
                    Err(error) => this.set_status(format!("Open pane: {error:#}"), true),
                }
                cx.notify();
                cx.refresh_windows();
            });
        })
        .detach();
    }

    pub(super) fn return_pane(
        &mut self,
        context: FeatureContext,
        pane: Pane,
        cx: &mut Context<Self>,
    ) {
        self.panes
            .detached
            .retain(|d| d.context != context || d.pane != pane);
        self.workspace.ensure(context).dock(pane);
        self.store_layout(context, cx);
        self.save_now(super::super::saver::SaveTarget::Session, cx);
    }

    pub(in crate::app) fn dock(
        &mut self,
        context: FeatureContext,
        pane: Pane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(handle) = self
            .panes
            .detached
            .iter()
            .find(|d| d.context == context && d.pane == pane)
            .map(|d| d.handle)
        {
            self.return_pane(context, pane, cx);
            if handle.window_id() == window.window_handle().window_id() {
                window.remove_window();
            } else if let Err(error) = handle.update(cx, |_, window, _| window.remove_window()) {
                self.set_status(format!("Close pane: {error:#}"), true);
            }
        }
    }

    /// Note that detached windows changed; the close path saves them.
    pub(in crate::app) fn save_windows(&mut self) {
        self.mark_unsaved(super::super::saver::SaveTarget::Session);
    }

    /// The detached pane windows as stored in the session.
    pub(in crate::app) fn window_config(&self) -> WindowConfig {
        WindowConfig {
            windows: self
                .panes
                .detached
                .iter()
                .map(|d| WindowRecord {
                    game: veyveytool_core::route::game_id(d.context.game).into(),
                    section: d.context.section,
                    pane: d.pane,
                    width: d.size.width.into(),
                    height: d.size.height.into(),
                    position: d.position.map(|p| [p.x.into(), p.y.into()]),
                })
                .collect(),
        }
    }

    pub(in crate::app) fn restore_windows(&mut self, config: WindowConfig, cx: &mut Context<Self>) {
        for record in &config.windows {
            if let Some(context) = record.context() {
                let mut absent = self.absent_panes(context);
                absent.extend(
                    (config.windows.iter())
                        .filter(|r| r.context() == Some(context))
                        .map(|r| r.pane),
                );
                self.workspace
                    .ensure(context)
                    .load_layout(&self.panes.layouts, &absent);
            }
        }
        for record in config.windows {
            if let Some(context) = record.context() {
                let [width, height] = record.size();
                self.open_pane(
                    context,
                    record.pane,
                    (
                        size(px(width), px(height)),
                        record
                            .position
                            .filter(|p| p.iter().all(|v| v.is_finite()))
                            .map(|p| point(px(p[0]), px(p[1]))),
                    ),
                    cx,
                );
            }
        }
    }
}
