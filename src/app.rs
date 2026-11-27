mod windows;

use crate::{
    appearance::Appearance,
    keybind::{Bindings, Shortcut},
    palette::{self, Palette},
    practice::{self, Practice, Section},
    sidebar::{Edit, Sidebar},
    starfield::Starfield,
};
use clap::ValueEnum;
use gubtool_bindings::Game;
use iced::{
    Background, Border, Color, Element, Fill, Size, Subscription, Task, Theme,
    keyboard::{self, Key, Modifiers, key::Named},
    widget::{
        Space, button, canvas, column, container, grid, mouse_area, row, rule, scrollable, stack,
        text,
    },
};
use std::time::Duration;

const SIDEBAR_WIDTH: f32 = 240.0;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, ValueEnum)]
pub enum Tab {
    #[default]
    Home,
    Practice,
    Saves,
    Settings,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Practice => "Practice",
            Self::Saves => "Saves",
            Self::Settings => "Settings",
        }
    }
}

struct App {
    main_window: iced::window::Id,
    panels: Vec<windows::Detached>,
    background: Vec<Practice>,
    dragged: Option<(practice::Context, practice::Pane)>,
    pointer_outside: bool,
    main_size: Size,
    window_revision: u64,
    tab: Tab,
    practice: Practice,
    sidebar: Sidebar,
    starfield: Starfield,
    editing_pins: bool,
    status: Option<String>,
    bindings: Bindings,
    palette: Option<Palette>,
    appearance: Appearance,
    modifiers: Modifiers,
}

#[derive(Clone, Debug)]
enum Message {
    WindowOpened(iced::window::Id),
    CloseWindow(iced::window::Id),
    Action(palette::Action),
    KeyPressed(iced::window::Id, Key, Modifiers, iced::event::Status),
    ModifiersChanged(Modifiers),
    TogglePalette,
    ChooseGame,
    Palette(palette::Message),
    EditPins,
    Sidebar(Edit),
    Practice(practice::Message),
    InContext(practice::Context, practice::Message),
    Pointer(iced::window::Id, iced::Point),
    PointerOutside(iced::window::Id, bool),
    PointerReleased(iced::window::Id),
    WindowResized(iced::window::Id, Size),
    WindowMoved(iced::window::Id, iced::Point),
    SaveWindows(u64),
}

pub fn run(tab: Tab, game: Option<Game>, section: Option<Section>) -> iced::Result {
    iced::daemon(
        move || {
            let mut status = None;
            let sidebar = Sidebar::load().unwrap_or_else(|error| {
                status = Some(format!("Load pins: {error:#}"));
                Sidebar::default()
            });
            let bindings = Bindings::load().unwrap_or_else(|error| {
                status = Some(format!("Load shortcuts: {error:#}"));
                Bindings::default()
            });
            let appearance = Appearance::load().unwrap_or_else(|error| {
                status = Some(format!("Load appearance: {error:#}"));
                Appearance::default()
            });
            let (main_window, open_window) = iced::window::open(iced::window::Settings {
                size: Size::new(1100.0, 720.0),
                min_size: Some(Size::new(680.0, 440.0)),
                exit_on_close_request: false,
                ..iced::window::Settings::default()
            });
            let mut app = App {
                main_window,
                panels: Vec::new(),
                background: Vec::new(),
                dragged: None,
                pointer_outside: false,
                main_size: Size::new(1100.0, 720.0),
                window_revision: 0,
                tab: Tab::Home,
                practice: Practice::default(),
                sidebar,
                starfield: Starfield::default(),
                editing_pins: false,
                bindings,
                palette: None,
                appearance,
                modifiers: Modifiers::empty(),
                status: None,
            };
            let game = game.map(|game| {
                app.practice
                    .update(practice::Message::Game(game))
                    .map(Message::Practice)
            });
            let open = section.map_or(palette::Action::Tab(tab), palette::Action::Feature);
            let open = app.action(open);
            if app.status.is_none() {
                app.status = status;
            }
            let restored = app.restore_windows();
            (
                app,
                Task::batch(game.into_iter().chain([
                    open,
                    open_window.map(Message::WindowOpened),
                    restored,
                ])),
            )
        },
        App::update,
        App::window_view,
    )
    .subscription(App::subscription)
    .title(|app: &App, window| {
        if let Some(panel) = app.panels.iter().find(|panel| panel.id == window) {
            return format!(
                "{} · {} · veyveytool",
                panel.context.game,
                panel.pane.label()
            );
        }
        if app.tab == Tab::Practice {
            format!(
                "{} · {} · veyveytool",
                app.practice.game(),
                app.practice.section().label()
            )
        } else {
            "veyveytool".into()
        }
    })
    .theme(|app: &App, _| app.appearance.theme())
    .run()
}

impl App {
    fn subscription(&self) -> Subscription<Message> {
        let keyboard = iced::event::listen_with(|event, status, id| match event {
            iced::Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modifiers,
                repeat: false,
                ..
            }) => Some(Message::KeyPressed(id, key, modifiers, status)),
            iced::Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                Some(Message::ModifiersChanged(modifiers))
            }
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                Some(Message::Pointer(id, position))
            }
            iced::Event::Mouse(iced::mouse::Event::CursorLeft) => {
                Some(Message::PointerOutside(id, true))
            }
            iced::Event::Mouse(iced::mouse::Event::CursorEntered) => {
                Some(Message::PointerOutside(id, false))
            }
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
                Some(Message::PointerReleased(id))
            }
            iced::Event::Window(iced::window::Event::Moved(point)) => {
                Some(Message::WindowMoved(id, point))
            }
            iced::Event::Window(iced::window::Event::Resized(size)) => {
                Some(Message::WindowResized(id, size))
            }
            iced::Event::Window(iced::window::Event::Unfocused) => {
                Some(Message::ModifiersChanged(Modifiers::empty()))
            }
            _ => None,
        });
        let practice = if self.practice.is_connected() {
            iced::time::every(Duration::from_millis(250))
                .map(|_| Message::Practice(practice::Message::Tick))
        } else {
            Subscription::none()
        };
        let target = if self.practice.is_connected()
            && (self.practice.section() == Section::Target || !self.panels.is_empty())
        {
            iced::time::every(Duration::from_millis(100))
                .map(|_| Message::Practice(practice::Message::TargetTick))
        } else {
            Subscription::none()
        };
        Subscription::batch([
            keyboard,
            practice,
            target,
            iced::window::close_requests().map(Message::CloseWindow),
        ])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WindowOpened(_id) => Task::none(),
            Message::CloseWindow(id) => {
                if id == self.main_window {
                    self.save_windows();
                    if let Err(error) = self.practice.flush_layouts() {
                        eprintln!("Save pane layouts: {error:#}");
                    }
                    for model in &mut self.background {
                        if let Err(error) = model.flush_layouts() {
                            eprintln!("Save pane layouts: {error:#}");
                        }
                    }
                    iced::exit()
                } else {
                    self.close_detached(id)
                }
            }
            Message::Action(action) => self.action(action),
            Message::KeyPressed(id, key, modifiers, status) => {
                if id == self.main_window || key == Key::Named(Named::Escape) {
                    self.key(key, modifiers, status)
                } else {
                    Task::none()
                }
            }
            Message::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers;
                Task::none()
            }
            Message::TogglePalette => self.toggle_palette(),
            Message::ChooseGame => self.open_palette("@"),
            Message::Palette(message) => self.update_palette(message),
            Message::Practice(message) => self.update_practice(message),
            Message::InContext(context, message) => self.update_context(context, message),
            Message::Pointer(id, point) => {
                if id == self.main_window {
                    self.pointer_outside = point.x < 0.0
                        || point.y < 0.0
                        || point.x >= self.main_size.width
                        || point.y >= self.main_size.height;
                }
                Task::none()
            }
            Message::PointerOutside(id, outside) => {
                if id == self.main_window {
                    self.pointer_outside = outside;
                }
                Task::none()
            }
            Message::WindowResized(id, size) => {
                if id == self.main_window {
                    self.main_size = size;
                } else if let Some(window) = self.panels.iter_mut().find(|window| window.id == id) {
                    window.size = size;
                    return self.schedule_window_save();
                }
                Task::none()
            }
            Message::WindowMoved(id, point) => {
                if let Some(window) = self.panels.iter_mut().find(|window| window.id == id) {
                    window.position = Some(point);
                    return self.schedule_window_save();
                }
                Task::none()
            }
            Message::SaveWindows(revision) => {
                if revision == self.window_revision {
                    self.save_windows();
                }
                Task::none()
            }
            Message::PointerReleased(id) => {
                if id == self.main_window
                    && self.pointer_outside
                    && let Some((context, pane)) = self.dragged.take()
                {
                    return self.open_detached(context, pane);
                }
                self.dragged = None;
                Task::none()
            }
            Message::EditPins => {
                self.editing_pins = !self.editing_pins;
                Task::none()
            }
            Message::Sidebar(edit) => {
                self.edit_pins(edit);
                Task::none()
            }
        }
    }

    fn key(
        &mut self,
        key: Key,
        modifiers: Modifiers,
        status: iced::event::Status,
    ) -> Task<Message> {
        if modifiers == Modifiers::CTRL && matches!(key.as_ref(), Key::Character("k" | "K")) {
            return self.toggle_palette();
        }
        if modifiers == Modifiers::CTRL
            && let Some((_, section)) =
                self.sidebar
                    .pins()
                    .iter()
                    .copied()
                    .enumerate()
                    .find(|(index, section)| {
                        section.available(self.practice.game())
                            && self
                                .bindings
                                .pin(*index)
                                .is_some_and(|shortcut| shortcut.matches(&key, modifiers))
                    })
        {
            self.palette = None;
            return self.action(palette::Action::Feature(section));
        }
        if self.tab == Tab::Practice && modifiers == Modifiers::CTRL {
            match key.as_ref() {
                Key::Named(Named::PageUp) => {
                    return self.update_practice(practice::Message::Section(
                        self.practice.next_section(true),
                    ));
                }
                Key::Named(Named::PageDown) => {
                    return self.update_practice(practice::Message::Section(
                        self.practice.next_section(false),
                    ));
                }
                _ => {}
            }
        }
        if self.palette.is_some() {
            return match key.as_ref() {
                Key::Named(Named::Escape) => self.update_palette(palette::Message::Close),
                Key::Named(Named::ArrowUp) => self.update_palette(palette::Message::Move(-1)),
                Key::Named(Named::ArrowDown) => self.update_palette(palette::Message::Move(1)),
                _ => Task::none(),
            };
        }
        if key == Key::Named(Named::Escape) {
            self.dragged = None;
            let canceled = self.practice.cancel_drag();
            let mut background_canceled = false;
            for model in &mut self.background {
                background_canceled |= model.cancel_drag();
            }
            if canceled || background_canceled {
                return Task::none();
            }
        }
        let local_search = match (key.as_ref(), modifiers) {
            (Key::Character("f" | "F"), Modifiers::CTRL) => true,
            (Key::Character("/"), mods) if mods.is_empty() => {
                status == iced::event::Status::Ignored
            }
            _ => false,
        };
        if local_search {
            if self.tab == Tab::Practice
                && let Some(input) = self.practice.search_input()
            {
                return self
                    .practice
                    .update(practice::Message::FocusSearch(input))
                    .map(Message::Practice);
            }
            return self.open_palette("");
        }
        if self.tab == Tab::Practice {
            match (key.as_ref(), modifiers) {
                (Key::Named(Named::Tab), mods)
                    if mods == Modifiers::CTRL || mods == (Modifiers::CTRL | Modifiers::SHIFT) =>
                {
                    return self.practice.cycle_feature_tab().map(Message::Practice);
                }
                (Key::Named(Named::F6), mods) if mods.is_empty() || mods == Modifiers::SHIFT => {
                    return self.practice.cycle_browser_pane().map(Message::Practice);
                }
                (Key::Named(key), mods)
                    if mods.is_empty() && status == iced::event::Status::Ignored =>
                {
                    let distance = match key {
                        Named::ArrowUp => Some(-40.0),
                        Named::ArrowDown => Some(40.0),
                        Named::PageUp => Some(-240.0),
                        Named::PageDown => Some(240.0),
                        _ => None,
                    };
                    if let Some(distance) = distance {
                        return self.practice.scroll_detail(distance).map(Message::Practice);
                    }
                }
                _ => {}
            }
        }
        if modifiers.is_empty() {
            match key.as_ref() {
                Key::Named(Named::F1) => {
                    return self.action(palette::Action::Feature(Section::Help));
                }
                Key::Named(Named::F12) => return self.open_palette("theme"),
                _ => {}
            }
        }
        status
            .eq(&iced::event::Status::Ignored)
            .then(|| self.bindings.find(&key, modifiers))
            .flatten()
            .map_or_else(Task::none, |tab| self.action(palette::Action::Tab(tab)))
    }

    fn toggle_palette(&mut self) -> Task<Message> {
        if self.palette.take().is_some() {
            Task::none()
        } else {
            self.open_palette("")
        }
    }

    fn open_palette(&mut self, query: &str) -> Task<Message> {
        self.palette = Some(Palette::new(&self.practice, &self.sidebar, query));
        Task::batch([
            iced::widget::operation::focus(palette::INPUT),
            iced::widget::operation::move_cursor_to_end(palette::INPUT),
        ])
    }

    fn update_palette(&mut self, message: palette::Message) -> Task<Message> {
        let Some(open) = &mut self.palette else {
            return Task::none();
        };
        match message {
            palette::Message::Query(query) => {
                open.set_query(query);
                iced::widget::operation::scroll_to(
                    palette::RESULTS,
                    scrollable::AbsoluteOffset {
                        x: Some(0.0),
                        y: Some(0.0),
                    },
                )
            }
            palette::Message::Move(by) => {
                let y = open.move_by(by);
                iced::widget::operation::scroll_to(
                    palette::RESULTS,
                    scrollable::AbsoluteOffset {
                        x: Some(0.0),
                        y: Some(y),
                    },
                )
            }
            palette::Message::Hover(index) => {
                open.hover(index);
                Task::none()
            }
            palette::Message::Scope(prefix) => {
                open.set_query(prefix.into());
                Task::batch([
                    iced::widget::operation::focus(palette::INPUT),
                    iced::widget::operation::move_cursor_to_end(palette::INPUT),
                    iced::widget::operation::snap_to(
                        palette::RESULTS,
                        scrollable::RelativeOffset::START,
                    ),
                ])
            }
            palette::Message::Close => {
                self.palette = None;
                Task::none()
            }
            palette::Message::Run(action) => {
                self.palette = None;
                self.action(action)
            }
            palette::Message::RunSelected => {
                if let Some(action) = open.selected() {
                    self.palette = None;
                    self.action(action)
                } else {
                    Task::none()
                }
            }
        }
    }

    fn edit_pins(&mut self, edit: Edit) {
        match self.sidebar.edited(edit) {
            Ok(sidebar) => {
                self.sidebar = sidebar;
                self.status = None;
            }
            Err(error) => self.status = Some(format!("Save pins: {error:#}")),
        }
    }

    fn action(&mut self, action: palette::Action) -> Task<Message> {
        use palette::Action;
        self.status = None;
        let mut scan = false;
        let message = match action {
            Action::Tab(tab) => {
                scan = tab == Tab::Practice && self.tab != Tab::Practice;
                self.tab = tab;
                return if scan {
                    self.update_practice(practice::Message::Scan)
                } else {
                    Task::none()
                };
            }
            Action::Feature(section) => {
                scan = self.tab != Tab::Practice;
                self.tab = Tab::Practice;
                if !section.available(self.practice.game()) {
                    self.status = Some(format!(
                        "{} is unavailable for {}.",
                        section.label(),
                        self.practice.game()
                    ));
                    return Task::none();
                }
                practice::Message::Section(section)
            }
            Action::EventLog => {
                self.tab = Tab::Practice;
                practice::Message::EventLog(true)
            }
            Action::Reveal(resource) => {
                self.tab = Tab::Practice;
                practice::Message::Reveal(resource)
            }
            Action::FindControl(section, index) => {
                self.tab = Tab::Practice;
                practice::Message::FindControl(section, index)
            }
            Action::Game(game) => {
                if self.practice.can_switch_game() {
                    self.tab = Tab::Practice;
                    scan = true;
                }
                practice::Message::Game(game)
            }
            Action::Scan => {
                self.tab = Tab::Practice;
                practice::Message::Scan
            }
            Action::Attach(id) => {
                self.tab = Tab::Practice;
                practice::Message::Attach(id)
            }
            Action::Detach => practice::Message::Detach,
            Action::TogglePin(section) => {
                self.edit_pins(Edit::Toggle(section));
                return Task::none();
            }
            Action::Theme(appearance) => {
                match appearance.save() {
                    Ok(()) => self.appearance = appearance,
                    Err(error) => self.status = Some(format!("Save appearance: {error:#}")),
                }
                return Task::none();
            }
            Action::Terminal => {
                if let Err(error) = open_terminal() {
                    self.status = Some(format!("{error:#}"));
                }
                return Task::none();
            }
            Action::Copy(game, name, argument) => {
                self.status = Some(if argument == Some("VALUE") {
                    "Copied command. Replace VALUE with the argument for your hotkey.".into()
                } else {
                    "Copied desktop hotkey command.".into()
                });
                return iced::clipboard::write(palette::cli(game, name, argument));
            }
        };
        let update = self.update_practice(message);
        if scan {
            Task::batch([update, self.update_practice(practice::Message::Scan)])
        } else {
            update
        }
    }

    fn window_view(&self, window: iced::window::Id) -> Element<'_, Message> {
        if let Some(panel) = self.panels.iter().find(|panel| panel.id == window) {
            return self.detached_view(panel);
        }
        self.view()
    }

    fn view(&self) -> Element<'_, Message> {
        let mut pins = column![].spacing(3);
        for (index, &section) in self.sidebar.pins().iter().enumerate() {
            let active = self.tab == Tab::Practice && self.practice.section() == section;
            let available = section.available(self.practice.game());
            let label = if available {
                section.label().into()
            } else {
                format!("{} · unavailable", section.label())
            };
            pins = pins.push(self.link(
                label,
                active,
                palette::Action::Feature(section),
                available.then(|| self.bindings.pin(index)).flatten(),
            ));
        }
        if self.sidebar.pins().is_empty() {
            pins = pins.push(text("Pin a feature from Home.").size(13));
        }
        let show_ctrl = self.modifiers == Modifiers::CTRL;
        let command_button = button(
            row![
                text("Command palette").size(13).width(Fill),
                shortcut_badge("Ctrl+K", show_ctrl),
            ]
            .spacing(12)
            .align_y(iced::Center),
        )
        .width(Fill)
        .padding([10, 12])
        .style(|theme, status| {
            let mut style = list_button(theme, status, false);
            if style.background.is_none() {
                style.background = Some(Background::Color(Color::from_rgb8(25, 25, 31)));
            }
            style.border = Border {
                color: Color::from_rgb8(45, 44, 53),
                width: 1.0,
                radius: 6.0.into(),
            };
            style
        })
        .on_press(Message::TogglePalette);

        let sidebar_controls = container(
            column![
                text("veyveytool").size(17),
                command_button,
                column![
                    self.tab_link(Tab::Home),
                    self.tab_link(Tab::Practice),
                    self.tab_link(Tab::Saves)
                ]
                .spacing(3),
                rule::horizontal(1),
                scrollable(column![text("Practice pins").size(12), pins].spacing(8)).height(Fill),
                self.tab_link(Tab::Settings),
            ]
            .spacing(11),
        )
        .width(SIDEBAR_WIDTH)
        .height(Fill)
        .padding(14);
        let sidebar = stack![
            canvas(&self.starfield).width(SIDEBAR_WIDTH).height(Fill),
            sidebar_controls,
        ];

        let mut content = column![].spacing(10).width(Fill);
        if let Some(status) = &self.status {
            content = content.push(text(status).size(14));
        }
        let page: Element<'_, Message> = match self.tab {
            Tab::Home => self.home(),
            Tab::Practice => {
                let section = self.practice.section();
                let pin = if self.sidebar.contains(section) {
                    "Unpin feature"
                } else {
                    "Pin feature"
                };
                self.practice
                    .view(pin, show_ctrl)
                    .map(|message| match message {
                        practice::Message::TogglePin(section) => {
                            Message::Action(palette::Action::TogglePin(section))
                        }
                        practice::Message::OpenTerminal => {
                            Message::Action(palette::Action::Terminal)
                        }
                        _ => Message::Practice(message),
                    })
            }
            Tab::Saves => column![
                text("Saves").size(26),
                text("Save management is unavailable in this version.")
            ]
            .spacing(12)
            .into(),
            Tab::Settings => self.settings(),
        };
        content = content.push(page);
        let content = container(content).padding([14, 20]).width(Fill);
        let body: Element<'_, Message> = if self.tab == Tab::Practice {
            content.height(Fill).into()
        } else {
            scrollable(content).width(Fill).height(Fill).into()
        };
        let workspace = row![sidebar, body].height(Fill);
        if let Some(palette) = &self.palette {
            let backdrop =
                mouse_area(container(Space::new()).width(Fill).height(Fill).style(|_| {
                    container::Style {
                        background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.58))),
                        ..container::Style::default()
                    }
                }))
                .on_press(Message::Palette(palette::Message::Close));
            stack![
                workspace,
                backdrop,
                palette
                    .view(&self.bindings, &self.sidebar)
                    .map(Message::Palette)
            ]
            .into()
        } else {
            workspace.into()
        }
    }

    fn tab_link(&self, tab: Tab) -> Element<'_, Message> {
        self.link(
            tab.label().into(),
            self.tab == tab,
            palette::Action::Tab(tab),
            self.bindings.for_tab(tab),
        )
    }

    fn link(
        &self,
        name: String,
        active: bool,
        action: palette::Action,
        shortcut: Option<Shortcut>,
    ) -> Element<'_, Message> {
        let mut label = row![text(name).size(14).width(Fill)]
            .spacing(5)
            .align_y(iced::Center);
        if let Some(shortcut) = shortcut
            && shortcut.matches_modifiers(self.modifiers)
        {
            label = label.push(shortcut_badge(shortcut.to_string(), true));
        }
        button(label)
            .width(Fill)
            .height(34)
            .padding([5, 10])
            .style(move |theme, status| list_button(theme, status, active))
            .on_press(Message::Action(action))
            .into()
    }

    fn settings(&self) -> Element<'_, Message> {
        let themes = row(Appearance::ALL.map(|appearance| {
            button(text(appearance.label()).size(14))
                .padding([7, 12])
                .style(move |theme, status| {
                    list_button(theme, status, self.appearance == appearance)
                })
                .on_press(Message::Action(palette::Action::Theme(appearance)))
                .into()
        }))
        .spacing(6);
        let shortcut = |label, binding| {
            row![
                text(label).size(14).width(Fill),
                shortcut_badge(binding, false)
            ]
            .align_y(iced::Center)
        };
        let mut shortcuts = column![
            shortcut("Command palette", "Ctrl+K".into()),
            shortcut("Find in feature", "Ctrl+F".into()),
            shortcut("Find from workspace", "/".into()),
            shortcut("Jump to a Practice pin", "Ctrl+1–9".into()),
            shortcut("Switch Practice sections", "Ctrl+PgUp / PgDn".into()),
            shortcut("Switch feature tabs", "Ctrl+Tab".into()),
            shortcut("Switch browser panes", "F6".into()),
            shortcut("Help", "F1".into()),
            shortcut("Theme picker", "F12".into()),
        ]
        .spacing(8);
        for &tab in Tab::value_variants() {
            if let Some(binding) = self.bindings.for_tab(tab) {
                shortcuts = shortcuts.push(shortcut(tab.label(), binding.to_string()));
            }
        }
        column![
            text("Settings").size(25),
            rule::horizontal(1),
            text("Appearance").size(17),
            themes,
            rule::horizontal(1),
            text("Keyboard shortcuts").size(17),
            shortcuts,
            text("Change tab bindings with veyveytool keybind.").size(12),
        ]
        .spacing(12)
        .max_width(580)
        .into()
    }

    fn home(&self) -> Element<'_, Message> {
        let game = self.practice.game();
        let mut layout = column![
            row![
                text(game.to_string()).size(27).width(Fill),
                button(text("Switch game").size(13))
                    .style(control_button)
                    .on_press_maybe(
                        self.practice
                            .can_switch_game()
                            .then_some(Message::ChooseGame)
                    )
            ]
            .align_y(iced::Center),
            rule::horizontal(1),
            row![
                text(if self.editing_pins {
                    "Practice pins"
                } else {
                    "Practice features"
                })
                .size(18)
                .width(Fill),
                button(
                    text(if self.editing_pins {
                        "Done"
                    } else {
                        "Reorder pins"
                    })
                    .size(13)
                )
                .style(control_button)
                .on_press(Message::EditPins)
            ]
            .align_y(iced::Center),
        ]
        .spacing(12)
        .width(Fill);

        let pin_button = |section| {
            button(
                text(if self.sidebar.contains(section) {
                    "Unpin"
                } else {
                    "Pin"
                })
                .size(12),
            )
            .style(button::text)
            .padding([7, 9])
            .on_press(Message::Sidebar(Edit::Toggle(section)))
        };
        if self.editing_pins {
            for (index, &section) in self.sidebar.pins().iter().enumerate() {
                layout = layout.push(
                    row![
                        text(section.label()).size(14).width(Fill),
                        pin_button(section),
                        button("↑").style(control_button).on_press_maybe(
                            (index > 0).then_some(Message::Sidebar(Edit::Move(section, -1))),
                        ),
                        button("↓").style(control_button).on_press_maybe(
                            (index + 1 < self.sidebar.pins().len())
                                .then_some(Message::Sidebar(Edit::Move(section, 1))),
                        ),
                    ]
                    .spacing(6)
                    .align_y(iced::Center),
                );
            }
            if self.sidebar.pins().is_empty() {
                layout = layout.push(text("No pinned features.").size(14));
            }
        } else {
            layout = layout.push(
                grid(
                    Section::ALL
                        .into_iter()
                        .filter(|section| section.available(game))
                        .map(|section| {
                            let open = button(
                                column![
                                    text(section.label()).size(15),
                                    text(section.description())
                                        .size(12)
                                        .color(Color::from_rgb8(166, 164, 175)),
                                ]
                                .spacing(4),
                            )
                            .style(|theme, status| list_button(theme, status, false))
                            .width(Fill)
                            .height(Fill)
                            .padding([8, 10])
                            .on_press(Message::Action(palette::Action::Feature(section)));
                            container(row![open, pin_button(section)].align_y(iced::Center))
                                .height(74)
                                .width(Fill)
                                .padding(3)
                                .style(|_| container::Style {
                                    background: Some(Background::Color(Color::from_rgb8(
                                        19, 19, 22,
                                    ))),
                                    border: Border {
                                        color: Color::from_rgb8(40, 40, 46),
                                        width: 1.0,
                                        radius: 6.0.into(),
                                    },
                                    ..container::Style::default()
                                })
                                .into()
                        }),
                )
                .fluid(330)
                .height(iced::Shrink)
                .spacing(8),
            );
        }
        layout.into()
    }
}

fn open_terminal() -> anyhow::Result<()> {
    let binary = std::env::current_exe()?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        std::process::Command::new(binary)
            .arg("tui")
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()?;
        Ok(())
    }
    #[cfg(unix)]
    {
        for (terminal, flag) in [
            ("xdg-terminal-exec", "--"),
            ("foot", "--"),
            ("konsole", "-e"),
            ("gnome-terminal", "--"),
            ("kitty", "--"),
            ("alacritty", "-e"),
            ("xterm", "-e"),
        ] {
            if terminal == "foot" && std::env::var_os("WAYLAND_DISPLAY").is_none() {
                continue;
            }
            match std::process::Command::new(terminal)
                .args([flag])
                .arg(&binary)
                .arg("tui")
                .spawn()
            {
                Ok(mut child) => {
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    return Ok(());
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        anyhow::bail!("No terminal launcher found. Run 'veyveytool tui' in your terminal.")
    }
}

pub(crate) fn list_button(theme: &Theme, status: button::Status, active: bool) -> button::Style {
    let mut style = button::text(theme, status);
    style.border.radius = 5.0.into();
    if active {
        let accent = theme.palette().primary;
        style.background = Some(Background::Color(Color::from_rgb(
            0.09 + accent.r * 0.09,
            0.08 + accent.g * 0.09,
            0.09 + accent.b * 0.09,
        )));
        style.text_color = accent;
    } else if status == button::Status::Hovered {
        style.background = Some(Background::Color(Color::from_rgb8(29, 29, 32)));
    }
    style
}

pub(crate) fn shortcut_badge<'a, M: 'a>(
    label: impl iced::widget::text::IntoFragment<'a>,
    active: bool,
) -> Element<'a, M> {
    container(text(label).size(11).font(iced::Font::MONOSPACE))
        .padding([2, 5])
        .style(move |theme: &Theme| {
            let accent = theme.palette().primary;
            container::Style {
                text_color: Some(if active {
                    accent
                } else {
                    Color::from_rgb8(177, 174, 185)
                }),
                background: Some(Background::Color(Color::from_rgba(0.72, 0.70, 0.78, 0.10))),
                border: Border {
                    color: Color::from_rgba(0.72, 0.70, 0.78, 0.15),
                    width: 1.0,
                    radius: 4.0.into(),
                },
                ..container::Style::default()
            }
        })
        .into()
}

pub(crate) fn control_button(theme: &Theme, status: button::Status) -> button::Style {
    let mut style = list_button(theme, status, false);
    if style.background.is_none() {
        style.background = Some(Background::Color(Color::from_rgb8(31, 30, 34)));
    }
    if status == button::Status::Disabled {
        style.text_color = Color::from_rgb8(145, 140, 150);
    }
    style
}
