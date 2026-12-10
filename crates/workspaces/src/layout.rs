//! Serializable pane layouts, independent of the rendering toolkit.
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

impl<T: Copy + PartialEq> Layout<T> {
    /// Fit columns to a narrow viewport without changing the persisted arrangement.
    pub fn fit_width(&self, width: f32, min_pane_width: f32) -> Self {
        match self {
            Self::Pane { value } => Self::Pane { value: *value },
            Self::Split {
                horizontal,
                ratio,
                a,
                b,
            } => {
                let horizontal = *horizontal
                    || width * ratio < min_pane_width
                    || width * (1. - ratio) < min_pane_width;
                let (a_width, b_width) = if horizontal {
                    (width, width)
                } else {
                    (width * ratio, width * (1. - ratio))
                };
                Self::Split {
                    horizontal,
                    ratio: *ratio,
                    a: Box::new(a.fit_width(a_width, min_pane_width)),
                    b: Box::new(b.fit_width(b_width, min_pane_width)),
                }
            }
        }
    }
    pub fn values(&self) -> Vec<T> {
        match self {
            Self::Pane { value } => vec![*value],
            Self::Split { a, b, .. } => a.values().into_iter().chain(b.values()).collect(),
        }
    }

    pub fn split(&mut self, target: T, value: T, horizontal: bool, before: bool) -> bool {
        match self {
            Self::Pane { value: current } if *current == target => {
                let old = Self::Pane { value: *current };
                let new = Self::Pane { value };
                let (a, b) = if before { (new, old) } else { (old, new) };
                *self = Self::Split {
                    horizontal,
                    ratio: 0.5,
                    a: Box::new(a),
                    b: Box::new(b),
                };
                true
            }
            Self::Split { a, b, .. } => {
                a.split(target, value, horizontal, before)
                    || b.split(target, value, horizontal, before)
            }
            _ => false,
        }
    }

    /// Remove a pane and collapse its parent split. None means the last pane was removed.
    pub fn without(self, target: T) -> Option<Self> {
        match self {
            Self::Pane { value } => (value != target).then_some(Self::Pane { value }),
            Self::Split {
                horizontal,
                ratio,
                a,
                b,
            } => match (a.without(target), b.without(target)) {
                (Some(a), Some(b)) => Some(Self::Split {
                    horizontal,
                    ratio,
                    a: Box::new(a),
                    b: Box::new(b),
                }),
                (a, b) => a.or(b),
            },
        }
    }

    pub fn normalize(&mut self) {
        if let Self::Split { ratio, a, b, .. } = self {
            *ratio = if ratio.is_finite() {
                ratio.clamp(0.1, 0.9)
            } else {
                0.5
            };
            a.normalize();
            b.normalize();
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Saved<T> {
    entries: Vec<Entry<T>>,
}
#[derive(Clone, Deserialize, Serialize)]
struct Entry<T> {
    key: String,
    layout: Layout<T>,
}
impl<T> Default for Saved<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}
impl<T: Copy + PartialEq> Saved<T> {
    pub fn find(&self, key: &str, expected: &[T]) -> Option<Layout<T>> {
        let mut layout = self
            .entries
            .iter()
            .find(|entry| entry.key == key)?
            .layout
            .clone();
        let values = layout.values();
        if values.len() != expected.len()
            || !expected
                .iter()
                .all(|value| values.iter().filter(|v| *v == value).count() == 1)
        {
            return None;
        }
        layout.normalize();
        Some(layout)
    }
    pub fn set(&mut self, key: String, mut layout: Layout<T>) {
        layout.normalize();
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.key == key) {
            entry.layout = layout;
        } else {
            self.entries.push(Entry { key, layout });
        }
    }
}
