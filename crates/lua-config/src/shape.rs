//! What settings can be, from the schema of their types.
use serde_json::{Map, Value};
use toml::Value as Setting;
use veyveytool_lua::mlua::{self, Lua, Table, Value as LuaValue};

/// More words than these aren't listed in a message.
const MOST_WORDS: usize = 30;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Shape {
    Bool,
    Integer {
        least: Option<i64>,
        most: Option<i64>,
    },
    Number,
    Text,
    Color,
    /// One of these words, with what they mean.
    Word(Vec<(String, String)>),
    List(Box<Shape>),
    /// With any names.
    Map(Box<Shape>),
    Fields(Vec<Field>),
    /// Something of each.
    Tuple(Vec<Shape>),
    /// One of these.
    Any(Vec<Shape>),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Field {
    /// As in the file.
    pub name: String,
    /// As in Lua.
    pub lua: String,
    pub about: String,
    pub shape: Shape,
    /// What it is if it's left out of a table.
    pub usual: Option<Setting>,
}

/// A value in a message.
pub(crate) fn shown(value: &LuaValue) -> String {
    match value {
        LuaValue::String(text) => format!("{:?}", text.to_string_lossy()),
        LuaValue::Integer(number) => number.to_string(),
        LuaValue::Number(number) => number.to_string(),
        LuaValue::Boolean(on) => on.to_string(),
        LuaValue::Nil => "nothing".into(),
        value => format!("a {}", value.type_name()),
    }
}

/// `apart-ms` can't be written after a dot in Lua, so it's `apart_ms`.
pub(crate) fn lua_name(name: &str) -> String {
    name.replace('-', "_")
}

impl Field {
    pub fn is(&self, name: &str) -> bool {
        self.lua == name || self.name == name
    }
}

impl Shape {
    pub fn of(schema: &Value) -> Self {
        Self::read(schema, schema["$defs"].as_object())
    }

    fn read(schema: &Value, known: Option<&Map<String, Value>>) -> Self {
        if let Some(name) = schema["$ref"].as_str() {
            let name = name.rsplit('/').next().unwrap_or_default();
            let schema = known.and_then(|known| known.get(name));
            return schema.map_or(Self::Any(Vec::new()), |schema| Self::read(schema, known));
        }
        if let Some(words) = schema["enum"].as_array() {
            let words = words.iter().filter_map(Value::as_str);
            return Self::Word(words.map(|word| (word.to_owned(), String::new())).collect());
        }
        if let Some(word) = schema["const"].as_str() {
            return Self::Word(vec![(word.to_owned(), about(schema))]);
        }
        let all = schema["oneOf"].as_array().or(schema["anyOf"].as_array());
        if let Some(all) = all {
            let all = all.iter().filter(|schema| schema["type"] != "null");
            return Self::any(all.map(|schema| Self::read(schema, known)).collect());
        }
        match &schema["type"] {
            Value::String(kind) => Self::kind(kind, schema, known),
            // `null` is left out, as it can't be in a file.
            Value::Array(kinds) => {
                let kinds = kinds.iter().filter_map(Value::as_str);
                let kinds = kinds.filter(|kind| *kind != "null");
                Self::any(kinds.map(|kind| Self::kind(kind, schema, known)).collect())
            }
            _ => Self::Any(Vec::new()),
        }
    }

    /// One of these. Words from different places are together.
    fn any(all: Vec<Self>) -> Self {
        let mut shapes = Vec::new();
        let mut words = Vec::new();
        for shape in all {
            match shape {
                Self::Word(more) => words.extend(more),
                Self::Any(more) => shapes.extend(more),
                shape => shapes.push(shape),
            }
        }
        if !words.is_empty() {
            shapes.insert(0, Self::Word(words));
        }
        match shapes.len() {
            1 => shapes.remove(0),
            _ => Self::Any(shapes),
        }
    }

    fn kind(kind: &str, schema: &Value, known: Option<&Map<String, Value>>) -> Self {
        match kind {
            "boolean" => Self::Bool,
            "integer" => Self::Integer {
                least: schema["minimum"].as_i64(),
                most: schema["maximum"].as_i64(),
            },
            "number" => Self::Number,
            "string" if schema["format"] == "color" => Self::Color,
            "string" => Self::Text,
            "array" => match schema["prefixItems"].as_array() {
                Some(items) => {
                    Self::Tuple(items.iter().map(|item| Self::read(item, known)).collect())
                }
                None => Self::List(Box::new(Self::read(&schema["items"], known))),
            },
            "object" => match schema["properties"].as_object() {
                Some(fields) => {
                    // What a file that's passed around must not decide.
                    let fields = fields.iter().filter(|(_, it)| it["x-lua"] != false);
                    Self::Fields(
                        fields
                            .map(|(name, it)| Field::read(name, it, known))
                            .collect(),
                    )
                }
                None => Self::Map(Box::new(Self::read(&schema["additionalProperties"], known))),
            },
            _ => Self::Any(Vec::new()),
        }
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        match self {
            Self::Fields(fields) => fields.iter().find(|field| field.is(name)),
            _ => None,
        }
    }

    /// What's in it is set one by one.
    pub fn has_names(&self) -> bool {
        matches!(self, Self::Map(_) | Self::Fields(_))
    }

    /// What it takes, in words.
    pub fn describe(&self) -> String {
        let list = |all: Vec<String>| match all.as_slice() {
            [] => "something else".to_owned(),
            [one] => one.clone(),
            [all @ .., last] => format!("{} or {last}", all.join(", ")),
        };
        match self {
            Self::Bool => "true or false".into(),
            Self::Integer {
                least: Some(least),
                most: Some(most),
            } => format!("a whole number from {least} to {most}"),
            Self::Integer { least: Some(0), .. } => "a whole number from 0".into(),
            Self::Integer { .. } => "a whole number".into(),
            Self::Number => "a number".into(),
            Self::Text => "text".into(),
            Self::Color => "a color like \"#c0392b\"".into(),
            Self::Word(words) if words.len() > MOST_WORDS => {
                format!("a name like {:?}", words[0].0)
            }
            Self::Word(words) => list(words.iter().map(|(word, _)| format!("{word:?}")).collect()),
            Self::List(_) | Self::Tuple(_) => "a list".into(),
            Self::Map(_) | Self::Fields(_) => "a table".into(),
            Self::Any(all) => list(all.iter().map(Self::describe).collect()),
        }
    }

    /// The setting for a value in a file. `path` is where it is, for messages.
    pub fn take(&self, value: &LuaValue, path: &str) -> Result<Setting, String> {
        let wrong = || Err(self.wrong(value, path));
        Ok(match (self, value) {
            (Self::Bool, LuaValue::Boolean(on)) => Setting::Boolean(*on),
            (Self::Integer { least, most }, LuaValue::Integer(_) | LuaValue::Number(_)) => {
                let number = match value {
                    LuaValue::Integer(number) => *number,
                    LuaValue::Number(number) if number.fract() == 0. => *number as i64,
                    _ => return wrong(),
                };
                if least.is_some_and(|least| number < least) || most.is_some_and(|m| number > m) {
                    return wrong();
                }
                Setting::Integer(number)
            }
            (Self::Number, LuaValue::Integer(number)) => Setting::Float(*number as f64),
            (Self::Number, LuaValue::Number(number)) if number.is_finite() => {
                Setting::Float(*number)
            }
            (Self::Text | Self::Color | Self::Word(_), LuaValue::String(text)) => {
                let text = text.to_string_lossy();
                if text.starts_with("\\\\") || text.starts_with("//") {
                    return Err(format!("{path} can't be in the network"));
                }
                if let Self::Word(words) = self {
                    let is = |word: &str| lua_name(word).eq_ignore_ascii_case(&lua_name(&text));
                    let word = words.iter().find(|(word, _)| is(word));
                    let Some((word, _)) = word else {
                        let words = words.iter().map(|(word, _)| word.as_str());
                        let close = close(&text, words)
                            .map_or(String::new(), |word| format!(" Did you mean {word:?}?"));
                        let takes = self.describe();
                        return Err(format!("{path} takes {takes}, not {text:?}.{close}"));
                    };
                    return Ok(Setting::String(word.clone()));
                }
                Setting::String(text)
            }
            (Self::List(each), LuaValue::Table(table)) => {
                let items = items(table).ok_or_else(|| self.wrong(value, path))?;
                let items = items.iter().enumerate();
                let items = items.map(|(at, item)| each.take(item, &format!("{path}[{}]", at + 1)));
                Setting::Array(items.collect::<Result<_, _>>()?)
            }
            (Self::Tuple(each), LuaValue::Table(table)) => {
                let items = items(table).filter(|items| items.len() == each.len());
                let items = items.ok_or_else(|| self.wrong(value, path))?;
                let items = items.iter().zip(each).enumerate();
                let items =
                    items.map(|(at, (item, each))| each.take(item, &format!("{path}[{}]", at + 1)));
                Setting::Array(items.collect::<Result<_, _>>()?)
            }
            (Self::Map(each), LuaValue::Table(table)) => {
                let pairs = pairs(table).ok_or_else(|| self.wrong(value, path))?;
                let pairs = pairs.into_iter().map(|(name, value)| {
                    let value = each.take(&value, &format!("{path}.{name}"))?;
                    Ok((name, value))
                });
                Setting::Table(pairs.collect::<Result<_, String>>()?)
            }
            (Self::Fields(_), LuaValue::Table(table)) => {
                let pairs = pairs(table).ok_or_else(|| self.wrong(value, path))?;
                let pairs = pairs.into_iter().map(|(name, value)| {
                    let field = self.field(&name).ok_or_else(|| self.unknown(&name, path))?;
                    let value = field.shape.take(&value, &format!("{path}.{name}"))?;
                    Ok((field.name.clone(), value))
                });
                Setting::Table(pairs.collect::<Result<_, String>>()?)
            }
            (Self::Any(all), _) => {
                let mut wrong = None;
                for shape in all {
                    match shape.take(value, path) {
                        Ok(value) => return Ok(value),
                        // The one that's the right kind says more.
                        Err(error) if shape.is_kind_of(value) => wrong = Some(error),
                        Err(_) => {}
                    }
                }
                return Err(wrong.unwrap_or_else(|| self.wrong(value, path)));
            }
            _ => return wrong(),
        })
    }

    fn is_kind_of(&self, value: &LuaValue) -> bool {
        matches!(
            (self, value),
            (Self::Text | Self::Word(_), LuaValue::String(_))
                | (Self::Fields(_), LuaValue::Table(_))
        )
    }

    fn wrong(&self, value: &LuaValue, path: &str) -> String {
        format!("{path} takes {}, not {}", self.describe(), shown(value))
    }

    /// That there's no such name in here.
    pub fn unknown(&self, name: &str, path: &str) -> String {
        let Self::Fields(fields) = self else {
            return format!("There's no {path}.{name}");
        };
        let names = fields.iter().map(|field| field.lua.as_str());
        let close =
            close(name, names).map_or(String::new(), |name| format!(" Did you mean {name}?"));
        format!("There's no {path}.{name}.{close}")
    }

    /// A setting as a value in Lua.
    pub fn give(&self, setting: &Setting, lua: &Lua) -> mlua::Result<LuaValue> {
        Ok(match (self, setting) {
            (_, Setting::Boolean(on)) => LuaValue::Boolean(*on),
            (_, Setting::Integer(number)) => LuaValue::Integer(*number),
            // Rust's numbers are often smaller, and 0.1 is 0.1.
            (_, Setting::Float(number)) => LuaValue::Number(short(*number)),
            (_, Setting::String(text)) => LuaValue::String(lua.create_string(text)?),
            (_, Setting::Datetime(time)) => LuaValue::String(lua.create_string(time.to_string())?),
            (_, Setting::Array(items)) => {
                let table = lua.create_table()?;
                for (at, item) in items.iter().enumerate() {
                    let shape = match self {
                        Self::List(each) => each,
                        Self::Tuple(all) => all.get(at).unwrap_or(self),
                        shape => shape,
                    };
                    table.raw_push(shape.give(item, lua)?)?;
                }
                LuaValue::Table(table)
            }
            (_, Setting::Table(all)) => {
                let table = lua.create_table()?;
                for (name, value) in all {
                    let field = match self {
                        Self::Any(shapes) => shapes.iter().find_map(|shape| shape.field(name)),
                        shape => shape.field(name),
                    };
                    let (name, shape) = match (field, self) {
                        (Some(field), _) => (field.lua.as_str(), &field.shape),
                        (None, Self::Map(each)) => (name.as_str(), &**each),
                        (None, shape) => (name.as_str(), shape),
                    };
                    table.raw_set(name, shape.give(value, lua)?)?;
                }
                LuaValue::Table(table)
            }
        })
    }
}

impl Field {
    fn read(name: &str, schema: &Value, known: Option<&Map<String, Value>>) -> Self {
        let shown = schema["x-lua"].as_str().unwrap_or(name);
        Self {
            name: name.to_owned(),
            lua: lua_name(shown),
            about: about(schema),
            shape: Shape::read(schema, known),
            usual: (schema.get("default")).and_then(|usual| Setting::try_from(usual).ok()),
        }
    }
}

fn about(schema: &Value) -> String {
    let text = schema["description"].as_str().unwrap_or_default();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A number with no more digits than one of 32 bits needs.
pub(crate) fn short(number: f64) -> f64 {
    let small = number as f32;
    match small.to_string().parse() {
        Ok(short) if f64::from(small) == number => short,
        _ => number,
    }
}

/// The items of a list, or `None` if it has names as well.
fn items(table: &Table) -> Option<Vec<LuaValue>> {
    let count = table.raw_len();
    let has_names = table.pairs::<LuaValue, LuaValue>().count() != count;
    let items = (1..=count).map(|at| table.raw_get(at).ok());
    (!has_names).then(|| items.collect())?
}

/// What's in a table by name, or `None` if it has something else.
pub(crate) fn pairs(table: &Table) -> Option<Vec<(String, LuaValue)>> {
    let pairs = table.pairs::<LuaValue, LuaValue>();
    let pairs = pairs.map(|pair| match pair {
        Ok((LuaValue::String(name), value)) => Some((name.to_string_lossy(), value)),
        _ => None,
    });
    let mut pairs: Vec<_> = pairs.collect::<Option<_>>()?;
    pairs.sort_by(|(a, _), (b, _)| a.cmp(b));
    Some(pairs)
}

/// The name that was probably meant.
pub(crate) fn close<'a>(name: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let name = lua_name(name).to_lowercase();
    let rated = names.map(|known| {
        let other = lua_name(known).to_lowercase();
        let rating = strsim::jaro_winkler(&name, &other);
        // `apart` is close to `apart_ms`, however long the rest is.
        let is_part = name.len() > 2 && (other.contains(&name) || name.contains(&other));
        (if is_part { rating.max(0.85) } else { rating }, known)
    });
    let best = rated.max_by(|(a, _), (b, _)| a.total_cmp(b))?;
    (best.0 > 0.8).then_some(best.1)
}
