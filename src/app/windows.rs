use super::*;
use iced::widget::{column, pane_grid, svg};
use practice::{Context, Pane};

pub(super) struct Detached {
    pub id: iced::window::Id,
    pub context: Context,
    pub pane: Pane,
    pub size: Size,
    pub position: Option<iced::Point>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct WindowConfig {
    windows: Vec<WindowRecord>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct WindowRecord {
    game: String,
    section: Section,
    pane: Pane,
    width: f32,
    height: f32,
    position: Option<[f32; 2]>,
}

impl App {
    fn ensure_model(&mut self, context: Context) {
        if self.model(context).is_none() {
            let mut model = Practice::for_context(context);
            if context.game == self.practice.game() {
                model.sync_connection(self.practice.connection_state());
            }
            self.background.push(model);
        }
    }

    pub(super) fn save_windows(&mut self) {
        let config = WindowConfig {
            windows: self
                .panels
                .iter()
                .map(|window| WindowRecord {
                    game: crate::route::game_id(window.context.game).into(),
                    section: window.context.section,
                    pane: window.pane,
                    width: window.size.width,
                    height: window.size.height,
                    position: window.position.map(|p| [p.x, p.y]),
                })
                .collect(),
        };
        if let Err(error) = crate::config::save("detached-panes.toml", &config) {
            self.status = Some(format!("Save detached panes: {error:#}"));
        }
    }

    pub(super) fn restore_windows(&mut self) -> Task<Message> {
        let config: WindowConfig = match crate::config::load("detached-panes.toml") {
            Ok(config) => config,
            Err(error) => {
                self.status = Some(format!("Load detached panes: {error:#}"));
                return Task::none();
            }
        };
        let records: Vec<_> = config
            .windows
            .into_iter()
            .filter_map(|record| {
                let game = gubtool_bindings::GAMES
                    .into_iter()
                    .find(|game| crate::route::game_id(*game) == record.game)?;
                if !record.section.available(game) {
                    return None;
                }
                Some((
                    Context {
                        game,
                        section: record.section,
                    },
                    record,
                ))
            })
            .collect();
        for (context, _) in &records {
            self.ensure_model(*context);
        }
        for (context, _) in &records {
            let panes: Vec<_> = records
                .iter()
                .filter(|(other, _)| other == context)
                .map(|(_, r)| r.pane)
                .collect();
            if let Some(model) = self.model_mut(*context) {
                model.restore_detached_layout(&panes);
            }
        }
        let mut tasks = Vec::new();
        for (context, record) in records {
            let size = Size::new(
                if record.width.is_finite() {
                    record.width.clamp(320.0, 4096.0)
                } else {
                    480.0
                },
                if record.height.is_finite() {
                    record.height.clamp(220.0, 2160.0)
                } else {
                    420.0
                },
            );
            let position = record
                .position
                .filter(|p| p.iter().all(|v| v.is_finite()))
                .map(|p| iced::Point::new(p[0], p[1]));
            tasks.push(self.open_detached_with(context, record.pane, size, position));
        }
        Task::batch(tasks)
    }

    pub(super) fn schedule_window_save(&mut self) -> Task<Message> {
        self.window_revision += 1;
        let revision = self.window_revision;
        Task::perform(
            async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                revision
            },
            Message::SaveWindows,
        )
    }

    pub(super) fn model(&self, context: Context) -> Option<&Practice> {
        if self.practice.context() == context {
            Some(&self.practice)
        } else {
            self.background
                .iter()
                .find(|model| model.context() == context)
        }
    }

    pub(super) fn model_mut(&mut self, context: Context) -> Option<&mut Practice> {
        if self.practice.context() == context {
            Some(&mut self.practice)
        } else {
            self.background
                .iter_mut()
                .find(|model| model.context() == context)
        }
    }

    pub(super) fn switch_context(&mut self, context: Context) {
        if context == self.practice.context() {
            return;
        }
        let connection = self.practice.connection_state();
        let old_context = self.practice.context();
        let old_game = old_context.game;
        if let Some(index) = self
            .background
            .iter()
            .position(|model| model.context() == context)
        {
            std::mem::swap(&mut self.practice, &mut self.background[index]);
        } else {
            let next = Practice::for_context(context);
            self.background
                .push(std::mem::replace(&mut self.practice, next));
        }
        if old_game == context.game {
            self.practice.sync_connection(connection);
        }
        if let Some(source) = self
            .background
            .iter()
            .find(|model| model.context() == old_context)
        {
            self.practice.sync_processes_from(source);
        }
    }

    pub(super) fn update_practice(&mut self, message: practice::Message) -> Task<Message> {
        let mut context = self.practice.context();
        match &message {
            practice::Message::Section(section) => context.section = *section,
            practice::Message::Game(game) if self.practice.can_switch_game() => {
                context.game = *game
            }
            practice::Message::Game(_) => return Task::none(),
            practice::Message::Reveal(resource) => context.section = resource.section(),
            practice::Message::FindControl(section, _) => context.section = *section,
            practice::Message::EventLog(_) => context.section = Section::Events,
            _ => {}
        }
        if !context.section.available(context.game) {
            context.section = Section::Player;
        }
        self.switch_context(context);
        if matches!(
            message,
            practice::Message::Game(_) | practice::Message::Section(_)
        ) {
            return Task::none();
        }
        self.update_context(context, message)
    }

    pub(super) fn update_context(
        &mut self,
        context: Context,
        message: practice::Message,
    ) -> Task<Message> {
        if matches!(
            message,
            practice::Message::Workspace(practice::WorkspaceAction::Reset)
                | practice::Message::Browse(practice::BrowserMessage::ResetLayout)
        ) {
            let ids = self
                .panels
                .iter()
                .filter(|window| window.context == context)
                .map(|window| window.id)
                .collect::<Vec<_>>();
            if !ids.is_empty() {
                let mut tasks = ids
                    .into_iter()
                    .map(|id| self.close_detached(id))
                    .collect::<Vec<_>>();
                if let Some(model) = self.model_mut(context) {
                    tasks.push(
                        model
                            .update(message)
                            .map(move |message| Message::InContext(context, message)),
                    );
                }
                return Task::batch(tasks);
            }
        }
        if let practice::Message::PopOutPane(pane) = message {
            return self.open_detached(context, pane);
        }
        if let practice::Message::Browse(practice::BrowserMessage::PopOut(pane)) = message {
            return self.open_detached(context, Pane::Browser(pane));
        }
        let drag = match &message {
            practice::Message::Workspace(practice::WorkspaceAction::Drag(event)) => {
                Some((*event, false))
            }
            practice::Message::Browse(practice::BrowserMessage::Drag(event)) => {
                Some((*event, true))
            }
            _ => None,
        };
        if let Some((event, browser)) = drag {
            match event {
                pane_grid::DragEvent::Picked { pane } => {
                    let kind = self
                        .model(context)
                        .and_then(|model| model.pane_at(pane, browser));
                    self.dragged = kind.map(|pane| (context, pane));
                }
                pane_grid::DragEvent::Dropped { pane, .. } if self.pointer_outside => {
                    let kind = self.dragged.take().map(|(_, pane)| pane).or_else(|| {
                        self.model(context)
                            .and_then(|model| model.pane_at(pane, browser))
                    });
                    if let Some(pane) = kind {
                        return self.open_detached(context, pane);
                    }
                }
                pane_grid::DragEvent::Dropped { .. } => self.dragged = None,
                pane_grid::DragEvent::Canceled { .. } if !self.pointer_outside => {
                    self.dragged = None
                }
                _ => {}
            }
        }
        let scan_error = if let practice::Message::Scanned(Err(error)) = &message {
            Some(error.clone())
        } else {
            None
        };
        let scanned = matches!(message, practice::Message::Scanned(Ok(_)));
        let refresh = matches!(
            message,
            practice::Message::Tick | practice::Message::Connected(_) | practice::Message::Detach
        );
        let target = matches!(message, practice::Message::TargetTick);
        let task = if let Some(model) = self.model_mut(context) {
            model
                .update(message)
                .map(move |message| Message::InContext(context, message))
        } else {
            return Task::none();
        };
        if let Some(error) = scan_error {
            self.status = Some(error);
        }
        if scanned {
            let processes = self
                .model(context)
                .expect("updated scan")
                .process_snapshot();
            if self.practice.context() != context {
                self.practice.set_processes(processes.clone());
            }
            for model in &mut self.background {
                if model.context() != context {
                    model.set_processes(processes.clone());
                }
            }
        }
        if refresh {
            let state = self
                .model(context)
                .expect("updated model")
                .connection_state();
            if self.practice.context() != context && self.practice.game() == context.game {
                self.practice.sync_connection(state.clone());
            }
            for model in &mut self.background {
                if model.context() != context && model.game() == context.game {
                    model.sync_connection(state.clone());
                }
            }
        }
        if target {
            for model in &mut self.background {
                if model.context() != context && model.game() == context.game {
                    let _task = model.update(practice::Message::TargetTick);
                }
            }
        }
        task
    }

    pub(super) fn open_detached(&mut self, context: Context, pane: Pane) -> Task<Message> {
        self.open_detached_with(context, pane, Size::new(480.0, 420.0), None)
    }

    fn open_detached_with(
        &mut self,
        context: Context,
        pane: Pane,
        size: Size,
        position: Option<iced::Point>,
    ) -> Task<Message> {
        if matches!(
            pane,
            Pane::Control(practice::ControlPane::Empty)
                | Pane::Browser(practice::BrowserPane::Empty)
        ) {
            return Task::none();
        }
        if let Some(existing) = self
            .panels
            .iter()
            .find(|window| window.context == context && window.pane == pane)
        {
            return iced::window::gain_focus(existing.id);
        }
        self.ensure_model(context);
        let Some(model) = self.model_mut(context) else {
            return Task::none();
        };
        model.detach_pane(pane);
        if let Err(error) = model.flush_layouts() {
            self.status = Some(format!("Save pane layout: {error:#}"));
        }
        let (id, task) = iced::window::open(iced::window::Settings {
            size,
            position: position.map_or(
                iced::window::Position::Default,
                iced::window::Position::Specific,
            ),
            min_size: Some(Size::new(320.0, 220.0)),
            exit_on_close_request: false,
            ..iced::window::Settings::default()
        });
        self.panels.push(Detached {
            id,
            context,
            pane,
            size,
            position,
        });
        self.save_windows();
        task.map(Message::WindowOpened)
    }

    pub(super) fn close_detached(&mut self, id: iced::window::Id) -> Task<Message> {
        if let Some(index) = self.panels.iter().position(|window| window.id == id) {
            let window = self.panels.remove(index);
            if let Some(model) = self.model_mut(window.context) {
                model.dock_pane(window.pane);
                if let Err(error) = model.flush_layouts() {
                    self.status = Some(format!("Save pane layout: {error:#}"));
                }
            }
        }
        self.save_windows();
        iced::window::close(id)
    }

    pub(super) fn detached_view(&self, window: &Detached) -> Element<'_, Message> {
        let context = window.context;
        let Some(model) = self.model(context) else {
            return text("Feature unavailable").into();
        };
        let content = model
            .pane_view(window.pane)
            .map(move |message| Message::InContext(context, message));
        let body: Element<'_, Message> =
            if matches!(window.pane, Pane::Browser(practice::BrowserPane::List)) {
                content
            } else {
                crate::scroll::scroll(content).height(Fill).into()
            };
        let body = if let Some(status) = model.action_status() {
            column![text(status).size(14), body]
                .spacing(12)
                .height(Fill)
                .into()
        } else {
            body
        };
        container(
            column![
                row![
                    text(window.pane.label()).size(16).width(Fill),
                    iced::widget::tooltip(
                        button(
                            svg(svg::Handle::from_memory(include_bytes!(
                                "../../assets/dock.svg"
                            )))
                            .width(18)
                            .height(18)
                        )
                        .padding(8)
                        .style(control_button)
                        .on_press(Message::CloseWindow(window.id)),
                        text("Dock pane").size(12),
                        iced::widget::tooltip::Position::Bottom,
                    ),
                ]
                .align_y(iced::Center),
                body,
            ]
            .spacing(12),
        )
        .padding(16)
        .width(Fill)
        .height(Fill)
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_window_config_preserves_pane_context_and_geometry() {
        let config = WindowConfig {
            windows: vec![
                WindowRecord {
                    game: "elden-ring".into(),
                    section: Section::Target,
                    pane: Pane::Control(practice::ControlPane::Target(practice::Panel::Poise)),
                    width: 480.0,
                    height: 320.0,
                    position: Some([120.0, 200.0]),
                },
                WindowRecord {
                    game: "dark-souls-2".into(),
                    section: Section::Items,
                    pane: Pane::Browser(practice::BrowserPane::Detail),
                    width: 500.0,
                    height: 600.0,
                    position: None,
                },
            ],
        };
        let text = toml::to_string_pretty(&config).unwrap();
        let decoded: WindowConfig = toml::from_str(&text).unwrap();
        assert_eq!(decoded.windows[0].pane, config.windows[0].pane);
        assert_eq!(decoded.windows[0].section, Section::Target);
        assert_eq!(decoded.windows[0].position, Some([120.0, 200.0]));
        assert_eq!(decoded.windows[1].game, "dark-souls-2");
        assert_eq!(decoded.windows[1].height, 600.0);
    }
}
