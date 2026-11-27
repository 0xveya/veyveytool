use iced::widget::pane_grid::{self, Configuration, Node};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Layout<T> {
    Pane {
        value: T,
    },
    Split {
        horizontal: bool,
        ratio: f32,
        a: Box<Self>,
        b: Box<Self>,
    },
}

impl<T: Copy> Layout<T> {
    pub fn capture(state: &pane_grid::State<T>) -> Self {
        fn node<T: Copy>(state: &pane_grid::State<T>, current: &Node) -> Layout<T> {
            match current {
                Node::Pane(pane) => Layout::Pane {
                    value: *state.get(*pane).expect("layout pane exists"),
                },
                Node::Split {
                    axis, ratio, a, b, ..
                } => Layout::Split {
                    horizontal: *axis == pane_grid::Axis::Horizontal,
                    ratio: *ratio,
                    a: Box::new(node(state, a)),
                    b: Box::new(node(state, b)),
                },
            }
        }
        node(state, state.layout())
    }

    pub fn configuration(&self) -> Configuration<T> {
        match self {
            Self::Pane { value } => Configuration::Pane(*value),
            Self::Split {
                horizontal,
                ratio,
                a,
                b,
            } => Configuration::Split {
                axis: if *horizontal {
                    pane_grid::Axis::Horizontal
                } else {
                    pane_grid::Axis::Vertical
                },
                ratio: if ratio.is_finite() {
                    ratio.clamp(0.1, 0.9)
                } else {
                    0.5
                },
                a: Box::new(a.configuration()),
                b: Box::new(b.configuration()),
            },
        }
    }

    pub fn values(&self) -> Vec<T> {
        match self {
            Self::Pane { value } => vec![*value],
            Self::Split { a, b, .. } => a.values().into_iter().chain(b.values()).collect(),
        }
    }
}

#[derive(Deserialize, Serialize)]
pub struct Saved<T> {
    entries: Vec<Entry<T>>,
}

impl<T> Default for Saved<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

#[derive(Deserialize, Serialize)]
struct Entry<T> {
    key: String,
    layout: Layout<T>,
}

impl<T: Copy + PartialEq> Saved<T> {
    pub fn find(&self, key: &str, expected: &[T]) -> Option<&Layout<T>> {
        let layout = &self.entries.iter().find(|entry| entry.key == key)?.layout;
        let values = layout.values();
        (values.len() == expected.len()
            && expected
                .iter()
                .all(|value| values.iter().filter(|v| *v == value).count() == 1))
        .then_some(layout)
    }

    pub fn set(&mut self, key: String, state: &pane_grid::State<T>) {
        let layout = Layout::capture(state);
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.key == key) {
            entry.layout = layout;
        } else {
            self.entries.push(Entry { key, layout });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_layout_round_trips_and_rejects_missing_panes() {
        let (mut state, first) = pane_grid::State::new(1u8);
        let (_, split) = state.split(pane_grid::Axis::Vertical, first, 2).unwrap();
        state.resize(split, 0.37);
        let mut saved = Saved::default();
        saved.set("items".into(), &state);
        let encoded = toml::to_string(&saved).unwrap();
        let decoded: Saved<u8> = toml::from_str(&encoded).unwrap();
        let restored = pane_grid::State::with_configuration(
            decoded.find("items", &[1, 2]).unwrap().configuration(),
        );
        assert_eq!(
            format!("{:?}", Layout::capture(&state)),
            format!("{:?}", Layout::capture(&restored))
        );
        assert!(decoded.find("items", &[1, 2, 3]).is_none());
    }
}
