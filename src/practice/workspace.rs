use super::{Panel, Section, catalog};
use gubtool_bindings::{Command, Game};
use iced::{
    Color, Theme,
    widget::{button, container, pane_grid, row, svg, text, text_input},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Pane {
    Empty,
    Modifiers,
    Actions,
    Stats,
    Tools,
    Target(Panel),
}

impl Pane {
    pub fn label(self) -> &'static str {
        match self {
            Self::Empty => "Detached",
            Self::Modifiers => "Modifiers",
            Self::Actions => "Actions and values",
            Self::Stats => "Stats",
            Self::Tools => "Menus and shops",
            Self::Target(panel) => panel.label(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Drag(pane_grid::DragEvent),
    Resize(pane_grid::ResizeEvent),
    Reset,
}

#[derive(Default)]
pub struct Workspace {
    saved: super::layout::Saved<Pane>,
    layouts: Vec<(Game, Section, pane_grid::State<Pane>)>,
}

fn arrange(axis: pane_grid::Axis, panes: &[Pane]) -> pane_grid::Configuration<Pane> {
    if panes.len() == 1 {
        pane_grid::Configuration::Pane(panes[0])
    } else {
        pane_grid::Configuration::Split {
            axis,
            ratio: 1.0 / panes.len() as f32,
            a: Box::new(pane_grid::Configuration::Pane(panes[0])),
            b: Box::new(arrange(axis, &panes[1..])),
        }
    }
}

impl Workspace {
    pub fn load(&mut self) -> anyhow::Result<()> {
        self.saved = crate::config::load("pane-layouts.toml")?;
        Ok(())
    }

    pub fn save(&mut self, game: Game, section: Section) -> anyhow::Result<()> {
        let mut saved: super::layout::Saved<Pane> = crate::config::load("pane-layouts.toml")?;
        saved.set(
            format!("{}-{}", crate::route::game_id(game), section.label()),
            self.state(game, section),
        );
        crate::config::save("pane-layouts.toml", &saved)?;
        self.saved = saved;
        Ok(())
    }

    pub fn restore_detached_layout(&mut self, game: Game, section: Section, detached: &[Pane]) {
        let mut expected: Vec<_> = self
            .state(game, section)
            .iter()
            .map(|(_, pane)| *pane)
            .filter(|pane| !detached.contains(pane))
            .collect();
        if expected.is_empty() {
            expected.push(Pane::Empty);
        }
        let key = format!("{}-{}", crate::route::game_id(game), section.label());
        if let Some(layout) = self.saved.find(&key, &expected) {
            let restored = pane_grid::State::with_configuration(layout.configuration());
            self.layouts
                .iter_mut()
                .find(|(g, s, _)| *g == game && *s == section)
                .expect("opened workspace")
                .2 = restored;
        }
    }

    pub fn detach(&mut self, game: Game, section: Section, pane: Pane) {
        let state = &mut self
            .layouts
            .iter_mut()
            .find(|(g, s, _)| *g == game && *s == section)
            .expect("opened workspace")
            .2;
        let id = state
            .iter()
            .find(|(_, value)| **value == pane)
            .map(|(id, _)| *id);
        if let Some(id) = id
            && state.close(id).is_none()
        {
            *state.get_mut(id).expect("remaining pane") = Pane::Empty;
        }
    }

    pub fn dock(&mut self, game: Game, section: Section, pane: Pane) {
        let state = &mut self
            .layouts
            .iter_mut()
            .find(|(g, s, _)| *g == game && *s == section)
            .expect("opened workspace")
            .2;
        if state.iter().any(|(_, value)| *value == pane) {
            return;
        }
        let empty = state
            .iter()
            .find(|(_, value)| **value == Pane::Empty)
            .map(|(id, _)| *id);
        if let Some(id) = empty {
            *state.get_mut(id).expect("empty pane") = pane;
        } else {
            let anchor = *state.iter().next().expect("workspace has a pane").0;
            state.split(pane_grid::Axis::Vertical, anchor, pane);
        }
    }

    pub fn open(&mut self, game: Game, section: Section) {
        if self
            .layouts
            .iter()
            .any(|(g, s, _)| *g == game && *s == section)
        {
            return;
        }
        let commands = catalog::controls(game, section);
        let mut panes = Vec::new();
        if commands
            .iter()
            .any(|command| matches!(command, Command::Toggle(_)))
        {
            panes.push(Pane::Modifiers);
        }
        if commands
            .iter()
            .any(|command| !matches!(command, Command::Toggle(_) | Command::Stat(_)))
        {
            panes.push(Pane::Actions);
        }
        if commands
            .iter()
            .any(|command| matches!(command, Command::Stat(_)))
        {
            panes.push(Pane::Stats);
        }
        if section == Section::Utility && game != Game::Bloodborne {
            panes.push(Pane::Tools);
        }
        if panes.is_empty() {
            panes.push(Pane::Actions);
        }
        if section == Section::Player {
            panes.sort_by_key(|pane| match pane {
                Pane::Modifiers => 0,
                Pane::Stats => 1,
                _ => 2,
            });
        }
        let config = if section == Section::Target {
            panes.sort_by_key(|pane| if *pane == Pane::Actions { 0 } else { 1 });
            let mut controls = arrange(pane_grid::Axis::Vertical, &panes);
            if let pane_grid::Configuration::Split { ratio, .. } = &mut controls {
                *ratio = 0.65;
            }
            pane_grid::Configuration::Split {
                axis: pane_grid::Axis::Vertical,
                ratio: 0.34,
                a: Box::new(arrange(
                    pane_grid::Axis::Horizontal,
                    &Panel::ALL.map(Pane::Target),
                )),
                b: Box::new(controls),
            }
        } else {
            arrange(pane_grid::Axis::Vertical, &panes)
        };
        let expected = if section == Section::Target {
            Panel::ALL
                .map(Pane::Target)
                .into_iter()
                .chain(panes)
                .collect::<Vec<_>>()
        } else {
            panes
        };
        let key = format!("{}-{}", crate::route::game_id(game), section.label());
        let config = self
            .saved
            .find(&key, &expected)
            .map_or(config, |layout| layout.configuration());
        self.layouts
            .push((game, section, pane_grid::State::with_configuration(config)));
    }

    pub fn state(&self, game: Game, section: Section) -> &pane_grid::State<Pane> {
        &self
            .layouts
            .iter()
            .find(|(g, s, _)| *g == game && *s == section)
            .expect("workspace opened with section")
            .2
    }

    pub fn update(&mut self, game: Game, section: Section, action: Action) {
        if matches!(action, Action::Reset) {
            self.layouts.retain(|(g, s, _)| *g != game || *s != section);
            let old = std::mem::take(&mut self.saved);
            self.open(game, section);
            self.saved = old;
            return;
        }
        if let Some((_, _, state)) = self
            .layouts
            .iter_mut()
            .find(|(g, s, _)| *g == game && *s == section)
        {
            match action {
                Action::Drag(pane_grid::DragEvent::Dropped { pane, target }) => {
                    state.drop(pane, target)
                }
                Action::Resize(event) => state.resize(event.split, event.ratio.clamp(0.15, 0.85)),
                _ => {}
            }
        }
    }
}

pub const SURFACE: Color = Color::from_rgb8(19, 18, 22);

pub fn surface(_: &Theme) -> container::Style {
    container::Style {
        background: Some(SURFACE.into()),
        border: iced::Border {
            radius: 12.0.into(),
            ..iced::Border::default()
        },
        ..container::Style::default()
    }
}

pub fn drag_style(theme: &Theme) -> pane_grid::Style {
    let accent = theme.palette().primary;
    pane_grid::Style {
        hovered_region: pane_grid::Highlight {
            background: Color::TRANSPARENT.into(),
            border: iced::Border::default(),
        },
        hovered_split: pane_grid::Line {
            color: accent,
            width: 2.0,
        },
        picked_split: pane_grid::Line {
            color: accent,
            width: 3.0,
        },
    }
}

pub fn drop_highlight(theme: &Theme) -> pane_grid::Highlight {
    pane_grid::Highlight {
        background: Color {
            a: 0.10,
            ..theme.palette().primary
        }
        .into(),
        border: iced::Border {
            color: theme.palette().primary,
            width: 2.0,
            radius: 10.0.into(),
        },
    }
}

pub fn pane_surface(theme: &Theme, dragging: bool) -> container::Style {
    let mut style = surface(theme);
    if dragging {
        style.background = Some(Color { a: 0.88, ..SURFACE }.into());
        style.border.color = theme.palette().primary;
        style.border.width = 1.0;
        style.shadow = iced::Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
            offset: iced::Vector::new(0.0, 6.0),
            blur_radius: 20.0,
        };
    }
    style
}

pub fn focus_surface(theme: &Theme, dragging: bool, focused: bool) -> container::Style {
    let mut style = pane_surface(theme, dragging);
    if focused && !dragging {
        let accent = theme.palette().primary;
        style.background = Some(
            Color::from_rgb(
                SURFACE.r + accent.r * 0.025,
                SURFACE.g + accent.g * 0.025,
                SURFACE.b + accent.b * 0.025,
            )
            .into(),
        );
    }
    style
}

pub fn pane_id(pane: pane_grid::Pane) -> String {
    format!("practice-pane-{pane:?}")
}

pub fn focus_first<M: Send + 'static>(id: impl Into<iced::widget::Id>) -> iced::Task<M> {
    use iced::advanced::widget::{operate, operation};
    operate(operation::focusable::unfocus()).chain(operate(operation::scope(
        id.into(),
        operation::focusable::focus_next(),
    )))
}

pub fn pane_order<T>(state: &pane_grid::State<T>) -> Vec<pane_grid::Pane> {
    let mut regions: Vec<_> = state
        .layout()
        .pane_regions(0.0, 0.0, iced::Size::new(1000.0, 1000.0))
        .into_iter()
        .collect();
    regions.sort_by(|(_, a), (_, b)| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    regions.into_iter().map(|(pane, _)| pane).collect()
}

pub fn input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let mut style = text_input::default(theme, status);
    style.background = Color::from_rgb8(30, 28, 34).into();
    style.border = iced::Border {
        color: match status {
            text_input::Status::Focused { .. } => theme.palette().primary,
            text_input::Status::Hovered => Color::from_rgb8(107, 99, 116),
            _ => Color::TRANSPARENT,
        },
        width: 1.0,
        radius: 8.0.into(),
    };
    style.placeholder = Color::from_rgb8(172, 164, 182);
    style
}

pub fn pop_out<M: Clone + 'static>(message: M) -> iced::Element<'static, M> {
    iced::widget::tooltip(
        button(
            svg(svg::Handle::from_memory(include_bytes!(
                "../../assets/pop-out.svg"
            )))
            .width(18)
            .height(18),
        )
        .padding(8)
        .style(crate::app::control_button)
        .on_press(message),
        text("Pop out").size(12),
        iced::widget::tooltip::Position::Bottom,
    )
    .into()
}

pub fn title<'a, M: 'a, R>(label: &'static str) -> pane_grid::TitleBar<'a, M, Theme, R>
where
    R: iced::advanced::text::Renderer<Font = iced::Font> + iced::advanced::svg::Renderer + 'a,
{
    let label = row![
        svg(svg::Handle::from_memory(include_bytes!(
            "../../assets/drag-handle.svg"
        )))
        .width(14)
        .height(12),
        text(label).size(13).color(Color::from_rgb8(208, 201, 214)),
    ]
    .spacing(8)
    .align_y(iced::Center)
    .into();
    pane_grid::TitleBar::new(super::drag_label::decorative(label))
        .padding([12, 16])
        .style(|_| container::Style {
            background: Some(SURFACE.into()),
            ..container::Style::default()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rearrangement_survives_section_switch_and_can_reset() {
        let mut workspace = Workspace::default();
        let game = Game::EldenRing;
        workspace.open(game, Section::Target);
        let initial = workspace.state(game, Section::Target).layout().clone();
        let ids: Vec<_> = workspace
            .state(game, Section::Target)
            .iter()
            .map(|(id, _)| *id)
            .collect();
        workspace.update(
            game,
            Section::Target,
            Action::Drag(pane_grid::DragEvent::Dropped {
                pane: ids[0],
                target: pane_grid::Target::Pane(ids[1], pane_grid::Region::Center),
            }),
        );
        let changed = format!("{:?}", workspace.state(game, Section::Target).layout());
        assert_ne!(changed, format!("{initial:?}"));
        workspace.open(game, Section::Player);
        workspace.open(game, Section::Target);
        assert_eq!(
            changed,
            format!("{:?}", workspace.state(game, Section::Target).layout())
        );
        workspace.update(game, Section::Target, Action::Reset);
        assert_eq!(workspace.state(game, Section::Target).iter().count(), 5);
    }
}

#[cfg(test)]
mod detached_tests {
    use super::*;

    #[test]
    fn detached_pane_can_return_without_duplicating_other_panes() {
        let mut workspace = Workspace::default();
        workspace.open(Game::EldenRing, Section::Target);
        let pane = Pane::Target(Panel::Poise);
        workspace.detach(Game::EldenRing, Section::Target, pane);
        assert_eq!(
            workspace
                .state(Game::EldenRing, Section::Target)
                .iter()
                .count(),
            4
        );
        workspace.dock(Game::EldenRing, Section::Target, pane);
        workspace.dock(Game::EldenRing, Section::Target, pane);
        assert_eq!(
            workspace
                .state(Game::EldenRing, Section::Target)
                .iter()
                .count(),
            5
        );
    }

    #[test]
    fn real_target_layout_serializes_with_monitor_panes() {
        let mut workspace = Workspace::default();
        workspace.open(Game::EldenRing, Section::Target);
        let mut saved = super::super::layout::Saved::default();
        saved.set(
            "target".into(),
            workspace.state(Game::EldenRing, Section::Target),
        );
        let encoded = toml::to_string_pretty(&saved).unwrap();
        let restored: super::super::layout::Saved<Pane> = toml::from_str(&encoded).unwrap();
        let expected = workspace
            .state(Game::EldenRing, Section::Target)
            .iter()
            .map(|(_, pane)| *pane)
            .collect::<Vec<_>>();
        assert!(restored.find("target", &expected).is_some());
    }
}

#[cfg(test)]
mod column_tests {
    use super::*;

    #[test]
    fn target_groups_monitors_left_and_gives_actions_more_width() {
        let mut workspace = Workspace::default();
        workspace.open(Game::EldenRing, Section::Target);
        let state = workspace.state(Game::EldenRing, Section::Target);
        let regions = state
            .layout()
            .pane_regions(10.0, 0.0, iced::Size::new(1200.0, 800.0));
        let region = |pane| regions[state.iter().find(|(_, value)| **value == pane).unwrap().0];
        let health = region(Pane::Target(Panel::Overview));
        let poise = region(Pane::Target(Panel::Poise));
        let activity = region(Pane::Target(Panel::Activity));
        let actions = region(Pane::Actions);
        let modifiers = region(Pane::Modifiers);
        assert_eq!(health.x, poise.x);
        assert_eq!(poise.x, activity.x);
        assert!(health.y < poise.y && poise.y < activity.y);
        assert!(health.x < actions.x && actions.x < modifiers.x);
        assert!(actions.width > modifiers.width);
    }
}
