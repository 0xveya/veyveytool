//! Home: one of five screens, chosen in its header.
mod bosses;
mod launcher;
mod recent;
mod runs;
mod status;
mod workspace;

pub(in crate::app) use status::processes_of;

use super::*;
use crate::app::home::{self as state, HomeAction};
use veyveytool_core::home::Screen;

/// From this width on, two columns fit beside each other.
const WIDE: f32 = 820.;

fn screen_icon(screen: Screen) -> &'static str {
    match screen {
        Screen::Runs => "hits",
        Screen::Recent => "play",
        Screen::Workspace => "dashboard",
        Screen::Bosses => "target",
        Screen::Launcher => "search",
    }
}

/// The name of a group of rows.
fn heading(text: impl Into<SharedString>) -> Div {
    muted(text)
        .text_size(dp(12.))
        .font_weight(FontWeight::MEDIUM)
}

/// One line when there's nothing to show, over what changes that.
fn nothing(text: &'static str, actions: impl IntoIterator<Item = Button>) -> Div {
    column()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_4()
        .p_6()
        .child(label(text).text_size(dp(18.)))
        .child(row().flex_wrap().justify_center().gap_2().children(actions))
}

impl Desktop {
    pub(super) fn home_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.start_saves(cx);
        #[cfg(feature = "inspector")]
        self.ensure_notes(cx);
        self.remember_boss(cx);
        let screen = self.home.settings.screen;
        let room = scale::units(window.viewport_size().width) - self.sidebar_width(window);
        let body = match screen {
            Screen::Runs => self.home_runs(room, window, cx),
            Screen::Recent => self.home_recent(room, cx),
            Screen::Workspace => self.home_panes(window, cx),
            Screen::Bosses => self.home_bosses(room, window, cx),
            Screen::Launcher => self.home_launcher(window, cx),
        };
        let header = page_header()
            .child(page_title("Home"))
            .child(self.home_switch(room, cx))
            .child(div().flex_1())
            .children((screen == Screen::Workspace).then(|| self.home_panes_menu(room, cx)))
            .child(self.home_status(room < WIDE, window, cx));
        #[cfg(feature = "launch")]
        let launch_feedback = self.launch_feedback(cx);
        #[cfg(not(feature = "launch"))]
        let launch_feedback: Option<AnyElement> = None;
        column()
            .flex_1()
            .child(header)
            .children(launch_feedback)
            .child(body)
            .into_any_element()
    }

    /// The screens Home can be.
    fn home_switch(&self, room: f32, cx: &Context<Self>) -> Div {
        const LABELS: f32 = 960.;
        let shown = self.home.settings.screen;
        let screens = Screen::ALL.map(|screen| {
            let is_shown = screen == shown;
            let action = Action::Home(HomeAction::Show(screen));
            let has_label = room >= LABELS || (is_shown && room >= 620.);
            let text = if has_label { screen.label() } else { "" };
            self.button(format!("home-{screen:?}"), text, action, true, cx)
                .ghost()
                .small()
                .selected(is_shown)
                .icon(icon(screen_icon(screen)).size(dp(16.)))
                .accessibility_label(screen.label())
                .when(!has_label, |button| button.tooltip(screen.label()))
        });
        row().flex_shrink_0().gap_0p5().children(screens)
    }

    /// Something that scrolls on its own and takes the room there is.
    fn home_scroll(&mut self, key: &'static str, content: impl IntoElement) -> Div {
        let scroll = self.ui.scrolls.entry(key.into()).or_default().clone();
        column().relative().flex_1().min_h_0().child(
            div()
                .id(key)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .vertical_scrollbar(&scroll)
                .child(content),
        )
    }
}
