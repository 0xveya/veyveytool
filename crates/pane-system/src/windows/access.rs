//! Screen readers and other programs that work with the window, through UI
//! Automation.
use super::Waker;
use super::sys::{self, Bool, Guid, Handle, Hresult, Point, Rect, S_OK, Unknown};
use crate::{Access as Request, Description, Role, Widget};
use std::cell::Cell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::mem::discriminant;
use std::ptr;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const ELEMENT_NOT_AVAILABLE: Hresult = 0x8004_0201_u32.cast_signed();

const IID_SIMPLE: Guid = Guid::new(0xd6dd68d1_86fd_4332_8666_9abedea2d24c);
const IID_FRAGMENT: Guid = Guid::new(0xf7063da8_8359_439c_9297_bbc5299a7d87);
const IID_FRAGMENT_ROOT: Guid = Guid::new(0x620ce2a5_ab8f_40a9_86cb_de3c75599b58);
const IID_INVOKE: Guid = Guid::new(0x54fcb24b_e18e_47a2_b4d3_eccbe77599a2);
const IID_TOGGLE: Guid = Guid::new(0x56d00bd0_c4f4_433c_a836_1a52a57e0892);

const PATTERN_INVOKE: i32 = 10000;
const PATTERN_TOGGLE: i32 = 10015;

const PROPERTY_CONTROL_TYPE: i32 = 30003;
const PROPERTY_NAME: i32 = 30005;
const PROPERTY_HAS_KEYBOARD_FOCUS: i32 = 30008;
const PROPERTY_IS_KEYBOARD_FOCUSABLE: i32 = 30009;
const PROPERTY_IS_ENABLED: i32 = 30010;
const PROPERTY_TOGGLE_STATE: i32 = 30086;

const TYPE_BUTTON: i32 = 50000;
const TYPE_CHECKBOX: i32 = 50002;
const TYPE_TEXT: i32 = 50020;
const TYPE_WINDOW: i32 = 50032;

const TO_PARENT: u32 = 0;
const TO_NEXT: u32 = 1;
const TO_PREVIOUS: u32 = 2;
const TO_FIRST_CHILD: u32 = 3;
const TO_LAST_CHILD: u32 = 4;

#[link(name = "uiautomationcore", kind = "raw-dylib")]
unsafe extern "system" {
    fn UiaReturnRawElementProvider(
        window: Handle,
        wparam: usize,
        lparam: isize,
        provider: Handle,
    ) -> isize;
    fn UiaHostProviderFromHwnd(window: Handle, to: *mut Handle) -> Hresult;
    fn UiaClientsAreListening() -> Bool;
    fn UiaRaiseAutomationEvent(provider: Handle, event: i32) -> Hresult;
    fn UiaRaiseAutomationPropertyChangedEvent(
        provider: Handle,
        property: i32,
        old: Variant,
        new: Variant,
    ) -> Hresult;
    fn UiaRaiseStructureChangedEvent(
        provider: Handle,
        change: u32,
        id: *const i32,
        length: i32,
    ) -> Hresult;
}

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysAllocStringLen(text: *const u16, length: u32) -> Handle;
    fn SysFreeString(text: Handle);
    fn SafeArrayCreateVector(kind: u16, first: i32, count: u32) -> Handle;
    fn SafeArrayPutElement(array: Handle, at: *const i32, value: *const c_void) -> Hresult;
}

/// A value and what kind of one it is.
#[repr(C)]
#[derive(Clone, Copy)]
struct Variant {
    kind: u16,
    reserved: [u16; 3],
    value: usize,
    rest: usize,
}

const KIND_NUMBER: u16 = 3;

impl Variant {
    const EMPTY: Self = Self::new(0, 0);

    const fn new(kind: u16, value: usize) -> Self {
        Self {
            kind,
            reserved: [0; 3],
            value,
            rest: 0,
        }
    }

    fn number(value: i32) -> Self {
        Self::new(KIND_NUMBER, value as u32 as usize)
    }

    fn flag(is_true: bool) -> Self {
        const KIND_FLAG: u16 = 11;
        Self::new(KIND_FLAG, if is_true { 0xFFFF } else { 0 })
    }

    /// Whoever gets this has to free the text.
    fn text(text: &str) -> Self {
        const KIND_TEXT: u16 = 8;
        let units: Vec<_> = text.encode_utf16().collect();
        // SAFETY: `units` is as long as this says, and is copied.
        let text = unsafe { SysAllocStringLen(units.as_ptr(), units.len() as u32) };
        Self::new(KIND_TEXT, text as usize)
    }
}

/// In pixels of all displays together.
#[repr(C)]
struct Area {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
}

/// `IRawElementProviderSimple`.
#[repr(C)]
struct Simple {
    unknown: Unknown,
    get_options: unsafe extern "system" fn(Handle, *mut u32) -> Hresult,
    get_pattern: unsafe extern "system" fn(Handle, i32, *mut Handle) -> Hresult,
    get_property: unsafe extern "system" fn(Handle, i32, *mut Variant) -> Hresult,
    get_host: unsafe extern "system" fn(Handle, *mut Handle) -> Hresult,
}

/// `IRawElementProviderFragment`.
#[repr(C)]
struct Fragment {
    unknown: Unknown,
    navigate: unsafe extern "system" fn(Handle, u32, *mut Handle) -> Hresult,
    get_id: unsafe extern "system" fn(Handle, *mut Handle) -> Hresult,
    get_area: unsafe extern "system" fn(Handle, *mut Area) -> Hresult,
    get_embedded: unsafe extern "system" fn(Handle, *mut Handle) -> Hresult,
    focus: unsafe extern "system" fn(Handle) -> Hresult,
    get_root: unsafe extern "system" fn(Handle, *mut Handle) -> Hresult,
}

/// `IRawElementProviderFragmentRoot`.
#[repr(C)]
struct Root {
    unknown: Unknown,
    get_element_at: unsafe extern "system" fn(Handle, f64, f64, *mut Handle) -> Hresult,
    get_focused: unsafe extern "system" fn(Handle, *mut Handle) -> Hresult,
}

/// `IInvokeProvider`.
#[repr(C)]
struct Invoke {
    unknown: Unknown,
    invoke: unsafe extern "system" fn(Handle) -> Hresult,
}

/// `IToggleProvider`.
#[repr(C)]
struct Toggle {
    unknown: Unknown,
    toggle: unsafe extern "system" fn(Handle) -> Hresult,
    get_state: unsafe extern "system" fn(Handle, *mut i32) -> Hresult,
}

/// What the window and its [`Provider`]s know, some of which others still have
/// when the window is gone.
struct Shared {
    /// 0 without one.
    window: AtomicUsize,
    /// `None` until someone wanted to know.
    description: Mutex<Option<Description>>,
    requests: Mutex<VecDeque<Request>>,
    waker: Waker,
}

impl Shared {
    fn window(&self) -> Option<Handle> {
        let window = self.window.load(Ordering::Acquire);
        (window != 0).then_some(window as Handle)
    }

    fn description(&self) -> MutexGuard<'_, Option<Description>> {
        lock(&self.description)
    }

    /// The first widget that `is_it`.
    fn find(&self, is_it: impl Fn(&Widget) -> bool) -> Option<Widget> {
        let description = self.description();
        let mut widgets = description.iter().flat_map(|it| &it.widgets);
        widgets.find(|widget| is_it(widget)).cloned()
    }

    /// Where the content of the window starts on the displays.
    fn origin(&self) -> Point {
        let mut at = Point::default();
        if let Some(window) = self.window() {
            // SAFETY: takes any window, and `at` is there to change.
            unsafe { sys::ClientToScreen(window, &mut at) };
        }
        at
    }

    fn has_keyboard(&self) -> bool {
        // SAFETY: takes nothing.
        self.window() == Some(unsafe { sys::GetForegroundWindow() })
    }

    fn request(&self, request: Request) -> Hresult {
        if self.window().is_none() {
            return ELEMENT_NOT_AVAILABLE;
        }
        lock(&self.requests).push_back(request);
        self.waker.wake();
        S_OK
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Access {
    shared: Arc<Shared>,
    /// Whether someone looked into the window.
    is_wanted: Cell<bool>,
}

impl Access {
    pub fn new(waker: Waker) -> Self {
        Self {
            shared: Arc::new(Shared {
                window: AtomicUsize::new(0),
                description: Mutex::default(),
                requests: Mutex::default(),
                waker,
            }),
            is_wanted: Cell::new(false),
        }
    }

    pub fn set_window(&self, window: Handle) {
        self.shared.window.store(window as usize, Ordering::Release);
    }

    pub fn next_request(&self) -> Option<Request> {
        lock(&self.shared.requests).pop_front()
    }

    /// Whether a `WM_GETOBJECT` is the first one to ask for what is in here.
    pub fn is_wanted_first(&self, lparam: isize) -> bool {
        is_for_automation(lparam) && !self.is_wanted.replace(true)
    }

    /// The answer to a `WM_GETOBJECT`.
    pub fn root(&self, wparam: usize, lparam: isize) -> Option<isize> {
        let window = self.shared.window()?;
        if !is_for_automation(lparam) {
            return None;
        }
        let root = Reference::new(&self.shared, None);
        // SAFETY: the window is ours, and it takes a reference of its own.
        Some(unsafe { UiaReturnRawElementProvider(window, wparam, lparam, root.this()) })
    }

    pub fn describe(&self, what: impl FnOnce() -> Description) {
        // SAFETY: takes nothing.
        if !self.is_wanted.get() && unsafe { UiaClientsAreListening() } == 0 {
            return;
        }
        let new = what();
        let Some(old) = self.shared.description().replace(new.clone()) else {
            return;
        };
        if old != new {
            self.tell(&old, &new);
        }
    }

    /// Says what is different to those who asked for it.
    fn tell(&self, old: &Description, new: &Description) {
        const CHILDREN_INVALIDATED: u32 = 2;
        let kinds = |widgets: &[Widget]| -> Vec<_> {
            let widgets = widgets.iter();
            widgets
                .map(|widget| (widget.key, discriminant(&widget.role)))
                .collect()
        };
        if kinds(&old.widgets) != kinds(&new.widgets) {
            let root = Reference::new(&self.shared, None);
            // SAFETY: `root` is alive, and nothing is needed to name it.
            unsafe {
                UiaRaiseStructureChangedEvent(root.this(), CHILDREN_INVALIDATED, ptr::null(), 0)
            };
        }
        for widget in &new.widgets {
            let mut before = old.widgets.iter();
            let before = before.find(|before| before.key == widget.key);
            if let Some(before) = before {
                if before.label != widget.label {
                    let name = Variant::text(widget.label.as_deref().unwrap_or_default());
                    self.tell_property(widget.key, PROPERTY_NAME, name);
                    // SAFETY: it is ours, and nobody has it after the call.
                    unsafe { SysFreeString(name.value as Handle) };
                }
                if before.role != widget.role
                    && let Role::Checkbox { is_checked } = widget.role
                {
                    let state = Variant::number(is_checked.into());
                    self.tell_property(widget.key, PROPERTY_TOGGLE_STATE, state);
                }
            }
            if widget.is_focused && !before.is_some_and(|before| before.is_focused) {
                self.tell_focus(widget.key);
            }
        }
    }

    fn tell_property(&self, key: u64, property: i32, value: Variant) {
        let widget = Reference::new(&self.shared, Some(key));
        // SAFETY: `widget` and `value` are alive, and neither is kept.
        unsafe {
            UiaRaiseAutomationPropertyChangedEvent(widget.this(), property, Variant::EMPTY, value)
        };
    }

    fn tell_focus(&self, key: u64) {
        const FOCUS_CHANGED: i32 = 20005;
        if self.shared.has_keyboard() {
            let widget = Reference::new(&self.shared, Some(key));
            // SAFETY: `widget` is alive.
            unsafe { UiaRaiseAutomationEvent(widget.this(), FOCUS_CHANGED) };
        }
    }

    /// Says what has the keyboard now that the window has it.
    pub fn came_to_front(&self) {
        if let Some(widget) = self.shared.find(|widget| widget.is_focused) {
            self.tell_focus(widget.key);
        }
    }

    /// The window is about to go. Those who have a [`Provider`] get no more
    /// answers.
    pub fn close(&self) {
        let window = self.shared.window.swap(0, Ordering::AcqRel) as Handle;
        if self.is_wanted.get() {
            // SAFETY: the window is still there. This lets go of what is known
            // about it.
            unsafe { UiaReturnRawElementProvider(window, 0, 0, ptr::null_mut()) };
        }
    }
}

fn is_for_automation(lparam: isize) -> bool {
    const ROOT_OBJECT: i32 = -25;
    lparam as i32 == ROOT_OBJECT
}

/// The window or a widget as an object of COM. An interface is a pointer to one
/// of the first fields, whose places these are:
#[repr(C)]
struct Provider {
    simple: &'static Simple,
    fragment: &'static Fragment,
    root: &'static Root,
    invoke: &'static Invoke,
    toggle: &'static Toggle,
    references: AtomicU32,
    shared: Arc<Shared>,
    /// Of the widget, or `None` for the window.
    key: Option<u64>,
}

const SIMPLE: usize = 0;
const FRAGMENT: usize = 1;
const ROOT: usize = 2;
const INVOKE: usize = 3;
const TOGGLE: usize = 4;

/// Lets go of a [`Provider`] when dropped.
struct Reference(*const Provider);

impl Reference {
    fn new(shared: &Arc<Shared>, key: Option<u64>) -> Self {
        Self(Box::into_raw(Box::new(Provider {
            simple: const {
                &Simple {
                    unknown: unknown::<SIMPLE>(),
                    get_options,
                    get_pattern,
                    get_property,
                    get_host,
                }
            },
            fragment: const {
                &Fragment {
                    unknown: unknown::<FRAGMENT>(),
                    navigate,
                    get_id,
                    get_area,
                    get_embedded,
                    focus,
                    get_root,
                }
            },
            root: const {
                &Root {
                    unknown: unknown::<ROOT>(),
                    get_element_at,
                    get_focused,
                }
            },
            invoke: const {
                &Invoke {
                    unknown: unknown::<INVOKE>(),
                    invoke: click::<INVOKE>,
                }
            },
            toggle: const {
                &Toggle {
                    unknown: unknown::<TOGGLE>(),
                    toggle: click::<TOGGLE>,
                    get_state,
                }
            },
            references: AtomicU32::new(1),
            shared: shared.clone(),
            key,
        })))
    }

    fn this(&self) -> Handle {
        self.0.cast_mut().cast()
    }

    /// One of its interfaces, for someone else to let go of.
    fn into_interface(self, place: usize) -> Handle {
        let place = self.this().cast::<Handle>().wrapping_add(place);
        std::mem::forget(self);
        place.cast()
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        // SAFETY: this reference is ours.
        unsafe { release::<SIMPLE>(self.this()) };
    }
}

impl Provider {
    /// Another reference to this.
    fn again(&self) -> Reference {
        self.references.fetch_add(1, Ordering::Relaxed);
        Reference(self)
    }

    /// An interface to find the way with, of another widget or the window.
    fn other(&self, key: Option<u64>) -> Handle {
        Reference::new(&self.shared, key).into_interface(FRAGMENT)
    }

    fn other_widget(&self, widget: Option<&Widget>) -> Handle {
        widget.map_or(ptr::null_mut(), |widget| self.other(Some(widget.key)))
    }

    /// `None` if it isn't there any more.
    fn widget(&self) -> Option<Widget> {
        self.shared.find(|widget| Some(widget.key) == self.key)
    }

    fn property(&self, property: i32) -> Option<Variant> {
        self.shared.window()?;
        let has_keyboard = self.shared.has_keyboard();
        if self.key.is_none() {
            // Windows knows all else about it.
            return Some(match property {
                PROPERTY_CONTROL_TYPE => Variant::number(TYPE_WINDOW),
                PROPERTY_HAS_KEYBOARD_FOCUS => {
                    let focused = self.shared.find(|widget| widget.is_focused);
                    Variant::flag(has_keyboard && focused.is_none())
                }
                PROPERTY_IS_KEYBOARD_FOCUSABLE => Variant::flag(true),
                _ => Variant::EMPTY,
            });
        }
        let widget = self.widget()?;
        Some(match property {
            PROPERTY_CONTROL_TYPE => Variant::number(match widget.role {
                Role::Button => TYPE_BUTTON,
                Role::Checkbox { .. } => TYPE_CHECKBOX,
                Role::Text => TYPE_TEXT,
            }),
            PROPERTY_NAME => widget
                .label
                .map_or(Variant::EMPTY, |label| Variant::text(&label)),
            PROPERTY_HAS_KEYBOARD_FOCUS => Variant::flag(has_keyboard && widget.is_focused),
            PROPERTY_IS_KEYBOARD_FOCUSABLE => Variant::flag(widget.role != Role::Text),
            PROPERTY_IS_ENABLED => Variant::flag(true),
            _ => Variant::EMPTY,
        })
    }

    /// The next one in a direction, or null.
    fn neighbor(&self, direction: u32) -> Option<Handle> {
        self.shared.window()?;
        let description = self.shared.description();
        let widgets = description.as_ref().map_or(&[][..], |it| &it.widgets);
        let Some(key) = self.key else {
            return Some(self.other_widget(match direction {
                TO_FIRST_CHILD => widgets.first(),
                TO_LAST_CHILD => widgets.last(),
                _ => None,
            }));
        };
        let at = widgets.iter().position(|widget| widget.key == key)?;
        Some(match direction {
            TO_PARENT => self.other(None),
            TO_NEXT => self.other_widget(widgets.get(at + 1)),
            TO_PREVIOUS => self.other_widget(widgets[..at].last()),
            _ => ptr::null_mut(),
        })
    }

    fn area(&self) -> Option<Area> {
        let window = self.shared.window()?;
        let origin = self.shared.origin();
        let (left, top) = (f64::from(origin.x), f64::from(origin.y));
        if self.key.is_none() {
            let mut area = Rect::default();
            // SAFETY: takes any window, and `area` is there to change.
            unsafe { sys::GetClientRect(window, &mut area) };
            return Some(Area {
                left,
                top,
                width: area.width().into(),
                height: area.height().into(),
            });
        }
        let area = self.widget()?.area;
        Some(Area {
            left: left + f64::from(area.left),
            top: top + f64::from(area.top),
            width: area.width().into(),
            height: area.height().into(),
        })
    }

    /// The numbers that tell widgets apart. The window has those of Windows.
    fn id(&self) -> Handle {
        const APPEND_TO_WINDOW: i32 = 3;
        let Some(key) = self.key else {
            return ptr::null_mut();
        };
        let numbers = [APPEND_TO_WINDOW, key as i32, (key >> 32) as i32];
        // SAFETY: the array has the kind and count of what is put into it.
        unsafe {
            let id = SafeArrayCreateVector(KIND_NUMBER, 0, numbers.len() as u32);
            for (at, number) in (0..).zip(&numbers) {
                SafeArrayPutElement(id, &at, ptr::from_ref(number).cast());
            }
            id
        }
    }
}

/// The [`Provider`] of an interface that is at `PLACE` in there.
///
/// # Safety
/// `this` has to be such an interface that is alive.
unsafe fn provider<'a, const PLACE: usize>(this: Handle) -> &'a Provider {
    // SAFETY: the interfaces are the first fields, each as large as a pointer.
    unsafe { &*this.cast::<Handle>().sub(PLACE).cast() }
}

/// Gives `answer`, or says that the element isn't there any more.
///
/// # Safety
/// There has to be a place for it at `to`.
unsafe fn give<T>(to: *mut T, answer: Option<T>) -> Hresult {
    // SAFETY: up to the caller. All answers may be zero.
    unsafe {
        let Some(answer) = answer else {
            to.write_bytes(0, 1);
            return ELEMENT_NOT_AVAILABLE;
        };
        to.write(answer);
    }
    S_OK
}

const fn unknown<const PLACE: usize>() -> Unknown {
    Unknown {
        query_interface: query_interface::<PLACE>,
        add_ref: add_ref::<PLACE>,
        release: release::<PLACE>,
    }
}

// SAFETY of what follows: UI Automation calls these with an interface that is
// alive, at the place that is expected, and with a place for the answer.

unsafe extern "system" fn query_interface<const PLACE: usize>(
    this: Handle,
    iid: *const Guid,
    to: *mut Handle,
) -> Hresult {
    // SAFETY: see above.
    let (provider, iid) = unsafe { (provider::<PLACE>(this), *iid) };
    let is_window = provider.key.is_none();
    let place = match iid {
        sys::IID_UNKNOWN | IID_SIMPLE => Some(SIMPLE),
        IID_FRAGMENT => Some(FRAGMENT),
        IID_FRAGMENT_ROOT if is_window => Some(ROOT),
        IID_INVOKE if !is_window => Some(INVOKE),
        IID_TOGGLE if !is_window => Some(TOGGLE),
        _ => None,
    };
    let interface = place.map(|place| provider.again().into_interface(place));
    // SAFETY: see above.
    let result = unsafe { give(to, interface) };
    if result == S_OK {
        S_OK
    } else {
        sys::E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref<const PLACE: usize>(this: Handle) -> u32 {
    // SAFETY: see above.
    let provider = unsafe { provider::<PLACE>(this) };
    provider.references.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release<const PLACE: usize>(this: Handle) -> u32 {
    // SAFETY: see above.
    let provider: *const Provider = unsafe { provider::<PLACE>(this) };
    // SAFETY: this reference keeps it alive until here.
    let left = unsafe { (*provider).references.fetch_sub(1, Ordering::AcqRel) } - 1;
    if left == 0 {
        // SAFETY: it comes from a box, and that was the last reference.
        drop(unsafe { Box::from_raw(provider.cast_mut()) });
    }
    left
}

unsafe extern "system" fn get_options(_: Handle, to: *mut u32) -> Hresult {
    const SERVER_SIDE: u32 = 0x2;
    /// Calls come on the thread of the window, between its messages.
    const USE_COM_THREADING: u32 = 0x20;
    // SAFETY: see above.
    unsafe { give(to, Some(SERVER_SIDE | USE_COM_THREADING)) }
}

unsafe extern "system" fn get_pattern(this: Handle, pattern: i32, to: *mut Handle) -> Hresult {
    // SAFETY: see above.
    let provider = unsafe { provider::<SIMPLE>(this) };
    let role = provider.widget().map(|widget| widget.role);
    let place = match (pattern, role) {
        (PATTERN_INVOKE, Some(Role::Button)) => Some(INVOKE),
        (PATTERN_TOGGLE, Some(Role::Checkbox { .. })) => Some(TOGGLE),
        _ => None,
    };
    let pattern = place.map(|place| provider.again().into_interface(place));
    // SAFETY: see above.
    unsafe { give(to, Some(pattern.unwrap_or(ptr::null_mut()))) }
}

unsafe extern "system" fn get_property(this: Handle, property: i32, to: *mut Variant) -> Hresult {
    // SAFETY: see above.
    unsafe { give(to, provider::<SIMPLE>(this).property(property)) }
}

unsafe extern "system" fn get_host(this: Handle, to: *mut Handle) -> Hresult {
    // SAFETY: see above.
    let provider = unsafe { provider::<SIMPLE>(this) };
    let window = provider.shared.window();
    // SAFETY: see above, and it takes any window.
    unsafe {
        match window.filter(|_| provider.key.is_none()) {
            Some(window) => UiaHostProviderFromHwnd(window, to),
            None => give(to, Some(ptr::null_mut())),
        }
    }
}

unsafe extern "system" fn navigate(this: Handle, direction: u32, to: *mut Handle) -> Hresult {
    // SAFETY: see above.
    unsafe { give(to, provider::<FRAGMENT>(this).neighbor(direction)) }
}

unsafe extern "system" fn get_id(this: Handle, to: *mut Handle) -> Hresult {
    // SAFETY: see above.
    unsafe { give(to, Some(provider::<FRAGMENT>(this).id())) }
}

unsafe extern "system" fn get_area(this: Handle, to: *mut Area) -> Hresult {
    // SAFETY: see above.
    unsafe { give(to, provider::<FRAGMENT>(this).area()) }
}

unsafe extern "system" fn get_embedded(_: Handle, to: *mut Handle) -> Hresult {
    // SAFETY: see above.
    unsafe { give(to, Some(ptr::null_mut())) }
}

unsafe extern "system" fn focus(this: Handle) -> Hresult {
    // SAFETY: see above.
    let provider = unsafe { provider::<FRAGMENT>(this) };
    // Windows gives the window the keyboard before it asks for this.
    let Some(key) = provider.key else {
        return S_OK;
    };
    provider.shared.request(Request::Focus(key))
}

unsafe extern "system" fn get_root(this: Handle, to: *mut Handle) -> Hresult {
    // SAFETY: see above.
    let provider = unsafe { provider::<FRAGMENT>(this) };
    let root = Reference::new(&provider.shared, None).into_interface(ROOT);
    // SAFETY: see above.
    unsafe { give(to, Some(root)) }
}

unsafe extern "system" fn get_element_at(this: Handle, x: f64, y: f64, to: *mut Handle) -> Hresult {
    // SAFETY: see above.
    let provider = unsafe { provider::<ROOT>(this) };
    let origin = provider.shared.origin();
    let at = (
        (x - f64::from(origin.x)) as f32,
        (y - f64::from(origin.y)) as f32,
    );
    let widget = provider.shared.find(|widget| widget.area.contains(at));
    // SAFETY: see above.
    unsafe { give(to, Some(provider.other_widget(widget.as_ref()))) }
}

unsafe extern "system" fn get_focused(this: Handle, to: *mut Handle) -> Hresult {
    // SAFETY: see above.
    let provider = unsafe { provider::<ROOT>(this) };
    let widget = provider.shared.find(|widget| widget.is_focused);
    // SAFETY: see above.
    unsafe { give(to, Some(provider.other_widget(widget.as_ref()))) }
}

unsafe extern "system" fn click<const PLACE: usize>(this: Handle) -> Hresult {
    // SAFETY: see above.
    let provider = unsafe { provider::<PLACE>(this) };
    let Some(widget) = provider.widget() else {
        return ELEMENT_NOT_AVAILABLE;
    };
    provider.shared.request(Request::Click(widget.key))
}

unsafe extern "system" fn get_state(this: Handle, to: *mut i32) -> Hresult {
    // SAFETY: see above.
    let widget = unsafe { provider::<TOGGLE>(this) }.widget();
    let is_checked = Role::Checkbox { is_checked: true };
    let state = widget.map(|widget| i32::from(widget.role == is_checked));
    // SAFETY: see above.
    unsafe { give(to, state) }
}

#[cfg(test)]
mod tests;
