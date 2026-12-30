//! What comes from the desktop by D-Bus: whether to move less, dialogs for
//! files, and whether a screen reader listens. A desktop may have none of it.
use super::Events;
use super::access::Access;
use super::dbus::{Body, Bus, Call, Kind, Message, Reader, decode};
use crate::{Asked, Description, Event, PathOptions};
use anyhow::anyhow;
use std::io;
use std::os::fd::RawFd;
use std::path::PathBuf;

const NO_DIALOG: &str =
    "Couldn't open file picker due to missing xdg-desktop-portal implementation.";
const PORTAL: Call<'_> = Call {
    to: "org.freedesktop.portal.Desktop",
    path: "/org/freedesktop/portal/desktop",
    interface: "org.freedesktop.portal.Settings",
    member: "Read",
};
const APPEARANCE: &str = "org.freedesktop.appearance";
const REDUCED_MOTION: &str = "reduced-motion";
const ACCESS: Call<'_> = Call {
    to: "org.a11y.Bus",
    path: "/org/a11y/bus",
    interface: "org.a11y.Bus",
    member: "GetAddress",
};
const ACCESS_STATUS: &str = "org.a11y.Status";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// What a call was for.
enum Question {
    ReduceMotion,
    IsAccessOn,
    AccessAddress,
    Dialog,
}

struct Dialog {
    /// The call that opens it.
    serial: u32,
    /// The object that says what was chosen.
    path: String,
    asked: Asked,
}

pub(super) struct Services {
    session: Option<Bus>,
    questions: Vec<(u32, Question)>,
    dialogs: Vec<Dialog>,
    asked_before: u32,
    access: Option<Access>,
}

impl Services {
    pub fn connect() -> Self {
        let mut this = Self {
            session: Bus::session().ok(),
            questions: Vec::new(),
            dialogs: Vec::new(),
            asked_before: 0,
            access: None,
        };
        if this.ask_for_settings().is_err() {
            this.session = None;
        }
        this
    }

    fn ask_for_settings(&mut self) -> io::Result<()> {
        let Some(bus) = &mut self.session else {
            return Ok(());
        };
        let rule = format!("type='signal',member='SettingChanged',arg0='{APPEARANCE}'");
        bus.listen(&rule)?;
        let rule = format!("type='signal',member='PropertiesChanged',arg0='{ACCESS_STATUS}'");
        bus.listen(&rule)?;
        // Not every portal sends the answer of a dialog only to who asked.
        bus.listen("type='signal',interface='org.freedesktop.portal.Request',member='Response'")?;
        let body = Body::default().text(APPEARANCE).text(REDUCED_MOTION);
        let serial = bus.call(PORTAL, "ss", body)?;
        self.questions.push((serial, Question::ReduceMotion));
        let status = Call {
            interface: PROPERTIES,
            member: "Get",
            ..ACCESS
        };
        let body = Body::default().text(ACCESS_STATUS).text("IsEnabled");
        let serial = bus.call(status, "ss", body)?;
        self.questions.push((serial, Question::IsAccessOn));
        Ok(())
    }

    /// What to wait for beside the window. Negative ones are ignored.
    pub fn fds(&self) -> [RawFd; 2] {
        [
            self.session.as_ref().map_or(-1, Bus::fd),
            self.access.as_ref().map_or(-1, Access::fd),
        ]
    }

    pub fn read_session(&mut self, events: &mut Events) {
        let messages = match &mut self.session {
            Some(bus) => bus.read(),
            None => return,
        };
        let Ok(messages) = messages else {
            self.session = None;
            for dialog in self.dialogs.drain(..) {
                (dialog.asked)(Ok(None));
            }
            return;
        };
        for message in messages {
            match message.kind {
                Kind::Signal => self.hear(&message, events),
                Kind::Answer | Kind::Error => self.handle_answer(&message, events),
                Kind::Call | Kind::Other => {}
            }
        }
    }

    fn hear(&mut self, message: &Message, events: &mut Events) {
        let mut body = message.reader();
        match &*message.member {
            "SettingChanged" => {
                let changed = (body.text(), body.text());
                if changed == (Some(APPEARANCE), Some(REDUCED_MOTION)) {
                    let reduces = number(&mut body) == Some(1);
                    events.push_back(Event::ReduceMotion(reduces));
                }
            }
            "PropertiesChanged" => {
                if let Some(is_on) = changed_status(&mut body) {
                    self.set_access(is_on);
                }
            }
            "Response" => {
                let place = (self.dialogs.iter()).position(|dialog| dialog.path == message.path);
                if let Some(place) = place {
                    let dialog = self.dialogs.swap_remove(place);
                    // Anything but 0 means that it was closed.
                    let paths = (body.uint() == Some(0)).then(|| chosen(&mut body));
                    (dialog.asked)(Ok(paths));
                }
            }
            _ => {}
        }
    }

    fn handle_answer(&mut self, message: &Message, events: &mut Events) {
        let mut questions = self.questions.iter();
        let place = questions.position(|(serial, _)| *serial == message.answers);
        let Some(place) = place else { return };
        let (serial, question) = self.questions.swap_remove(place);
        let mut body = message.reader();
        let is_error = message.kind == Kind::Error;
        match question {
            Question::Dialog => {
                let mut dialogs = self.dialogs.iter();
                let Some(place) = dialogs.position(|dialog| dialog.serial == serial) else {
                    return;
                };
                if is_error {
                    let error = match &*message.error {
                        "org.freedesktop.DBus.Error.ServiceUnknown"
                        | "org.freedesktop.DBus.Error.NameHasNoOwner"
                        | "org.freedesktop.DBus.Error.UnknownInterface"
                        | "org.freedesktop.DBus.Error.UnknownMethod" => anyhow!(NO_DIALOG),
                        name => anyhow!("{name}: {}", body.text().unwrap_or_default()),
                    };
                    (self.dialogs.swap_remove(place).asked)(Err(error));
                } else if let Some(path) = body.text() {
                    // Old portals choose the path themselves.
                    path.clone_into(&mut self.dialogs[place].path);
                }
            }
            _ if is_error => {}
            Question::ReduceMotion => {
                let reduces = number(&mut body) == Some(1);
                events.push_back(Event::ReduceMotion(reduces));
            }
            Question::IsAccessOn => self.set_access(number(&mut body) == Some(1)),
            Question::AccessAddress => {
                let address = body.text().unwrap_or_default();
                self.access = Access::connect(address).ok();
                // The next frame tells it what there is.
                events.push_back(Event::Changed);
            }
        }
    }

    fn set_access(&mut self, is_on: bool) {
        if !is_on {
            self.access = None;
        } else if self.access.is_none()
            && let Some(bus) = &mut self.session
            && let Ok(serial) = bus.call(ACCESS, "", Body::default())
        {
            self.questions.push((serial, Question::AccessAddress));
        }
    }

    pub fn read_access(&mut self, events: &mut Events) {
        if let Some(access) = &mut self.access
            && access.read(events).is_err()
        {
            self.access = None;
        }
    }

    pub fn follow(&mut self, has_keyboard: bool, origin: (i32, i32)) {
        if let Some(access) = &mut self.access {
            // Reading notices it if the connection is gone.
            let _ = access.follow(has_keyboard, origin);
        }
    }

    pub fn describe(&mut self, size: (usize, usize), what: impl FnOnce() -> Description) {
        if let Some(access) = &mut self.access {
            let _ = access.describe(size, what());
        }
    }

    pub fn ask_for_paths(&mut self, window: &str, options: &PathOptions, asked: Asked) {
        let Some(bus) = &mut self.session else {
            return asked(Err(anyhow!(NO_DIALOG)));
        };
        self.asked_before += 1;
        let token = format!("veyveytool{}_{}", std::process::id(), self.asked_before);
        let name = bus.name.trim_start_matches(':').replace('.', "_");
        let path = format!("{}/request/{name}/{token}", PORTAL.path);
        let title = if options.directories {
            "Open Folder"
        } else {
            "Open File"
        };
        let flag = |body: Body, name: &str, value: bool| {
            body.group(|pair| {
                let pair = pair.text(name);
                pair.variant("b", |it| it.bool(value))
            })
        };
        let text = |body: Body, name: &str, value: &str| {
            body.group(|pair| {
                let pair = pair.text(name);
                pair.variant("s", |it| it.text(value))
            })
        };
        let body = Body::default().text(window).text(title);
        let body = body.array(8, |mut all| {
            all = text(all, "handle_token", &token);
            if let Some(prompt) = &options.prompt {
                all = text(all, "accept_label", prompt);
            }
            all = flag(all, "modal", true);
            all = flag(all, "multiple", options.multiple);
            flag(all, "directory", options.directories)
        });
        let call = Call {
            interface: "org.freedesktop.portal.FileChooser",
            member: "OpenFile",
            ..PORTAL
        };
        match bus.call(call, "ssa{sv}", body) {
            Ok(serial) => {
                self.questions.push((serial, Question::Dialog));
                self.dialogs.push(Dialog {
                    serial,
                    path,
                    asked,
                });
            }
            Err(error) => asked(Err(error.into())),
        }
    }
}

/// A number or a yes or no, however many variants it is in.
fn number(body: &mut Reader<'_>) -> Option<u32> {
    loop {
        match body.signature()? {
            "v" => {}
            "u" | "b" | "i" => return body.uint(),
            _ => return None,
        }
    }
}

/// Whether a screen reader listens, if that is what changed.
fn changed_status(body: &mut Reader<'_>) -> Option<bool> {
    if body.text()? != ACCESS_STATUS {
        return None;
    }
    let end = body.array(8)?;
    while body.is_before(end) {
        body.group()?;
        if body.text()? == "IsEnabled" {
            return Some(number(body)? == 1);
        }
        body.skip("v")?;
    }
    None
}

/// The files or folders in the answer of a dialog.
fn chosen(body: &mut Reader<'_>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut read = || {
        let end = body.array(8)?;
        while body.is_before(end) {
            body.group()?;
            if body.text()? != "uris" {
                body.skip("v")?;
                continue;
            }
            body.signature().filter(|types| *types == "as")?;
            let end = body.array(4)?;
            while body.is_before(end) {
                paths.extend(path_of(body.text()?));
            }
        }
        Some(())
    };
    read();
    paths
}

fn path_of(link: &str) -> Option<PathBuf> {
    let path = link.strip_prefix("file://")?;
    // After the slashes may come the name of this machine.
    Some(decode(&path[path.find('/')?..]).into())
}

#[cfg(test)]
mod tests {
    use super::super::dbus::{Body, Message};
    use super::{ACCESS_STATUS, changed_status, chosen, number, path_of};
    use std::path::PathBuf;

    fn message(body: Body) -> Message {
        Message {
            body: body.0,
            ..Message::default()
        }
    }

    #[test]
    fn paths_come_out_of_a_dialogs_answer() {
        let answer = message(Body::default().uint(0).array(8, |all| {
            let all = all.group(|pair| {
                pair.text("choices")
                    .variant("a(ss)", |it| it.array(8, |it| it))
            });
            all.group(|pair| {
                pair.text("uris").variant("as", |it| {
                    it.array(4, |it| it.text("file:///a%20b").text("file://pc/c"))
                })
            })
        }));
        let mut body = answer.reader();
        assert_eq!(body.uint(), Some(0));
        assert_eq!(chosen(&mut body), [PathBuf::from("/a b"), "/c".into()]);
        assert_eq!(path_of("https://example.org/a"), None);
    }

    #[test]
    fn settings_are_found_in_variants() {
        let answer = message(Body::default().variant("v", |it| it.variant("u", |it| it.uint(1))));
        assert_eq!(number(&mut answer.reader()), Some(1));
        let changed = message(Body::default().text(ACCESS_STATUS).array(8, |all| {
            let all = all.group(|pair| {
                pair.text("ScreenReaderEnabled")
                    .variant("b", |it| it.bool(false))
            });
            all.group(|pair| pair.text("IsEnabled").variant("b", |it| it.bool(true)))
        }));
        assert_eq!(changed_status(&mut changed.reader()), Some(true));
    }
}
