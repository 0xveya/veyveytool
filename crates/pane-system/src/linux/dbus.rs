//! D-Bus: messages between programs, by way of a daemon.
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::time::Duration;

/// The arguments of a message. Whoever writes them also says their types.
#[derive(Clone, Debug, Default)]
pub(super) struct Body(pub Vec<u8>);

impl Body {
    fn pad(&mut self, to: usize) {
        self.0.resize(self.0.len().next_multiple_of(to), 0);
    }

    pub fn uint(mut self, value: u32) -> Self {
        self.pad(4);
        self.0.extend(value.to_le_bytes());
        self
    }

    pub fn int(self, value: i32) -> Self {
        self.uint(value.cast_unsigned())
    }

    pub fn bool(self, value: bool) -> Self {
        self.uint(u32::from(value))
    }

    /// Also for the path of an object.
    pub fn text(mut self, text: &str) -> Self {
        self = self.uint(text.len() as u32);
        self.0.extend(text.as_bytes());
        self.0.push(0);
        self
    }

    fn signature(mut self, types: &str) -> Self {
        self.0.push(types.len() as u8);
        self.0.extend(types.as_bytes());
        self.0.push(0);
        self
    }

    /// Values of the same type, which starts at a multiple of `align`.
    pub fn array(mut self, align: usize, values: impl FnOnce(Self) -> Self) -> Self {
        self = self.uint(0);
        let length = self.0.len() - 4;
        self.pad(align);
        let start = self.0.len();
        self = values(self);
        let size = (self.0.len() - start) as u32;
        self.0[length..length + 4].copy_from_slice(&size.to_le_bytes());
        self
    }

    /// Several values as one, also in a dictionary.
    pub fn group(mut self, values: impl FnOnce(Self) -> Self) -> Self {
        self.pad(8);
        values(self)
    }

    /// A value together with its type.
    pub fn variant(self, types: &str, value: impl FnOnce(Self) -> Self) -> Self {
        value(self.signature(types))
    }
}

/// Reads what a [`Body`] holds.
pub(super) struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, align: usize, count: usize) -> Option<&'a [u8]> {
        let start = self.at.next_multiple_of(align);
        self.at = start.checked_add(count)?;
        self.bytes.get(start..self.at)
    }

    pub fn uint(&mut self) -> Option<u32> {
        let bytes = self.take(4, 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }

    pub fn int(&mut self) -> Option<i32> {
        Some(self.uint()?.cast_signed())
    }

    pub fn text(&mut self) -> Option<&'a str> {
        let length = self.uint()? as usize;
        let text = self.take(1, length.checked_add(1)?)?;
        std::str::from_utf8(&text[..length]).ok()
    }

    pub fn signature(&mut self) -> Option<&'a str> {
        let length = usize::from(self.take(1, 1)?[0]);
        std::str::from_utf8(&self.take(1, length + 1)?[..length]).ok()
    }

    /// Where the array ends that starts here.
    pub fn array(&mut self, align: usize) -> Option<usize> {
        let length = self.uint()? as usize;
        self.take(align, 0)?;
        self.at
            .checked_add(length)
            .filter(|end| *end <= self.bytes.len())
    }

    pub fn is_before(&self, end: usize) -> bool {
        self.at < end
    }

    pub fn group(&mut self) -> Option<()> {
        self.take(8, 0).map(|_| ())
    }

    /// Passes over a value of the first of these types and returns the others.
    pub fn skip<'t>(&mut self, types: &'t str) -> Option<&'t str> {
        let rest = types.get(1..)?;
        match types.as_bytes()[0] {
            b'y' => self.take(1, 1).map(|_| rest),
            b'n' | b'q' => self.take(2, 2).map(|_| rest),
            b'b' | b'i' | b'u' | b'h' => self.take(4, 4).map(|_| rest),
            b'x' | b't' | b'd' => self.take(8, 8).map(|_| rest),
            b's' | b'o' => self.text().map(|_| rest),
            b'g' => self.signature().map(|_| rest),
            b'v' => {
                let types = self.signature()?;
                self.skip(types).map(|_| rest)
            }
            b'a' => {
                let align = match rest.as_bytes().first()? {
                    b'(' | b'{' | b'x' | b't' | b'd' => 8,
                    b'n' | b'q' => 2,
                    b'y' | b'g' | b'v' => 1,
                    _ => 4,
                };
                self.at = self.array(align)?;
                // What the array holds is one type, however long.
                let mut depth = 0;
                let end = rest.find(|part| {
                    match part {
                        '(' | '{' => depth += 1,
                        ')' | '}' => depth -= 1,
                        _ => {}
                    }
                    depth == 0 && part != 'a'
                })?;
                rest.get(end + 1..)
            }
            b'(' | b'{' => {
                self.group()?;
                let mut rest = rest;
                while !rest.starts_with([')', '}']) {
                    rest = self.skip(rest)?;
                }
                rest.get(1..)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Kind {
    #[default]
    Other,
    Call,
    Answer,
    Error,
    Signal,
}

#[derive(Debug, Default)]
pub(super) struct Message {
    pub kind: Kind,
    pub serial: u32,
    /// Which of our calls it answers.
    pub answers: u32,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub error: String,
    pub sender: String,
    pub body: Vec<u8>,
}

impl Message {
    pub fn reader(&self) -> Reader<'_> {
        Reader {
            bytes: &self.body,
            at: 0,
        }
    }

    /// The first message in `input`, if it is whole.
    fn take(input: &mut Vec<u8>) -> Option<Result<Self>> {
        let word = |at: usize| {
            let bytes = input.get(at..at + 4)?;
            Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize)
        };
        let (body, fields) = (word(4)?, word(12)?);
        // D-Bus itself has a limit of 128 MB, and daemons keep the byte order of
        // the sender, which is on the same machine.
        if input[0] != b'l' || body.max(fields) > 1 << 27 {
            return Some(Err(ErrorKind::InvalidData.into()));
        }
        let start = (16 + fields).next_multiple_of(8);
        if input.len() < start + body {
            return None;
        }
        let bytes: Vec<_> = input.drain(..start + body).collect();
        let message = Self::parse(&bytes[..start], bytes[start..].to_vec());
        Some(message.ok_or_else(|| ErrorKind::InvalidData.into()))
    }

    fn parse(head: &[u8], body: Vec<u8>) -> Option<Self> {
        let kinds = [Kind::Call, Kind::Answer, Kind::Error, Kind::Signal];
        let kind = usize::from(head[1]).wrapping_sub(1);
        let mut message = Self {
            kind: kinds.get(kind).copied().unwrap_or_default(),
            body,
            ..Self::default()
        };
        let mut head = Reader { bytes: head, at: 8 };
        message.serial = head.uint()?;
        let end = head.array(8)?;
        while head.is_before(end) {
            head.group()?;
            let field = head.take(1, 1)?[0];
            let types = head.signature()?;
            let text = match field {
                1 => &mut message.path,
                2 => &mut message.interface,
                3 => &mut message.member,
                4 => &mut message.error,
                5 => {
                    message.answers = head.uint()?;
                    continue;
                }
                7 => &mut message.sender,
                _ => {
                    head.skip(types)?;
                    continue;
                }
            };
            head.text()?.clone_into(text);
        }
        Some(message)
    }
}

/// Whom a message goes to and what it is.
#[derive(Clone, Copy)]
pub(super) struct Call<'a> {
    pub to: &'a str,
    pub path: &'a str,
    pub interface: &'a str,
    pub member: &'a str,
}

/// The daemon itself.
const DAEMON: Call<'_> = Call {
    to: "org.freedesktop.DBus",
    path: "/org/freedesktop/DBus",
    interface: "org.freedesktop.DBus",
    member: "Hello",
};

pub(super) struct Bus {
    stream: UnixStream,
    /// What others know this program by, once the daemon said so.
    pub name: String,
    hello: u32,
    serial: u32,
    input: Vec<u8>,
}

impl Bus {
    /// The bus of everything the user runs.
    pub fn session() -> Result<Self> {
        let set = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
        if let Some(address) = set.filter(|address| !address.is_empty()) {
            return Self::connect(&address);
        }
        let folder = std::env::var("XDG_RUNTIME_DIR").map_err(Error::other)?;
        Self::connect(&format!("unix:path={folder}/bus"))
    }

    /// Takes the first of the addresses that works.
    pub fn connect(addresses: &str) -> Result<Self> {
        let mut last = Error::from(ErrorKind::NotFound);
        for address in addresses.split(';') {
            match Self::connect_to(address) {
                Ok(bus) => return Ok(bus),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    fn connect_to(address: &str) -> Result<Self> {
        let options = address
            .strip_prefix("unix:")
            .ok_or(ErrorKind::Unsupported)?;
        let mut options = options
            .split(',')
            .filter_map(|option| option.split_once('='));
        let socket = options.find_map(|(name, value)| {
            let value = decode(value);
            match name {
                "path" => Some(SocketAddr::from_pathname(value)),
                "abstract" => Some(SocketAddr::from_abstract_name(value.as_encoded_bytes())),
                _ => None,
            }
        });
        let stream = UnixStream::connect_addr(&socket.ok_or(ErrorKind::Unsupported)??)?;
        // Nothing here may keep the window waiting for long.
        stream.set_read_timeout(Some(Duration::from_secs(1)))?;
        stream.set_write_timeout(Some(Duration::from_secs(1)))?;
        let mut bus = Self {
            stream,
            name: String::new(),
            hello: 0,
            serial: 0,
            input: Vec::new(),
        };
        bus.log_in()?;
        bus.hello = bus.call(DAEMON, "", Body::default())?;
        Ok(bus)
    }

    /// The daemon asks the kernel whether the user is who they say.
    fn log_in(&mut self) -> Result<()> {
        // SAFETY: geteuid can't fail and takes nothing.
        let user = unsafe { libc::geteuid() }.to_string();
        let user: String = user.bytes().map(|digit| format!("{digit:02x}")).collect();
        write!(self.stream, "\0AUTH EXTERNAL {user}\r\n")?;
        let mut answer = Vec::new();
        while !answer.ends_with(b"\r\n") {
            let mut byte = [0];
            self.stream.read_exact(&mut byte)?;
            answer.extend(byte);
        }
        if !answer.starts_with(b"OK") {
            return Err(ErrorKind::PermissionDenied.into());
        }
        self.stream.write_all(b"BEGIN\r\n")
    }

    pub fn fd(&self) -> RawFd {
        self.stream.as_raw_fd()
    }

    /// Sends a message and returns its number. `fields` are what it has beside
    /// the body, each with its code and type.
    fn send(
        &mut self,
        kind: u8,
        fields: &[(u8, char, &str)],
        answers: Option<u32>,
        types: &str,
        body: &Body,
    ) -> Result<u32> {
        /// Messages that nobody has to answer.
        const NO_ANSWER: u8 = 1;
        self.serial += 1;
        let flags = if kind == 1 { 0 } else { NO_ANSWER };
        let head = Body(vec![b'l', kind, flags, 1]).uint(body.0.len() as u32);
        let mut head = head.uint(self.serial).array(8, |mut head| {
            for (code, kind, text) in fields {
                head.pad(8);
                head.0.push(*code);
                head = head.variant(kind.encode_utf8(&mut [0; 4]), |head| head.text(text));
            }
            if let Some(serial) = answers {
                head.pad(8);
                head.0.push(5);
                head = head.variant("u", |head| head.uint(serial));
            }
            if !types.is_empty() {
                head.pad(8);
                head.0.push(8);
                head = head.variant("g", |head| head.signature(types));
            }
            head
        });
        head.pad(8);
        head.0.extend(&body.0);
        self.stream.write_all(&head.0)?;
        Ok(self.serial)
    }

    pub fn call(&mut self, call: Call<'_>, types: &str, body: Body) -> Result<u32> {
        let fields = [
            (1, 'o', call.path),
            (2, 's', call.interface),
            (3, 's', call.member),
            (6, 's', call.to),
        ];
        self.send(1, &fields, None, types, &body)
    }

    /// Asks for the signals that this rule describes.
    pub fn listen(&mut self, rule: &str) -> Result<()> {
        let member = "AddMatch";
        self.call(Call { member, ..DAEMON }, "s", Body::default().text(rule))?;
        Ok(())
    }

    pub fn answer(&mut self, call: &Message, types: &str, body: Body) -> Result<()> {
        let fields = [(6, 's', &*call.sender)];
        self.send(2, &fields, Some(call.serial), types, &body)?;
        Ok(())
    }

    pub fn refuse(&mut self, call: &Message) -> Result<()> {
        let error = "org.freedesktop.DBus.Error.UnknownMethod";
        let fields = [(4, 's', error), (6, 's', &call.sender)];
        self.send(3, &fields, Some(call.serial), "", &Body::default())?;
        Ok(())
    }

    /// Tells everyone who listens.
    pub fn signal(&mut self, call: Call<'_>, types: &str, body: Body) -> Result<()> {
        let fields = [
            (1, 'o', call.path),
            (2, 's', call.interface),
            (3, 's', call.member),
        ];
        self.send(4, &fields, None, types, &body)?;
        Ok(())
    }

    /// Reads once what came in, and returns the messages that are whole.
    pub fn read(&mut self) -> Result<Vec<Message>> {
        let mut bytes = [0; 4096];
        let read = self.stream.read(&mut bytes)?;
        if read == 0 {
            return Err(ErrorKind::ConnectionReset.into());
        }
        self.input.extend(&bytes[..read]);
        let mut messages = Vec::new();
        while let Some(message) = Message::take(&mut self.input) {
            let message = message?;
            if message.kind == Kind::Answer && message.answers == self.hello {
                message
                    .reader()
                    .text()
                    .unwrap_or_default()
                    .clone_into(&mut self.name);
            }
            messages.push(message);
        }
        Ok(messages)
    }
}

/// Undoes `%20` and the like, as in addresses and links.
pub(super) fn decode(text: &str) -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((first, others)) = rest.split_first() {
        let code = others.get(..2).filter(|_| *first == b'%');
        let code = code.and_then(|code| std::str::from_utf8(code).ok());
        let code = code.and_then(|code| u8::from_str_radix(code, 16).ok());
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &others[2..] } else { others };
    }
    std::ffi::OsString::from_vec(bytes)
}

#[cfg(test)]
mod tests {
    use super::{Body, Bus, Call, Kind, Message, Reader, decode};
    use std::os::unix::net::UnixStream;

    fn pair() -> (Bus, Bus) {
        let bus = |stream| Bus {
            stream,
            name: String::new(),
            hello: 0,
            serial: 0,
            input: Vec::new(),
        };
        let (a, b) = UnixStream::pair().unwrap();
        (bus(a), bus(b))
    }

    #[test]
    fn a_call_and_its_answer_arrive() {
        let (mut a, mut b) = pair();
        let call = Call {
            to: "org.example",
            path: "/org/example",
            interface: "org.example.Thing",
            member: "Do",
        };
        let serial = a.call(call, "sb", Body::default().text("now").bool(true));
        let [asked] = &b.read().unwrap()[..] else {
            panic!("one message");
        };
        assert_eq!((asked.kind, &*asked.path), (Kind::Call, "/org/example"));
        assert_eq!((&*asked.member, asked.serial), ("Do", serial.unwrap()));
        let mut reader = asked.reader();
        assert_eq!((reader.text(), reader.uint()), (Some("now"), Some(1)));
        b.answer(asked, "", Body::default()).unwrap();
        b.refuse(asked).unwrap();
        let answers = a.read().unwrap();
        let kinds: Vec<_> = answers.iter().map(|it| (it.kind, it.answers)).collect();
        assert_eq!(kinds, [(Kind::Answer, 1), (Kind::Error, 1)]);
    }

    #[test]
    fn half_a_message_waits_for_the_rest() {
        let head = Body(vec![b'l', 4, 1, 1])
            .uint(4)
            .uint(7)
            .array(8, |head| head);
        let mut whole = head;
        whole.pad(8);
        let whole = whole.uint(5).0;
        let mut input = whole[..whole.len() - 1].to_vec();
        assert!(Message::take(&mut input).is_none());
        input.push(whole[whole.len() - 1]);
        let message = Message::take(&mut input).unwrap().unwrap();
        assert_eq!((message.serial, message.reader().uint()), (7, Some(5)));
        assert!(input.is_empty());
    }

    #[test]
    fn any_value_can_be_passed_over() {
        let types = "a{sv}(ia(ss))asu";
        let body = Body::default()
            .array(8, |all| {
                let all = all.group(|pair| {
                    pair.text("a").variant("(yd)", |it| {
                        it.group(|mut it| {
                            it.0.push(1);
                            it.pad(8);
                            it.0.extend([0; 8]);
                            it
                        })
                    })
                });
                all.group(|pair| {
                    pair.text("b")
                        .variant("as", |it| it.array(4, |it| it.text("c")))
                })
            })
            .group(|it| {
                it.int(-1)
                    .array(8, |it| it.group(|it| it.text("d").text("e")))
            })
            .array(4, |it| it)
            .uint(42);
        let mut reader = Reader {
            bytes: &body.0,
            at: 0,
        };
        let mut rest = types;
        while rest != "u" {
            rest = reader.skip(rest).unwrap();
        }
        assert_eq!(reader.uint(), Some(42));
    }

    #[test]
    fn codes_become_letters() {
        assert_eq!(decode("/a%20b/%C3%A4%"), "/a b/ä%");
    }
}
