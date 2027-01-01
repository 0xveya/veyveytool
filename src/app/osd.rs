//! A line of text over whatever is on the screen, for hotkeys pressed in a game.
use super::*;
use gpui::WindowKind;
#[cfg(feature = "overlay")]
use veyveytool_core::game_message;

const SHOWN: std::time::Duration = std::time::Duration::from_millis(2200);
const LIT: std::time::Duration = std::time::Duration::from_millis(450);
const WIDTH: f32 = 640.;
const HEIGHT: f32 = 60.;

pub(super) struct Osd {
    line: Entity<Line>,
    window: Option<AnyWindowHandle>,
    /// Closes the window, unless it's replaced first.
    _hide: Task<()>,
}

struct Line {
    text: SharedString,
    is_error: bool,
    icon: &'static str,
    accent: u32,
    /// Counts what was shown, so the same text twice lights up twice.
    count: usize,
}

impl Render for Line {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = if self.is_error {
            gpui::Rgba::from(Theme::global(cx).danger)
        } else {
            rgb(self.accent)
        };
        let line = row()
            .max_w_full()
            .h(px(40.))
            .px_4()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(BORDER.rgb())
            .shadow_lg()
            .overflow_hidden()
            .child(
                icon(if self.is_error { "close" } else { self.icon })
                    .size(px(16.))
                    .flex_shrink_0()
                    .text_color(color),
            )
            .child(label(self.text.clone()).truncate())
            .with_animation(("osd", self.count), Animation::new(LIT), move |line, at| {
                let base = BG.rgb();
                let mix = |base: f32, lit: f32| base + (lit - base) * 0.55 * (1. - at);
                line.bg(gpui::Rgba {
                    r: mix(base.r, color.r),
                    g: mix(base.g, color.g),
                    b: mix(base.b, color.b),
                    a: 0.94,
                })
            });
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(15.))
            .font_family("Inter")
            .text_color(TEXT.rgb())
            .child(line)
    }
}

/// Above fullscreen windows where the compositor lets an app ask for that.
fn kind() -> WindowKind {
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
        return WindowKind::LayerShell(LayerShellOptions {
            namespace: "veyveytool-osd".into(),
            layer: Layer::Overlay,
            anchor: Anchor::TOP,
            margin: Some((px(48.), px(0.), px(0.), px(0.))),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        });
    }
    WindowKind::PopUp
}

impl Desktop {
    /// `icon` says what it is about, and gives way to a cross for an error.
    pub(super) fn show_osd(
        &mut self,
        icon: &'static str,
        text: String,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        let accent = ACCENT.get();
        #[cfg(feature = "overlay")]
        if let Some(game) = self.panel_game()
            && game_message::show(
                game,
                &text,
                is_error,
                (&self.ui.look.themes.current().palette()).into(),
                game_message::SHORT,
            )
        {
            return;
        }
        if let Some(osd) = &mut self.ui.osd {
            if let Some(window) = osd.window {
                let shown = window.update(cx, |_, window, cx| {
                    osd.line.update(cx, |line, _| {
                        line.text = text.clone().into();
                        line.is_error = is_error;
                        line.icon = icon;
                        line.accent = accent;
                        line.count += 1;
                    });
                    window.refresh();
                });
                if shown.is_ok() {
                    osd._hide = Self::hide_osd(cx);
                    return;
                }
                self.ui.osd = None;
            } else {
                // Window is already opening asynchronously; update its line in place.
                osd.line.update(cx, |line, cx| {
                    line.text = text.clone().into();
                    line.is_error = is_error;
                    line.icon = icon;
                    line.accent = accent;
                    line.count += 1;
                    cx.notify();
                });
                osd._hide = Self::hide_osd(cx);
                return;
            }
        }
        let line = cx.new(|_| Line {
            text: text.clone().into(),
            is_error,
            icon,
            accent,
            count: 0,
        });
        self.ui.osd = Some(Osd {
            line: line.clone(),
            window: None,
            _hide: Self::hide_osd(cx),
        });
        // Not while this is being drawn or updated.
        cx.spawn(async move |this, cx| {
            let root = line.clone();
            let opened = cx.update(|cx| {
                let size = size(px(WIDTH), px(HEIGHT));
                let mut bounds = Bounds::centered(None, size, cx);
                if let Some(display) = cx.primary_display() {
                    bounds.origin.y = display.bounds().origin.y + px(48.);
                }
                cx.open_window(
                    WindowOptions {
                        kind: kind(),
                        app_id: Some("veyveytool".into()),
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: None,
                        // The game keeps the keyboard.
                        focus: false,
                        is_movable: false,
                        is_resizable: false,
                        is_minimizable: false,
                        window_background: WindowBackgroundAppearance::Transparent,
                        inactive_frame_interval: None,
                        low_power_frame_interval: None,
                        ..Default::default()
                    },
                    move |window, _| {
                        // And the mouse.
                        window.set_input_region(Some(&[]));
                        root
                    },
                )
            });
            let _ = this.update(cx, |this, cx| match opened {
                Ok(window) => {
                    if let Some(osd) = &mut this.ui.osd
                        && osd.line == line
                    {
                        osd.window = Some(window.into());
                    } else {
                        // Already hidden or replaced while opening; close the stale window.
                        let handle: AnyWindowHandle = window.into();
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                }
                Err(_) => {
                    if this.ui.osd.as_ref().is_some_and(|osd| osd.line == line) {
                        this.ui.osd = None;
                    }
                    veyveytool_core::own::notify(&text, is_error);
                }
            });
        })
        .detach();
    }

    fn hide_osd(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOWN).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(osd) = this.ui.osd.take() {
                    // This task goes with it, so it can't be the last to act.
                    if let Some(window) = osd.window {
                        let _ = window.update(cx, |_, window, _| window.remove_window());
                    }
                    osd._hide.detach();
                }
            });
        })
    }
}
