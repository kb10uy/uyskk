use std::{
    ffi::OsString,
    io,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use uyskk_protocol::pipe;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{
            GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
            TokenIntegrityLevel,
        },
        System::{
            LibraryLoader::GetModuleFileNameW,
            SystemServices::SECURITY_MANDATORY_MEDIUM_RID,
            Threading::{
                CREATE_NO_WINDOW, CreateProcessW, GetCurrentProcess, OpenProcessToken, PROCESS_INFORMATION,
                STARTUPINFOW,
            },
        },
    },
    core::HSTRING,
};

use crate::{log, module};

const PROGRAM: &str = "uyskk-server.exe";
const RETRY_INTERVAL: Duration = Duration::from_secs(5);

static LAST_START: Mutex<Option<Instant>> = Mutex::new(None);

pub fn ensure_running() {
    if let Err(error) = start_if_absent() {
        log(&format!("could not start the dictionary server: {error}"));
    }
}

fn start_if_absent() -> io::Result<()> {
    if pipe::exists(&pipe::default_name()?) || !has_medium_integrity()? {
        return Ok(());
    }
    let mut last_start = LAST_START.lock().unwrap_or_else(PoisonError::into_inner);
    if last_start.is_some_and(|at| at.elapsed() < RETRY_INTERVAL) {
        return Ok(());
    }
    *last_start = Some(Instant::now());
    start()
}

fn has_medium_integrity() -> io::Result<bool> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = OwnedHandle::from_raw_handle(token.0);
        let mut label = [0usize; 16];
        let mut length = 0;
        GetTokenInformation(
            HANDLE(token.as_raw_handle()),
            TokenIntegrityLevel,
            Some(label.as_mut_ptr().cast()),
            size_of_val(&label) as u32,
            &mut length,
        )?;
        let sid = (*label.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = *GetSidSubAuthorityCount(sid) - 1;
        Ok(*GetSidSubAuthority(sid, last.into()) == SECURITY_MANDATORY_MEDIUM_RID as u32)
    }
}

fn directory() -> io::Result<PathBuf> {
    let mut path = [0; 1024];
    let length = unsafe { GetModuleFileNameW(Some(module().into()), &mut path) } as usize;
    if length == 0 || length == path.len() {
        return Err(io::Error::last_os_error());
    }
    let mut path = PathBuf::from(OsString::from_wide(&path[..length]));
    path.pop();
    Ok(path)
}

fn start() -> io::Result<()> {
    let directory = directory()?;
    let program = directory.join(PROGRAM);
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            &HSTRING::from(program.as_os_str()),
            None,
            None,
            None,
            false,
            CREATE_NO_WINDOW,
            None,
            &HSTRING::from(directory.as_os_str()),
            &startup,
            &mut process,
        )?;
        let _ = CloseHandle(process.hThread);
        let _ = CloseHandle(process.hProcess);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_integrity_level() {
        has_medium_integrity().unwrap();
    }

    #[test]
    fn finds_the_directory_of_the_module() {
        assert!(directory().unwrap().is_dir());
    }
}
