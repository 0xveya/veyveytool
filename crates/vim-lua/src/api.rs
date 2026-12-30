//! What `vim` has in Lua: Neovim's names for what makes sense in one text.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
use veyveytool_lua::{
    mlua::{self, Function, Lua, Result, Table, Value, Variadic},
    place,
};
use veyveytool_vim::{Clipboard, Does, Key, MapMode, Mapping, Mode, Vim};

/// The clipboard for as long as a function runs.
#[derive(Default)]
pub struct Copied {
    text: Option<String>,
    pub written: Option<String>,
}

impl Copied {
    pub fn new(text: Option<String>) -> Self {
        Self {
            text,
            written: None,
        }
    }
}

impl Clipboard for Copied {
    fn get(&mut self) -> Option<String> {
        self.written.clone().or_else(|| self.text.clone())
    }

    fn set(&mut self, text: &str) {
        self.written = Some(text.to_owned());
    }
}

/// What a mapping calls.
#[derive(Clone)]
pub enum Bound {
    Function(Function),
    /// One that gives the keys.
    Keys {
        function: Function,
        is_remap: bool,
    },
    /// `<Cmd>…<CR>`
    Line(String),
}

/// What Lua works on: the editor's Vim while a function runs, and an empty one
/// while the file is read.
pub struct Shared {
    pub vim: RefCell<Vim>,
    pub copied: RefCell<Copied>,
    pub functions: RefCell<Vec<Bound>>,
    pub timeout: Cell<Duration>,
    pub problems: RefCell<Vec<String>>,
}

impl Shared {
    pub fn new(vim: Vim) -> Self {
        Self {
            vim: RefCell::new(vim),
            copied: RefCell::default(),
            functions: RefCell::default(),
            timeout: Cell::new(Duration::from_secs(1)),
            problems: RefCell::default(),
        }
    }

    pub fn run_line(&self, line: &str) {
        let line = line.trim_start_matches([' ', ':']);
        (self.vim.borrow_mut()).run_line(line, &mut *self.copied.borrow_mut());
    }

    pub fn press(&self, keys: &str, is_remap: bool) {
        let mut vim = self.vim.borrow_mut();
        let keys = vim.keymap.keys(keys);
        vim.press_all(&keys, is_remap, &mut *self.copied.borrow_mut());
    }

    fn lines(&self) -> Vec<String> {
        let vim = self.vim.borrow();
        vim.text().split('\n').map(str::to_owned).collect()
    }

    /// The line with the cursor from 0, and the bytes before it.
    fn place(&self) -> (usize, usize) {
        let vim = self.vim.borrow();
        let before = &vim.text()[..vim.cursor()];
        let start = before.rfind('\n').map_or(0, |at| at + 1);
        (before.matches('\n').count(), before.len() - start)
    }

    fn set_lines(&self, lines: &[String], (line, column): (usize, usize)) {
        let line = line.min(lines.len().saturating_sub(1));
        let before: usize = lines[..line].iter().map(|line| line.len() + 1).sum();
        let column = column.min(lines.get(line).map_or(0, String::len));
        let text = lines.join("\n");
        self.vim.borrow_mut().set_text(&text, before + column);
    }

    /// Something that means nothing here, in the line where Lua is.
    fn problem(&self, lua: &Lua, text: &str) {
        let problem = format!("{}: {text}", place(lua));
        self.problems.borrow_mut().push(problem);
    }

    fn set_option(&self, lua: &Lua, name: &str, value: &Value) -> Result<()> {
        let wrong = || mlua::Error::runtime(format!("{name} can't be that"));
        let on = || value.as_boolean().ok_or_else(wrong);
        let number = || {
            let number = value.as_usize().filter(|number| *number > 0);
            number.ok_or_else(wrong)
        };
        let options = &mut self.vim.borrow_mut().options;
        match name {
            "ignorecase" | "ic" => options.ignore_case = on()?,
            "smartcase" | "scs" => options.smart_case = on()?,
            "autoindent" | "ai" => options.auto_indent = on()?,
            "shiftwidth" | "sw" => options.shift_width = number()?.min(16),
            "timeoutlen" | "tm" => {
                let most = 60_000;
                let millis = u64::try_from(number()?.min(most)).unwrap_or_default();
                self.timeout.set(Duration::from_millis(millis));
            }
            "clipboard" | "cb" => {
                let value = value.as_string().ok_or_else(wrong)?.to_string_lossy();
                options.uses_clipboard = value.contains("unnamed");
            }
            _ => self.problem(lua, &format!("There's no option {name}")),
        }
        Ok(())
    }

    fn option(&self, lua: &Lua, name: &str) -> Result<Value> {
        let options = self.vim.borrow().options;
        Ok(match name {
            "ignorecase" | "ic" => Value::Boolean(options.ignore_case),
            "smartcase" | "scs" => Value::Boolean(options.smart_case),
            "autoindent" | "ai" => Value::Boolean(options.auto_indent),
            "shiftwidth" | "sw" => integer(options.shift_width),
            "timeoutlen" | "tm" => Value::Number(self.timeout.get().as_secs_f64() * 1000.),
            "clipboard" | "cb" => {
                let value = ["", "unnamedplus"][usize::from(options.uses_clipboard)];
                Value::String(lua.create_string(value)?)
            }
            _ => Value::Nil,
        })
    }

    fn map(&self, lua: &Lua, modes: &Value, from: &str, to: Value, how: How) -> Result<()> {
        let does = match to {
            Value::Function(function) => {
                let bound = if how.gives_keys {
                    Bound::Keys {
                        function,
                        is_remap: how.is_remap,
                    }
                } else {
                    Bound::Function(function)
                };
                self.bind(bound)
            }
            Value::String(keys) => {
                let keys = keys.to_string_lossy();
                match command(&keys) {
                    Some(line) => self.bind(Bound::Line(line.to_owned())),
                    None => Does::Keys {
                        keys: self.vim.borrow().keymap.keys(&keys),
                        is_remap: how.is_remap,
                    },
                }
            }
            _ => {
                return Err(mlua::Error::runtime("It needs keys or a function to do"));
            }
        };
        let modes = modes_of(modes)?;
        let keymap = &mut self.vim.borrow_mut().keymap;
        let name = from;
        let from = keymap.keys(name);
        if name.len() > 3 && name.starts_with('<') && from.len() == name.chars().count() {
            self.problem(lua, &format!("There's no key {name}"));
            return Ok(());
        }
        for mode in modes {
            keymap.set(Mapping {
                mode,
                from: from.clone(),
                does: does.clone(),
            });
        }
        Ok(())
    }

    fn bind(&self, bound: Bound) -> Does {
        let mut functions = self.functions.borrow_mut();
        functions.push(bound);
        Does::Call(functions.len() - 1)
    }
}

#[derive(Clone, Copy)]
struct How {
    is_remap: bool,
    gives_keys: bool,
}

impl How {
    /// `is_remap` is what's meant without saying so.
    fn read(options: Option<&Table>, is_remap: bool) -> Result<Self> {
        let read = |name| match options {
            Some(options) => options.get::<Option<bool>>(name),
            None => Ok(None),
        };
        let noremap = read("noremap")?.map(|no| !no);
        Ok(Self {
            is_remap: read("remap")?.or(noremap).unwrap_or(is_remap),
            gives_keys: read("expr")?.unwrap_or(false),
        })
    }
}

fn integer(number: usize) -> Value {
    Value::Integer(i64::try_from(number).unwrap_or(i64::MAX))
}

/// The line in `<Cmd>…<CR>`.
fn command(keys: &str) -> Option<&str> {
    let start = keys.get(..5)?;
    let end = keys.len().checked_sub(4)?;
    let is_command =
        start.eq_ignore_ascii_case("<cmd>") && keys.get(end..)?.eq_ignore_ascii_case("<cr>");
    is_command.then(|| keys.get(5..end))?
}

fn modes_of(modes: &Value) -> Result<Vec<MapMode>> {
    use MapMode::{Insert, Normal, Operator, Visual};
    let names: Vec<String> = match modes {
        Value::String(name) => vec![name.to_string_lossy()],
        Value::Table(names) => names.sequence_values().collect::<Result<_>>()?,
        _ => return Err(mlua::Error::runtime("Which mode?")),
    };
    let mut found = Vec::new();
    for name in names {
        found.extend_from_slice(match name.as_str() {
            "" => &[Normal, Visual, Operator],
            "n" => &[Normal],
            "v" | "x" => &[Visual],
            "i" => &[Insert],
            "o" => &[Operator],
            // Modes a note doesn't have.
            "s" | "c" | "t" | "l" => &[],
            _ => return Err(mlua::Error::runtime(format!("There's no mode {name}"))),
        });
    }
    Ok(found)
}

/// Lines `from..to` as Neovim counts them: from 0, and negative from the end.
fn span(from: i64, to: i64, count: usize) -> std::ops::Range<usize> {
    let line = |at: i64| {
        let count = i64::try_from(count).unwrap_or(i64::MAX);
        let at = if at < 0 { count + 1 + at } else { at };
        usize::try_from(at.clamp(0, count)).unwrap_or(0)
    };
    let (from, to) = (line(from), line(to));
    from..to.max(from)
}

fn shown(values: &Variadic<Value>) -> Result<String> {
    let values = values.iter().map(Value::to_string);
    Ok(values.collect::<Result<Vec<_>>>()?.join(" "))
}

pub fn add(lua: &Lua, shared: &Rc<Shared>) -> Result<()> {
    let vim = lua.create_table()?;
    vim.set("g", globals(lua, shared)?)?;
    let options = options(lua, shared)?;
    for name in ["o", "opt", "bo", "wo", "go", "opt_local"] {
        vim.set(name, &options)?;
    }
    vim.set("keymap", keymap(lua, shared)?)?;
    vim.set("api", api(lua, shared)?)?;
    vim.set("fn", functions(lua, shared)?)?;
    let it = shared.clone();
    let run = lua.create_function(move |_, lines: String| {
        lines.lines().for_each(|line| it.run_line(line));
        Ok(())
    })?;
    vim.set("cmd", run)?;
    let it = shared.clone();
    let say = lua.create_function(move |_, values: Variadic<Value>| {
        it.vim.borrow_mut().say(shown(&values)?);
        Ok(())
    })?;
    lua.globals().set("print", say)?;
    let it = shared.clone();
    let notify = lua.create_function(move |_, message: String| {
        it.vim.borrow_mut().say(message);
        Ok(())
    })?;
    vim.set("notify", notify)?;
    lua.globals().set("vim", vim)
}

/// `vim.g`, where only the leader means something.
fn globals(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let (all, kept, meta) = (
        lua.create_table()?,
        lua.create_table()?,
        lua.create_table()?,
    );
    meta.set("__index", &kept)?;
    let it = shared.clone();
    let set = move |_: &Lua, (_, name, value): (Table, String, Value)| {
        if name == "mapleader"
            && let Some(keys) = value.as_string()
        {
            it.vim.borrow_mut().keymap.leader = Key::parse(&keys.to_string_lossy());
        }
        kept.set(name, value)
    };
    meta.set("__newindex", lua.create_function(set)?)?;
    all.set_metatable(Some(meta))?;
    Ok(all)
}

fn options(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let (all, meta) = (lua.create_table()?, lua.create_table()?);
    let it = shared.clone();
    let get = move |lua: &Lua, (_, name): (Table, String)| it.option(lua, &name);
    meta.set("__index", lua.create_function(get)?)?;
    let it = shared.clone();
    let set = move |lua: &Lua, (_, name, value): (Table, String, Value)| {
        it.set_option(lua, &name, &value)
    };
    meta.set("__newindex", lua.create_function(set)?)?;
    all.set_metatable(Some(meta))?;
    Ok(all)
}

fn keymap(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let keymap = lua.create_table()?;
    let it = shared.clone();
    let set = move |lua: &Lua, (modes, from, to, how): (Value, String, Value, Option<Table>)| {
        it.map(lua, &modes, &from, to, How::read(how.as_ref(), false)?)
    };
    keymap.set("set", lua.create_function(set)?)?;
    let it = shared.clone();
    let remove = move |_: &Lua, (modes, from): (Value, String)| {
        let keymap = &mut it.vim.borrow_mut().keymap;
        let from = keymap.keys(&from);
        for mode in modes_of(&modes)? {
            keymap.remove(mode, &from);
        }
        Ok(())
    };
    keymap.set("del", lua.create_function(remove)?)?;
    Ok(keymap)
}

fn api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let api = lua.create_table()?;
    lines(lua, shared, &api)?;
    let it = shared.clone();
    let set = move |lua: &Lua, (mode, from, to, how): (Value, String, Value, Option<Table>)| {
        let function = how.as_ref().map(|how| how.get("callback")).transpose()?;
        let to = function.filter(|to: &Value| !to.is_nil()).unwrap_or(to);
        it.map(lua, &mode, &from, to, How::read(how.as_ref(), true)?)
    };
    api.set("nvim_set_keymap", lua.create_function(set)?)?;
    let it = shared.clone();
    let feed = move |_: &Lua, (keys, how, _): (String, Option<String>, Value)| {
        it.press(&keys, !how.unwrap_or_default().contains('n'));
        Ok(())
    };
    api.set("nvim_feedkeys", lua.create_function(feed)?)?;
    // Keys keep their names until they're pressed.
    let same = |_: &Lua, (keys, _): (String, Variadic<Value>)| Ok(keys);
    api.set("nvim_replace_termcodes", lua.create_function(same)?)?;
    let it = shared.clone();
    let mode = move |lua: &Lua, (): ()| {
        let mode = lua.create_table()?;
        mode.set("mode", mode_name(it.vim.borrow().mode()))?;
        mode.set("blocking", false)?;
        Ok(mode)
    };
    api.set("nvim_get_mode", lua.create_function(mode)?)?;
    for name in ["nvim_get_current_buf", "nvim_get_current_win"] {
        api.set(name, lua.create_function(|_, (): ()| Ok(0))?)?;
    }
    let it = shared.clone();
    let run = move |_: &Lua, line: String| {
        it.run_line(&line);
        Ok(())
    };
    api.set("nvim_command", lua.create_function(run)?)?;
    Ok(api)
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Normal => "n",
        Mode::Insert => "i",
        Mode::Replace => "R",
        Mode::Visual => "v",
        Mode::VisualLine => "V",
        Mode::VisualBlock => "\u{16}",
    }
}

/// The part of `vim.api` about the text and the cursor.
fn lines(lua: &Lua, shared: &Rc<Shared>, api: &Table) -> Result<()> {
    let it = shared.clone();
    let get = move |_: &Lua, (): ()| Ok(it.lines().swap_remove(it.place().0));
    api.set("nvim_get_current_line", lua.create_function(get)?)?;
    let it = shared.clone();
    let set = move |_: &Lua, new: String| {
        let (mut lines, place) = (it.lines(), it.place());
        lines[place.0] = new.replace('\n', " ");
        it.set_lines(&lines, place);
        Ok(())
    };
    api.set("nvim_set_current_line", lua.create_function(set)?)?;
    let it = shared.clone();
    let count = move |_: &Lua, _: Value| Ok(it.lines().len());
    api.set("nvim_buf_line_count", lua.create_function(count)?)?;
    let it = shared.clone();
    let get = move |_: &Lua, (_, from, to, _): (Value, i64, i64, Value)| {
        let lines = it.lines();
        Ok(lines[span(from, to, lines.len())].to_vec())
    };
    api.set("nvim_buf_get_lines", lua.create_function(get)?)?;
    let it = shared.clone();
    let set = move |_: &Lua, (_, from, to, _, new): (Value, i64, i64, Value, Vec<String>)| {
        let (mut lines, mut place) = (it.lines(), it.place());
        let span = span(from, to, lines.len());
        if span.end <= place.0 {
            place.0 = place.0 + new.len() - span.len();
        }
        let new = new.into_iter().map(|line| line.replace('\n', " "));
        lines.splice(span, new);
        if lines.is_empty() {
            lines.push(String::new());
        }
        it.set_lines(&lines, place);
        Ok(())
    };
    api.set("nvim_buf_set_lines", lua.create_function(set)?)?;
    let it = shared.clone();
    let get = move |_: &Lua, _: Value| {
        let (line, column) = it.place();
        Ok(vec![line + 1, column])
    };
    api.set("nvim_win_get_cursor", lua.create_function(get)?)?;
    let it = shared.clone();
    let set = move |_: &Lua, (_, place): (Value, Vec<usize>)| {
        let [line, column] = place[..] else {
            return Err(mlua::Error::runtime("The cursor needs a line and a column"));
        };
        it.set_lines(&it.lines(), (line.saturating_sub(1), column));
        Ok(())
    };
    api.set("nvim_win_set_cursor", lua.create_function(set)?)?;
    let it = shared.clone();
    let put = move |_: &Lua, (new, kind, after, follow): (Vec<String>, String, bool, bool)| {
        it.put(&new, kind.starts_with('l'), after, follow);
        Ok(())
    };
    api.set("nvim_put", lua.create_function(put)?)
}

impl Shared {
    fn put(&self, new: &[String], is_lines: bool, after: bool, follow: bool) {
        let (mut lines, (line, column)) = (self.lines(), self.place());
        if is_lines {
            let at = line + usize::from(after);
            lines.splice(at..at, new.iter().cloned());
            let place = if follow { at + new.len() } else { line };
            return self.set_lines(&lines, (place, 0));
        }
        let is_typing = matches!(self.vim.borrow().mode(), Mode::Insert | Mode::Replace);
        let here = &lines[line];
        let next = here[column..].chars().next().map_or(0, char::len_utf8);
        let at = column + if after && !is_typing { next } else { 0 };
        let mut text = lines[..line].join("\n");
        text.extend((line > 0).then_some('\n'));
        text.push_str(&here[..at]);
        let start = text.len();
        text.push_str(&new.join("\n"));
        let end = text.len();
        text.push_str(&here[at..]);
        for line in &lines[line + 1..] {
            text.push('\n');
            text.push_str(line);
        }
        let last = text[start..end]
            .chars()
            .next_back()
            .map_or(0, char::len_utf8);
        let cursor = match (follow, is_typing) {
            (true, true) => end,
            (true, false) => end - last,
            (false, _) => self.vim.borrow().cursor(),
        };
        self.vim.borrow_mut().set_text(&text, cursor);
    }
}

fn functions(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let functions = lua.create_table()?;
    let it = shared.clone();
    let line = move |_: &Lua, what: String| match what.as_str() {
        "." => Ok(it.place().0 + 1),
        "$" => Ok(it.lines().len()),
        _ => Err(mlua::Error::runtime(format!("There's no line {what}"))),
    };
    functions.set("line", lua.create_function(line)?)?;
    let it = shared.clone();
    let column = move |_: &Lua, _: Value| Ok(it.place().1 + 1);
    functions.set("col", lua.create_function(column)?)?;
    let it = shared.clone();
    let get = move |_: &Lua, line: Value| {
        let at = line
            .as_usize()
            .map_or(it.place().0, |line| line.saturating_sub(1));
        Ok(it.lines().get(at).cloned().unwrap_or_default())
    };
    functions.set("getline", lua.create_function(get)?)?;
    let it = shared.clone();
    let mode = move |_: &Lua, _: Value| Ok(mode_name(it.vim.borrow().mode()));
    functions.set("mode", lua.create_function(mode)?)?;
    let date: Function = lua.globals().get::<Table>("os")?.get("date")?;
    functions.set("strftime", date)?;
    Ok(functions)
}
