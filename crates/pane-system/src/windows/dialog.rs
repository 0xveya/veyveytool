//! The system's dialog for files and folders.
use super::sys::{self, Bool, Com, ComPtr, Guid, Handle, Hresult, Unknown, Unused};
use crate::{Asked, PathOptions};
use std::cell::RefCell;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

const FILE_OPEN_DIALOG: Guid = Guid::new(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
const IID_FILE_OPEN_DIALOG: Guid = Guid::new(0xd57c7288_d4ad_4768_be02_9d969532d960);

/// `IFileOpenDialog`.
#[repr(C)]
struct Dialog {
    unknown: Unknown,
    show: unsafe extern "system" fn(Handle, Handle) -> Hresult,
    _file_types: [Unused; 3],
    _advise: [Unused; 2],
    set_options: unsafe extern "system" fn(Handle, u32) -> Hresult,
    get_options: unsafe extern "system" fn(Handle, *mut u32) -> Hresult,
    _folders: [Unused; 4],
    _file_name: [Unused; 2],
    _set_title: Unused,
    set_ok_button_label: unsafe extern "system" fn(Handle, *const u16) -> Hresult,
    _rest: [Unused; 8],
    get_results: unsafe extern "system" fn(Handle, *mut Handle) -> Hresult,
}

/// `IShellItemArray`.
#[repr(C)]
struct Items {
    unknown: Unknown,
    _properties: [Unused; 4],
    get_count: unsafe extern "system" fn(Handle, *mut u32) -> Hresult,
    get_item_at: unsafe extern "system" fn(Handle, u32, *mut Handle) -> Hresult,
}

/// `IShellItem`.
#[repr(C)]
struct Item {
    unknown: Unknown,
    _others: [Unused; 2],
    get_display_name: unsafe extern "system" fn(Handle, u32, *mut *mut u16) -> Hresult,
}

/// Every dialog has a thread of its own, as showing one takes until someone
/// answers it.
#[derive(Default)]
pub struct Dialogs {
    shared: Arc<Shared>,
    threads: RefCell<Vec<JoinHandle<()>>>,
}

#[derive(Default)]
struct Shared {
    /// Held by the dialog that shows. The others wait for it.
    turn: Mutex<()>,
    is_closing: AtomicBool,
}

impl Dialogs {
    pub fn ask(&self, window: Handle, options: &PathOptions, asked: Asked) {
        let shared = self.shared.clone();
        let options = options.clone();
        let window = window as usize;
        let mut threads = self.threads.borrow_mut();
        threads.retain(|thread| !thread.is_finished());
        threads.push(std::thread::spawn(move || {
            let turn = shared.turn.lock().unwrap_or_else(PoisonError::into_inner);
            let answer = if shared.is_closing.load(Ordering::Acquire) {
                Ok(None)
            } else {
                ask(window as Handle, &options)
            };
            drop(turn);
            asked(answer.map_err(Into::into));
        }));
    }

    /// Closes what is open. The window has to stay until then.
    pub fn close(&self) {
        self.shared.is_closing.store(true, Ordering::Release);
        for thread in self.threads.take() {
            // The dialog sends messages to the window, so waiting without
            // handing these out would take forever. It may also be just about to
            // open. 5 s is for one that doesn't want to close.
            for _ in 0..50 {
                if thread.is_finished() {
                    break;
                }
                let handle = thread.as_raw_handle();
                // SAFETY: `thread` keeps the handle, and `close_dialog` takes
                // any window.
                unsafe { sys::EnumThreadWindows(sys::GetThreadId(handle), close_dialog, 0) };
                super::pump();
                super::wait_for_message(Some(handle), 100);
            }
        }
    }
}

unsafe extern "system" fn close_dialog(window: Handle, _: isize) -> Bool {
    /// What Windows calls the class of dialogs.
    const DIALOG: u32 = 32770;
    // SAFETY: these take any window.
    unsafe {
        if sys::GetClassLongW(window, sys::GCW_ATOM) == DIALOG {
            sys::PostMessageW(window, sys::WM_CLOSE, 0, 0);
        }
    }
    1
}

fn ask(window: Handle, options: &PathOptions) -> io::Result<Option<Vec<PathBuf>>> {
    const CANCELLED: Hresult = 0x8007_04C7_u32.cast_signed();
    let _com = Com::start()?;
    let dialog = dialog(options)?;
    // SAFETY: `dialog` is alive, and so is `window` until `Dialogs::close`.
    let result = unsafe { (dialog.show)(dialog.this(), window) };
    if result == CANCELLED {
        return Ok(None);
    }
    sys::check(result)?;
    // SAFETY: `dialog` is alive and gives the interface that is expected.
    let items = unsafe { ComPtr::<Items>::made(|to| (dialog.get_results)(dialog.this(), to))? };
    let mut count = 0;
    // SAFETY: `items` is alive.
    sys::check(unsafe { (items.get_count)(items.this(), &mut count) })?;
    let paths = (0..count).map(|index| path(&items, index));
    paths.collect::<io::Result<_>>().map(Some)
}

/// The dialog, before anyone sees it.
fn dialog(options: &PathOptions) -> io::Result<ComPtr<Dialog>> {
    const IN_THIS_PROCESS: u32 = 1;
    // SAFETY: the interface is the one of the methods.
    let dialog = unsafe {
        ComPtr::<Dialog>::made(|to| {
            sys::CoCreateInstance(
                &FILE_OPEN_DIALOG,
                ptr::null_mut(),
                IN_THIS_PROCESS,
                &IID_FILE_OPEN_DIALOG,
                to,
            )
        })?
    };
    // SAFETY: `dialog` is alive.
    sys::check(unsafe { (dialog.set_options)(dialog.this(), flags(options)) })?;
    if let Some(prompt) = &options.prompt {
        let prompt = sys::wide(prompt);
        // SAFETY: `dialog` is alive, and copies the text, which ends with a zero.
        sys::check(unsafe { (dialog.set_ok_button_label)(dialog.this(), prompt.as_ptr()) })?;
    }
    Ok(dialog)
}

fn flags(options: &PathOptions) -> u32 {
    const PICK_FOLDERS: u32 = 0x20;
    /// Nothing like a phone or a library, which have no path.
    const FORCE_FILE_SYSTEM: u32 = 0x40;
    const ALLOW_MULTIPLE: u32 = 0x200;
    const HAS_TO_EXIST: u32 = 0x1000;
    let mut flags = FORCE_FILE_SYSTEM | HAS_TO_EXIST;
    if options.directories {
        flags |= PICK_FOLDERS;
    }
    if options.multiple {
        flags |= ALLOW_MULTIPLE;
    }
    flags
}

fn path(items: &ComPtr<Items>, index: u32) -> io::Result<PathBuf> {
    const FILE_SYSTEM_PATH: u32 = 0x8005_8000;
    let mut name = ptr::null_mut();
    // SAFETY: both are alive and give what is expected. The name ends with a
    // zero, and is ours to free.
    unsafe {
        let item = ComPtr::<Item>::made(|to| (items.get_item_at)(items.this(), index, to))?;
        sys::check((item.get_display_name)(
            item.this(),
            FILE_SYSTEM_PATH,
            &mut name,
        ))?;
        let length = (0..).take_while(|at| *name.add(*at) != 0).count();
        let path = OsString::from_wide(std::slice::from_raw_parts(name, length));
        sys::CoTaskMemFree(name.cast());
        Ok(path.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(directories: bool, multiple: bool) -> PathOptions {
        PathOptions {
            directories,
            multiple,
            prompt: Some("Choose".into()),
        }
    }

    #[test]
    fn asks_for_what_is_wanted() {
        assert_eq!(flags(&options(false, false)), 0x1040);
        assert_eq!(flags(&options(true, false)), 0x1060);
        assert_eq!(flags(&options(false, true)), 0x1240);
    }

    #[test]
    fn windows_makes_the_dialog() {
        let _com = Com::start().unwrap();
        let dialog = dialog(&options(true, true)).unwrap();
        let mut flags = 0;
        // SAFETY: `dialog` is alive.
        sys::check(unsafe { (dialog.get_options)(dialog.this(), &mut flags) }).unwrap();
        assert_eq!(flags & 0x1260, 0x1260);
    }

    #[test]
    fn nobody_waits_for_an_answer_after_closing() {
        let dialogs = Dialogs::default();
        dialogs.shared.is_closing.store(true, Ordering::Release);
        let (sender, receiver) = std::sync::mpsc::channel();
        let asked = Box::new(move |answer| sender.send(answer).unwrap());
        dialogs.ask(ptr::null_mut(), &options(false, false), asked);
        assert_eq!(receiver.recv().unwrap().unwrap(), None);
        dialogs.close();
    }
}
