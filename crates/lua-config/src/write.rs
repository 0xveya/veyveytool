//! Settings as Lua, and what an editor needs to know about them.
use crate::{
    acts::Event,
    shape::{Field, Shape, lua_name, short},
};
use anyhow::Result;
use std::{collections::BTreeMap, fmt::Write as _};
use toml::{Table as Settings, Value as Setting};
use veyveytool_core::settings::Part;

/// More words than these get a name of their own.
const MOST_WORDS: usize = 8;

const START: &str = include_str!("start.lua");
const TYPES: &str = include_str!("types.lua");

/// The settings there are now as a file. What isn't the default counts, and the
/// rest is there as comments, or everything if it's a file to start from.
pub fn export(parts: &[Part], is_start: bool) -> Result<String> {
    let mut text = match is_start {
        true => START.to_owned(),
        false => "local vt = veyveytool\n".to_owned(),
    };
    for part in parts {
        let shape = Shape::of(&part.schema().to_value());
        let path = format!("vt.{}", lua_name(part.name()));
        let mut lines = Vec::new();
        add_lines(&shape, &path, &part.now()?, &part.defaults()?, &mut lines);
        text.push('\n');
        for line in lines {
            let off = if is_start || line.is_usual { "-- " } else { "" };
            // A table has several lines.
            let code = line.code.replace('\n', &format!("\n{off}"));
            let about = match line.about.as_str() {
                "" => String::new(),
                about => format!(" -- {about}"),
            };
            writeln!(text, "{off}{code}{about}")?;
        }
    }
    Ok(text)
}

struct Line {
    code: String,
    about: String,
    /// It's the default.
    is_usual: bool,
}

/// A line for each setting in `shape`, which is at `path`.
fn add_lines(shape: &Shape, path: &str, now: &Settings, usual: &Settings, lines: &mut Vec<Line>) {
    let Shape::Fields(fields) = shape else {
        // Nothing is in it yet.
        if now.is_empty() {
            return lines.push(Line {
                code: format!("{path} = {{}}"),
                about: String::new(),
                is_usual: true,
            });
        }
        let each = |(name, value): (&String, &Setting)| Line {
            code: format!("{path}{} = {}", key(name), written(shape, name, value, 0)),
            about: String::new(),
            is_usual: usual.get(name) == Some(value),
        };
        return lines.extend(now.iter().map(each));
    };
    for field in fields {
        let path = format!("{path}{}", key(&field.lua));
        let (value, before) = (now.get(&field.name), usual.get(&field.name));
        if let Some(Setting::Table(inner)) = value
            && field.shape.has_names()
        {
            let nothing = Settings::new();
            let before = before.and_then(Setting::as_table).unwrap_or(&nothing);
            add_lines(&field.shape, &path, inner, before, lines);
            continue;
        }
        let value_now = value.map(|value| written(shape, &field.name, value, 0));
        lines.push(Line {
            code: format!("{path} = {}", value_now.as_deref().unwrap_or("nil")),
            about: field.about.clone(),
            is_usual: value == before,
        });
    }
}

/// What comes after a table for a name in it.
fn key(name: &str) -> String {
    match is_word(name) {
        true => format!(".{name}"),
        false => format!("[{name:?}]"),
    }
}

fn is_word(name: &str) -> bool {
    const TAKEN: [&str; 22] = [
        "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if",
        "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
    ];
    let is_part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    !TAKEN.contains(&name)
        && name.chars().all(is_part)
        && name.starts_with(|c: char| !c.is_ascii_digit())
}

/// The value of `name` in a table of the shape `of`.
fn written(of: &Shape, name: &str, value: &Setting, depth: usize) -> String {
    let shape = match of {
        Shape::Map(each) => each,
        of => of.field(name).map_or(of, |field| &field.shape),
    };
    value_of(shape, value, depth)
}

fn value_of(shape: &Shape, value: &Setting, depth: usize) -> String {
    match value {
        Setting::String(text) => format!("{text:?}"),
        Setting::Integer(number) => number.to_string(),
        Setting::Float(number) => short(*number).to_string(),
        Setting::Boolean(on) => on.to_string(),
        Setting::Datetime(time) => format!("{:?}", time.to_string()),
        Setting::Array(items) if items.is_empty() => "{}".into(),
        Setting::Table(all) if all.is_empty() => "{}".into(),
        Setting::Array(items) => {
            let each = |at: usize| match shape {
                Shape::List(each) => each,
                Shape::Tuple(all) => all.get(at).unwrap_or(shape),
                shape => shape,
            };
            let has_tables = items.iter().any(Setting::is_table);
            let inner = depth + usize::from(has_tables);
            let items = items.iter().enumerate();
            let items: Vec<_> = items
                .map(|(at, item)| value_of(each(at), item, inner))
                .collect();
            match has_tables {
                true => lines_of(&items, depth),
                false => format!("{{ {} }}", items.join(", ")),
            }
        }
        Setting::Table(all) => {
            let shape = match shape {
                Shape::Any(shapes) => {
                    let has_names = shapes.iter().find(|shape| shape.has_names());
                    has_names.unwrap_or(shape)
                }
                shape => shape,
            };
            let items: Vec<_> = (all.iter())
                .map(|(name, value)| {
                    let shown = shape.field(name).map_or(name.as_str(), |field| &field.lua);
                    let shown = match is_word(shown) {
                        true => shown.to_owned(),
                        false => format!("[{shown:?}]"),
                    };
                    format!("{shown} = {}", written(shape, name, value, depth + 1))
                })
                .collect();
            lines_of(&items, depth)
        }
    }
}

fn lines_of(items: &[String], depth: usize) -> String {
    let space = "    ".repeat(depth);
    let items = items.iter().map(|item| format!("{space}    {item},\n"));
    format!("{{\n{}{space}}}", items.collect::<String>())
}

/// What lua-language-server needs to know about `veyveytool`.
pub fn types(parts: &[Part]) -> String {
    let mut classes = Classes::default();
    let mut fields = String::new();
    for part in parts {
        let name = lua_name(part.name());
        let shape = Shape::of(&part.schema().to_value());
        let kind = classes.kind(&shape, &format!("veyveytool.{name}"), false);
        let _ = writeln!(fields, "---@field {name} {kind}");
    }
    let mut text = TYPES.replace("---FIELDS\n", &fields);
    for (name, about) in Event::ALL {
        let fields: String = (about.iter())
            .map(|(name, kind)| format!("---@field {name} {kind}\n"))
            .collect();
        let _ = write!(text, "\n---@class veyveytool.event.{name}\n{fields}");
    }
    for (name, class) in classes.all {
        let _ = write!(text, "\n{}", class.replace("NAME", &name));
    }
    text
}

/// What has a name of its own.
#[derive(Default)]
struct Classes {
    all: BTreeMap<String, String>,
}

impl Classes {
    /// The type of a setting. In a list or by name it's written as a whole, and
    /// then nothing has to be there.
    fn kind(&mut self, shape: &Shape, name: &str, is_whole: bool) -> String {
        match shape {
            Shape::Bool => "boolean".into(),
            Shape::Integer { .. } => "integer".into(),
            Shape::Number => "number".into(),
            Shape::Text | Shape::Color => "string".into(),
            Shape::Word(words) => {
                let has_abouts = words.iter().any(|(_, about)| !about.is_empty());
                if words.len() <= MOST_WORDS && !has_abouts {
                    let words = words.iter().map(|(word, _)| format!("{word:?}"));
                    return words.collect::<Vec<_>>().join("|");
                }
                let words = words.iter().map(|(word, about)| match about.as_str() {
                    "" => format!("---| {word:?}\n"),
                    about => format!("---| {word:?} # {about}\n"),
                });
                let words = words.collect::<String>();
                self.all
                    .insert(name.to_owned(), format!("---@alias NAME\n{words}"));
                name.to_owned()
            }
            Shape::List(each) => format!("({})[]", self.kind(each, &format!("{name}.item"), true)),
            Shape::Tuple(all) => {
                let all = all.iter().enumerate();
                let all = all.map(|(at, each)| self.kind(each, &format!("{name}.{at}"), true));
                format!("[{}]", all.collect::<Vec<_>>().join(", "))
            }
            Shape::Map(each) => {
                let each = self.kind(each, &format!("{name}.item"), true);
                format!("table<string, {each}>")
            }
            Shape::Fields(fields) => {
                let fields: String = (fields.iter())
                    .map(|field| self.field(field, name, is_whole))
                    .collect();
                self.all
                    .insert(name.to_owned(), format!("---@class NAME\n{fields}"));
                name.to_owned()
            }
            Shape::Any(all) if all.is_empty() => "any".into(),
            Shape::Any(all) => {
                let all = all.iter().enumerate();
                let all = all.map(|(at, each)| self.kind(each, &format!("{name}.{at}"), is_whole));
                all.collect::<Vec<_>>().join("|")
            }
        }
    }

    fn field(&mut self, field: &Field, name: &str, is_whole: bool) -> String {
        let Field {
            lua, about, shape, ..
        } = field;
        let kind = self.kind(shape, &format!("{name}.{lua}"), is_whole);
        // Tables and lists are always there, so that they can be changed.
        let is_there = shape.has_names() || matches!(shape, Shape::List(_));
        let mark = if is_there && !is_whole { "" } else { "?" };
        let lua = match is_word(lua) {
            true => format!("{lua}{mark}"),
            false => format!("[{lua:?}]{mark}"),
        };
        match about.as_str() {
            "" => format!("---@field {lua} {kind}\n"),
            about => format!("---@field {lua} {kind} {about}\n"),
        }
    }
}
