#![cfg(target_os = "linux")]

mod key;
mod mode;
mod session;
#[cfg(test)]
mod tests;

use std::{
    cell::RefCell,
    ffi::c_void,
    panic::{self, AssertUnwindSafe},
    ptr,
    rc::Rc,
    slice,
    sync::Arc,
    time::Duration,
};

use uyskk_core::{Choice, Config, InputMode};
use uyskk_shelf::{Directories, Shelf};

use mode::MODES;
use session::Session;

const SAVE_DELAY: Duration = Duration::from_secs(2);

struct View {
    config: Arc<Config>,
    annotations: bool,
    initial_mode: InputMode,
}

impl View {
    fn new(shelf: &Shelf) -> Result<Self, String> {
        let settings = shelf.settings();
        Ok(Self {
            config: Arc::new(settings.config().map_err(|error| error.to_string())?),
            annotations: settings.candidate_annotations,
            initial_mode: settings.initial_mode.unwrap_or(InputMode::Hiragana),
        })
    }
}

/// The dictionaries and the configuration that every session shares.
#[derive(Clone)]
pub struct OpenShelf {
    shelf: Arc<Shelf>,
    view: Rc<RefCell<View>>,
}

impl OpenShelf {
    fn reload(&self) -> Result<(), String> {
        self.shelf.reload()?;
        self.shelf.settle();
        *self.view.borrow_mut() = View::new(&self.shelf)?;
        Ok(())
    }
}

#[repr(C)]
pub struct Text {
    data: *const u8,
    length: usize,
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self {
            data: text.as_ptr(),
            length: text.len(),
        }
    }
}

#[repr(C)]
pub struct PageView {
    count: usize,
    selected: usize,
    has_previous: bool,
    has_next: bool,
    position: Text,
}

#[repr(C)]
pub struct RowView {
    label: Text,
    text: Text,
    annotation: Text,
}

// Fcitx keeps standard error in the journal of the session.
fn report(message: String) {
    eprintln!("uySKK: {message}");
}

// A panic that reached C++ would abort Fcitx.
fn guard<T>(fallback: T, body: impl FnOnce() -> T) -> T {
    panic::catch_unwind(AssertUnwindSafe(body)).unwrap_or(fallback)
}

// A session that panicked may be left halfway through a transition.
fn guard_session(session: &mut Session, body: impl FnOnce(&mut Session) -> bool) -> bool {
    guard(None, || Some(body(session))).unwrap_or_else(|| {
        session.reset();
        false
    })
}

fn open() -> Result<OpenShelf, String> {
    let directories = Directories::find().map_err(|error| error.to_string())?;
    let shelf = Shelf::open(directories, SAVE_DELAY, report);
    let view = View::new(&shelf)?;
    Ok(OpenShelf {
        shelf: Arc::new(shelf),
        view: Rc::new(RefCell::new(view)),
    })
}

unsafe extern "C" {
    fn uyskk_addon_factory() -> *mut c_void;
}

#[unsafe(no_mangle)]
pub extern "C" fn fcitx_addon_factory_instance() -> *mut c_void {
    unsafe { uyskk_addon_factory() }
}

#[unsafe(no_mangle)]
pub extern "C" fn uyskk_shelf_open() -> *mut OpenShelf {
    guard(ptr::null_mut(), || match open() {
        Ok(shelf) => Box::into_raw(Box::new(shelf)),
        Err(error) => {
            report(error);
            ptr::null_mut()
        }
    })
}

/// # Safety
///
/// `shelf` comes from `uyskk_shelf_open` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_shelf_save(shelf: *const OpenShelf) {
    let shelf = unsafe { &*shelf };
    guard((), || shelf.shelf.save());
}

/// # Safety
///
/// `shelf` comes from `uyskk_shelf_open` and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_shelf_free(shelf: *mut OpenShelf) {
    let shelf = unsafe { Box::from_raw(shelf) };
    guard((), || drop(shelf));
}

/// # Safety
///
/// `shelf` comes from `uyskk_shelf_open` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_new(shelf: *const OpenShelf) -> *mut Session {
    let shelf = unsafe { &*shelf };
    let mode = shelf.view.borrow().initial_mode;
    let session = Session::new(shelf.clone(), mode);
    Box::into_raw(Box::new(session))
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_free(session: *mut Session) {
    let session = unsafe { Box::from_raw(session) };
    guard((), || drop(session));
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_key(session: *mut Session, sym: u32, unicode: u32, states: u32) -> bool {
    let session = unsafe { &mut *session };
    guard_session(session, |session| {
        if let Some(mode) = key::mode_switch(sym, states, session.mode()) {
            session.switch_mode(mode);
            return true;
        }
        key::translate(sym, unicode, states).is_some_and(|key| session.process_key(&key))
    })
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_pastes(session: *mut Session, sym: u32, unicode: u32, states: u32) -> bool {
    guard_session(unsafe { &mut *session }, |session| {
        key::translate(sym, unicode, states).is_some_and(|key| session.pastes(&key))
    })
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed, and `data` points to `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_paste(session: *mut Session, data: *const u8, length: usize) -> bool {
    let text = String::from_utf8_lossy(unsafe { slice::from_raw_parts(data, length) });
    guard_session(unsafe { &mut *session }, |session| session.paste(&text))
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_select(session: *mut Session, row: usize) -> bool {
    guard_session(unsafe { &mut *session }, |session| session.select(row))
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_turn_page(session: *mut Session, forward: bool) -> bool {
    let choice = if forward {
        Choice::NextPage
    } else {
        Choice::PreviousPage
    };
    guard_session(unsafe { &mut *session }, |session| session.choose(choice))
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_reset(session: *mut Session) {
    let session = unsafe { &mut *session };
    guard((), || session.reset());
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_committed(session: *const Session) -> Text {
    unsafe { &*session }.committed().into()
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_preedit(session: *const Session) -> Text {
    unsafe { &*session }.preedit().into()
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_cursor(session: *const Session) -> usize {
    unsafe { &*session }.cursor()
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_page(session: *const Session) -> PageView {
    match unsafe { &*session }.page() {
        Some(page) => PageView {
            count: page.rows.len(),
            selected: page.selected,
            has_previous: page.has_previous,
            has_next: page.has_next,
            position: page.position.as_str().into(),
        },
        None => PageView {
            count: 0,
            selected: 0,
            has_previous: false,
            has_next: false,
            position: "".into(),
        },
    }
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed, and its page has the row.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_row(session: *const Session, row: usize) -> RowView {
    let row = unsafe { &*session }.page().and_then(|page| page.rows.get(row));
    let text = |text: fn(&session::Row) -> &String| row.map_or("", |row| text(row).as_str()).into();
    RowView {
        label: text(|row| &row.label),
        text: text(|row| &row.text),
        annotation: text(|row| &row.annotation),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn uyskk_mode_count() -> usize {
    MODES.len()
}

#[unsafe(no_mangle)]
pub extern "C" fn uyskk_mode_glyph(mode: usize) -> Text {
    MODES.get(mode).map_or("", |&mode| mode::glyph(mode)).into()
}

#[unsafe(no_mangle)]
pub extern "C" fn uyskk_mode_name(mode: usize) -> Text {
    MODES.get(mode).map_or("", |&mode| mode::name(mode)).into()
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_mode(session: *const Session) -> usize {
    let current = unsafe { &*session }.mode();
    MODES.iter().position(|&mode| mode == current).unwrap_or_default()
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_set_mode(session: *mut Session, mode: usize) {
    let session = unsafe { &mut *session };
    if let Some(&mode) = MODES.get(mode) {
        guard((), || session.set_mode(mode));
    }
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_set_learning(session: *mut Session, learning: bool) {
    unsafe { &mut *session }.set_learning(learning);
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_reload(session: *mut Session) {
    let session = unsafe { &mut *session };
    guard((), || session.reload());
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_update(session: *mut Session) {
    let session = unsafe { &mut *session };
    guard((), || session.update());
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_notice(session: *const Session) -> Text {
    unsafe { &*session }.notice().into()
}

/// # Safety
///
/// `session` comes from `uyskk_session_new` and has not been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn uyskk_session_dismiss_notice(session: *mut Session) {
    unsafe { &mut *session }.dismiss_notice();
}
