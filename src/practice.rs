use anyhow::{Context, Result, ensure};
use gubtool_bindings::{
    Command, CommandAction, CommandRegistration, GAMES, Game, OptCmd, ValCmd, attached, bloodborne,
    commands, darksouls2, darksouls3, eldenring,
};
use iced::{
    Element, Fill, Task,
    widget::{Space, button, column, pick_list, row, rule, scrollable, text, text_input},
};

#[derive(Debug, Clone)]
pub enum Message {
    Game(Game),
    Scan,
    Attach(u32),
    Connected(Result<String, String>),
    Detach,
    Search(String),
    Select(&'static str),
    Input(String),
    Execute,
    Clear,
    Tick,
}

struct Process {
    pid: u32,
    game: Game,
    label: String,
}

pub struct Practice {
    game: Game,
    processes: Vec<Process>,
    connecting: bool,
    connection: Option<String>,
    query: String,
    catalog: Vec<&'static CommandRegistration>,
    selected: Option<&'static CommandRegistration>,
    input: String,
    current: Option<String>,
    status: String,
}

impl Default for Practice {
    fn default() -> Self {
        let game = Game::EldenRing;
        Self {
            game,
            processes: Vec::new(),
            connecting: false,
            connection: None,
            query: String::new(),
            catalog: catalog(game),
            selected: None,
            input: String::new(),
            current: None,
            status: String::new(),
        }
    }
}

fn catalog(game: Game) -> Vec<&'static CommandRegistration> {
    let mut entries: Vec<_> = commands(game).entries().iter().collect();
    entries.sort_unstable_by_key(|entry| entry.name);
    entries
}

impl Practice {
    pub fn is_connected(&self) -> bool {
        self.connection.is_some()
    }

    pub fn scan(&mut self) {
        if self.connecting || self.is_connected() {
            return;
        }
        attached::refresh_processes();
        self.processes = attached::game_processes()
            .iter()
            .map(|process| Process {
                pid: process.pid.as_u32(),
                game: process.game_version.game(),
                label: format!("{} · PID {}", process.game_version, process.pid),
            })
            .collect();
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Game(game) => {
                self.game = game;
                self.catalog = catalog(game);
                self.query.clear();
                self.selected = None;
                self.input.clear();
                self.current = None;
            }
            Message::Scan => self.scan(),
            Message::Attach(pid) if !self.connecting && !self.is_connected() => {
                self.connecting = true;
                self.status.clear();
                return Task::perform(connect(self.game, pid), Message::Connected);
            }
            Message::Connected(result) => {
                self.connecting = false;
                match result {
                    Ok(label) => self.connection = Some(label),
                    Err(error) => self.status = error,
                }
                self.refresh_value();
            }
            Message::Detach if self.is_connected() => {
                attached::detach();
                self.connection = None;
                self.current = None;
                self.status.clear();
                self.scan();
            }
            Message::Search(query) => self.query = query,
            Message::Select(name) => {
                self.selected = self
                    .catalog
                    .iter()
                    .copied()
                    .find(|entry| entry.name == name);
                self.input.clear();
                self.status.clear();
                self.refresh_value();
            }
            Message::Input(input) => self.input = input,
            Message::Execute | Message::Clear => {
                if let Some(entry) = self.selected.filter(|_| self.can_execute()) {
                    self.status = match execute(
                        entry.command,
                        &self.input,
                        matches!(message, Message::Clear),
                    ) {
                        Ok(()) => format!("Applied {}", entry.name),
                        Err(error) => error.to_string(),
                    };
                    self.refresh_value();
                }
            }
            Message::Tick if self.is_connected() => {
                attached::detach_if_invalid();
                match attached::game() {
                    Ok(Game::DarkSouls2) => darksouls2::update(),
                    Ok(Game::DarkSouls3) => darksouls3::update(),
                    Ok(Game::Bloodborne) => bloodborne::update(),
                    Ok(Game::EldenRing) => eldenring::update(),
                    Err(_) => {
                        self.connection = None;
                        self.status = "The game process closed.".into();
                        self.scan();
                    }
                }
                self.refresh_value();
            }
            _ => {}
        }
        Task::none()
    }

    fn can_execute(&self) -> bool {
        self.is_connected() && attached::game().is_ok_and(|game| game == self.game)
    }

    fn refresh_value(&mut self) {
        self.current = self
            .selected
            .filter(|_| self.can_execute())
            .and_then(|entry| read_value(entry.command));
    }

    pub fn view(&self) -> Element<'_, Message> {
        let connection = if self.connecting {
            column![text("Attaching…")]
        } else if let Some(label) = &self.connection {
            column![
                row![
                    text(label),
                    Space::new().width(Fill),
                    button("Detach").on_press(Message::Detach)
                ]
                .align_y(iced::Center)
            ]
        } else {
            let mut connection = column![
                row![
                    text("Game process"),
                    Space::new().width(Fill),
                    button("Scan").on_press(Message::Scan),
                ]
                .align_y(iced::Center)
            ]
            .spacing(6);
            let mut found = false;
            for process in self
                .processes
                .iter()
                .filter(|process| process.game == self.game)
            {
                found = true;
                connection = connection.push(
                    row![
                        text(&process.label).width(Fill),
                        button("Attach").on_press(Message::Attach(process.pid)),
                    ]
                    .align_y(iced::Center),
                );
            }
            if !found {
                connection = connection.push(
                    text("No matching process found. Start the game, then scan again.").size(14),
                );
            }
            connection
        };
        let games = pick_list(GAMES.as_slice(), Some(self.game), Message::Game);
        let connection = if self.is_connected() && !self.can_execute() {
            connection.push(text("Detach to switch the connected game.").size(14))
        } else {
            connection
        };
        let query = self.query.trim().to_ascii_lowercase();
        let entries = self
            .catalog
            .iter()
            .copied()
            .filter(|entry| entry.name.contains(&query));
        let mut list = column![].spacing(2);
        let mut count = 0;
        for entry in entries {
            count += 1;
            let selected = self.selected.is_some_and(|item| item.name == entry.name);
            list = list.push(
                button(text(entry.name).size(14))
                    .width(Fill)
                    .style(if selected {
                        button::secondary
                    } else {
                        button::text
                    })
                    .on_press(Message::Select(entry.name)),
            );
        }
        if count == 0 {
            list = list.push(text("No matching commands.").size(14));
        }
        let mut detail = column![].spacing(12).width(Fill);
        if let Some(entry) = self.selected {
            detail = detail
                .push(text(entry.name).size(22))
                .push(text(entry.command.to_string()).size(14));
            if let Some(value) = &self.current {
                detail = detail.push(text(format!("Current value · {value}")).size(14));
            }
            detail = detail.push(self.controls(entry.command));
        } else {
            detail = detail.push(text("Select a command to view its controls.").size(14));
        }
        if !self.status.is_empty() {
            detail = detail.push(text(&self.status).size(14));
        }
        column![
            games,
            connection,
            rule::horizontal(1),
            row![
                column![
                    text_input("Filter commands", &self.query).on_input(Message::Search),
                    scrollable(list).height(360),
                ]
                .spacing(8)
                .width(245),
                detail,
            ]
            .spacing(20),
        ]
        .spacing(14)
        .into()
    }

    fn controls<'a>(&'a self, command: &Command) -> Element<'a, Message> {
        let enabled = self.can_execute();
        let run = enabled.then_some(Message::Execute);
        match command {
            Command::Unit(_) => button("Run").on_press_maybe(run).into(),
            Command::Toggle(_) => button("Toggle").on_press_maybe(run).into(),
            Command::Empty(_) => text("This entry has no action.").size(14).into(),
            Command::Stat(_) | Command::Value(_) | Command::Option(_) => {
                let input = text_input(input_label(command), &self.input).width(180);
                let input = if enabled {
                    input.on_input(Message::Input).on_submit(Message::Execute)
                } else {
                    input
                };
                let mut controls = row![input, button("Set").on_press_maybe(run)].spacing(6);
                if matches!(command, Command::Option(_)) {
                    controls = controls
                        .push(button("Clear").on_press_maybe(enabled.then_some(Message::Clear)));
                }
                controls.into()
            }
        }
    }
}

async fn connect(game: Game, pid: u32) -> Result<String, String> {
    let result = async {
        {
            attached::refresh_processes();
            let processes = attached::game_processes();
            let process = processes
                .iter()
                .find(|process| process.pid.as_u32() == pid && process.game_version.game() == game)
                .context("The selected process is no longer available")?;
            process.attach()?;
        }

        match game {
            Game::DarkSouls2 => {
                darksouls2::reset();
                darksouls2::attach().await?;
            }
            Game::DarkSouls3 => {
                darksouls3::reset();
                darksouls3::attach().await?;
            }
            Game::Bloodborne => {
                bloodborne::reset();
                bloodborne::attach().await?;
            }
            Game::EldenRing => {
                eldenring::reset();
                eldenring::attach().await?;
            }
        }
        attached::detach_if_invalid();
        Ok::<_, anyhow::Error>(format!("{} · PID {}", attached::game_version()?, pid))
    }
    .await;
    if result.is_err() {
        attached::detach();
    }
    result.map_err(|error| error.to_string())
}

fn execute(command: &'static Command, input: &str, clear: bool) -> Result<()> {
    let input = input.trim();
    let finite = |value: &str| -> Result<f32> {
        let number: f32 = value.parse()?;
        ensure!(number.is_finite(), "Enter a finite number");
        Ok(number)
    };
    match command {
        Command::Option(OptCmd::F32(command)) => {
            command.set((!clear).then(|| finite(input)).transpose()?)
        }
        Command::Value(ValCmd::F32(command)) => command.set(finite(input)?),
        Command::Toggle(command) => command.set(!command.is()?),
        Command::Empty(_) => anyhow::bail!("This entry has no action"),
        Command::Unit(_) => CommandAction::get(command, None)?.execute(),
        Command::Value(_) | Command::Stat(_) => {
            CommandAction::get(command, Some(input.into()))?.execute()
        }
    }
}

fn input_label(command: &Command) -> &'static str {
    match command {
        Command::Value(ValCmd::ActArray(_)) => "Space-separated acts",
        _ => "Value",
    }
}

fn read_value(command: &Command) -> Option<String> {
    match command {
        Command::Toggle(command) => command
            .is()
            .ok()
            .map(|on| if on { "On" } else { "Off" }.into()),
        Command::Stat(command) => Some(command.get().to_string()),
        Command::Option(OptCmd::F32(command)) => Some(
            command
                .get()
                .map_or_else(|| "Off".into(), |value| value.to_string()),
        ),
        Command::Value(command) => match command {
            ValCmd::I32(command) if command.can_get() => command.get().ok()?.to_string(),
            ValCmd::F32(command) if command.can_get() => command.get().ok()?.to_string(),
            ValCmd::U8(command) if command.can_get() => command.get().ok()?.to_string(),
            ValCmd::U32(command) if command.can_get() => command.get().ok()?.to_string(),
            ValCmd::U64(command) if command.can_get() => command.get().ok()?.to_string(),
            ValCmd::ActArray(command) if command.can_get() => command.get().ok()?.to_string(),
            _ => return None,
        }
        .into(),
        _ => None,
    }
}
