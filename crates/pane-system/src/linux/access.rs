//! Tells screen readers what is in the window, by AT-SPI.
//!
//! The tree is as flat as the window is simple: the program, its window, and in
//! it the buttons and checkboxes.
use super::Events;
use super::dbus::{Body, Bus, Call, Kind, Message, Reader};
use crate::{Access as Request, Description, Event, Role, Widget};
use std::io::Result;
use std::os::fd::RawFd;

const ROOT: &str = "/org/a11y/atspi/accessible/root";
const WINDOW: &str = "/org/a11y/atspi/accessible/window";
const WIDGETS: &str = "/org/a11y/atspi/accessible/";
const NOBODY: &str = "/org/a11y/atspi/null";

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const ACTION: &str = "org.a11y.atspi.Action";
const APPLICATION: &str = "org.a11y.atspi.Application";
const COMPONENT: &str = "org.a11y.atspi.Component";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

// Bits of the state of an object.
const ACTIVE: u64 = 1 << 1;
const CHECKED: u64 = 1 << 4;
const ENABLED: u64 = 1 << 8;
const FOCUSABLE: u64 = 1 << 11;
const FOCUSED: u64 = 1 << 12;
const SENSITIVE: u64 = 1 << 24;
const SHOWING: u64 = 1 << 25;
const VISIBLE: u64 = 1 << 30;
const CHECKABLE: u64 = 1 << 41;

/// The states that change, as events call them.
const CHANGING: [(u64, &str); 3] = [
    (ACTIVE, "active"),
    (CHECKED, "checked"),
    (FOCUSED, "focused"),
];

/// The object that a call is about.
#[derive(Clone, Copy)]
enum Object<'a> {
    Program,
    Window,
    Widget(&'a Widget),
}

impl Object<'_> {
    /// Whether it can be clicked, and have the keyboard.
    fn is_control(self) -> bool {
        matches!(self, Object::Widget(widget) if widget.role != Role::Text)
    }
}

pub(super) struct Access {
    bus: Bus,
    /// The call that shows the program to the desktop.
    embed: Option<u32>,
    /// What the program is in, the desktop.
    parent: (String, String),
    /// A number that the desktop gives the program.
    id: i32,
    title: String,
    size: (i32, i32),
    widgets: Vec<Widget>,
    has_keyboard: bool,
    origin: (i32, i32),
}

impl Access {
    pub fn connect(address: &str) -> Result<Self> {
        Ok(Self {
            bus: Bus::connect(address)?,
            embed: None,
            parent: (String::new(), NOBODY.into()),
            id: 0,
            title: String::new(),
            size: (0, 0),
            widgets: Vec::new(),
            has_keyboard: false,
            origin: (0, 0),
        })
    }

    pub fn fd(&self) -> RawFd {
        self.bus.fd()
    }

    pub fn read(&mut self, events: &mut Events) -> Result<()> {
        for message in self.bus.read()? {
            match message.kind {
                Kind::Call => self.handle(&message, events)?,
                Kind::Answer if self.embed == Some(message.answers) => {
                    let mut body = message.reader();
                    let parent = body
                        .group()
                        .and_then(|()| Some((body.text()?, body.text()?)));
                    if let Some((name, path)) = parent {
                        self.parent = (name.into(), path.into());
                    }
                }
                _ => {}
            }
        }
        if self.embed.is_none() && !self.bus.name.is_empty() {
            let call = Call {
                to: "org.a11y.atspi.Registry",
                path: ROOT,
                interface: "org.a11y.atspi.Socket",
                member: "Embed",
            };
            let body = Body::default().group(|it| it.text(&self.bus.name).text(ROOT));
            self.embed = Some(self.bus.call(call, "(so)", body)?);
        }
        Ok(())
    }

    /// Notes whether the window has the keyboard, and where it is.
    pub fn follow(&mut self, has_keyboard: bool, origin: (i32, i32)) -> Result<()> {
        self.origin = origin;
        if self.has_keyboard == has_keyboard {
            return Ok(());
        }
        let before = self.states();
        self.has_keyboard = has_keyboard;
        let call = Call {
            to: "",
            path: WINDOW,
            interface: "org.a11y.atspi.Event.Window",
            member: if has_keyboard {
                "Activate"
            } else {
                "Deactivate"
            },
        };
        let title = self.title.clone();
        self.tell(call, "", 0, |it| it.variant("s", |it| it.text(&title)))?;
        self.tell_states(&before)
    }

    /// Notes what the window shows and tells what is new about it.
    pub fn describe(&mut self, size: (usize, usize), what: Description) -> Result<()> {
        let Description { title, widgets } = what;
        self.size = (size.0 as i32, size.1 as i32);
        if *title == *self.title && widgets == self.widgets {
            return Ok(());
        }
        let before = self.states();
        (*title).clone_into(&mut self.title);
        let old = std::mem::replace(&mut self.widgets, widgets);
        let new = self.widgets.clone();
        let is_in = |all: &[Widget], key| all.iter().any(|widget| widget.key == key);
        for (index, widget) in new.iter().enumerate() {
            let path = path(widget.key);
            let Some(old) = old.iter().find(|old| old.key == widget.key) else {
                self.tell_child("add", index as i32, &path)?;
                continue;
            };
            if old.label != widget.label {
                let label = widget.label.as_deref().unwrap_or_default();
                let call = event(&path, "PropertyChange");
                self.tell(call, "accessible-name", 0, |it| {
                    it.variant("s", |it| it.text(label))
                })?;
            }
            if old.area != widget.area {
                let area = self.extents(Object::Widget(widget));
                self.tell(event(&path, "BoundsChanged"), "", 0, |it| {
                    it.variant("(iiii)", |it| rectangle(it, area))
                })?;
            }
        }
        for widget in old.iter().filter(|old| !is_in(&new, old.key)) {
            self.tell_child("remove", -1, &path(widget.key))?;
        }
        self.tell_states(&before)
    }

    /// The state of the window and of everything in it.
    fn states(&self) -> Vec<(String, u64)> {
        let window = (WINDOW.to_owned(), self.state(Object::Window));
        let widgets = self.widgets.iter();
        let widgets = widgets.map(|it| (path(it.key), self.state(Object::Widget(it))));
        std::iter::once(window).chain(widgets).collect()
    }

    /// Tells which states are different from `before`, first what ended.
    fn tell_states(&mut self, before: &[(String, u64)]) -> Result<()> {
        for is_new in [false, true] {
            for (path, state) in self.states() {
                let known = before.iter().find(|(known, _)| *known == path);
                let before = known.map_or(0, |(_, state)| *state);
                for (bit, name) in CHANGING {
                    if (before ^ state) & bit != 0 && (state & bit != 0) == is_new {
                        self.tell(
                            event(&path, "StateChanged"),
                            name,
                            i32::from(is_new),
                            |it| it.variant("i", |it| it.int(0)),
                        )?;
                    }
                }
            }
        }
        Ok(())
    }

    fn tell_child(&mut self, what: &str, index: i32, path: &str) -> Result<()> {
        let name = self.bus.name.clone();
        self.tell(event(WINDOW, "ChildrenChanged"), what, index, |it| {
            it.variant("(so)", |it| it.group(|it| it.text(&name).text(path)))
        })
    }

    fn tell(
        &mut self,
        call: Call<'_>,
        what: &str,
        detail: i32,
        data: impl FnOnce(Body) -> Body,
    ) -> Result<()> {
        let body = data(Body::default().text(what).int(detail).int(0));
        let body = body.array(8, |it| it);
        self.bus.signal(call, "siiva{sv}", body)
    }

    fn object(&self, at: &str) -> Option<Object<'_>> {
        match at {
            ROOT => Some(Object::Program),
            WINDOW => Some(Object::Window),
            _ => {
                let key = at.strip_prefix(WIDGETS)?.parse().ok()?;
                let mut widgets = self.widgets.iter();
                let widget = widgets.find(|widget| widget.key == key);
                widget.map(Object::Widget)
            }
        }
    }

    fn state(&self, object: Object<'_>) -> u64 {
        let mut state = ENABLED | SENSITIVE | SHOWING | VISIBLE;
        let is_focused = match object {
            Object::Program => return 0,
            Object::Window => {
                if self.has_keyboard {
                    state |= ACTIVE;
                }
                !self.widgets.iter().any(|widget| widget.is_focused)
            }
            Object::Widget(widget) => {
                state |= match widget.role {
                    Role::Button => FOCUSABLE,
                    Role::Checkbox { is_checked: false } => FOCUSABLE | CHECKABLE,
                    Role::Checkbox { is_checked: true } => FOCUSABLE | CHECKABLE | CHECKED,
                    Role::Text => 0,
                };
                widget.is_focused
            }
        };
        if is_focused && self.has_keyboard {
            state |= FOCUSED;
        }
        state
    }

    /// Where an object is in the window, and how large.
    fn extents(&self, object: Object<'_>) -> [i32; 4] {
        match object {
            Object::Program => [0; 4],
            Object::Window => [0, 0, self.size.0, self.size.1],
            Object::Widget(widget) => {
                let area = widget.area;
                [area.left, area.top, area.width(), area.height()].map(|at| at as i32)
            }
        }
    }

    fn handle(&mut self, call: &Message, events: &mut Events) -> Result<()> {
        if call.interface == PROPERTIES && call.member == "Set" {
            let mut body = call.reader();
            let is_id = body.text() == Some(APPLICATION) && body.text() == Some("Id");
            if is_id && body.signature() == Some("i") {
                self.id = body.int().unwrap_or_default();
            }
            return self.bus.answer(call, "", Body::default());
        }
        let answer = self.object(&call.path).and_then(|object| {
            if let Object::Widget(widget) = object
                && object.is_control()
            {
                let request = match (&*call.interface, &*call.member) {
                    (ACTION, "DoAction") => Some(Request::Click(widget.key)),
                    (COMPONENT, "GrabFocus") => Some(Request::Focus(widget.key)),
                    _ => None,
                };
                if let Some(request) = request {
                    events.push_back(Event::Access(request));
                    return Some(("b", Body::default().bool(true)));
                }
            }
            self.answer(object, call)
        });
        match answer {
            Some((types, body)) => self.bus.answer(call, types, body),
            None => self.bus.refuse(call),
        }
    }

    fn answer(&self, object: Object<'_>, call: &Message) -> Option<(&'static str, Body)> {
        let mut arguments = call.reader();
        match &*call.interface {
            PROPERTIES => self.answer_properties(object, call, &mut arguments),
            ACCESSIBLE => self.answer_accessible(object, &call.member, &mut arguments),
            COMPONENT => self.answer_component(object, &call.member, &mut arguments),
            ACTION if object.is_control() => {
                let text = |text: &str| Some(("s", Body::default().text(text)));
                match &*call.member {
                    "GetName" | "GetLocalizedName" => text("click"),
                    "GetDescription" | "GetKeyBinding" => text(""),
                    "GetActions" => {
                        let actions = Body::default()
                            .array(8, |it| it.group(|it| it.text("click").text("").text("")));
                        Some(("a(sss)", actions))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn answer_properties(
        &self,
        object: Object<'_>,
        call: &Message,
        arguments: &mut Reader<'_>,
    ) -> Option<(&'static str, Body)> {
        let interface = arguments.text()?;
        if call.member == "Get" {
            let value = self.property(Body::default(), object, interface, arguments.text()?);
            return Some(("v", value?));
        }
        let names: &[&str] = match interface {
            ACCESSIBLE => &[
                "Name",
                "Description",
                "Parent",
                "ChildCount",
                "Locale",
                "AccessibleId",
            ],
            APPLICATION => &["ToolkitName", "Version", "AtspiVersion", "Id"],
            ACTION => &["NActions"],
            _ => &[],
        };
        let all = Body::default().array(8, |mut all| {
            for name in names {
                // A pair starts at a multiple of 8, also if there is none.
                let pair = all.clone().group(|it| it.text(name));
                all = self.property(pair, object, interface, name).unwrap_or(all);
            }
            all
        });
        (call.member == "GetAll").then_some(("a{sv}", all))
    }

    /// Adds the value of a property to `body`.
    fn property(
        &self,
        body: Body,
        object: Object<'_>,
        interface: &str,
        name: &str,
    ) -> Option<Body> {
        let text = |body: Body, text: &str| Some(body.variant("s", |it| it.text(text)));
        let int = |body: Body, value| Some(body.variant("i", |it| it.int(value)));
        let is_program = matches!(object, Object::Program);
        match (interface, name) {
            (ACCESSIBLE, "Name") => match object {
                Object::Program => text(body, &program()),
                Object::Window => text(body, &self.title),
                Object::Widget(widget) => text(body, widget.label.as_deref().unwrap_or_default()),
            },
            (ACCESSIBLE, "Description" | "Locale" | "AccessibleId" | "HelpText") => text(body, ""),
            (ACCESSIBLE, "Parent") => {
                let (name, path) = match object {
                    Object::Program => (&*self.parent.0, &*self.parent.1),
                    Object::Window => (&*self.bus.name, ROOT),
                    Object::Widget(_) => (&*self.bus.name, WINDOW),
                };
                Some(body.variant("(so)", |it| it.group(|it| it.text(name).text(path))))
            }
            (ACCESSIBLE, "ChildCount") => int(body, self.children(object).len() as i32),
            (APPLICATION, "ToolkitName") if is_program => text(body, "tiny-gpui"),
            (APPLICATION, "Version") if is_program => text(body, env!("CARGO_PKG_VERSION")),
            (APPLICATION, "AtspiVersion") if is_program => text(body, "2.1"),
            (APPLICATION, "Id") if is_program => int(body, self.id),
            (ACTION, "NActions") => int(body, i32::from(object.is_control())),
            _ => None,
        }
    }

    fn children(&self, object: Object<'_>) -> Vec<String> {
        match object {
            Object::Program => vec![WINDOW.into()],
            Object::Window => self.widgets.iter().map(|it| path(it.key)).collect(),
            Object::Widget(_) => Vec::new(),
        }
    }

    fn answer_accessible(
        &self,
        object: Object<'_>,
        member: &str,
        arguments: &mut Reader<'_>,
    ) -> Option<(&'static str, Body)> {
        let body = Body::default();
        let refer = |body: Body, path: &str| {
            let name = if path == NOBODY { "" } else { &self.bus.name };
            body.group(|it| it.text(name).text(path))
        };
        let (role, role_name) = match object {
            Object::Program => (75, "application"),
            Object::Window => (23, "frame"),
            Object::Widget(widget) => match widget.role {
                Role::Button => (43, "button"),
                Role::Checkbox { .. } => (7, "check box"),
                Role::Text => (29, "label"),
            },
        };
        Some(match member {
            "GetChildAtIndex" => {
                let index = usize::try_from(arguments.int()?).ok()?;
                let children = self.children(object);
                let child = children.get(index).map_or(NOBODY, |child| child);
                ("(so)", refer(body, child))
            }
            "GetChildren" => {
                let children = self.children(object);
                let all = body.array(8, |it| children.iter().fold(it, |it, at| refer(it, at)));
                ("a(so)", all)
            }
            "GetIndexInParent" => {
                let index = match object {
                    Object::Program => -1,
                    Object::Window => 0,
                    Object::Widget(widget) => {
                        let mut widgets = self.widgets.iter();
                        widgets.position(|it| it.key == widget.key)? as i32
                    }
                };
                ("i", body.int(index))
            }
            "GetRelationSet" => ("a(ua(so))", body.array(8, |it| it)),
            "GetRole" => ("u", body.uint(role)),
            "GetRoleName" | "GetLocalizedRoleName" => ("s", body.text(role_name)),
            "GetState" => {
                let state = self.state(object);
                let parts = [state as u32, (state >> 32) as u32];
                ("au", body.array(4, |it| it.uint(parts[0]).uint(parts[1])))
            }
            "GetAttributes" => ("a{ss}", body.array(8, |it| it)),
            "GetApplication" => ("(so)", refer(body, ROOT)),
            "GetInterfaces" => {
                let names: &[&str] = match object {
                    Object::Program => &[ACCESSIBLE, APPLICATION],
                    Object::Window => &[ACCESSIBLE, COMPONENT],
                    Object::Widget(_) if object.is_control() => &[ACCESSIBLE, ACTION, COMPONENT],
                    Object::Widget(_) => &[ACCESSIBLE, COMPONENT],
                };
                let all = body.array(4, |it| names.iter().fold(it, |it, name| it.text(name)));
                ("as", all)
            }
            _ => return None,
        })
    }

    fn answer_component(
        &self,
        object: Object<'_>,
        member: &str,
        arguments: &mut Reader<'_>,
    ) -> Option<(&'static str, Body)> {
        /// Counted from the corner of the screen rather than the window.
        const SCREEN: u32 = 0;
        let body = Body::default();
        let origin = |kind| if kind == SCREEN { self.origin } else { (0, 0) };
        let holds = |[left, top, width, height]: [i32; 4], (x, y): (i32, i32)| {
            (left..left + width).contains(&x) && (top..top + height).contains(&y)
        };
        let mut point = || {
            let (x, y) = (arguments.int()?, arguments.int()?);
            let (left, top) = origin(arguments.uint()?);
            Some((x - left, y - top))
        };
        Some(match member {
            "Contains" => ("b", body.bool(holds(self.extents(object), point()?))),
            "GetAccessibleAtPoint" => {
                let at = point()?;
                let mut widgets = self.widgets.iter().rev();
                let widget = widgets.find(|it| holds(self.extents(Object::Widget(it)), at));
                let found = match object {
                    Object::Window => widget.map(|widget| path(widget.key)),
                    _ => None,
                };
                let is_found = found.is_some();
                let name = if is_found { &*self.bus.name } else { "" };
                let path = found.unwrap_or_else(|| NOBODY.into());
                ("(so)", body.group(|it| it.text(name).text(&path)))
            }
            "GetExtents" => {
                let (left, top) = origin(arguments.uint()?);
                let [x, y, width, height] = self.extents(object);
                let area = [x + left, y + top, width, height];
                ("(iiii)", rectangle(body, area))
            }
            // A window or something in one.
            "GetLayer" => {
                let is_window = matches!(object, Object::Window);
                ("u", body.uint(if is_window { 7 } else { 3 }))
            }
            "GrabFocus" => ("b", body.bool(false)),
            _ => return None,
        })
    }
}

fn path(key: u64) -> String {
    format!("{WIDGETS}{key}")
}

fn rectangle(body: Body, area: [i32; 4]) -> Body {
    body.group(|it| area.into_iter().fold(it, Body::int))
}

fn event<'a>(path: &'a str, member: &'a str) -> Call<'a> {
    Call {
        to: "",
        path,
        interface: "org.a11y.atspi.Event.Object",
        member,
    }
}

fn program() -> String {
    let program = std::env::current_exe().unwrap_or_default();
    let name = program.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}
