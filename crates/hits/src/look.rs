use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

/// `0xrrggbb`, kept as `#rrggbb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.trim().trim_start_matches('#');
        (hex.len() == 6 && hex.is_ascii())
            .then(|| u32::from_str_radix(hex, 16).ok())
            .flatten()
            .map(Self)
    }
}

impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "#{:06x}", self.0 & 0xff_ffff)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = String::deserialize(from)?;
        Self::parse(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("{text:?} isn't #rrggbb")))
    }
}

/// What a color is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Paint {
    /// Every other row.
    Stripe,
    /// The rows between those.
    Row,
    Current,
    /// A split without a hit.
    Clean,
    Hit,
    Fewer,
    More,
}

impl Paint {
    pub const ALL: [(Self, &str); 7] = [
        (Self::Row, "Rows"),
        (Self::Stripe, "Every other row"),
        (Self::Current, "Current split"),
        (Self::Clean, "No hits"),
        (Self::Hit, "Hits"),
        (Self::Fewer, "Fewer than the best"),
        (Self::More, "More than the best"),
    ];
}

/// A column with numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Column {
    Time,
    Hits,
    Way,
    Difference,
    Best,
    BestTime,
}

impl Column {
    pub const ALL: [(Self, &str); 6] = [
        (Self::Time, "Time"),
        (Self::BestTime, "Best time"),
        (Self::Way, "On the way"),
        (Self::Hits, "Hits"),
        (Self::Difference, "Difference"),
        (Self::Best, "Best"),
    ];

    pub fn name(self) -> &'static str {
        let known = Self::ALL.iter().find(|(column, _)| *column == self);
        known.map_or("", |(_, name)| name)
    }
}

/// Where a run's areas are named.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Areas {
    /// Beside the first split of each.
    #[default]
    Column,
    /// Above their splits, which can be folded away.
    Headings,
    Off,
}

/// A number about the whole run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Total {
    Hits,
    Difference,
    BestSoFar,
    BestRun,
    Time,
    Attempt,
    Splits,
}

impl Total {
    pub const ALL: [(Self, &str); 7] = [
        (Self::Hits, "Hits"),
        (Self::Difference, "To the best"),
        (Self::BestSoFar, "Best so far"),
        (Self::BestRun, "Best run"),
        (Self::Time, "Time"),
        (Self::Attempt, "Attempt"),
        (Self::Splits, "Split"),
    ];
}

/// How the splits of a run are shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Look {
    /// Every other row has another color.
    pub stripes: bool,
    pub areas: Areas,
    pub numbers: bool,
    pub row: u8,
    pub text: u8,
    /// Those that are shown, in this order.
    pub columns: Vec<Column>,
    pub totals: Vec<Total>,
    /// Those that aren't the theme's.
    pub colors: BTreeMap<Paint, Color>,
}

impl Default for Look {
    fn default() -> Self {
        use Column::{Best, Difference, Hits, Time, Way};
        Self {
            stripes: true,
            areas: Areas::Column,
            numbers: true,
            row: 27,
            text: 14,
            columns: vec![Way, Hits, Best, Difference, Time],
            totals: vec![
                Total::Hits,
                Total::Difference,
                Total::BestRun,
                Total::Time,
                Total::Attempt,
            ],
            colors: BTreeMap::new(),
        }
    }
}

impl Look {
    pub const ROW: std::ops::RangeInclusive<u8> = 21..=57;
    pub const TEXT: std::ops::RangeInclusive<u8> = 11..=24;

    /// Whatever a file says, within what can be shown.
    pub fn checked(mut self) -> Self {
        self.row = self.row.clamp(*Self::ROW.start(), *Self::ROW.end());
        self.text = self.text.clamp(*Self::TEXT.start(), *Self::TEXT.end());
        let mut seen = Vec::new();
        self.columns.retain(|column| {
            let is_new = !seen.contains(column);
            seen.push(*column);
            is_new
        });
        self
    }

    pub fn color(&self, paint: Paint) -> Option<u32> {
        self.colors.get(&paint).map(|color| color.0)
    }

    /// Show a column, after the others, or stop showing it.
    pub fn toggle_column(&mut self, column: Column) {
        match self.columns.iter().position(|shown| *shown == column) {
            Some(at) => {
                self.columns.remove(at);
            }
            None => self.columns.push(column),
        }
    }

    /// Move a column to the left or to the right.
    /// Put a column where another one is, or at the end if that isn't shown.
    pub fn move_column(&mut self, column: Column, to: Column) {
        let place = |look: &Self, column| look.columns.iter().position(|shown| *shown == column);
        let to = place(self, to);
        if let Some(from) = place(self, column) {
            self.columns.remove(from);
        }
        let to = to.unwrap_or(self.columns.len()).min(self.columns.len());
        self.columns.insert(to, column);
    }

    pub fn toggle_total(&mut self, total: Total) {
        if self.totals.contains(&total) {
            self.totals.retain(|shown| *shown != total);
        } else {
            self.totals.push(total);
            // They always come in the same order.
            let place = |total: &Total| Total::ALL.iter().position(|(known, _)| known == total);
            self.totals.sort_by_key(place);
        }
    }
}

/// What was counted in an area of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    /// The indexes of its first split and of the one after its last.
    pub from: usize,
    pub to: usize,
    pub hits: u32,
    /// The best attempt's, if it had one of the splits.
    pub best: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_is_kept_and_a_bad_one_is_made_to_fit() {
        let mut look = Look::default();
        look.colors.insert(Paint::Stripe, Color(0x01_02ff));
        let text = serde_json::to_string(&look).unwrap();
        assert!(text.contains(r##""stripe":"#0102ff""##), "{text}");
        assert_eq!(serde_json::from_str::<Look>(&text).unwrap(), look);
        let odd = r#"{"row":255,"text":0,"columns":["hits","hits","time"]}"#;
        let odd = serde_json::from_str::<Look>(odd).unwrap().checked();
        assert_eq!((odd.row, odd.text), (57, 11));
        assert_eq!(odd.columns, [Column::Hits, Column::Time]);
        assert!(odd.stripes);
        assert_eq!(Color::parse("#12345"), None);
        assert_eq!(Color::parse("ZZZZZZ"), None);
    }

    #[test]
    fn columns_move_within_the_table() {
        let mut look = Look {
            columns: vec![Column::Hits, Column::Best],
            ..Look::default()
        };
        // To the left, to the right and one that wasn't shown.
        look.move_column(Column::Best, Column::Hits);
        assert_eq!(look.columns, [Column::Best, Column::Hits]);
        look.move_column(Column::Best, Column::Hits);
        assert_eq!(look.columns, [Column::Hits, Column::Best]);
        look.move_column(Column::Time, Column::Best);
        assert_eq!(look.columns, [Column::Hits, Column::Time, Column::Best]);
        look.move_column(Column::Hits, Column::Way);
        assert_eq!(look.columns, [Column::Time, Column::Best, Column::Hits]);
        look.toggle_column(Column::Hits);
        assert_eq!(look.columns, [Column::Time, Column::Best]);
    }

    #[test]
    fn totals_keep_their_order() {
        let mut look = Look::default();
        look.toggle_total(Total::Hits);
        look.toggle_total(Total::Hits);
        assert_eq!(look, Look::default());
    }
}
