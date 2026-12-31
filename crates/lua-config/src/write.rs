//! Settings as Lua, and what an editor needs to know about them.
use crate::{
    acts::Event,
    hotkeys,
    shape::{Field, Shape, lua_name, short},
};
use anyhow::Result;
use std::{collections::BTreeMap, fmt::Write as _};
use toml::{Table as Settings, Value as Setting};
use veyveytool_core::{desktop_hotkeys, settings::Part};

/// More words than these get a name of their own.
const MOST_WORDS: usize = 8;

/// How long a line gets.
const WIDTH: usize = 100;

const START: &str = include_str!("start.lua");
const TYPES: &str = include_str!("types.lua");

/// The settings there are now as a file: what isn't the default, or everything
/// as comments if it's a file to start from.
pub fn export(parts: &[Part], is_start: bool) -> Result<String> {
    let all = (parts.iter()).map(|part| Ok((*part, part.to_export()?)));
    written(all.collect::<Result<_>>()?, is_start)
}

pub(crate) fn written(mut parts: Vec<(Part, Settings)>, is_start: bool) -> Result<String> {
    let mut text = match is_start {
        true => START.to_owned(),
        false => "local vt = veyveytool\n".to_owned(),
    };
    parts.sort_by_key(|(part, _)| part.group);
    for group in parts.chunk_by(|(one, _), (other, _)| one.group == other.group) {
        let mut lines = Vec::new();
        for (part, now) in group {
            add_part(part, now.clone(), &mut lines)?;
        }
        lines.retain(|line| is_start || !line.is_usual);
        let Some(((first, _), before)) = group.first().zip(lines.first()) else {
            continue;
        };
        writeln!(text, "\n-- {}", first.group.title())?;
        let mut before = before.is_long();
        for (at, line) in lines.iter().enumerate() {
            // Room around what has several lines.
            if at > 0 && (before || line.is_long()) {
                text.push('\n');
            }
            before = line.is_long();
            let off = if is_start { "-- " } else { "" };
            let code = line.code.replace('\n', &format!("\n{off}"));
            let has_room = is_start || line.code.len() + line.about.len() + 4 <= WIDTH;
            let about = match line.about.as_str() {
                about if !about.is_empty() && has_room && !line.is_long() => {
                    format!(" -- {about}")
                }
                _ => String::new(),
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

impl Line {
    fn is_long(&self) -> bool {
        self.code.contains('\n')
    }
}

fn add_part(part: &Part, mut now: Settings, lines: &mut Vec<Line>) -> Result<()> {
    let mut shape = Shape::of(&part.schema().to_value());
    let path = format!("vt.{}", lua_name(part.name()));
    let mut hotkeys = None;
    if part.file == desktop_hotkeys::FILE
        && let Some(entries) = now.get("entries")
    {
        hotkeys = hotkeys::lines(entries, &hotkeys::usual_hotkeys(Some(part)));
    }
    if hotkeys.is_some() {
        now.remove("entries");
        if let Shape::Fields(fields) = &mut shape {
            fields.retain(|field| field.name != "entries");
        }
    }
    add_lines(&shape, &path, &now, &part.defaults()?, lines);
    lines.extend(hotkeys.into_iter().flatten().map(|(code, is_usual)| Line {
        code,
        about: String::new(),
        is_usual,
    }));
    Ok(())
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
        let each = |(name, value): (&String, &Setting)| {
            let path = format!("{path}{}", key(name));
            let value_now = written_in(shape, name, value, 0, path.len() + 3);
            Line {
                code: format!("{path} = {value_now}"),
                about: String::new(),
                is_usual: usual.get(name) == Some(value),
            }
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
        let used = path.len() + 3;
        let value_now = value.map(|value| written_in(shape, &field.name, value, 0, used));
        lines.push(Line {
            code: format!("{path} = {}", value_now.as_deref().unwrap_or("nil")),
            about: field.about.clone(),
            // What isn't there can't be set.
            is_usual: value.is_none() || value == before.or(field.usual.as_ref()),
        });
    }
}

/// What comes after a table for a name in it.
fn key(name: &str) -> String {
    match is_word(name) {
        true => format!(".{name}"),
        false => format!("[{}]", quoted(name)),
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

/// Text as Lua has it, in brackets if it has several lines.
fn quoted(text: &str) -> String {
    let is_plain = |c: char| c == '\n' || c == '\t' || !c.is_control();
    if !text.contains('\n') || !text.chars().all(is_plain) {
        return format!("{text:?}");
    }
    // As many signs as it takes for the text not to end it.
    let after = format!("{text}]");
    let mut signs = (0..).map(|count| "=".repeat(count));
    let signs = signs.find(|signs| !after.contains(&format!("]{signs}]")));
    let signs = signs.unwrap_or_default();
    format!("[{signs}[\n{text}]{signs}]")
}

/// The value of `name` in a table of the shape `of`, after `used` letters of
/// its line.
fn written_in(of: &Shape, name: &str, value: &Setting, depth: usize, used: usize) -> String {
    let shape = match of {
        Shape::Map(each) => each,
        of => of.field(name).map_or(of, |field| &field.shape),
    };
    value_of(shape, value, depth, used)
}

fn value_of(shape: &Shape, value: &Setting, depth: usize, used: usize) -> String {
    let space = 4 * (depth + 1);
    match value {
        Setting::String(text) => quoted(text),
        Setting::Integer(number) => number.to_string(),
        Setting::Float(number) => short(*number).to_string(),
        Setting::Boolean(on) => on.to_string(),
        Setting::Datetime(time) => format!("{:?}", time.to_string()),
        Setting::Array(items) => {
            let each = |at: usize| match shape {
                Shape::List(each) => each,
                Shape::Tuple(all) => all.get(at).unwrap_or(shape),
                shape => shape,
            };
            let items: Vec<_> = (items.iter().enumerate())
                .map(|(at, item)| value_of(each(at), item, depth + 1, space))
                .collect();
            table(&items, depth, used)
        }
        Setting::Table(all) => {
            let shape = match shape {
                Shape::Any(shapes) => {
                    let is_it = |shape: &&Shape| all.keys().all(|name| shape.field(name).is_some());
                    let has_names = || shapes.iter().find(|shape| shape.has_names());
                    shapes
                        .iter()
                        .find(is_it)
                        .or_else(has_names)
                        .unwrap_or(shape)
                }
                shape => shape,
            };
            // In the order somebody thought of, and without what's usual.
            let place = |name: &str| match shape {
                Shape::Fields(fields) => fields.iter().position(|field| field.name == name),
                _ => None,
            };
            let mut all: Vec<_> = (all.iter())
                .filter(|(name, value)| {
                    let usual = shape.field(name).and_then(|field| field.usual.as_ref());
                    usual.is_none_or(|usual| usual != *value)
                })
                .collect();
            all.sort_by_key(|(name, _)| place(name));
            let items: Vec<_> = (all.into_iter())
                .map(|(name, value)| {
                    let shown = shape.field(name).map_or(name.as_str(), |field| &field.lua);
                    let shown = match is_word(shown) {
                        true => shown.to_owned(),
                        false => format!("[{}]", quoted(shown)),
                    };
                    let used = space + shown.len() + 3;
                    format!(
                        "{shown} = {}",
                        written_in(shape, name, value, depth + 1, used)
                    )
                })
                .collect();
            table(&items, depth, used)
        }
    }
}

/// In one line if there's room, else as many as fit into each, or one each if
/// they are tables or have names.
fn table(items: &[String], depth: usize, used: usize) -> String {
    if items.is_empty() {
        return "{}".into();
    }
    let one = format!("{{ {} }}", items.join(", "));
    if !one.contains('\n') && used + one.len() <= WIDTH {
        return one;
    }
    let space = "    ".repeat(depth);
    let is_word = |item: &String| !item.contains(['{', '=', '\n']);
    let mut lines: Vec<String> = Vec::new();
    for item in items {
        match lines.last_mut() {
            Some(line) if items.iter().all(is_word) && line.len() + item.len() + 3 <= WIDTH => {
                line.push_str(&format!(" {item},"));
            }
            _ => lines.push(format!("{space}    {item},")),
        }
    }
    format!("{{\n{}\n{space}}}", lines.join("\n"))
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
