//! What keys do in the whole app: [`command`] says what a key means, and
//! [`Desktop::key`] does it.
use super::*;
use veyveytool_core::workspace::{BrowserPane, ListRow};

/// A key with its modifiers, as shortcuts name them.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pressed<'a> {
    key: &'a str,
    modifiers: Modifiers,
}

impl<'a> Pressed<'a> {
    fn new(keystroke: &'a gpui::Keystroke) -> Self {
        let raw_key = keystroke.key.as_str();
        let held = keystroke.modifiers;
        // GPUI folds Shift into punctuation when it normalizes keystrokes.
        let shifted = match raw_key {
            "!" => Some("1"),
            "@" => Some("2"),
            "#" => Some("3"),
            "$" => Some("4"),
            "%" => Some("5"),
            "^" => Some("6"),
            "&" => Some("7"),
            "*" => Some("8"),
            "(" => Some("9"),
            ")" => Some("0"),
            "<" => Some(","),
            _ => None,
        };
        let key = if held.control || held.alt || held.platform {
            shifted.unwrap_or(raw_key)
        } else {
            raw_key
        };
        let mut modifiers = Modifiers::empty();
        modifiers.set(Modifiers::CTRL, held.control);
        modifiers.set(Modifiers::ALT, held.alt);
        modifiers.set(Modifiers::SHIFT, held.shift || shifted.is_some());
        modifiers.set(Modifiers::LOGO, held.platform);
        Self { key, modifiers }
    }
}

/// What the meaning of a key depends on.
struct Screen<'a> {
    location: Location,
    bindings: &'a Bindings,
    /// The pages of the game that the sidebar shows.
    pages: &'a [Section],
    palette: Option<OpenPalette>,
}

#[derive(Clone, Copy)]
struct OpenPalette {
    rows: usize,
    selected: usize,
    /// It's one of bawa's windows, and its search has the focus.
    searching_window: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum KeyCommand {
    ZoomPane,
    /// Make the interface larger or smaller; `None` puts it back.
    Scale(Option<bool>),
    ToggleRail,
    OpenPalette(&'static str),
    PickTheme,
    ClosePalette,
    /// From the search of one of bawa's windows back to its list.
    LeaveSearch,
    PaletteMove(isize),
    PaletteRun(usize),
    SearchHistory,
    /// The picker of notes, by name or by what's in them.
    FindNote {
        in_text: bool,
    },
    Tab(Tab),
    Feature(Section),
    /// Go to the page before or after this one.
    History {
        back: bool,
    },
    Find,
    /// Escape, with no palette open.
    Cancel,
    FindWorkspace,
    SwitchLibrary,
    FocusPane {
        back: bool,
    },
    /// Pop the focused pane out, or dock it again from its own window.
    MovePane,
}

/// What Ctrl+D and Ctrl+U move by in lists, like in bawa and in vim.
const HALF_PAGE: isize = 5;

/// The rows a key moves the palette's selection by: those of bawa's fuzzy
/// finder, and pages.
fn palette_step(Pressed { key, modifiers }: Pressed) -> Option<isize> {
    match key {
        "n" if modifiers == Modifiers::CTRL => Some(1),
        "d" if modifiers == Modifiers::CTRL => Some(HALF_PAGE),
        "u" if modifiers == Modifiers::CTRL => Some(-HALF_PAGE),
        "p" if modifiers == Modifiers::CTRL => Some(-1),
        "tab" if modifiers == Modifiers::SHIFT => Some(-1),
        "down" | "tab" if modifiers.is_empty() => Some(1),
        "up" if modifiers.is_empty() => Some(-1),
        "pagedown" if modifiers.is_empty() => Some(7),
        "pageup" if modifiers.is_empty() => Some(-7),
        _ => None,
    }
}

fn command(pressed: Pressed, screen: &Screen) -> Option<KeyCommand> {
    let Pressed { key, modifiers } = pressed;
    let ctrl = modifiers == Modifiers::CTRL;
    match key {
        "space" if ctrl => return Some(KeyCommand::ZoomPane),
        "b" if ctrl => return Some(KeyCommand::ToggleRail),
        "0" if ctrl => return Some(KeyCommand::Scale(None)),
        "-" if ctrl => return Some(KeyCommand::Scale(Some(false))),
        // Where + needs Shift, it comes as itself, with Shift, or as the key
        // it's on.
        "+" | "=" if modifiers.contains(Modifiers::CTRL) && !modifiers.contains(Modifiers::ALT) => {
            return Some(KeyCommand::Scale(Some(true)));
        }
        "k" if ctrl => {
            return Some(match screen.palette {
                Some(_) => KeyCommand::ClosePalette,
                None => KeyCommand::OpenPalette(""),
            });
        }
        "k" if modifiers == (Modifiers::CTRL | Modifiers::SHIFT) => {
            return Some(KeyCommand::SearchHistory);
        }
        "n" | "f" if modifiers == (Modifiers::CTRL | Modifiers::SHIFT) => {
            return Some(KeyCommand::FindNote {
                in_text: key == "f",
            });
        }
        _ => {}
    }
    if screen.palette.is_some_and(|palette| palette.rows > 0)
        && let Some(amount) = palette_step(pressed)
    {
        return Some(KeyCommand::PaletteMove(amount));
    }
    if let Some(tab) = screen.bindings.find(key, modifiers) {
        return Some(KeyCommand::Tab(tab));
    }
    match (key, screen.palette) {
        ("o" | "i", _) if ctrl => Some(KeyCommand::History { back: key == "o" }),
        ("f", _) if ctrl => Some(KeyCommand::Find),
        ("escape", Some(palette)) if palette.searching_window => Some(KeyCommand::LeaveSearch),
        ("escape", Some(_)) => Some(KeyCommand::ClosePalette),
        ("enter", Some(palette)) => Some(KeyCommand::PaletteRun(palette.selected)),
        // The rest is for the page behind the palette.
        (_, Some(_)) => None,
        ("escape", None) => Some(KeyCommand::Cancel),
        _ => page_command(pressed, screen),
    }
}

/// What a key means while no palette is open.
fn page_command(Pressed { key, modifiers }: Pressed, screen: &Screen) -> Option<KeyCommand> {
    let ctrl = modifiers == Modifiers::CTRL;
    let ctrl_shift = modifiers == (Modifiers::CTRL | Modifiers::SHIFT);
    let FeatureContext { game, section } = screen.location.context;
    let practice = screen.location.tab == Tab::Practice;
    if modifiers == (Modifiers::ALT | Modifiers::SHIFT) {
        return Section::ALL
            .into_iter()
            .find(|s| {
                s.available(game) && veyveytool_core::keybind::feature(*s).matches(key, modifiers)
            })
            .map(KeyCommand::Feature);
    }
    if practice && key == "j" && (ctrl || ctrl_shift) {
        return Some(KeyCommand::FocusPane { back: ctrl_shift });
    }
    if ctrl && key == "p" {
        return Some(KeyCommand::FindWorkspace);
    }
    if ctrl && key.len() == 1 {
        return (screen.pages.iter().enumerate())
            .find(|(i, _)| {
                (screen.bindings.pin(*i)).is_some_and(|binding| binding.matches(key, modifiers))
            })
            .map(|(_, s)| KeyCommand::Feature(*s));
    }
    match key {
        "pageup" | "pagedown" if practice && ctrl => {
            neighbour(screen.pages, Some(section), key == "pageup").map(KeyCommand::Feature)
        }
        "tab" if practice && (ctrl || ctrl_shift) => match section {
            Section::Travel | Section::Items => Some(KeyCommand::SwitchLibrary),
            _ => None,
        },
        "f6" if practice
            && (modifiers.contains(Modifiers::CTRL)
                || matches!(section, Section::Travel | Section::Items)) =>
        {
            Some(KeyCommand::FocusPane {
                back: modifiers.contains(Modifiers::SHIFT),
            })
        }
        "o" if ctrl_shift => Some(KeyCommand::MovePane),
        "f1" => Some(KeyCommand::Feature(Section::Help)),
        "f12" => Some(KeyCommand::PickTheme),
        _ => None,
    }
}

/// The item before or after `current`, around the ends. One that isn't listed
/// counts as the first.
fn neighbour<T: Copy + PartialEq>(items: &[T], current: Option<T>, back: bool) -> Option<T> {
    let at = current
        .and_then(|current| items.iter().position(|item| *item == current))
        .unwrap_or(0);
    let by = if back { items.len().checked_sub(1)? } else { 1 };
    items.get((at + by).checked_rem(items.len())?).copied()
}

/// The other list of a library page.
fn other_library(library: Library) -> Library {
    match library {
        Library::Checkpoints => Library::Bosses,
        Library::Bosses => Library::Checkpoints,
        Library::Items => Library::Categories,
        Library::Categories => Library::Items,
    }
}

/// The place in `matched` that's `by` rows from the selected entry, or from
/// the first if that isn't listed, stopping at the ends.
pub(super) fn listed_from(matched: &[usize], selected: Option<usize>, by: isize) -> Option<usize> {
    let last = matched.len().checked_sub(1)?;
    let current = selected
        .and_then(|entry| matched.iter().position(|other| *other == entry))
        .unwrap_or(0);
    Some(current.saturating_add_signed(by).min(last))
}

fn scroll_by_rows(scroll: &ScrollHandle, rows: isize) {
    let offset = scroll.offset();
    scroll.set_offset(point(
        offset.x,
        (offset.y - px(rows as f32 * 40.)).min(px(0.)),
    ));
}

impl Desktop {
    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.note_dialog_open() {
            if event.keystroke.key == "escape" {
                self.note_file_action(notes::files::FileAction::Close, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.ui.wizard.is_some() {
            if event.keystroke.key == "escape" {
                self.close_wizard(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if self.capture_key(event, window, cx) {
            return;
        }
        let stopped = event.keystroke.key == "escape"
            && (cx.stop_active_drag(window) || self.cancel_canvas_drag());
        if stopped {
            self.saves.forget_drop();
            self.ui.reorder = None;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        #[cfg(feature = "lua")]
        if self.lua_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.saves_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        self.ui.hints.press();
        let pressed = Pressed::new(&event.keystroke);
        if self.home_key(pressed.key, pressed.modifiers, window, cx) {
            cx.stop_propagation();
            return;
        }
        #[cfg(feature = "unpacker")]
        if self.ui.palette.is_none() && self.unpack_key(pressed.key, pressed.modifiers, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.ui.palette.is_none() && self.edit_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.ui.palette.is_none() && self.canvas_key(pressed.key, pressed.modifiers, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        let pages: Vec<_> = self.ui.pins.pages(self.context().game).collect();
        let screen = Screen {
            location: self.workspace.location,
            bindings: &self.ui.bindings,
            pages: &pages,
            palette: self.ui.palette.as_ref().map(|palette| OpenPalette {
                rows: palette.rows(),
                selected: palette.selected,
                searching_window: palette.window.is_some() && !self.ui.focus.is_focused(window),
            }),
        };
        if let Some(command) = command(pressed, &screen)
            && self.run_key_command(command, window, cx)
        {
            cx.stop_propagation();
        }
    }

    /// `false` if there was nothing to do.
    fn run_key_command(
        &mut self,
        command: KeyCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let context = self.context();
        let action = match command {
            KeyCommand::ZoomPane => Action::ZoomPane(self.pane_to_zoom()),
            KeyCommand::ToggleRail => Action::Pin(PinEdit::ToggleRail),
            KeyCommand::OpenPalette(query) => Action::Palette(query.into()),
            KeyCommand::PickTheme => Action::Theme(themes::ThemeEdit::Pick),
            KeyCommand::ClosePalette => Action::ClosePalette,
            KeyCommand::PaletteMove(amount) => Action::PaletteMove(amount),
            KeyCommand::PaletteRun(row) => Action::PaletteRun(row),
            KeyCommand::Tab(tab) => Action::Go(Destination::Tab(tab)),
            KeyCommand::Feature(section) => Action::Go(Destination::Feature(section)),
            KeyCommand::FindWorkspace => Action::WorkspacePicker,
            KeyCommand::SwitchLibrary => {
                Action::Library(context, other_library(self.workspace.feature().library))
            }
            KeyCommand::FindNote { in_text } => Action::FindNote { in_text },
            KeyCommand::MovePane => match self.moved_pane(window) {
                Some(action) => action,
                None => return false,
            },
            // Between the names of notes and what's in them.
            KeyCommand::Find if let Some(in_text) = self.finds_notes() => {
                Action::FindNote { in_text: !in_text }
            }
            KeyCommand::Find if let Some(field) = self.local_search() => {
                self.focus_field(field, window, cx);
                return true;
            }
            #[cfg(feature = "unpacker")]
            KeyCommand::Find
                if self.workspace.location.tab == Tab::Unpack
                    && self.focus_unpack_filter(window, cx) =>
            {
                return true;
            }
            KeyCommand::Find => Action::Palette(String::new()),
            KeyCommand::LeaveSearch => {
                window.focus(&self.ui.focus, cx);
                cx.notify();
                return true;
            }
            KeyCommand::SearchHistory => {
                self.open_palette("", true, window, cx);
                cx.notify();
                return true;
            }
            KeyCommand::History { back } => {
                self.step_history(back, window, cx);
                return true;
            }
            KeyCommand::Scale(to) => {
                let now = self.ui.scale;
                let scale = match to {
                    Some(true) => now.larger(),
                    Some(false) => now.smaller(),
                    None => Some(Default::default()),
                };
                if let Some(scale) = scale {
                    self.set_scale(scale, cx);
                }
                return true;
            }
            KeyCommand::Cancel => return self.cancel(window, cx),
            KeyCommand::FocusPane { back } => return self.focus_next_pane(back, window, cx),
        };
        self.action(action, window, cx);
        true
    }

    /// The pane under the pointer, else the focused one; none restores the
    /// layout of a zoomed one.
    fn pane_to_zoom(&mut self) -> Option<(panes::Scope, veyveytool_core::custom::Slot)> {
        if self.panes.zoomed.is_some() {
            return None;
        }
        self.panes.hovered_pane.get().or_else(|| {
            let context = self.context();
            let pane = self.workspace.ensure(context).focused?;
            Some((
                panes::Scope::Feature(context),
                veyveytool_core::custom::Slot::pane(context, pane),
            ))
        })
    }

    fn step_history(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.ui.palette = None;
        let cursor = self.workspace.cursor;
        let next = if back {
            cursor.checked_sub(1)
        } else {
            Some(cursor + 1).filter(|i| *i < self.workspace.history.len())
        };
        if let Some(index) = next {
            self.open_history(index);
        }
        if let Some(index) = self.workspace.feature().focused_field {
            self.focus_field(Field::Control(index), window, cx);
        } else {
            window.focus(&self.ui.focus, cx);
        }
        cx.notify();
    }

    /// Stop a drag, naming a strat, asking whether to delete fights, an edit of a
    /// category or shortcut, or the settings, whichever is on top.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        #[cfg(feature = "launch")]
        if self.game_launch.close_popover() {
            window.focus(&self.ui.focus, cx);
            cx.notify();
            return true;
        }
        if self.panes.drag.take().is_some() || self.panes.resize.take().is_some() {
            cx.notify();
            return true;
        }
        let on_fights = self.workspace.location.tab == Tab::Practice
            && self.context().section == Section::Fights;
        #[cfg(feature = "inspector")]
        let is_naming = self.cancel_name();
        #[cfg(not(feature = "inspector"))]
        let is_naming = false;
        if is_naming || on_fights && self.fights.cancel() {
            window.focus(&self.ui.focus, cx);
            cx.notify();
            return true;
        }
        if self.cancel_edit(window, cx) {
            self.ui.measure += 1;
            cx.notify();
            return true;
        }
        if self.cancel_group() || std::mem::take(&mut self.panes.arranging) {
            self.ui.measure += 1;
            cx.notify();
            return true;
        }
        if self.workspace.location.tab == Tab::Hits {
            return self.close_hits_side(window, cx);
        }
        if self.workspace.location.tab != Tab::Settings {
            return false;
        }
        let editing_shortcut = self.hotkeys.ds1_edit.take().is_some()
            || self
                .hotkeys
                .capture_fields
                .values()
                .any(|focus| focus.is_focused(window));
        if editing_shortcut {
            self.hotkeys.capture_error = None;
            window.focus(&self.ui.focus, cx);
        } else if self.let_go_of_wheel(window, cx) || self.hits.close_wheel() {
            window.focus(&self.ui.focus, cx);
        } else if self.settings.is_searched() {
            self.settings.query.clear();
            window.focus(&self.ui.focus, cx);
        } else {
            let location = self.workspace.settings_return.take().unwrap_or(Location {
                tab: Tab::Home,
                context: self.context(),
            });
            self.go(location);
        }
        cx.notify();
        true
    }

    fn focus_next_pane(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(next) = self.pane_beside(back) else {
            return false;
        };
        self.workspace.feature_mut().focused = Some(next);
        window.focus(&self.ui.focus, cx);
        cx.notify();
        true
    }

    /// The pane after the one in use, or before it. None if there's no other.
    pub(super) fn pane_beside(&self, back: bool) -> Option<Pane> {
        let feature = self.workspace.feature();
        let panes = feature.layout.as_ref()?.values();
        neighbour(&panes, feature.focused, back).filter(|next| Some(*next) != feature.focused)
    }

    fn moved_pane(&self, window: &Window) -> Option<Action> {
        if let Some((context, pane)) = self.detached_in(window) {
            return Some(Action::Dock(context, pane));
        }
        if self.workspace.location.tab != Tab::Practice {
            return None;
        }
        let feature = self.workspace.feature();
        let panes = feature.layout.as_ref()?.values();
        let pane = feature
            .focused
            .filter(|pane| panes.contains(pane))
            .or_else(|| panes.first().copied())?;
        Some(Action::PopOut(self.context(), pane))
    }

    pub(super) fn local_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = event.keystroke.modifiers;
        let is_half_page = modifiers == gpui::Modifiers::control();
        if self.ui.wizard.is_some() {
            return;
        }
        if (modifiers != gpui::Modifiers::default() && !is_half_page) || Self::typing(window) {
            return;
        }
        let key = match event.keystroke.key.as_str() {
            key @ ("d" | "u") if is_half_page => key,
            _ if is_half_page => return,
            "d" | "u" => return,
            key => key,
        };
        if key == "/" {
            #[cfg(feature = "unpacker")]
            if self.workspace.location.tab == Tab::Unpack && self.focus_unpack_filter(window, cx) {
                cx.stop_propagation();
                return;
            }
            match self.local_search() {
                Some(field) => self.focus_field(field, window, cx),
                None => self.open_palette("", false, window, cx),
            }
            cx.stop_propagation();
            return;
        }
        let practice = self.workspace.location.tab == Tab::Practice;
        if practice
            && let Some(Pane::Fights(pane)) = self.workspace.feature().focused
            && self.fights_key(pane, key)
        {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let amount = match key {
            "up" => -1,
            "down" => 1,
            "pageup" => -6,
            "pagedown" => 6,
            "u" => -HALF_PAGE,
            "d" => HALF_PAGE,
            _ => return,
        };
        if !practice {
            return;
        }
        let context = self.context();
        let feature = self.workspace.feature_mut();
        match feature.focused {
            Some(Pane::Browser(BrowserPane::List)) => {
                if let Some(next) = listed_from(&feature.matched, feature.selected, amount) {
                    let index = feature.matched[next];
                    feature.select(Some(index));
                    let row = ListRow::Entry(index);
                    let next = feature.rows.iter().position(|other| *other == row);
                    let next = next.unwrap_or(0);
                    if let Some(scroll) = self.ui.lists.get(&format!("{context:?}")) {
                        scroll.scroll_to_item(next, ScrollStrategy::Center);
                    }
                }
            }
            Some(Pane::Browser(BrowserPane::Detail)) => {
                if let Some(scroll) = self.ui.scrolls.get(&format!("details-{context:?}")) {
                    scroll_by_rows(scroll, amount);
                }
            }
            Some(Pane::Control(pane)) => {
                let key = format!("controls-{context:?}-{pane:?}");
                if let Some(scroll) = self.ui.scrolls.get(&key) {
                    scroll_by_rows(scroll, amount);
                }
            }
            _ => {}
        }
        cx.stop_propagation();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Bindings, FeatureContext, Game, KeyCommand, Location, Modifiers, OpenPalette, Pressed,
        Screen, Section, Tab, command, listed_from, neighbour,
    };
    use gpui_kit::Keystroke;

    const PAGES: [Section; 3] = [Section::Player, Section::Items, Section::Travel];

    fn at(tab: Tab, section: Section) -> Location {
        Location {
            tab,
            context: FeatureContext {
                game: Game::EldenRing,
                section,
            },
        }
    }

    fn press(
        keys: &'static str,
        location: Location,
        palette: Option<OpenPalette>,
    ) -> Option<KeyCommand> {
        let keystroke = Keystroke::parse(keys).unwrap();
        let bindings = Bindings::default();
        let screen = Screen {
            location,
            bindings: &bindings,
            pages: &PAGES,
            palette,
        };
        command(Pressed::new(&keystroke), &screen)
    }

    #[test]
    fn shifted_punctuation_is_the_key_it_is_on() {
        let pressed = |key: &str, control| {
            let mut keystroke = Keystroke::parse("a").unwrap();
            keystroke.key = key.into();
            keystroke.modifiers.control = control;
            let pressed = Pressed::new(&keystroke);
            (pressed.key.to_owned(), pressed.modifiers)
        };
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
        assert_eq!(pressed("@", true), ("2".into(), ctrl_shift));
        assert_eq!(pressed("<", true), (",".into(), ctrl_shift));
        // Typed, it stays what it is.
        assert_eq!(pressed("@", false), ("@".into(), Modifiers::SHIFT));
        assert_eq!(pressed("2", true), ("2".into(), Modifiers::CTRL));
    }

    #[test]
    fn an_open_palette_takes_the_keys_of_the_page() {
        let page = at(Tab::Practice, Section::Travel);
        let palette = |rows| {
            Some(OpenPalette {
                rows,
                selected: 2,
                searching_window: false,
            })
        };
        let open = |keys| press(keys, page, palette(5));
        let closed = |keys| press(keys, page, None);
        assert_eq!(open("ctrl-p"), Some(KeyCommand::PaletteMove(-1)));
        assert_eq!(closed("ctrl-p"), Some(KeyCommand::FindWorkspace));
        assert_eq!(open("shift-tab"), Some(KeyCommand::PaletteMove(-1)));
        assert_eq!(open("pagedown"), Some(KeyCommand::PaletteMove(7)));
        assert_eq!(open("enter"), Some(KeyCommand::PaletteRun(2)));
        assert_eq!(closed("enter"), None);
        assert_eq!(open("f1"), None);
        assert_eq!(closed("f1"), Some(KeyCommand::Feature(Section::Help)));
        assert_eq!(closed("f12"), Some(KeyCommand::PickTheme));
        assert_eq!(open("ctrl-k"), Some(KeyCommand::ClosePalette));
        assert_eq!(closed("ctrl-k"), Some(KeyCommand::OpenPalette("")));
        // Shortcuts between tabs work over it.
        assert_eq!(open("alt-1"), Some(KeyCommand::Tab(Tab::Home)));
        // There's nothing to move through.
        assert_eq!(press("ctrl-p", page, palette(0)), None);
    }

    #[test]
    fn escape_leaves_one_thing_at_a_time() {
        let page = at(Tab::Settings, Section::Player);
        let palette = |searching_window| {
            Some(OpenPalette {
                rows: 1,
                selected: 0,
                searching_window,
            })
        };
        let escape = |palette| press("escape", page, palette);
        assert_eq!(escape(palette(true)), Some(KeyCommand::LeaveSearch));
        assert_eq!(escape(palette(false)), Some(KeyCommand::ClosePalette));
        assert_eq!(escape(None), Some(KeyCommand::Cancel));
    }

    #[test]
    fn numbers_open_pins_that_the_game_has() {
        let page = at(Tab::Home, Section::Player);
        let ctrl = |keys| press(keys, page, None);
        assert_eq!(ctrl("ctrl-2"), Some(KeyCommand::Feature(Section::Items)));
        assert_eq!(ctrl("ctrl-4"), None);
        assert_eq!(ctrl("ctrl-0"), Some(KeyCommand::Scale(None)));
        assert_eq!(ctrl("ctrl-="), Some(KeyCommand::Scale(Some(true))));
        assert_eq!(ctrl("ctrl-shift-+"), Some(KeyCommand::Scale(Some(true))));
        assert_eq!(ctrl("ctrl--"), Some(KeyCommand::Scale(Some(false))));
        assert_eq!(ctrl("-"), None);
        assert_eq!(ctrl("2"), None);
    }

    #[test]
    fn pages_go_around_only_in_practice() {
        let (first, last) = (PAGES[0], PAGES[PAGES.len() - 1]);
        let go = |keys, tab, section| press(keys, at(tab, section), None);
        assert_eq!(
            go("ctrl-pageup", Tab::Practice, first),
            Some(KeyCommand::Feature(last))
        );
        assert_eq!(
            go("ctrl-pagedown", Tab::Practice, last),
            Some(KeyCommand::Feature(first))
        );
        assert_eq!(go("ctrl-pagedown", Tab::Home, first), None);
    }

    #[test]
    fn keys_for_lists_and_panes_depend_on_the_page() {
        let go = |keys, section| press(keys, at(Tab::Practice, section), None);
        assert_eq!(go("ctrl-tab", Section::Events), None);
        assert_eq!(
            go("ctrl-shift-tab", Section::Items),
            Some(KeyCommand::SwitchLibrary)
        );
        assert_eq!(go("ctrl-tab", Section::Player), None);
        let forward = Some(KeyCommand::FocusPane { back: false });
        assert_eq!(go("f6", Section::Items), forward);
        assert_eq!(go("f6", Section::Player), None);
        assert_eq!(go("ctrl-f6", Section::Player), forward);
        assert_eq!(go("ctrl-j", Section::Player), forward);
        assert_eq!(
            go("ctrl-shift-j", Section::Player),
            Some(KeyCommand::FocusPane { back: true })
        );
        assert_eq!(
            press("ctrl-j", at(Tab::Settings, Section::Player), None),
            None
        );
        assert_eq!(
            go("shift-f6", Section::Items),
            Some(KeyCommand::FocusPane { back: true })
        );
        assert_eq!(
            go("ctrl-o", Section::Player),
            Some(KeyCommand::History { back: true })
        );
        assert_eq!(
            go("ctrl-shift-o", Section::Player),
            Some(KeyCommand::MovePane)
        );
    }

    #[test]
    fn neighbours_go_around_the_ends() {
        let items = ['a', 'b', 'c'];
        assert_eq!(neighbour(&items, Some('c'), false), Some('a'));
        assert_eq!(neighbour(&items, Some('a'), true), Some('c'));
        assert_eq!(neighbour(&items, None, false), Some('b'));
        assert_eq!(neighbour(&items, Some('z'), true), Some('c'));
        assert_eq!(neighbour(&['a'], Some('a'), true), Some('a'));
        assert_eq!(neighbour::<char>(&[], None, false), None);
        assert_eq!(neighbour::<char>(&[], None, true), None);
    }

    #[test]
    fn arrows_stop_at_the_ends_of_what_matches() {
        let matched = [4, 7, 9];
        assert_eq!(listed_from(&matched, Some(7), 1), Some(2));
        assert_eq!(listed_from(&matched, Some(9), 6), Some(2));
        assert_eq!(listed_from(&matched, Some(4), -6), Some(0));
        // Filtered out since it was selected.
        assert_eq!(listed_from(&matched, Some(5), 1), Some(1));
        assert_eq!(listed_from(&[], Some(4), 1), None);
    }
}
