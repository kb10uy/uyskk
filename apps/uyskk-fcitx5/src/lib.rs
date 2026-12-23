#![cfg(target_os = "linux")]

mod key;
mod session;
#[cfg(test)]
mod tests;

use std::{
    ffi::c_void,
    panic::{self, AssertUnwindSafe},
    ptr,
    sync::Arc,
    time::Duration,
};

use uyskk_core::{Config, InputMode};
use uyskk_shelf::{Directories, Shelf};

use session::Session;

const SAVE_DELAY: Duration = Duration::from_secs(2);

/// The dictionaries and the configuration that every session shares.
pub struct OpenShelf {
    shelf: Arc<Shelf>,
    config: Arc<Config>,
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

// Fcitx keeps standard error in the journal of the session.
fn report(message: String) {
    eprintln!("uySKK: {message}");
}

// A panic that reached C++ would abort Fcitx.
fn guard<T>(fallback: T, body: impl FnOnce() -> T) -> T {
    panic::catch_unwind(AssertUnwindSafe(body)).unwrap_or(fallback)
}

fn open() -> Result<OpenShelf, String> {
    let directories = Directories::find().map_err(|error| error.to_string())?;
    let shelf = Shelf::open(directories, SAVE_DELAY, report);
    let config = shelf.settings().config().map_err(|error| error.to_string())?;
    Ok(OpenShelf {
        shelf: Arc::new(shelf),
        config: Arc::new(config),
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
    let session = Session::new(Arc::clone(&shelf.config), shelf.shelf.clone(), InputMode::Hiragana);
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
    let processed = guard(None, || {
        let consumed = key::translate(sym, unicode, states).is_some_and(|key| session.process_key(&key));
        Some(consumed)
    });
    processed.unwrap_or_else(|| {
        session.reset();
        false
    })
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
