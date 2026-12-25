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

    /// Two panes beside each other become the one that `instead` returns for them.
    pub fn one_instead(&self, instead: &mut impl FnMut(T, T) -> Option<T>) -> Self {
        match self {
            Self::Pane { value } => Self::Pane { value: *value },
            Self::Split {
                horizontal,
                ratio,
                a,
                b,
            } => {
                if !horizontal
                    && let (Self::Pane { value: a }, Self::Pane { value: b }) = (&**a, &**b)
                    && let Some(value) = instead(*a, *b)
                {
                    return Self::Pane { value };
                }
                Self::Split {
                    horizontal: *horizontal,
                    ratio: *ratio,
                    a: Box::new(a.one_instead(instead)),
                    b: Box::new(b.one_instead(instead)),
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

    /// Adds a pane where it is in `like`: on the same side of the panes that
    /// were next to it, as big as it was. `false` if it's here already, or none
    /// of the others is.
    pub fn put_back(&mut self, value: T, like: &Self) -> bool {
        let here = self.values();
        if here.contains(&value) {
            return false;
        }
        let Some(place) = like.place_of(value, &here) else {
            return false;
        };
        let beside = self.around(&place.beside);
        let old = Box::new(beside.clone());
        let new = Box::new(Self::Pane { value });
        let (a, b) = if place.before { (new, old) } else { (old, new) };
        *beside = Self::Split {
            horizontal: place.horizontal,
            ratio: place.ratio,
            a,
            b,
        };
        true
    }

    /// Where a pane is, seen from the closest panes that are also in `here`.
    fn place_of(&self, value: T, here: &[T]) -> Option<Place<T>> {
        let Self::Split {
            horizontal,
            ratio,
            a,
            b,
        } = self
        else {
            return None;
        };
        let before = a.values().contains(&value);
        let (own, other) = if before { (a, b) } else { (b, a) };
        if !own.values().contains(&value) {
            return None;
        }
        own.place_of(value, here).or_else(|| {
            let mut beside = other.values();
            beside.retain(|pane| here.contains(pane));
            (!beside.is_empty()).then_some(Place {
                beside,
                horizontal: *horizontal,
                ratio: *ratio,
                before,
            })
        })
    }

    /// The smallest part with all of these panes.
    fn around(&mut self, panes: &[T]) -> &mut Self {
        let has_all = |part: &Self| {
            let values = part.values();
            panes.iter().all(|pane| values.contains(pane))
        };
        let (in_a, in_b) = match &*self {
            Self::Split { a, b, .. } => (has_all(a), has_all(b)),
            Self::Pane { .. } => (false, false),
        };
        if !in_a && !in_b {
            return self;
        }
        match self {
            Self::Split { a, b, .. } => (if in_a { a } else { b }).around(panes),
            part => part,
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

/// Where a pane is in a layout.
struct Place<T> {
    /// The panes on the other side of its split.
    beside: Vec<T>,
    horizontal: bool,
    ratio: f32,
    before: bool,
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
    }

    #[test]
    fn a_pane_goes_back_to_where_it_was() {
        let pane = |v: u8| Box::new(Layout::Pane { value: v });
        let split = |horizontal, ratio, a, b| {
            Box::new(Layout::Split {
                horizontal,
                ratio,
                a,
                b,
            })
        };
        let whole = *split(
            false,
            0.3,
            split(true, 0.2, pane(1), split(true, 0.6, pane(2), pane(3))),
            split(false, 0.7, pane(4), pane(5)),
        );
        for value in 1..=5 {
            let mut layout = whole.clone().without(value).unwrap();
            assert!(layout.put_back(value, &whole));
            assert_eq!(layout, whole, "{value}");
            assert!(!layout.put_back(value, &whole), "it's there already");
        }
        // Its neighbor is gone too: next to what else was in that column.
        let without = |gone: &[u8]| {
            (gone.iter()).fold(whole.clone(), |layout, pane| layout.without(*pane).unwrap())
        };
        let mut layout = without(&[2, 3]);
        assert!(layout.put_back(3, &whole));
        assert_eq!(layout.values(), [1, 3, 4, 5]);
        assert!(layout.put_back(2, &whole));
        assert_eq!(layout.values(), [1, 2, 3, 4, 5]);
        assert!(!Layout::Pane { value: 9 }.put_back(1, &whole));
    }

    #[test]
    fn one_pane_can_stand_in_for_two_beside_each_other() {
        let split = |horizontal, a, b| Layout::Split {
            horizontal,
            ratio: 0.5,
            a: Box::new(a),
            b: Box::new(b),
        };
        let pane = |value| Layout::<u8>::Pane { value };
        let layout = split(
            true,
            split(false, pane(1), pane(2)),
            split(false, pane(3), pane(4)),
        );
        let one = layout.one_instead(&mut |a, b| (a == 3).then_some(b));
        assert_eq!(one, split(true, split(false, pane(1), pane(2)), pane(4)));
        let above = split(true, pane(3), pane(4));
        assert_eq!(above.one_instead(&mut |_, b| Some(b)), above);
    }
}
