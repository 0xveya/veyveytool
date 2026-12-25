//! What the keys pressed so far mean in normal and visual mode.
use crate::key::Key;

/// One key, or a line that was typed after `/`, `?` or `:`.
#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Key(Key),
    Line(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Motion {
    Left,
    Right,
    /// Space and Backspace also go to other lines.
    Onward,
    Backward,
    Up,
    Down,
    /// `-`, `+` and `_`: lines away, to the first word there.
    LineUp,
    LineDown,
    ThisLine,
    LineStart,
    FirstWord,
    LineEnd,
    LastWord,
    Column,
    Word {
        big: bool,
    },
    WordEnd {
        big: bool,
    },
    WordBack {
        big: bool,
    },
    WordEndBack {
        big: bool,
    },
    Find {
        c: char,
        till: bool,
        back: bool,
    },
    FindAgain {
        reverse: bool,
    },
    Top,
    Bottom,
    Paragraph {
        back: bool,
    },
    Sentence {
        back: bool,
    },
    Match,
    High,
    Middle,
    Low,
    Search {
        pattern: String,
        back: bool,
    },
    SearchAgain {
        reverse: bool,
    },
    SearchWord {
        back: bool,
        whole: bool,
    },
    Mark {
        name: char,
        line: bool,
    },
    HalfPage {
        back: bool,
    },
    Page {
        back: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Object {
    Word { big: bool },
    Sentence,
    Paragraph,
    Quote(char),
    Block(char, char),
    Tag,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Delete,
    Change,
    Yank,
    Indent,
    Outdent,
    Upper,
    Lower,
    Swap,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Over {
    Motion(Motion),
    Object {
        object: Object,
        around: bool,
    },
    Lines,
    /// `gn`: what the last search finds next.
    Found {
        back: bool,
    },
    /// What is selected.
    Visual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Before,
    After,
    FirstWord,
    LineStart,
    LineEnd,
    Below,
    Above,
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Chars,
    Lines,
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    Top,
    Center,
    Bottom,
    LineDown,
    LineUp,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Move(Motion),
    /// `iw` and the like in visual mode.
    Select {
        object: Object,
        around: bool,
    },
    SelectFound {
        back: bool,
    },
    Operate {
        op: Op,
        over: Over,
        /// `v` or `V` after the operator. A block goes to the line ends then.
        force: Option<Look>,
    },
    Insert(Place),
    Put {
        before: bool,
        leave_after: bool,
    },
    ReplaceChar(char),
    ReplaceMode,
    SwapCase,
    Join {
        spaces: bool,
    },
    Undo,
    Redo,
    Repeat,
    Visual(Look),
    Reselect,
    OtherEnd,
    OtherCorner,
    BlockInsert {
        append: bool,
    },
    Record(char),
    StopRecording,
    Play(char),
    SetMark(char),
    Add {
        sign: i64,
    },
    SubstituteAgain,
    Ex(String),
    Scroll(Scroll),
    Quit {
        write: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub register: Option<char>,
    pub count: Option<usize>,
    pub what: What,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// It isn't finished yet.
    More,
    /// A line is typed next.
    Line(char),
    /// There's no such command.
    Unknown,
}

type Parsed<T> = Result<T, Stop>;

/// What the parser has to know about the mode.
#[derive(Clone, Copy)]
pub struct Context {
    pub visual: Option<Look>,
    pub recording: bool,
}

pub fn command(tokens: &[Token], context: Context) -> Parsed<Command> {
    let mut reader = Reader {
        tokens,
        at: 0,
        context,
        register: None,
        count: None,
    };
    let what = reader.what()?;
    Ok(Command {
        register: reader.register,
        count: reader.count,
        what,
    })
}

struct Reader<'a> {
    tokens: &'a [Token],
    at: usize,
    context: Context,
    register: Option<char>,
    count: Option<usize>,
}

impl Reader<'_> {
    fn key(&mut self) -> Parsed<Key> {
        let token = self.tokens.get(self.at).ok_or(Stop::More)?;
        self.at += 1;
        match token {
            Token::Key(key) => Ok(*key),
            Token::Line(_) => Err(Stop::Unknown),
        }
    }

    fn char(&mut self) -> Parsed<char> {
        match self.key()? {
            Key::Char(c) => Ok(c),
            Key::Enter => Ok('\n'),
            Key::Tab => Ok('\t'),
            _ => Err(Stop::Unknown),
        }
    }

    fn line(&mut self, sign: char) -> Parsed<String> {
        match self.tokens.get(self.at) {
            Some(Token::Line(line)) => {
                self.at += 1;
                Ok(line.clone())
            }
            _ => Err(Stop::Line(sign)),
        }
    }

    /// Counts and a register before a command; counts multiply.
    fn prefix(&mut self) -> Parsed<Key> {
        let mut number: Option<usize> = None;
        loop {
            let key = self.key()?;
            match key {
                Key::Char(c) if c.is_ascii_digit() && (c != '0' || number.is_some()) => {
                    let digit = c as usize - '0' as usize;
                    let more = number.unwrap_or(0).saturating_mul(10) + digit;
                    number = Some(more.min(99_999));
                }
                Key::Char('"') if self.context.visual.is_none() || self.register.is_none() => {
                    self.register = Some(self.char()?);
                }
                key => {
                    if let Some(n) = number {
                        self.count = Some((self.count.unwrap_or(1) * n).min(99_999));
                    }
                    return Ok(key);
                }
            }
        }
    }

    fn what(&mut self) -> Parsed<What> {
        let key = self.prefix()?;
        if let Some(motion) = self.motion(key)? {
            return Ok(What::Move(motion));
        }
        if self.context.visual.is_some()
            && let Some(what) = self.visual(key)?
        {
            return Ok(what);
        }
        self.normal(key)
    }

    fn visual(&mut self, key: Key) -> Parsed<Option<What>> {
        let is_block = self.context.visual == Some(Look::Block);
        let operate = |op, force| What::Operate {
            op,
            over: Over::Visual,
            force,
        };
        let lines = Some(Look::Lines);
        Ok(Some(match key {
            Key::Char('d' | 'x') | Key::Delete => operate(Op::Delete, None),
            Key::Char('D') if is_block => operate(Op::Delete, Some(Look::Block)),
            Key::Char('X' | 'D') => operate(Op::Delete, (!is_block).then_some(Look::Lines)),
            Key::Char('c' | 's') => operate(Op::Change, None),
            Key::Char('C') if is_block => operate(Op::Change, Some(Look::Block)),
            Key::Char('C' | 'S' | 'R') => operate(Op::Change, lines),
            Key::Char('y') => operate(Op::Yank, None),
            Key::Char('Y') => operate(Op::Yank, (!is_block).then_some(Look::Lines)),
            Key::Char('>') => operate(Op::Indent, None),
            Key::Char('<') => operate(Op::Outdent, None),
            Key::Char('u') => operate(Op::Lower, None),
            Key::Char('U') => operate(Op::Upper, None),
            Key::Char('~') => operate(Op::Swap, None),
            Key::Char('o') => What::OtherEnd,
            Key::Char('O') => What::OtherCorner,
            Key::Char('I') => What::BlockInsert { append: false },
            Key::Char('A') => What::BlockInsert { append: true },
            Key::Char(c @ ('i' | 'a')) => What::Select {
                object: self.object()?,
                around: c == 'a',
            },
            _ => return Ok(None),
        }))
    }

    fn normal(&mut self, key: Key) -> Parsed<What> {
        let operate = |op, motion| What::Operate {
            op,
            over: Over::Motion(motion),
            force: None,
        };
        let lines = |op| What::Operate {
            op,
            over: Over::Lines,
            force: None,
        };
        Ok(match key {
            Key::Char('d') => self.operator(Op::Delete, 'd')?,
            Key::Char('c') => self.operator(Op::Change, 'c')?,
            Key::Char('y') => self.operator(Op::Yank, 'y')?,
            Key::Char('>') => self.operator(Op::Indent, '>')?,
            Key::Char('<') => self.operator(Op::Outdent, '<')?,
            Key::Char('g') => self.after_g()?,
            Key::Char('z') => What::Scroll(match self.key()? {
                Key::Char('t') | Key::Enter => Scroll::Top,
                Key::Char('z' | '.') => Scroll::Center,
                Key::Char('b' | '-') => Scroll::Bottom,
                _ => return Err(Stop::Unknown),
            }),
            Key::Char('Z') => match self.char()? {
                'Z' => What::Quit { write: true },
                'Q' => What::Quit { write: false },
                _ => return Err(Stop::Unknown),
            },
            Key::Char('x') | Key::Delete => operate(Op::Delete, Motion::Right),
            Key::Char('X') => operate(Op::Delete, Motion::Left),
            Key::Char('D') => operate(Op::Delete, Motion::LineEnd),
            Key::Char('C') => operate(Op::Change, Motion::LineEnd),
            Key::Char('s') => operate(Op::Change, Motion::Right),
            Key::Char('S') => lines(Op::Change),
            Key::Char('Y') => lines(Op::Yank),
            Key::Char('i') => What::Insert(Place::Before),
            Key::Char('a') => What::Insert(Place::After),
            Key::Char('I') => What::Insert(Place::FirstWord),
            Key::Char('A') => What::Insert(Place::LineEnd),
            Key::Char('o') => What::Insert(Place::Below),
            Key::Char('O') => What::Insert(Place::Above),
            Key::Char(c @ ('p' | 'P')) => What::Put {
                before: c == 'P',
                leave_after: false,
            },
            Key::Char('r') => What::ReplaceChar(self.char()?),
            Key::Char('R') => What::ReplaceMode,
            Key::Char('~') => What::SwapCase,
            Key::Char('J') => What::Join { spaces: true },
            Key::Char('u') => What::Undo,
            Key::Ctrl('r') => What::Redo,
            Key::Char('.') => What::Repeat,
            Key::Char('v') => What::Visual(Look::Chars),
            Key::Char('V') => What::Visual(Look::Lines),
            Key::Ctrl('v' | 'q') => What::Visual(Look::Block),
            Key::Char('q') if self.context.recording => What::StopRecording,
            Key::Char('q') => What::Record(self.char()?),
            Key::Char('@') => What::Play(self.char()?),
            Key::Char('m') => What::SetMark(self.char()?),
            Key::Char('&') => What::SubstituteAgain,
            Key::Char(':') => What::Ex(self.line(':')?),
            Key::Ctrl('a') => What::Add { sign: 1 },
            Key::Ctrl('x') => What::Add { sign: -1 },
            Key::Ctrl('e') => What::Scroll(Scroll::LineDown),
            Key::Ctrl('y') => What::Scroll(Scroll::LineUp),
            _ => return Err(Stop::Unknown),
        })
    }

    /// Commands that begin with `g` and aren't motions.
    fn after_g(&mut self) -> Parsed<What> {
        let is_visual = self.context.visual.is_some();
        Ok(match self.key()? {
            Key::Char(c @ ('u' | 'U' | '~')) => {
                let op = match c {
                    'u' => Op::Lower,
                    'U' => Op::Upper,
                    _ => Op::Swap,
                };
                if is_visual {
                    What::Operate {
                        op,
                        over: Over::Visual,
                        force: None,
                    }
                } else {
                    self.operator(op, c)?
                }
            }
            Key::Char('J') => What::Join { spaces: false },
            Key::Char('v') => What::Reselect,
            Key::Char(c @ ('n' | 'N')) => What::SelectFound { back: c == 'N' },
            Key::Char('i') => What::Insert(Place::Last),
            Key::Char('I') => What::Insert(Place::LineStart),
            Key::Char(c @ ('p' | 'P')) => What::Put {
                before: c == 'P',
                leave_after: true,
            },
            _ => return Err(Stop::Unknown),
        })
    }

    fn operator(&mut self, op: Op, sign: char) -> Parsed<What> {
        let mut force = None;
        loop {
            let key = self.prefix()?;
            let twice = key == Key::Char(sign)
                || (matches!(op, Op::Lower | Op::Upper | Op::Swap)
                    && key == Key::Char('g')
                    && matches!(self.tokens.get(self.at), Some(Token::Key(k)) if *k == Key::Char(sign)));
            let over = if twice {
                Over::Lines
            } else if let Some(motion) = self.motion(key)? {
                Over::Motion(motion)
            } else if key == Key::Char('g') {
                match self.key()? {
                    Key::Char(c @ ('n' | 'N')) => Over::Found { back: c == 'N' },
                    _ => return Err(Stop::Unknown),
                }
            } else {
                match key {
                    Key::Char('v') => {
                        force = Some(Look::Chars);
                        continue;
                    }
                    Key::Char('V') => {
                        force = Some(Look::Lines);
                        continue;
                    }
                    Key::Char(c @ ('i' | 'a')) => Over::Object {
                        object: self.object()?,
                        around: c == 'a',
                    },
                    _ => return Err(Stop::Unknown),
                }
            };
            return Ok(What::Operate { op, over, force });
        }
    }

    fn object(&mut self) -> Parsed<Object> {
        Ok(match self.char()? {
            'w' => Object::Word { big: false },
            'W' => Object::Word { big: true },
            's' => Object::Sentence,
            'p' => Object::Paragraph,
            c @ ('"' | '\'' | '`') => Object::Quote(c),
            '(' | ')' | 'b' => Object::Block('(', ')'),
            '{' | '}' | 'B' => Object::Block('{', '}'),
            '[' | ']' => Object::Block('[', ']'),
            '<' | '>' => Object::Block('<', '>'),
            't' => Object::Tag,
            _ => return Err(Stop::Unknown),
        })
    }

    fn motion(&mut self, key: Key) -> Parsed<Option<Motion>> {
        Ok(Some(match key {
            Key::Char('h') | Key::Left | Key::Ctrl('h') => Motion::Left,
            Key::Char('l') | Key::Right => Motion::Right,
            Key::Char(' ') => Motion::Onward,
            Key::Backspace => Motion::Backward,
            Key::Char('k') | Key::Up | Key::Ctrl('p') => Motion::Up,
            Key::Char('j') | Key::Down | Key::Ctrl('n' | 'j') => Motion::Down,
            Key::Char('-') => Motion::LineUp,
            Key::Char('+') | Key::Enter | Key::Ctrl('m') => Motion::LineDown,
            Key::Char('_') => Motion::ThisLine,
            Key::Char('0') | Key::Home => Motion::LineStart,
            Key::Char('^') => Motion::FirstWord,
            Key::Char('$') | Key::End => Motion::LineEnd,
            Key::Char('|') => Motion::Column,
            Key::Char(c @ ('w' | 'W')) => Motion::Word { big: c == 'W' },
            Key::Char(c @ ('e' | 'E')) => Motion::WordEnd { big: c == 'E' },
            Key::Char(c @ ('b' | 'B')) => Motion::WordBack { big: c == 'B' },
            Key::Char(c @ ('f' | 't' | 'F' | 'T')) => Motion::Find {
                c: self.char()?,
                till: c.eq_ignore_ascii_case(&'t'),
                back: c.is_ascii_uppercase(),
            },
            Key::Char(c @ (';' | ',')) => Motion::FindAgain { reverse: c == ',' },
            Key::Char('G') => Motion::Bottom,
            Key::Char(c @ ('{' | '}')) => Motion::Paragraph { back: c == '{' },
            Key::Char(c @ ('(' | ')')) => Motion::Sentence { back: c == '(' },
            Key::Char('%') => Motion::Match,
            Key::Char('H') => Motion::High,
            Key::Char('M') => Motion::Middle,
            Key::Char('L') => Motion::Low,
            Key::Char(c @ ('/' | '?')) => Motion::Search {
                pattern: self.line(c)?,
                back: c == '?',
            },
            Key::Char(c @ ('n' | 'N')) => Motion::SearchAgain { reverse: c == 'N' },
            Key::Char(c @ ('*' | '#')) => Motion::SearchWord {
                back: c == '#',
                whole: true,
            },
            Key::Char(c @ ('\'' | '`')) => Motion::Mark {
                name: self.char()?,
                line: c == '\'',
            },
            Key::Ctrl(c @ ('d' | 'u')) => Motion::HalfPage { back: c == 'u' },
            Key::Ctrl(c @ ('f' | 'b')) => Motion::Page { back: c == 'b' },
            Key::Char('g') => match self.key()? {
                Key::Char('g') => Motion::Top,
                Key::Char('_') => Motion::LastWord,
                Key::Char('j') | Key::Down => Motion::Down,
                Key::Char('k') | Key::Up => Motion::Up,
                Key::Char('0') => Motion::LineStart,
                Key::Char('^') => Motion::FirstWord,
                Key::Char('$') => Motion::LineEnd,
                Key::Char(c @ ('e' | 'E')) => Motion::WordEndBack { big: c == 'E' },
                Key::Char(c @ ('*' | '#')) => Motion::SearchWord {
                    back: c == '#',
                    whole: false,
                },
                _ => {
                    self.at -= 1;
                    return Ok(None);
                }
            },
            _ => return Ok(None),
        }))
    }
}
