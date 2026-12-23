//! The text that narrows the tree to some saves: `#hitless boss:sif ng:0`.
//!
//! Every part has to match. `a,b` matches either, `-` in front turns a part
//! around, and quotes keep spaces. Bare words are looked for in everything a
//! save has: its path, fields, tags, runs, links and note.
//!
//! What a folder is tagged with counts for everything in it.
use crate::{
    View,
    meta::{self, Meta},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    negative: bool,
    test: Test,
}

#[derive(Clone, Debug, PartialEq)]
enum Test {
    Word(String),
    Tag(String),
    /// A field has one of these values.
    Field(String, Vec<Value>),
    Run(Vec<String>),
    Split(Vec<String>),
    /// The snapshot says one of these bosses is dead, or that none is.
    Killed(Vec<String>, bool),
    Has(String),
}

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Text(String),
    /// The order of the field's value to a number, and whether equal is fine.
    Number(Option<std::cmp::Ordering>, bool, f64),
}

impl Value {
    fn parse(text: &str) -> Self {
        use std::cmp::Ordering::{Greater, Less};
        let (order, equal, rest) = if let Some(rest) = text.strip_prefix(">=") {
            (Some(Greater), true, rest)
        } else if let Some(rest) = text.strip_prefix("<=") {
            (Some(Less), true, rest)
        } else if let Some(rest) = text.strip_prefix('>') {
            (Some(Greater), false, rest)
        } else if let Some(rest) = text.strip_prefix('<') {
            (Some(Less), false, rest)
        } else {
            (None, true, text)
        };
        match rest.trim().trim_start_matches('+').parse() {
            Ok(number) => Self::Number(order, equal, number),
            Err(_) => Self::Text(text.to_owned()),
        }
    }

    fn matches(&self, value: &str) -> bool {
        match self {
            Self::Text(text) => value.to_lowercase().contains(text),
            Self::Number(order, equal, number) => {
                let Ok(value) = value.trim().parse::<f64>() else {
                    // `weapon:15` still finds `Uchigatana +15`.
                    return order.is_none() && value.contains(&number.to_string());
                };
                match value.partial_cmp(number) {
                    Some(std::cmp::Ordering::Equal) => *equal,
                    found => order.is_some() && found == *order,
                }
            }
        }
    }
}

/// Splits at spaces outside quotes, keeping the quotes.
fn words(text: &str, at: impl Fn(char) -> bool) -> Vec<&str> {
    let mut quoted = false;
    text.split(|c| {
        quoted ^= c == '"';
        !quoted && at(c)
    })
    .filter(|word| !word.is_empty())
    .collect()
}

fn plain(text: &str) -> String {
    text.replace('"', "").trim().to_lowercase()
}

impl Filter {
    pub fn parse(text: &str) -> Self {
        let parts = words(text, char::is_whitespace)
            .into_iter()
            .filter_map(|word| {
                let (negative, word) = match word.strip_prefix('-') {
                    Some(word) => (true, word),
                    None => (false, word),
                };
                let test = if let Some(tag) = word.strip_prefix('#') {
                    Test::Tag(plain(tag))
                } else if let Some((key, values)) =
                    word.split_once(':').filter(|(key, _)| !key.contains('"'))
                {
                    let values: Vec<_> = words(values, |c| c == ',')
                        .into_iter()
                        .map(plain)
                        .filter(|value| !value.is_empty())
                        .collect();
                    match key.to_lowercase().as_str() {
                        // Still being typed.
                        _ if values.is_empty() => return None,
                        "tag" => Test::Tag(values.into_iter().next()?),
                        "run" => Test::Run(values),
                        "split" => Test::Split(values),
                        "killed" | "dead" => Test::Killed(values, true),
                        "alive" => Test::Killed(values, false),
                        "has" => Test::Has(values.into_iter().next()?),
                        key => Test::Field(
                            key.to_owned(),
                            values.iter().map(|value| Value::parse(value)).collect(),
                        ),
                    }
                } else {
                    Test::Word(plain(word))
                };
                let is_empty =
                    matches!(&test, Test::Word(text) | Test::Tag(text) if text.is_empty());
                (!is_empty).then_some(Part { negative, test })
            })
            .collect();
        Self { parts }
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// The nodes of the saves that match, in order.
    pub fn saves(&self, view: &View) -> Vec<usize> {
        (0..view.nodes.len())
            .filter(|index| !view.nodes[*index].is_folder && self.matches(view, *index))
            .collect()
    }

    fn matches(&self, view: &View, index: usize) -> bool {
        // The save, then the folders it's in.
        let mut chain: Vec<&crate::Node> = Vec::with_capacity(4);
        let mut cur = Some(&view.nodes[index]);
        while let Some(node) = cur {
            chain.push(node);
            cur = node.parent.map(|parent| &view.nodes[parent]);
        }
        let metas: Vec<&Meta> = chain
            .iter()
            .filter_map(|node| node.meta.as_deref())
            .collect();
        let own = view.nodes[index].meta.as_deref();
        let mut path_lower: Option<String> = None;
        self.parts.iter().all(|part| {
            let found = match &part.test {
                Test::Word(word) => {
                    let path = path_lower.get_or_insert_with(|| view.path(index).to_lowercase());
                    path.contains(word)
                        || chain.iter().any(|node| {
                            view.about
                                .get(&node.id)
                                .is_some_and(|about| about.to_lowercase().contains(word))
                        })
                }
                Test::Tag(tag) => {
                    (metas.iter().flat_map(|meta| &meta.tags)).any(|own| own.starts_with(tag))
                }
                Test::Field(key, values) => {
                    let value = metas.iter().find_map(|meta| meta.field(key));
                    value.is_some_and(|value| values.iter().any(|wanted| wanted.matches(value)))
                }
                Test::Run(names) => (metas.iter().flat_map(|meta| &meta.runs))
                    .any(|pair| contains(&pair.run_name, names)),
                Test::Split(names) => (metas.iter().flat_map(|meta| &meta.runs))
                    .any(|pair| contains(&pair.split_name, names)),
                Test::Killed(names, dead) => match own.and_then(|meta| meta.is_killed(names)) {
                    Some(killed) => killed == *dead,
                    // Nobody knows, so it's neither killed nor alive.
                    None => return false,
                },
                Test::Has(what) => metas.iter().any(|meta| match what.as_str() {
                    "note" => !meta.note.is_empty(),
                    "link" | "links" => !meta.links.is_empty(),
                    "tag" | "tags" => !meta.tags.is_empty(),
                    "run" | "runs" | "split" | "splits" => !meta.runs.is_empty(),
                    key => meta.field(key).is_some(),
                }),
            };
            found != part.negative
        })
    }
}

fn contains(text: &str, any: &[String]) -> bool {
    let text = text.to_lowercase();
    any.iter().any(|word| text.contains(word.as_str()))
}

/// A part that finds what has this value, to add to a filter.
pub fn part(key: &str, value: &str) -> String {
    if key == meta::TAG_KEY {
        return format!("#{value}");
    }
    if value.contains([' ', ',']) {
        format!("{key}:\"{value}\"")
    } else {
        format!("{key}:{value}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_told_apart() {
        let parse = |text| Filter::parse(text).parts;
        let one = |text| parse(text).pop().unwrap();
        assert_eq!(parse("  \"\" # boss: -").len(), 0);
        assert_eq!(one("Sif").test, Test::Word("sif".into()));
        assert_eq!(one("\"wolf sif\"").test, Test::Word("wolf sif".into()));
        assert_eq!(one("-#Hitless").test, Test::Tag("hitless".into()));
        assert!(one("-#hitless").negative);
        assert_eq!(
            one("run:\"All Bosses\",any").test,
            Test::Run(vec!["all bosses".into(), "any".into()])
        );
        assert_eq!(parse("boss:\"o & s\" ng:0").len(), 2);
    }

    #[test]
    fn numbers_compare_and_text_contains() {
        let matches = |wanted: &str, value: &str| Value::parse(wanted).matches(value);
        assert!(matches("0", "0") && !matches("0", "10") && !matches("1", "0"));
        assert!(matches("<40", "39") && !matches("<40", "40") && matches("<=40", "40"));
        assert!(matches(">=1", "7") && !matches(">1", "1"));
        assert!(matches("15", "Uchigatana +15") && !matches(">1", "Club"));
        assert!(matches("uchi", "Uchigatana +15"));
    }

    #[test]
    fn a_part_made_from_a_value_finds_it() {
        assert_eq!(part("boss", "Sif"), "boss:Sif");
        assert_eq!(
            part("boss", "Great Grey Wolf Sif"),
            "boss:\"Great Grey Wolf Sif\""
        );
        assert_eq!(part(meta::TAG_KEY, "hitless"), "#hitless");
    }
}
