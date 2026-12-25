//! Serializable pane layouts, independent of the rendering toolkit.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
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

/// Deepest split nesting a layout may have.
pub const MAX_DEPTH: usize = 32;

impl<T: Copy + PartialEq> Layout<T> {
    /// Reject layouts that would misbehave: a pane twice (applying it would
    /// drop another pane), split ratios outside (0, 1) or not finite, or
    /// nesting deeper than [`MAX_DEPTH`]. Use it on anything decoded from
    /// outside (share codes, stored data from another version).
    pub fn validate(&self) -> anyhow::Result<()> {
        fn walk<T>(layout: &Layout<T>, depth: usize) -> anyhow::Result<()> {
            anyhow::ensure!(depth <= MAX_DEPTH, "The layout is nested too deeply");
            if let Layout::Split { ratio, a, b, .. } = layout {
                anyhow::ensure!(
                    ratio.is_finite() && *ratio > 0. && *ratio < 1.,
                    "The layout has an invalid split ratio"
                );
                walk(a, depth + 1)?;
                walk(b, depth + 1)?;
            }
            Ok(())
        }
        walk(self, 0)?;
        let values = self.values();
        for (index, value) in values.iter().enumerate() {
            anyhow::ensure!(
                !values[..index].contains(value),
                "The layout shows the same pane twice"
            );
        }
        Ok(())
    }

    /// Exactly the same panes as `other` (each once), in any arrangement.
    pub fn same_panes(&self, other: &Self) -> bool {
        let (a, b) = (self.values(), other.values());
        a.len() == b.len()
            && a.iter().all(|p| b.iter().filter(|q| *q == p).count() == 1)
            && b.iter().all(|p| a.iter().filter(|q| *q == p).count() == 1)
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_rejects_duplicates_bad_ratios_and_deep_nesting() {
        let pane = |v: u8| Box::new(Layout::Pane { value: v });
        let split = |ratio: f32, a: Box<Layout<u8>>, b: Box<Layout<u8>>| Layout::Split {
            horizontal: false,
            ratio,
            a,
            b,
        };
        assert!(split(0.5, pane(1), pane(2)).validate().is_ok());
        assert!(
            split(0.5, pane(1), pane(1)).validate().is_err(),
            "a pane twice"
        );
        assert!(split(f32::NAN, pane(1), pane(2)).validate().is_err());
        assert!(split(1.0, pane(1), pane(2)).validate().is_err());
        let mut deep = Layout::Pane { value: 0u8 };
        for v in 1..=40u8 {
            deep = split(0.5, Box::new(deep), pane(v));
        }
        assert!(deep.validate().is_err(), "too deep");
        // [X, X, Y] must not count as the same panes as [X, Y, Z].
        let twice = split(0.5, pane(1), Box::new(split(0.5, pane(1), pane(2))));
        let three = split(0.5, pane(1), Box::new(split(0.5, pane(2), pane(3))));
        assert!(!twice.same_panes(&three));
        assert!(three.same_panes(&split(0.3, pane(3), Box::new(split(0.6, pane(1), pane(2))))));
    }
}
