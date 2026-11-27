mod backend;
pub use browser::{Resource, resources};
mod browser;
mod catalog;
mod diagnostics;
mod drag_label;
mod events;
mod layout;
mod reflow;
mod tab_strip;
mod target;
pub use browser::Message as BrowserMessage;
pub use browser::Pane as BrowserPane;
pub use target::Panel;
pub use workspace::Action as WorkspaceAction;
pub use workspace::Pane as ControlPane;
mod utility;
mod workspace;

use crate::app::{control_button, shortcut_badge};
use clap::ValueEnum;
use gubtool_bindings::{
    Command, GAMES, Game, attached, bloodborne, darksouls2, darksouls3, eldenring,
};
use iced::{
    Color, Element, Fill, Task,
    widget::{
        Space, button, column, container, pane_grid, pick_list, row, rule, scrollable, text,
        text_input, toggler,
    },
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Section {
    #[default]
    Player,
    Target,
    Travel,
    Items,
    Events,
    Utility,
    AttachOptions,
    Diagnostics,
    Help,
}

impl Section {
    pub const ALL: [Self; 9] = [
        Self::Player,
        Self::Target,
        Self::Travel,
        Self::Items,
        Self::Events,
        Self::Utility,
        Self::AttachOptions,
        Self::Diagnostics,
        Self::Help,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Player => "Player",
            Self::Target => "Target",
            Self::Travel => "Travel",
            Self::Items => "Items",
            Self::Events => "Events",
            Self::Utility => "Utility",
            Self::AttachOptions => "Attach options",
            Self::Diagnostics => "Diagnostics",
            Self::Help => "Help",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Player => "Stats and modifiers",
            Self::Target => "Inspect the locked-on target",
            Self::Travel => "Bosses and checkpoints",
            Self::Items => "Catalog and spawn options",
            Self::Events => "Flags and event log",
            Self::Utility => "Menus and game settings",
            Self::AttachOptions => "Options applied when attaching",
            Self::Diagnostics => "Process and connection information",
            Self::Help => "Keyboard shortcuts",
        }
    }

    pub fn available(self, game: Game) -> bool {
        match self {
            Self::Items => game != Game::Bloodborne,
            Self::AttachOptions => !catalog::attach_options(game).is_empty(),
            _ => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Context {
    pub game: Game,
    pub section: Section,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pane {
    Control(ControlPane),
    Browser(BrowserPane),
}

impl Pane {
    pub fn label(self) -> &'static str {
        match self {
            Self::Control(pane) => pane.label(),
            Self::Browser(BrowserPane::List) => "List",
            Self::Browser(BrowserPane::Detail) => "Details",
            Self::Browser(BrowserPane::Empty) => "Detached",
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    FocusSearch(&'static str),
    FocusPane(pane_grid::Pane),
    Reveal(Resource),
    FindControl(Section, usize),
    TogglePin(Section),
    OpenTerminal,
    CopyCli(usize),
    Increment(usize, i32),
    Game(Game),
    Section(Section),
    Scan,
    Scanned(Result<Vec<Process>, String>),
    Attach(u32),
    Connected(Result<String, String>),
    Detach,
    Filter(String),
    Input(usize, String),
    Execute(usize, bool),
    Browse(browser::Message),
    Log(events::Action),
    EventLog(bool),
    Utility(utility::Action),
    ActionComplete(Result<(), String>),
    Covenant(u8),
    Tick,
    TargetTick,
    PopOutPane(Pane),
    Workspace(workspace::Action),
    SaveLayout(u64),
}

#[derive(Debug, Clone)]
pub struct Process {
    pid: u32,
    game: Game,
    label: String,
}

pub struct Practice {
    game: Game,
    section: Section,
    processes: Vec<Process>,
    scanning: bool,
    scanned: bool,
    connecting: bool,
    connection: Option<String>,
    busy: bool,
    filter: String,
    inputs: Vec<String>,
    values: Vec<Option<String>>,
    browser: browser::Browser,
    events: events::Events,
    show_event_log: bool,
    utility: utility::Utility,
    target: Option<target::Target>,
    workspace: workspace::Workspace,
    layout_revision: u64,
    drag_epoch: u64,
    dragging: Option<pane_grid::Pane>,
    focused_pane: Option<pane_grid::Pane>,
    landing: Option<(usize, std::time::Instant)>,
    diagnostics: diagnostics::Diagnostics,
    status: String,
}

impl Default for Practice {
    fn default() -> Self {
        Self::for_context(Context {
            game: Game::EldenRing,
            section: Section::Player,
        })
    }
}

impl Practice {
    pub fn for_context(context: Context) -> Self {
        let mut practice = Self {
            game: context.game,
            section: context.section,
            processes: Vec::new(),
            scanning: false,
            scanned: false,
            connecting: false,
            connection: None,
            busy: false,
            filter: String::new(),
            inputs: Vec::new(),
            values: Vec::new(),
            browser: browser::Browser::default(),
            events: events::Events::new(context.game),
            show_event_log: false,
            utility: utility::Utility::new(context.game),
            target: None,
            workspace: workspace::Workspace::default(),
            layout_revision: 0,
            drag_epoch: 0,
            dragging: None,
            focused_pane: None,
            landing: None,
            diagnostics: diagnostics::Diagnostics::default(),
            status: String::new(),
        };
        let workspace_error = practice.workspace.load().err();
        let browser_error = practice.browser.load_layouts().err();
        practice.open(context.section);
        if let Some(error) = workspace_error.or(browser_error) {
            practice.status = format!("Load pane layout: {error:#}");
        }
        practice
    }

    pub fn context(&self) -> Context {
        Context {
            game: self.game,
            section: self.section,
        }
    }

    pub fn sync_processes_from(&mut self, source: &Self) {
        self.processes.clone_from(&source.processes);
        self.scanned = source.scanned;
    }

    pub fn action_status(&self) -> Option<&str> {
        if self.busy {
            Some("Working…")
        } else if self.status.is_empty() {
            None
        } else {
            Some(&self.status)
        }
    }

    pub fn connection_state(&self) -> (Option<String>, bool) {
        (self.connection.clone(), self.connecting)
    }

    pub fn sync_connection(&mut self, state: (Option<String>, bool)) {
        self.connection = state.0;
        self.connecting = state.1;
        if !self.is_connected() {
            self.target = None;
            self.values.fill(None);
        } else {
            self.refresh_values();
        }
    }

    pub fn pane_view(&self, pane: Pane) -> Element<'_, Message> {
        match pane {
            Pane::Control(pane) => self.pane_content(pane),
            Pane::Browser(pane) => self
                .browser
                .pane_view(pane, self.game, self.ready())
                .map(Message::Browse),
        }
    }

    pub fn restore_detached_layout(&mut self, panes: &[Pane]) {
        let controls = panes
            .iter()
            .filter_map(|pane| {
                if let Pane::Control(pane) = pane {
                    Some(*pane)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        let browser = panes
            .iter()
            .filter_map(|pane| {
                if let Pane::Browser(pane) = pane {
                    Some(*pane)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        if self.has_browser() {
            self.browser.restore_detached_layout(self.game, &browser);
        } else {
            self.workspace
                .restore_detached_layout(self.game, self.section, &controls);
        }
    }

    pub fn pane_at(&self, id: pane_grid::Pane, browser: bool) -> Option<Pane> {
        if browser {
            self.browser.pane_at(id).map(Pane::Browser)
        } else {
            self.workspace
                .state(self.game, self.section)
                .get(id)
                .copied()
                .map(Pane::Control)
        }
    }

    pub fn detach_pane(&mut self, pane: Pane) {
        match pane {
            Pane::Control(pane) => self.workspace.detach(self.game, self.section, pane),
            Pane::Browser(pane) => self.browser.detach(pane),
        }
        self.dragging = None;
        self.drag_epoch += 1;
        self.layout_revision += 1;
    }

    pub fn dock_pane(&mut self, pane: Pane) {
        match pane {
            Pane::Control(pane) => self.workspace.dock(self.game, self.section, pane),
            Pane::Browser(pane) => self.browser.dock(pane),
        }
        self.drag_epoch += 1;
        self.layout_revision += 1;
    }

    pub fn search_input(&self) -> Option<&'static str> {
        match self.section {
            Section::Items | Section::Travel => Some(browser::SEARCH),
            Section::Diagnostics | Section::Help => None,
            Section::Events if self.show_event_log => None,
            _ => Some("practice-control-search"),
        }
    }

    fn has_browser(&self) -> bool {
        matches!(self.section, Section::Items | Section::Travel)
    }

    pub fn next_section(&self, backwards: bool) -> Section {
        let sections: Vec<_> = Section::ALL
            .into_iter()
            .filter(|section| section.available(self.game))
            .collect();
        let current = sections
            .iter()
            .position(|section| *section == self.section)
            .unwrap_or(0);
        let next = if backwards {
            (current + sections.len() - 1) % sections.len()
        } else {
            (current + 1) % sections.len()
        };
        sections[next]
    }

    pub fn cycle_feature_tab(&mut self) -> Task<Message> {
        match self.section {
            Section::Items | Section::Travel => {
                self.update(Message::Browse(browser::Message::CycleLibrary))
            }
            Section::Events => self.update(Message::EventLog(!self.show_event_log)),
            _ => Task::none(),
        }
    }

    pub fn cycle_browser_pane(&mut self) -> Task<Message> {
        if self.has_browser() {
            self.browser.cycle_pane()
        } else {
            Task::none()
        }
    }

    pub fn cycle_pane(&mut self, backwards: bool) -> Task<Message> {
        if self.has_browser() {
            return self.browser.cycle_pane();
        }
        if matches!(self.section, Section::Diagnostics | Section::Help)
            || (self.section == Section::Events && self.show_event_log)
        {
            return Task::none();
        }
        let state = self.workspace.state(self.game, self.section);
        let panes: Vec<_> = workspace::pane_order(state)
            .into_iter()
            .filter(|id| state.get(*id) != Some(&workspace::Pane::Empty))
            .collect();
        if panes.is_empty() {
            return Task::none();
        }
        let index = self
            .focused_pane
            .and_then(|id| panes.iter().position(|pane| *pane == id));
        let next = match index {
            Some(index) if backwards => (index + panes.len() - 1) % panes.len(),
            Some(index) => (index + 1) % panes.len(),
            None if backwards => panes.len() - 1,
            None => 0,
        };
        let pane = panes[next];
        self.focused_pane = Some(pane);
        workspace::focus_first(workspace::pane_id(pane))
    }

    pub fn scroll_detail(&self, distance: f32) -> Task<Message> {
        if self.has_browser() {
            self.browser.scroll_detail(distance)
        } else if let Some(pane) = self.focused_pane {
            iced::widget::operation::scroll_by(
                format!("{}-scroll", workspace::pane_id(pane)),
                scrollable::AbsoluteOffset {
                    x: 0.0,
                    y: distance,
                },
            )
        } else {
            Task::none()
        }
    }

    pub fn field_id(index: usize) -> iced::widget::Id {
        format!("practice-field-{index}").into()
    }

    pub fn focus_label(game: Game, section: Section, id: &iced::widget::Id) -> Option<String> {
        catalog::controls(game, section)
            .iter()
            .enumerate()
            .find(|(index, _)| Self::field_id(*index) == *id)
            .map(|(_, command)| command.to_string())
    }

    pub fn restore_focus(&mut self, id: iced::widget::Id) -> Task<Message> {
        if let Some(index) = self
            .controls()
            .iter()
            .enumerate()
            .find_map(|(index, _)| (Self::field_id(index) == id).then_some(index))
        {
            self.filter = self.controls()[index].to_string();
            self.landing = Some((index, std::time::Instant::now()));
        }
        iced::widget::operation::focus(id)
    }

    pub fn control_names(&self) -> impl Iterator<Item = (Section, usize, String)> {
        Section::ALL
            .into_iter()
            .filter(|section| section.available(self.game))
            .flat_map(|section| {
                catalog::controls(self.game, section)
                    .iter()
                    .enumerate()
                    .map(move |(index, control)| (section, index, control.to_string()))
            })
    }

    pub fn game(&self) -> Game {
        self.game
    }

    pub fn section(&self) -> Section {
        self.section
    }

    pub fn can_switch_game(&self) -> bool {
        !self.connecting && !self.is_connected()
    }

    pub fn processes(&self) -> impl Iterator<Item = (u32, &str)> {
        self.processes
            .iter()
            .filter(move |process| process.game == self.game)
            .map(|process| (process.pid, process.label.as_str()))
    }

    pub fn is_connected(&self) -> bool {
        self.connection.is_some()
    }

    fn ready(&self) -> bool {
        self.is_connected() && !self.busy
    }

    fn editable(&self) -> bool {
        if self.section == Section::AttachOptions {
            !self.busy && !self.connecting
        } else {
            self.ready()
        }
    }

    fn controls(&self) -> &'static [Command] {
        catalog::controls(self.game, self.section)
    }

    fn open(&mut self, section: Section) {
        self.section = section;
        self.workspace.open(self.game, section);
        self.show_event_log = false;
        self.filter.clear();
        self.focused_pane = None;
        self.status.clear();
        self.inputs = vec![String::new(); self.controls().len()];
        self.values = vec![None; self.controls().len()];
        self.browser.open(self.game, section);
        self.refresh_values();
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning
    }

    pub fn process_snapshot(&self) -> Vec<Process> {
        self.processes.clone()
    }

    pub fn set_processes(&mut self, processes: Vec<Process>) {
        self.processes = processes;
        self.scanned = true;
    }

    pub fn scan_completed(&self) -> bool {
        self.scanned
    }

    pub fn scan(&mut self) -> Task<Message> {
        if self.connecting || self.is_connected() || self.scanning {
            return Task::none();
        }
        self.scanning = true;
        Task::perform(
            async {
                tokio::task::spawn_blocking(backend::scan)
                    .await
                    .map_err(|error| format!("Scan failed: {error}"))
            },
            Message::Scanned,
        )
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::FocusPane(pane) => self.focused_pane = Some(pane),
            Message::FocusSearch(input) => {
                if input == browser::SEARCH {
                    self.browser.focus_list();
                }
                return Task::batch([
                    iced::widget::operation::snap_to(
                        "practice-page",
                        scrollable::RelativeOffset::START,
                    ),
                    iced::widget::operation::focus(input),
                    iced::widget::operation::select_all(input),
                ]);
            }
            Message::Reveal(resource) if resource.section().available(self.game) => {
                self.open(resource.section());
                self.browser.reveal(self.game, resource);
                return Task::batch([
                    iced::widget::operation::snap_to(
                        "practice-page",
                        scrollable::RelativeOffset::START,
                    ),
                    iced::widget::operation::snap_to(
                        browser::LIST,
                        scrollable::RelativeOffset::START,
                    ),
                ]);
            }
            Message::FindControl(section, index) if section.available(self.game) => {
                if let Some(command) = catalog::controls(self.game, section).get(index) {
                    if self.section != section {
                        self.open(section);
                    }
                    self.filter = command.to_string();
                    self.landing = Some((index, std::time::Instant::now()));
                    return Task::batch([
                        iced::widget::operation::focus(Self::field_id(index)),
                        iced::widget::operation::snap_to(
                            "practice-page",
                            scrollable::RelativeOffset::START,
                        ),
                    ]);
                }
            }
            Message::Game(game) if !self.is_connected() && !self.connecting => {
                self.game = game;
                self.events = events::Events::new(game);
                self.utility = utility::Utility::new(game);
                let section = if (game == Game::Bloodborne && self.section == Section::Items)
                    || (self.section == Section::AttachOptions
                        && catalog::attach_options(game).is_empty())
                {
                    Section::Player
                } else {
                    self.section
                };
                self.open(section);
            }
            Message::Section(section)
                if self.section != section && section.available(self.game) =>
            {
                self.open(section);
                return iced::widget::operation::snap_to(
                    "practice-page",
                    iced::widget::scrollable::RelativeOffset::START,
                );
            }
            Message::Scan => return self.scan(),
            Message::Scanned(result) => {
                self.scanning = false;
                match result {
                    Ok(processes) => self.set_processes(processes),
                    Err(error) => self.status = error,
                }
            }
            Message::Attach(pid) if !self.connecting && !self.is_connected() => {
                self.connecting = true;
                self.status.clear();
                return Task::perform(backend::connect(self.game, pid), Message::Connected);
            }
            Message::Connected(result) => {
                self.connecting = false;
                match result {
                    Ok(label) => self.connection = Some(label),
                    Err(error) => self.status = error,
                }
                self.refresh_values();
            }
            Message::Detach if self.ready() => {
                attached::detach();
                self.disconnected();
                return self.scan();
            }
            Message::Filter(query) => self.filter = query,
            Message::Input(index, input) => {
                if let Some(value) = self.inputs.get_mut(index) {
                    *value = input;
                }
            }
            Message::Increment(index, amount) if self.editable() => {
                if let Some(Command::Stat(command)) = self.controls().get(index) {
                    self.set_status(command.increment(amount));
                    self.refresh_values();
                }
            }
            Message::CopyCli(index) if self.section != Section::AttachOptions => {
                if let Some(command) = self.controls().get(index)
                    && let Some(key) = command.key()
                    && gubtool_bindings::commands(self.game)
                        .get_command(key)
                        .is_some()
                {
                    let value = crate::action::template_value(command);
                    self.status = "Copied CLI command".into();
                    return iced::clipboard::write(crate::palette::cli(self.game, key, value));
                }
            }
            Message::Execute(index, clear) if self.editable() => {
                if let Some(command) = self.controls().get(index) {
                    let result = backend::execute(command, &self.inputs[index], clear);
                    if result.is_ok() {
                        self.inputs[index].clear();
                    }
                    self.set_status(result);
                    self.refresh_values();
                }
            }
            Message::Browse(message) => {
                let save_layout = matches!(
                    message,
                    browser::Message::ResetLayout
                        | browser::Message::Resize(_)
                        | browser::Message::Drag(
                            iced::widget::pane_grid::DragEvent::Dropped { .. }
                        )
                );
                let reset = matches!(
                    message,
                    browser::Message::Category(_)
                        | browser::Message::Library(_)
                        | browser::Message::CycleLibrary
                        | browser::Message::Search(_)
                );
                if let Some(action) = self
                    .browser
                    .update(self.game, message)
                    .filter(|_| self.ready())
                {
                    self.busy = true;
                    self.status.clear();
                    return Task::perform(
                        async move {
                            browser::execute(action)
                                .await
                                .map_err(|error| format!("{error:#}"))
                        },
                        Message::ActionComplete,
                    );
                }
                if save_layout {
                    return self.schedule_layout_save();
                }
                if reset {
                    return iced::widget::operation::snap_to(
                        browser::LIST,
                        iced::widget::scrollable::RelativeOffset::START,
                    );
                }
            }
            Message::EventLog(show) => {
                if self.section != Section::Events {
                    self.open(Section::Events);
                }
                self.show_event_log = show;
                return iced::widget::operation::snap_to(
                    "practice-page",
                    scrollable::RelativeOffset::START,
                );
            }
            Message::Log(action) if self.ready() => {
                self.status = match self.events.apply(action) {
                    Ok(message) => message,
                    Err(error) => format!("{error:#}"),
                };
            }
            Message::Utility(utility::Action::Select(tool, choice)) => {
                self.utility.select(tool, choice);
            }
            Message::Utility(utility::Action::Open(tool, index)) if self.ready() => {
                let game = self.game;
                self.busy = true;
                self.status.clear();
                return Task::perform(
                    async move {
                        utility::open(game, tool, index).map_err(|error| format!("{error:#}"))
                    },
                    Message::ActionComplete,
                );
            }
            Message::Covenant(covenant) if self.ready() && self.game == Game::DarkSouls2 => {
                if let Ok(covenant) = darksouls2::covenant::CovenantKind::try_from(covenant) {
                    self.set_status(
                        darksouls2::covenant::Covenant
                            .set(covenant)
                            .map_err(Into::into),
                    );
                }
            }
            Message::ActionComplete(result) => {
                self.busy = false;
                self.status = result.err().unwrap_or_else(|| "Done".into());
            }
            Message::Workspace(action) => {
                match action {
                    workspace::Action::Drag(pane_grid::DragEvent::Picked { pane }) => {
                        self.dragging = Some(pane);
                        return Task::none();
                    }
                    workspace::Action::Drag(
                        pane_grid::DragEvent::Dropped { .. }
                        | pane_grid::DragEvent::Canceled { .. },
                    ) => self.dragging = None,
                    _ => {}
                }
                self.workspace.update(self.game, self.section, action);
                return self.schedule_layout_save();
            }
            Message::SaveLayout(revision) if revision == self.layout_revision => {
                let result = self.flush_layouts();
                if let Err(error) = result {
                    self.status = format!("Save pane layout: {error:#}");
                }
            }
            Message::TargetTick if self.ready() => {
                self.target = target::read(self.game);
            }
            Message::Tick if self.ready() => {
                attached::detach_if_invalid();
                match attached::game() {
                    Ok(Game::DarkSouls2) => darksouls2::update(),
                    Ok(Game::DarkSouls3) => darksouls3::update(),
                    Ok(Game::Bloodborne) => bloodborne::update(),
                    Ok(Game::EldenRing) => eldenring::update(),
                    Err(_) => {
                        self.disconnected();
                        self.status = "The game process closed.".into();
                        return self.scan();
                    }
                }
                if self.is_connected() {
                    self.events.poll();
                    self.refresh_values();
                }
            }
            _ => {}
        }
        Task::none()
    }

    pub fn cancel_drag(&mut self) -> bool {
        let canceled = self.dragging.is_some() || self.browser.cancel_drag();
        if canceled {
            self.dragging = None;
            self.drag_epoch += 1;
        }
        canceled
    }

    pub fn flush_layouts(&mut self) -> anyhow::Result<()> {
        if self.layout_revision > 0 {
            if self.has_browser() {
                self.browser.save_layout(self.game)?;
            } else {
                self.workspace.save(self.game, self.section)?;
            }
        }
        Ok(())
    }

    fn schedule_layout_save(&mut self) -> Task<Message> {
        self.layout_revision += 1;
        let revision = self.layout_revision;
        Task::perform(
            async move {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                revision
            },
            Message::SaveLayout,
        )
    }

    fn disconnected(&mut self) {
        self.connection = None;
        self.events = events::Events::new(self.game);
        self.status.clear();
        self.values.fill(None);
        self.target = None;
    }

    fn set_status(&mut self, result: anyhow::Result<()>) {
        self.status = match result {
            Ok(()) => "Applied".into(),
            Err(error) => format!("{error:#}"),
        };
    }

    fn refresh_values(&mut self) {
        if self.editable() {
            if self.section == Section::Diagnostics {
                self.diagnostics.refresh(self.game);
            }
            for (value, command) in self
                .values
                .iter_mut()
                .zip(catalog::controls(self.game, self.section))
            {
                *value = backend::read_value(command);
            }
        }
    }

    pub fn view<'a>(
        &'a self,
        pin: &'a str,
        show_shortcuts: bool,
        show_features: bool,
        landing: Option<std::time::Instant>,
    ) -> Element<'a, Message> {
        let (status, status_color) = if self.connecting {
            ("Attaching…", Color::from_rgb8(230, 190, 127))
        } else if self.is_connected() {
            ("Attached", Color::from_rgb8(139, 207, 173))
        } else {
            ("Disconnected", Color::from_rgb8(161, 158, 171))
        };
        let muted = Color::from_rgb8(171, 169, 182);
        let game = if self.can_switch_game() {
            pick_list(GAMES.as_slice(), Some(self.game), Message::Game)
                .text_size(14)
                .width(180)
                .padding([8, 12])
                .style(|theme, status| {
                    let mut style = pick_list::default(theme, status);
                    style.background = Color::from_rgb8(25, 23, 29).into();
                    style.border = iced::Border {
                        color: if matches!(
                            status,
                            pick_list::Status::Hovered | pick_list::Status::Opened { .. }
                        ) {
                            theme.palette().primary
                        } else {
                            Color::from_rgb8(65, 59, 72)
                        },
                        width: 1.0,
                        radius: 7.0.into(),
                    };
                    style.handle_color = Color::from_rgb8(184, 176, 195);
                    style
                })
                .into()
        } else {
            Element::from(text(self.game.to_string()).size(15))
        };
        let breadcrumb = row![text("Practice").size(16).color(muted), game,]
            .spacing(8)
            .align_y(iced::Center)
            .wrap();
        let mut header = row![
            breadcrumb,
            Space::new().width(Fill),
            text(status).size(12).color(status_color),
        ]
        .spacing(9)
        .align_y(iced::Center);
        if self.can_switch_game() {
            header = header.push(
                button(
                    text(if self.is_scanning() {
                        "Scanning…"
                    } else {
                        "Scan"
                    })
                    .size(13),
                )
                .style(control_button)
                .on_press_maybe((!self.is_scanning()).then_some(Message::Scan)),
            );
        } else if self.is_connected() {
            header = header.push(
                button("Detach")
                    .style(control_button)
                    .on_press_maybe(self.ready().then_some(Message::Detach)),
            );
        }
        let navigation = row(Section::ALL
            .into_iter()
            .filter(|section| section.available(self.game))
            .map(|section| {
                let mut label = row![text(section.label()).size(14)]
                    .spacing(6)
                    .align_y(iced::Center);
                if show_features {
                    label = label.push(shortcut_badge(
                        crate::keybind::feature(section).to_string(),
                        true,
                    ));
                }
                button(label)
                    .padding([8, 12])
                    .style(move |theme, status| {
                        crate::app::list_button(theme, status, self.section == section)
                    })
                    .on_press(Message::Section(section))
                    .into()
            }))
        .spacing(4)
        .wrap();
        let mut view = column![header, navigation, rule::horizontal(1)].spacing(12);
        if let Some(connection) = &self.connection {
            view = view.push(text(connection).size(13).color(muted));
        } else if !self.connecting {
            for (pid, label) in self.processes() {
                view = view.push(
                    row![
                        text(label).width(Fill),
                        button("Attach").on_press(Message::Attach(pid)),
                    ]
                    .align_y(iced::Center),
                );
            }
        }
        let mut actions = row![
            crate::beacon::heading(self.section.label(), 25, landing),
            Space::new().width(Fill),
            button(text(pin).size(12))
                .style(control_button)
                .on_press(Message::TogglePin(self.section)),
        ]
        .spacing(8)
        .align_y(iced::Center);
        if show_shortcuts
            && !matches!(self.section, Section::Diagnostics | Section::Help)
            && !(self.section == Section::Events && self.show_event_log)
        {
            actions = actions.push(shortcut_badge("Ctrl+F6 / Ctrl+Shift+F6 · panes", true));
        }
        if let Some(input) = self.search_input() {
            let mut find = row![text("Find").size(12)].spacing(5).align_y(iced::Center);
            if show_shortcuts {
                find = find.push(shortcut_badge("Ctrl+F", true));
            }
            actions = actions.push(
                button(find)
                    .height(28)
                    .style(control_button)
                    .on_press(Message::FocusSearch(input)),
            );
        }
        view = view.push(actions);
        if self.busy {
            view = view.push(text("Gubtool is working…").size(14));
        } else if !self.status.is_empty() {
            view = view.push(text(&self.status).size(14));
        }
        if self.has_browser() {
            return view
                .push(
                    self.browser
                        .view(self.game, self.ready(), show_shortcuts)
                        .map(Message::Browse),
                )
                .height(Fill)
                .into();
        }
        let page = match self.section {
            Section::Diagnostics => self.diagnostics.view(self.is_connected()),
            Section::Help => help(),
            Section::Events => {
                let tabs = tab_strip::view(
                    [
                        ("Flags", !self.show_event_log, Message::EventLog(false)),
                        ("Event log", self.show_event_log, Message::EventLog(true)),
                    ],
                    show_shortcuts,
                );
                let pane = if self.show_event_log {
                    self.events.view(self.ready()).map(Message::Log)
                } else {
                    self.control_view()
                };
                column![tabs, pane].spacing(12).into()
            }
            _ => self.control_view(),
        };
        if !matches!(self.section, Section::Diagnostics | Section::Help)
            && !(self.section == Section::Events && self.show_event_log)
        {
            return view.push(page).height(Fill).into();
        }
        view.push(
            crate::scroll::scroll(page)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new()
                        .width(7)
                        .scroller_width(7)
                        .spacing(10),
                ))
                .height(Fill)
                .width(Fill)
                .id("practice-page"),
        )
        .into()
    }

    fn control_view(&self) -> Element<'_, Message> {
        let panes = pane_grid::PaneGrid::new(
            self.workspace.state(self.game, self.section),
            |id, pane, _| {
                let mut title = workspace::title(pane.label());
                if *pane != workspace::Pane::Empty {
                    title = title
                        .controls(workspace::pop_out(Message::PopOutPane(Pane::Control(
                            *pane,
                        ))))
                        .always_show_controls();
                }
                let content = self.pane_content(*pane);
                pane_grid::Content::new(
                    container(
                        crate::scroll::scroll(content)
                            .height(Fill)
                            .id(format!("{}-scroll", workspace::pane_id(id))),
                    )
                    .id(workspace::pane_id(id))
                    .padding(iced::Padding {
                        top: 4.0,
                        right: 16.0,
                        bottom: 16.0,
                        left: 16.0,
                    })
                    .height(Fill),
                )
                .title_bar(title)
                .style(move |theme| {
                    workspace::focus_surface(
                        theme,
                        self.dragging == Some(id),
                        self.focused_pane == Some(id),
                    )
                })
            },
        )
        .spacing(10)
        .style(workspace::drag_style)
        .on_click(Message::FocusPane)
        .on_drag(|event| Message::Workspace(workspace::Action::Drag(event)))
        .on_resize(8, |event| {
            Message::Workspace(workspace::Action::Resize(event))
        });
        let mut view = column![
            row![
                text_input("Filter controls", &self.filter)
                    .style(workspace::input)
                    .padding([10, 12])
                    .size(14)
                    .id("practice-control-search")
                    .on_input(Message::Filter),
                button(text("Reset layout").size(12))
                    .style(control_button)
                    .on_press(Message::Workspace(workspace::Action::Reset)),
            ]
            .spacing(8),
            iced::widget::keyed_column([(
                self.drag_epoch,
                reflow::animated(
                    self.workspace.state(self.game, self.section),
                    self.dragging,
                    panes.into(),
                )
            )])
            .height(Fill)
        ]
        .spacing(10)
        .height(Fill);
        if self.section == Section::AttachOptions {
            view = view
                .push(text("These settings apply when Gubtool attaches to this game.").size(13));
        }
        view.into()
    }

    fn pane_content(&self, pane: workspace::Pane) -> Element<'_, Message> {
        if pane == workspace::Pane::Empty {
            return text("Pane opened in a separate window. Close that window to dock it here.")
                .size(14)
                .into();
        }
        if let workspace::Pane::Target(panel) = pane {
            return target::panel(self.target.as_ref(), self.is_connected(), panel, false);
        }
        if pane == workspace::Pane::Tools {
            return self.utility.view(self.ready()).map_or_else(
                || text("No menus available.").into(),
                |tools| tools.map(Message::Utility),
            );
        }
        let query = self.filter.trim().to_lowercase();
        let mut controls = column![].spacing(5).width(Fill);
        let mut count = 0;
        for (index, command) in self.controls().iter().enumerate() {
            let group = match command {
                Command::Toggle(_) => workspace::Pane::Modifiers,
                Command::Stat(_) => workspace::Pane::Stats,
                _ => workspace::Pane::Actions,
            };
            let name = command.to_string();
            if group == pane
                && query
                    .split_whitespace()
                    .all(|term| name.to_lowercase().contains(term))
            {
                controls = controls.push(crate::beacon::flash(
                    self.control(index, name, command),
                    self.landing
                        .filter(|(target, _)| *target == index)
                        .map(|(_, time)| time),
                ));
                count += 1;
            }
        }
        if pane == workspace::Pane::Stats
            && self.section == Section::Player
            && self.game == Game::DarkSouls2
            && query.is_empty()
        {
            use darksouls2::covenant::{self, CovenantKind};
            let choices = (0u8..)
                .map_while(|key| CovenantKind::try_from(key).ok())
                .collect::<Vec<_>>();
            let selected = self
                .ready()
                .then(|| covenant::Covenant.get().ok())
                .flatten();
            controls = controls.push(
                row![
                    text("Covenant").width(Fill),
                    if self.ready() {
                        Element::from(
                            pick_list(choices, selected, |kind| Message::Covenant(kind as u8))
                                .placeholder("Choose covenant"),
                        )
                    } else {
                        Element::from(text("—"))
                    }
                ]
                .align_y(iced::Center),
            );
            count += 1;
        }
        if count == 0 {
            controls = controls.push(text("No matching controls.").size(14));
        }
        controls.into()
    }

    fn control<'a>(
        &'a self,
        index: usize,
        name: String,
        command: &'a Command,
    ) -> Element<'a, Message> {
        iced::widget::responsive(move |size| {
            let minimum = match command {
                Command::Toggle(_) => 240.0,
                Command::Unit(_) => 280.0,
                Command::Stat(_) => 430.0,
                _ => 360.0,
            };
            self.control_layout(index, name.clone(), command, size.width < minimum)
        })
        .into()
    }

    fn control_layout(
        &self,
        index: usize,
        name: String,
        command: &Command,
        compact: bool,
    ) -> Element<'_, Message> {
        let run = self.editable().then_some(Message::Execute(index, false));
        let value = self.values[index].as_deref();
        let controls: Element<'_, Message> = match command {
            Command::Unit(_) => button("Run")
                .style(control_button)
                .on_press_maybe(run)
                .into(),
            Command::Toggle(_) => toggler(value == Some("On"))
                .size(15)
                .on_toggle_maybe(
                    run.filter(|_| value.is_some())
                        .map(|message| move |_| message.clone()),
                )
                .into(),
            _ => {
                let field = text_input(
                    value.unwrap_or(backend::input_label(command)),
                    &self.inputs[index],
                )
                .id(Self::field_id(index))
                .style(workspace::input)
                .size(14)
                .padding([6, 8])
                .width(if compact {
                    iced::Length::Fill
                } else {
                    iced::Length::Fixed(106.0)
                });
                let field = if let Some(run) = &run {
                    field
                        .on_input(move |input| Message::Input(index, input))
                        .on_submit(run.clone())
                } else {
                    field
                };
                let mut controls = row![
                    field,
                    button("Set").style(control_button).on_press_maybe(run)
                ]
                .spacing(6);
                if matches!(command, Command::Stat(_)) {
                    controls = controls
                        .push(button("−").style(control_button).on_press_maybe(
                            self.editable().then_some(Message::Increment(index, -1)),
                        ))
                        .push(button("+").style(control_button).on_press_maybe(
                            self.editable().then_some(Message::Increment(index, 1)),
                        ));
                }
                if matches!(command, Command::Option(_)) {
                    controls =
                        controls.push(button("Clear").on_press_maybe(
                            self.editable().then_some(Message::Execute(index, true)),
                        ));
                }
                controls.into()
            }
        };
        let mut line = if compact {
            row![controls].width(Fill)
        } else {
            row![text(name.clone()).width(Fill).size(15), controls]
        }
        .spacing(8)
        .align_y(iced::Center);
        if self.section != Section::AttachOptions
            && command.key().is_some_and(|key| {
                gubtool_bindings::commands(self.game)
                    .get_command(key)
                    .is_some()
            })
        {
            line = line.push(iced::widget::tooltip(
                button(text("CLI").size(12))
                    .style(button::text)
                    .on_press(Message::CopyCli(index)),
                text("Copy desktop hotkey command"),
                iced::widget::tooltip::Position::Top,
            ));
        }
        let body: Element<'_, Message> = if compact {
            column![text(name).width(Fill).size(15), line]
                .spacing(8)
                .width(Fill)
                .into()
        } else {
            line.into()
        };
        container(body).padding([8, 10]).width(Fill).into()
    }
}

fn help() -> Element<'static, Message> {
    column![
        row![text("Ctrl+K").width(130), text("Open or close the command palette")],
        row![text("↑ / ↓").width(130), text("Select a palette result")],
        row![text("Enter / Esc").width(130), text("Activate a result or dismiss the palette")],
        row![text("Ctrl+1–9").width(130), text("Jump to a sidebar pin")],
        row![text("Ctrl+Tab").width(130), text("Switch feature tabs")],
        row![text("F6").width(130), text("Switch browser panes")],
        row![text("F12").width(130), text("Find a theme")],
        rule::horizontal(1),
        text("Search for a Gubtool command in the palette or use an inline CLI button to copy its desktop hotkey command.").size(14),
        button("Open Gubtool terminal tools").on_press(Message::OpenTerminal),
    ].spacing(12).max_width(660).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_clears_drag_without_changing_layout() {
        let mut practice = Practice::default();
        let pane = *practice
            .workspace
            .state(practice.game, practice.section)
            .iter()
            .next()
            .unwrap()
            .0;
        let before = format!(
            "{:?}",
            practice
                .workspace
                .state(practice.game, practice.section)
                .layout()
        );
        let _task = practice.update(Message::Workspace(workspace::Action::Drag(
            pane_grid::DragEvent::Picked { pane },
        )));
        assert!(practice.cancel_drag());
        assert!(!practice.cancel_drag());
        assert_eq!(
            before,
            format!(
                "{:?}",
                practice
                    .workspace
                    .state(practice.game, practice.section)
                    .layout()
            )
        );
        assert_eq!(practice.drag_epoch, 1);
    }
}
