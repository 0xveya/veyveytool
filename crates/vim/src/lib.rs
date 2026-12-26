#![doc = include_str!("../README.md")]
mod edit;
mod ex;
mod history;
mod insert;
mod key;
mod keymap;
mod motion;
mod object;
mod parse;
mod pattern;
mod register;
mod text;

pub use key::Key;
pub use keymap::{Does, Keymap, MapMode, Mapping};
pub use parse::Scroll;
pub use register::Clipboard;

use history::History;
use motion::Reach;
use parse::{Command, Context, Look, Over, Stop, Token, What};
use register::Registers;
use std::{collections::HashMap, ops::Range};

/// Macros that call themselves end here.
const DEEPEST: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Replace,
    Visual,
    VisualLine,
    VisualBlock,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Searches don't care about case.
    pub ignore_case: bool,
    /// Except with a capital in the pattern.
    pub smart_case: bool,
    /// How far `>` moves a line, in spaces.
    pub shift_width: usize,
    /// New lines start like the one they come from.
    pub auto_indent: bool,
    /// Yanks and deletes without a register go to the clipboard too.
    pub uses_clipboard: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            ignore_case: true,
            smart_case: true,
            shift_width: 2,
            auto_indent: true,
            uses_clipboard: true,
        }
    }
}

/// The text as the editor has it.
#[derive(Clone, Debug)]
pub struct View<'a> {
    pub text: &'a str,
    pub cursor: usize,
    /// The lines on screen, from 0.
    pub shown: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Save,
    Close,
    Scroll(Scroll),
    /// A line after `:` that isn't Vim's. Those start with a capital.
    Command(String),
    /// The function of a mapping, see [`Does::Call`].
    Call(usize),
}

/// Put `text` in the place of `range`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

/// What a key did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Without this the key is for the editor, like a letter in insert mode.
    pub is_handled: bool,
    pub edit: Option<Edit>,
    pub cursor: usize,
    /// What to show as selected.
    pub selected: Vec<Range<usize>>,
    pub asks: Vec<Ask>,
    pub message: Option<String>,
    /// The keys so far may become a longer mapping. After a moment without
    /// another key, call [`Vim::timeout`].
    pub waits: bool,
}

/// The line typed after `:`, `/` or `?`.
#[derive(Clone, Debug)]
struct Line {
    sign: char,
    text: String,
}

/// What `.` does again.
#[derive(Clone)]
struct Repeat {
    command: Command,
    /// How many lines and columns were selected.
    size: Option<(usize, usize)>,
    look: Option<Look>,
    typed: insert::Typed,
}

pub struct Vim {
    pub options: Options,
    pub keymap: Keymap,
    text: String,
    cursor: usize,
    /// The column `j` and `k` try to stay in.
    want: Option<usize>,
    mode: Mode,
    /// The other end of the selection.
    anchor: usize,
    /// Without the last key: what was selected before, and how.
    last_visual: Option<(usize, usize, Look)>,
    pending: Vec<Token>,
    /// Typed keys that may become a mapping.
    waiting: Vec<Key>,
    line: Option<Line>,
    registers: Registers,
    history: History,
    marks: HashMap<char, usize>,
    jumped_from: Option<usize>,
    find: Option<(char, bool, bool)>,
    /// The pattern, and whether it looks backward.
    search: Option<(String, bool)>,
    substitute: Option<ex::Substitute>,
    last: Option<Repeat>,
    insert: Option<insert::Insert>,
    /// The register a macro goes to, and what it has so far.
    recording: Option<(char, String)>,
    played: Option<char>,
    /// How deep macros are in each other. Keys from one are typed here, not by
    /// the editor.
    depth: usize,
    /// The same for the keys of mappings, which macros record.
    types_itself: bool,
    /// How deep mappings are in each other.
    mapped: usize,
    has_failed: bool,
    /// Changes are part of a bigger step for undo.
    is_quiet: bool,
    /// `:noh`, until the next search.
    hides_found: bool,
    /// Where the cursor was before a command went over lines.
    kept_cursor: usize,
    /// Where the cursor was at the first change of a command, for undo.
    changed_at: Option<usize>,
    shown: Range<usize>,
    asks: Vec<Ask>,
    message: Option<String>,
}

impl Default for Vim {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

impl Vim {
    pub fn new(options: Options) -> Self {
        Self {
            options,
            keymap: Keymap::default(),
            text: String::new(),
            cursor: 0,
            want: None,
            mode: Mode::Normal,
            anchor: 0,
            last_visual: None,
            pending: Vec::new(),
            waiting: Vec::new(),
            line: None,
            registers: Registers::default(),
            history: History::default(),
            marks: HashMap::new(),
            jumped_from: None,
            find: None,
            search: None,
            substitute: None,
            last: None,
            insert: None,
            recording: None,
            played: None,
            depth: 0,
            types_itself: false,
            mapped: 0,
            has_failed: false,
            is_quiet: false,
            hides_found: false,
            kept_cursor: 0,
            changed_at: None,
            shown: 0..1,
            asks: Vec::new(),
            message: None,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The keys of a command that isn't finished, or the line being typed.
    pub fn pending(&self) -> String {
        if let Some(line) = &self.line {
            return format!("{}{}", line.sign, line.text);
        }
        let keys = self.pending.iter().map(|token| match token {
            Token::Key(key) => key.shown(),
            Token::Line(line) => line.clone(),
        });
        // In insert mode they're in the text.
        let is_typing = matches!(self.mode, Mode::Insert | Mode::Replace);
        let waiting = self.waiting.iter().filter(|_| !is_typing);
        keys.chain(waiting.map(|key| key.shown())).collect()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Selects `range`, for example because the mouse did: visual mode.
    pub fn select(&mut self, view: &View, range: Range<usize>) {
        self.catch_up(view);
        if range.is_empty() || matches!(self.mode, Mode::Insert | Mode::Replace) {
            return;
        }
        self.leave_visual();
        self.pending.clear();
        self.waiting.clear();
        self.line = None;
        self.anchor = range.start.min(self.text.len());
        self.cursor = text::prev(&self.text, range.end.min(self.text.len()));
        self.want = None;
        self.mode = Mode::Visual;
    }

    /// What a register has, without asking the clipboard.
    pub fn register(&self, name: char) -> Option<String> {
        self.registers.get(Some(name), &mut ()).map(|r| r.text)
    }

    /// The register a macro is being recorded to.
    pub fn recording(&self) -> Option<char> {
        self.recording.as_ref().map(|r| r.0)
    }

    /// Where the last search finds something, while it's being typed too.
    pub fn found(&self, text: &str) -> Vec<Range<usize>> {
        let Some(pattern) = self.search() else {
            return Vec::new();
        };
        let found = pattern.find_iter(text).map(|m| m.range());
        found.filter(|r| !r.is_empty()).collect()
    }

    /// What to show as found.
    fn search(&self) -> Option<regex::Regex> {
        if self.hides_found && self.line.is_none() {
            return None;
        }
        let typed = (self.line.as_ref())
            .filter(|l| l.sign != ':')
            .map(|l| &l.text);
        let pattern = typed.or(self.search.as_ref().map(|s| &s.0))?;
        self.pattern(pattern).ok().filter(|_| !pattern.is_empty())
    }

    pub fn key(&mut self, key: Key, view: &View, clipboard: &mut dyn Clipboard) -> Outcome {
        self.act(view, |vim| vim.typed_key(key, clipboard))
    }

    /// Nothing was typed for a moment: the keys so far are all there is.
    pub fn timeout(&mut self, view: &View, clipboard: &mut dyn Clipboard) -> Outcome {
        self.act(view, |vim| {
            let is_typing = matches!(vim.mode, Mode::Insert | Mode::Replace);
            let written = if is_typing { vim.waiting.len() } else { 0 };
            vim.settle(written, true, clipboard)
        })
    }

    /// Does several things that `u` takes back at once.
    pub fn at_once(&mut self, view: &View, does: impl FnOnce(&mut Self)) -> Outcome {
        self.act(view, |vim| {
            vim.waiting.clear();
            vim.as_one_step(does);
            true
        })
    }

    fn act(&mut self, view: &View, does: impl FnOnce(&mut Self) -> bool) -> Outcome {
        self.catch_up(view);
        self.registers.uses_clipboard = self.options.uses_clipboard;
        self.message = None;
        let before = self.text.clone();
        let is_handled = does(self);
        let edit = text::difference(&before, &self.text).map(|(range, text)| Edit {
            range,
            text: text.to_owned(),
        });
        Outcome {
            is_handled,
            edit,
            cursor: self.cursor,
            selected: self.selected(),
            asks: std::mem::take(&mut self.asks),
            message: self.message.take(),
            waits: !self.waiting.is_empty(),
        }
    }

    fn as_one_step(&mut self, does: impl FnOnce(&mut Self)) {
        if self.insert.is_some() {
            // What was typed before belongs to it.
            return does(self);
        }
        let (before, cursor) = (self.text.clone(), self.cursor);
        let start = self.history.start();
        does(self);
        self.history.join(start, &before, &self.text, cursor);
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Puts the text and the cursor as they should be. A step for undo.
    pub fn set_text(&mut self, text: &str, cursor: usize) {
        let before = (self.text.clone(), self.cursor);
        if let Some((range, new)) = text::difference(&before.0, text) {
            self.replace(range, new);
        }
        if self.insert.is_none() {
            self.history.add(&before.0, text, before.1);
        }
        self.cursor = cursor.min(self.text.len());
        self.keep_on_chars();
        self.want = None;
        if self.mode == Mode::Normal {
            self.cursor = text::on_char(&self.text, self.cursor);
        }
    }

    /// Shows a message, or an error, with the next outcome.
    pub fn say(&mut self, message: impl Into<String>) {
        self.message = Some(message.into());
    }

    /// Runs a line as if it was typed after `:`.
    pub fn run_line(&mut self, line: &str, clipboard: &mut dyn Clipboard) {
        let command = Command {
            register: None,
            count: None,
            what: What::Ex(line.to_owned()),
        };
        self.has_failed = false;
        self.run_whole(&command, clipboard);
    }

    /// Another text is edited from now on: there's nothing of it to undo.
    /// Registers, macros and the last search stay.
    pub fn open(&mut self, text: &str) {
        self.text = text.to_owned();
        self.cursor = 0;
        self.want = None;
        self.mode = Mode::Normal;
        self.insert = None;
        self.last_visual = None;
        self.history = History::default();
        self.marks.clear();
        self.pending.clear();
        self.waiting.clear();
        self.line = None;
    }

    /// Takes over what the editor did since the last key.
    fn catch_up(&mut self, view: &View) {
        self.shown = view.shown.clone();
        if view.text != self.text {
            if self.insert.is_none() {
                self.history.add(&self.text, view.text, self.cursor);
            }
            if let Some((range, new)) = text::difference(&self.text, view.text) {
                let new = new.to_owned();
                self.replace(range, &new);
            }
        }
        if view.cursor != self.cursor {
            self.cursor = view.cursor.min(self.text.len());
            self.want = None;
        }
        if self.mode == Mode::Normal {
            self.cursor = text::on_char(&self.text, self.cursor);
        }
    }

    /// Nothing if the key is for the editor.
    fn press(&mut self, key: Key, clipboard: &mut dyn Clipboard) -> Option<()> {
        if matches!(self.mode, Mode::Insert | Mode::Replace) {
            return self.insert_key(key, clipboard);
        }
        if self.line.is_some() {
            self.line_key(key);
            if self.line.is_some() {
                return Some(());
            }
        } else if key == Key::Esc || key == Key::Ctrl('[') || key == Key::Ctrl('c') {
            if self.pending.is_empty() && self.is_visual() {
                self.leave_visual();
            }
            self.pending.clear();
            return Some(());
        } else {
            self.pending.push(Token::Key(key));
        }
        if self.pending.is_empty() {
            return Some(());
        }
        match parse::command(&self.pending, self.context()) {
            Ok(command) => {
                let tokens = std::mem::take(&mut self.pending);
                self.record(&tokens, &command);
                self.run_whole(&command, clipboard);
            }
            Err(Stop::More) => {}
            Err(Stop::Line(sign)) => {
                let text = if sign == ':' && self.is_visual() {
                    "'<,'>"
                } else {
                    ""
                };
                self.line = Some(Line {
                    sign,
                    text: text.into(),
                });
            }
            Err(Stop::Unknown) => {
                self.pending.clear();
                self.fail();
            }
        }
        Some(())
    }

    fn context(&self) -> Context {
        Context {
            visual: self.look(),
            recording: self.recording.is_some(),
        }
    }

    fn line_key(&mut self, key: Key) {
        let Some(line) = &mut self.line else {
            return;
        };
        match key {
            Key::Char(c) => line.text.push(c),
            Key::Tab => line.text.push('\t'),
            Key::Enter | Key::Ctrl('m' | 'j') => {
                let text = std::mem::take(&mut line.text);
                self.line = None;
                self.pending.push(Token::Line(text));
            }
            Key::Backspace | Key::Ctrl('h') if !line.text.is_empty() => {
                line.text.pop();
            }
            Key::Ctrl('u') => line.text.clear(),
            Key::Ctrl('w') => {
                let kept = line.text.trim_end();
                let kept = kept.rfind(' ').map_or(0, |i| i + 1);
                line.text.truncate(kept);
            }
            Key::Esc | Key::Backspace | Key::Ctrl('c' | '[' | 'h') => {
                self.line = None;
                self.pending.clear();
            }
            _ => {}
        }
    }

    fn record(&mut self, tokens: &[Token], command: &Command) {
        // What a macro does is already in it.
        if self.depth > 0 || command.what == What::StopRecording {
            return;
        }
        let Some((_, keys)) = &mut self.recording else {
            return;
        };
        for token in tokens {
            match token {
                Token::Key(key) => keys.push(key.as_text()),
                Token::Line(line) => {
                    keys.push_str(line);
                    keys.push('\r');
                }
            }
        }
    }

    /// Something couldn't be done: a macro ends there.
    fn fail(&mut self) {
        self.has_failed = true;
    }

    /// Runs a command as one step for undo.
    fn run_whole(&mut self, command: &Command, clipboard: &mut dyn Clipboard) {
        let is_history = matches!(command.what, What::Undo | What::Redo);
        // Steps of a macro are its own.
        let before = (!is_history).then(|| (self.text.clone(), self.cursor));
        if !self.is_quiet {
            self.changed_at = None;
        }
        let repeat = self.repeat_of(command);
        let is_done = self.run(command, clipboard).is_some();
        if is_done && repeat.is_some() {
            self.last = repeat;
        }
        if !matches!(
            command.what,
            What::Move(_) | What::Visual(_) | What::Reselect | What::Scroll(_)
        ) {
            self.want = None;
        }
        if !is_done {
            self.fail();
        }
        let is_nested = matches!(command.what, What::Play(_));
        match before {
            Some((text, at)) if self.insert.is_none() && !is_nested && !self.is_quiet => {
                let at = self.changed_at.unwrap_or(at);
                self.history.add(&text, &self.text, at);
            }
            Some((text, _)) => {
                let at = self.changed_at.unwrap_or(self.cursor);
                if let Some(insert) = &mut self.insert {
                    insert.before.get_or_insert((text, at));
                }
            }
            None => {}
        }
        if self.mode == Mode::Normal {
            self.cursor = text::on_char(&self.text, self.cursor);
        }
    }

    fn run(&mut self, command: &Command, clipboard: &mut dyn Clipboard) -> Option<()> {
        let count = command.count;
        let n = count.unwrap_or(1).max(1);
        let is_vertical = matches!(
            command.what,
            What::Move(parse::Motion::Up | parse::Motion::Down)
        );
        if matches!(command.what, What::Move(_)) && !is_vertical {
            self.want = None;
        }
        match &command.what {
            What::Move(motion) => {
                let from = self.cursor;
                let goal = self.go(motion, count, None)?;
                self.cursor = goal.at;
                if let Some(from) = self.jumped_from.take() {
                    self.marks.insert('\'', from);
                }
                if *motion == parse::Motion::LineEnd {
                    self.want = Some(usize::MAX);
                }
                if goal.reach == Reach::Lines && !self.is_visual() && from != goal.at {
                    self.cursor = text::on_char(&self.text, self.cursor);
                }
            }
            What::Select { object, around } => {
                let found = self.object(*object, *around, n)?;
                if self.anchor > self.cursor {
                    self.anchor = found.end;
                    self.cursor = found.start;
                    return Some(());
                }
                if found.end <= found.start {
                    return None;
                }
                self.anchor = found.start;
                self.cursor = text::prev(&self.text, found.end);
                if !found.lines && self.mode == Mode::VisualLine {
                    self.mode = Mode::Visual;
                }
                if found.lines {
                    self.mode = Mode::VisualLine;
                    self.cursor = text::line_start(&self.text, found.end);
                }
            }
            What::SelectFound { back } => {
                let found = self.next_found(*back)?;
                if !self.is_visual() {
                    self.anchor = found.start;
                    self.mode = Mode::Visual;
                }
                self.cursor = text::prev(&self.text, found.end);
            }
            What::Operate { op, over, force } => {
                let area = self.area(*op, over, *force, count)?;
                let by = if *over == Over::Visual { n } else { 1 };
                self.leave_visual_for(over);
                self.cursor = area.first;
                self.operate(*op, &area, command.register, by, clipboard);
            }
            What::Insert(place) => self.start_insert(*place, n)?,
            What::Put {
                before,
                leave_after,
            } => self.put(command.register, *before, *leave_after, n, clipboard)?,
            What::ReplaceChar(c) => self.replace_char(*c, n)?,
            What::ReplaceMode => self.start_replace(n),
            What::SwapCase => self.swap_case(n)?,
            What::Join { spaces } => self.join(*spaces, count)?,
            What::Undo => self.step_back(n)?,
            What::Redo => self.step_forward(n)?,
            What::Repeat => self.repeat(count, clipboard)?,
            What::Visual(look) => self.start_visual(*look),
            What::Reselect => {
                let (anchor, cursor, look) = self.last_visual?;
                self.anchor = anchor.min(self.text.len());
                self.cursor = cursor.min(self.text.len());
                self.mode = mode_of(look);
            }
            What::OtherEnd => std::mem::swap(&mut self.anchor, &mut self.cursor),
            What::OtherCorner => self.other_corner(),
            What::BlockInsert { append } => self.start_block_insert(*append)?,
            What::Record(name) => self.recording = Some((*name, String::new())),
            What::StopRecording => {
                let (name, keys) = self.recording.take()?;
                self.registers.put(name, keys);
            }
            What::Play(name) => {
                let name = if *name == '@' { self.played? } else { *name };
                let keys = self.registers.get(Some(name), clipboard)?.text;
                self.played = Some(name);
                self.play(&keys, n, clipboard);
            }
            What::SetMark(name) => {
                self.marks.insert(*name, self.cursor);
            }
            What::Add { sign } => {
                let n = i64::try_from(n).ok()?;
                self.add(sign * n)?;
            }
            What::SubstituteAgain => self.ex("s", clipboard)?,
            What::Ex(line) => self.ex(line, clipboard)?,
            What::Scroll(scroll) => self.asks.push(Ask::Scroll(*scroll)),
            What::Quit { write } => {
                if *write {
                    self.asks.push(Ask::Save);
                }
                self.asks.push(Ask::Close);
            }
        }
        Some(())
    }

    /// What `.` would do after this command, if it changes something.
    fn repeat_of(&self, command: &Command) -> Option<Repeat> {
        let changes = match &command.what {
            What::Operate { op, .. } => *op != parse::Op::Yank,
            What::Insert(_)
            | What::Put { .. }
            | What::ReplaceChar(_)
            | What::ReplaceMode
            | What::SwapCase
            | What::Join { .. }
            | What::BlockInsert { .. }
            | What::Add { .. }
            | What::SubstituteAgain => true,
            _ => false,
        };
        changes.then(|| Repeat {
            command: command.clone(),
            size: self.is_visual().then(|| self.selected_size()),
            look: self.look(),
            typed: insert::Typed::default(),
        })
    }

    fn play(&mut self, keys: &str, times: usize, clipboard: &mut dyn Clipboard) {
        if self.depth >= DEEPEST {
            return self.fail();
        }
        self.has_failed = false;
        self.depth += 1;
        'times: for _ in 0..times {
            for c in keys.chars() {
                self.press(Key::from_text(c), clipboard);
                if self.has_failed {
                    break 'times;
                }
            }
        }
        self.depth -= 1;
        self.pending.clear();
        self.line = None;
    }

    fn is_visual(&self) -> bool {
        self.look().is_some()
    }

    fn look(&self) -> Option<Look> {
        match self.mode {
            Mode::Visual => Some(Look::Chars),
            Mode::VisualLine => Some(Look::Lines),
            Mode::VisualBlock => Some(Look::Block),
            _ => None,
        }
    }

    fn start_visual(&mut self, look: Look) {
        match self.look() {
            Some(now) if now == look => self.leave_visual(),
            Some(_) => self.mode = mode_of(look),
            None => {
                self.anchor = self.cursor;
                self.mode = mode_of(look);
            }
        }
    }

    fn leave_visual(&mut self) {
        if let Some(look) = self.look() {
            self.last_visual = Some((self.anchor, self.cursor, look));
            let (first, last) = (self.anchor.min(self.cursor), self.anchor.max(self.cursor));
            self.marks.insert('<', first);
            self.marks.insert('>', last);
            self.mode = Mode::Normal;
            self.cursor = text::on_char(&self.text, self.cursor);
        }
    }

    fn leave_visual_for(&mut self, over: &Over) {
        if *over == Over::Visual {
            self.leave_visual();
        }
    }

    fn mark(&self, name: char) -> Option<usize> {
        let name = if name == '`' { '\'' } else { name };
        // Before any jump `'` is the start.
        let at = self.marks.get(&name).or((name == '\'').then_some(&0));
        at.map(|at| (*at).min(self.text.len()))
    }

    fn pattern(&self, pattern: &str) -> Result<regex::Regex, String> {
        let case = pattern::Case {
            ignore: self.options.ignore_case,
            smart: self.options.smart_case,
        };
        pattern::compile(pattern, case)
    }

    /// The only way the text changes, so that marks stay where they belong.
    fn replace(&mut self, range: Range<usize>, new: &str) {
        self.changed_at.get_or_insert(self.cursor);
        self.text.replace_range(range.clone(), new);
        let moved = |at: usize| {
            if at < range.start {
                at
            } else if at < range.end {
                range.start + (at - range.start).min(new.len())
            } else {
                at - range.len() + new.len()
            }
        };
        for at in self.marks.values_mut() {
            *at = moved(*at);
        }
        self.anchor = moved(self.anchor);
        if let Some((anchor, cursor, _)) = &mut self.last_visual {
            *anchor = moved(*anchor);
            *cursor = moved(*cursor);
        }
        self.keep_on_chars();
    }

    fn keep_on_chars(&mut self) {
        let text = &self.text;
        let on_boundary = |at: &mut usize| {
            *at = (*at).min(text.len());
            while !text.is_char_boundary(*at) {
                *at -= 1;
            }
        };
        self.marks.values_mut().for_each(on_boundary);
        if let Some((anchor, cursor, _)) = &mut self.last_visual {
            on_boundary(anchor);
            on_boundary(cursor);
        }
        on_boundary(&mut self.cursor);
        on_boundary(&mut self.anchor);
    }
}

fn mode_of(look: Look) -> Mode {
    match look {
        Look::Chars => Mode::Visual,
        Look::Lines => Mode::VisualLine,
        Look::Block => Mode::VisualBlock,
    }
}
