use std::{
    fs::File,
    io::{self, ErrorKind, Read, Write},
    mem,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY,
            ERROR_PIPE_CONNECTED, GetLastError, HANDLE, HLOCAL, LocalFree, WAIT_TIMEOUT, WIN32_ERROR,
        },
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
                SDDL_REVISION_1, SE_KERNEL_OBJECT,
            },
            EqualSid, GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
            TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_SHARE_NONE,
            FILE_WRITE_DATA, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION,
            SECURITY_SQOS_PRESENT, WriteFile,
        },
        System::{
            IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED},
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
                PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, WaitNamedPipeW,
            },
            Threading::{CreateEventW, GetCurrentProcess, OpenProcessToken},
        },
    },
    core::{HSTRING, PWSTR},
};

use crate::{Request, Response, VERSION, read_frame, write_frame};

const BUFFER_SIZE: u32 = 64 * 1024;
const CLIENT_DATA_ACCESS: &str = "0x12019b";

fn owned(handle: HANDLE) -> OwnedHandle {
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn code(error: WIN32_ERROR) -> windows::core::HRESULT {
    error.to_hresult()
}

struct User {
    token_user: Vec<usize>,
}

impl User {
    fn current() -> io::Result<Self> {
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
            let token = owned(token);
            let mut length = 0;
            let _ = GetTokenInformation(raw(&token), TokenUser, None, 0, &mut length);
            let mut token_user = vec![0usize; (length as usize).div_ceil(size_of::<usize>())];
            let buffer = token_user.as_mut_ptr().cast();
            GetTokenInformation(raw(&token), TokenUser, Some(buffer), length, &mut length)?;
            Ok(Self { token_user })
        }
    }

    fn sid(&self) -> PSID {
        unsafe { (*self.token_user.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }

    fn sid_text(&self) -> io::Result<String> {
        unsafe {
            let mut text = PWSTR::null();
            ConvertSidToStringSidW(self.sid(), &mut text)?;
            let converted = text.to_string();
            LocalFree(Some(HLOCAL(text.0.cast())));
            converted.map_err(|error| io::Error::new(ErrorKind::InvalidData, error))
        }
    }
}

pub fn default_name() -> io::Result<String> {
    let product = if cfg!(debug_assertions) { "uyskk-dev" } else { "uyskk" };
    Ok(format!(r"\\.\pipe\{product}-{}", User::current()?.sid_text()?))
}

struct Descriptor(PSECURITY_DESCRIPTOR);

fn pipe_security(user: &User) -> io::Result<HSTRING> {
    let sid = user.sid_text()?;
    let text = format!("O:{sid}D:(A;;GA;;;{sid})(A;;{CLIENT_DATA_ACCESS};;;AC)S:(ML;;NW;;;LW)");
    Ok(HSTRING::from(text))
}

impl Descriptor {
    fn parse(text: &HSTRING) -> io::Result<Self> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(text, SDDL_REVISION_1, &mut descriptor, None)?;
        }
        Ok(Self(descriptor))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

pub struct Listener {
    name: HSTRING,
    security: HSTRING,
    pending: OwnedHandle,
}

impl Listener {
    pub fn bind(name: &str) -> io::Result<Self> {
        let name = HSTRING::from(name);
        let security = pipe_security(&User::current()?)?;
        let pending = Self::instance(&name, &security, true)?;
        Ok(Self {
            name,
            security,
            pending,
        })
    }

    fn instance(name: &HSTRING, security: &HSTRING, first: bool) -> io::Result<OwnedHandle> {
        let descriptor = Descriptor::parse(security)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0.0,
            bInheritHandle: false.into(),
        };
        let mut open_mode = PIPE_ACCESS_DUPLEX;
        if first {
            open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let handle = unsafe {
            CreateNamedPipeW(
                name,
                open_mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                BUFFER_SIZE,
                BUFFER_SIZE,
                0,
                Some(&attributes),
            )
        };
        if handle.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        Ok(owned(handle))
    }

    pub fn accept(&mut self) -> io::Result<File> {
        loop {
            match unsafe { ConnectNamedPipe(raw(&self.pending), None) } {
                Ok(()) => break,
                Err(error) if error.code() == code(ERROR_PIPE_CONNECTED) => break,
                Err(error) if error.code() == code(ERROR_NO_DATA) => unsafe {
                    DisconnectNamedPipe(raw(&self.pending))?;
                },
                Err(error) => return Err(error.into()),
            }
        }
        let next = Self::instance(&self.name, &self.security, false)?;
        Ok(File::from(mem::replace(&mut self.pending, next)))
    }
}

pub fn exists(name: &str) -> bool {
    unsafe { WaitNamedPipeW(&HSTRING::from(name), 1).as_bool() || GetLastError() != ERROR_FILE_NOT_FOUND }
}

pub struct Client {
    pipe: OwnedHandle,
    event: OwnedHandle,
    deadline: Instant,
}

impl Client {
    pub fn connect(name: &str, timeout: Duration) -> io::Result<Self> {
        let deadline = Instant::now() + timeout;
        let name = HSTRING::from(name);
        let pipe = loop {
            let opened = unsafe {
                CreateFileW(
                    &name,
                    (FILE_GENERIC_READ | FILE_WRITE_DATA).0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    None,
                )
            };
            match opened {
                Ok(pipe) => break owned(pipe),
                Err(error) if error.code() == code(ERROR_PIPE_BUSY) => {
                    let wait = remaining(deadline);
                    if wait == 0 || !unsafe { WaitNamedPipeW(&name, wait) }.as_bool() {
                        return Err(ErrorKind::TimedOut.into());
                    }
                }
                Err(error) => return Err(error.into()),
            }
        };
        verify_owner(&pipe)?;
        let event = owned(unsafe { CreateEventW(None, true, false, None) }?);
        let mut client = Self { pipe, event, deadline };
        match client.exchange(&Request::Hello { version: VERSION })? {
            Response::Hello { version: VERSION } => Ok(client),
            Response::Hello { version } => Err(io::Error::new(
                ErrorKind::Unsupported,
                format!("the server speaks protocol version {version}, not {VERSION}"),
            )),
            Response::Error(message) => Err(io::Error::other(message)),
            Response::Candidates(_) | Response::Done | Response::Settings(_) | Response::Readings(_) => {
                Err(io::Error::new(ErrorKind::InvalidData, "unexpected response"))
            }
        }
    }

    pub fn request(&mut self, request: &Request, timeout: Duration) -> io::Result<Response> {
        self.deadline = Instant::now() + timeout;
        self.exchange(request)
    }

    fn exchange(&mut self, request: &Request) -> io::Result<Response> {
        write_frame(self, &request.encode())?;
        Response::decode(&read_frame(self)?)
    }

    fn transfer(&self, start: impl FnOnce(*mut OVERLAPPED) -> windows::core::Result<()>) -> io::Result<usize> {
        let mut overlapped = OVERLAPPED {
            hEvent: raw(&self.event),
            ..Default::default()
        };
        match start(&mut overlapped) {
            Ok(()) => {}
            Err(error) if error.code() == code(ERROR_IO_PENDING) => {}
            Err(error) => return Err(error.into()),
        }
        let pipe = raw(&self.pipe);
        let mut transferred = 0;
        let finished =
            unsafe { GetOverlappedResultEx(pipe, &overlapped, &mut transferred, remaining(self.deadline), false) };
        match finished {
            Ok(()) => Ok(transferred as usize),
            Err(error) if [code(WIN32_ERROR(WAIT_TIMEOUT.0)), code(ERROR_IO_INCOMPLETE)].contains(&error.code()) => {
                unsafe {
                    let _ = CancelIoEx(pipe, Some(&overlapped));
                    let _ = GetOverlappedResult(pipe, &overlapped, &mut transferred, true);
                }
                Err(ErrorKind::TimedOut.into())
            }
            Err(error) => Err(error.into()),
        }
    }
}

impl Read for Client {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let pipe = raw(&self.pipe);
        self.transfer(|overlapped| unsafe { ReadFile(pipe, Some(buffer), None, Some(overlapped)) })
    }
}

impl Write for Client {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let pipe = raw(&self.pipe);
        self.transfer(|overlapped| unsafe { WriteFile(pipe, Some(buffer), None, Some(overlapped)) })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn remaining(deadline: Instant) -> u32 {
    let left = deadline.saturating_duration_since(Instant::now());
    left.as_millis().try_into().unwrap_or(u32::MAX)
}

fn verify_owner(pipe: &OwnedHandle) -> io::Result<()> {
    let user = User::current()?;
    let mut owner = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    unsafe {
        GetSecurityInfo(
            raw(pipe),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            Some(&mut descriptor),
        )
        .ok()?;
        let same = !owner.is_invalid() && EqualSid(owner, user.sid()).is_ok();
        LocalFree(Some(HLOCAL(descriptor.0)));
        if same {
            Ok(())
        } else {
            Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "the pipe belongs to another user",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        process,
        sync::atomic::{AtomicU32, Ordering},
        thread,
    };

    use uyskk_core::Candidate;

    use super::*;
    use crate::Lookup;

    const TIMEOUT: Duration = Duration::from_secs(5);

    fn unique_name() -> String {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        format!(r"\\.\pipe\uyskk-test-{}-{number}", process::id())
    }

    fn lookup(stem: &str) -> Request {
        Request::Lookup(Lookup {
            stem: stem.to_owned(),
            okuri: None,
        })
    }

    fn greet(stream: &mut File, version: u32) {
        let hello = Request::decode(&read_frame(stream).unwrap()).unwrap();
        assert_eq!(hello, Request::Hello { version: VERSION });
        write_frame(stream, &Response::Hello { version }.encode(VERSION)).unwrap();
    }

    fn echo(stream: &mut File) {
        while let Ok(body) = read_frame(stream) {
            let Request::Lookup(lookup) = Request::decode(&body).unwrap() else {
                panic!("expected a lookup");
            };
            let response = Response::Candidates(vec![Candidate::new(lookup.stem)]);
            write_frame(stream, &response.encode(VERSION)).unwrap();
        }
    }

    #[test]
    fn the_default_name_carries_the_user() {
        let name = default_name().unwrap();
        assert!(name.starts_with(r"\\.\pipe\uyskk"), "{name}");
        assert!(name.contains("-S-1-"), "{name}");
    }

    #[test]
    fn clients_exchange_messages_with_a_listener() {
        let name = unique_name();
        let mut listener = Listener::bind(&name).unwrap();
        let server = thread::spawn(move || {
            for _ in 0..2 {
                let mut stream = listener.accept().unwrap();
                greet(&mut stream, VERSION);
                echo(&mut stream);
            }
        });
        for word in ["かんじ", "へんかん"] {
            let mut client = Client::connect(&name, TIMEOUT).unwrap();
            for _ in 0..2 {
                let response = client.request(&lookup(word), TIMEOUT).unwrap();
                assert_eq!(response, Response::Candidates(vec![Candidate::new(word)]));
            }
        }
        server.join().unwrap();
    }

    #[test]
    fn large_responses_arrive_whole() {
        let name = unique_name();
        let mut listener = Listener::bind(&name).unwrap();
        let word = "語".repeat(100_000);
        let expected = word.clone();
        let server = thread::spawn(move || {
            let mut stream = listener.accept().unwrap();
            greet(&mut stream, VERSION);
            echo(&mut stream);
        });
        let mut client = Client::connect(&name, TIMEOUT).unwrap();
        let response = client.request(&lookup(&word), TIMEOUT).unwrap();
        assert_eq!(response, Response::Candidates(vec![Candidate::new(expected)]));
        drop(client);
        server.join().unwrap();
    }

    #[test]
    fn a_name_has_one_listener() {
        let name = unique_name();
        let _listener = Listener::bind(&name).unwrap();
        let error = Listener::bind(&name).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    }

    #[test]
    fn a_name_exists_while_it_has_a_listener() {
        let name = unique_name();
        assert!(!exists(&name));
        let listener = Listener::bind(&name).unwrap();
        assert!(exists(&name));
        drop(listener);
        assert!(!exists(&name));
    }

    #[test]
    fn connecting_without_a_server_fails_at_once() {
        let started = Instant::now();
        let error = Client::connect(&unique_name(), TIMEOUT).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::NotFound);
        assert!(started.elapsed() < TIMEOUT / 2);
    }

    #[test]
    fn a_silent_server_times_out() {
        let name = unique_name();
        let mut listener = Listener::bind(&name).unwrap();
        let server = thread::spawn(move || {
            let mut stream = listener.accept().unwrap();
            let mut rest = Vec::new();
            let _ = stream.read_to_end(&mut rest);
        });
        let started = Instant::now();
        let error = Client::connect(&name, Duration::from_millis(100)).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::TimedOut);
        assert!(started.elapsed() < TIMEOUT / 2);
        server.join().unwrap();
    }

    #[test]
    fn a_late_answer_times_out() {
        let name = unique_name();
        let mut listener = Listener::bind(&name).unwrap();
        let server = thread::spawn(move || {
            let mut stream = listener.accept().unwrap();
            greet(&mut stream, VERSION);
            let _ = read_frame(&mut stream);
            thread::sleep(Duration::from_millis(300));
            let _ = write_frame(&mut stream, &Response::Candidates(Vec::new()).encode(VERSION));
            echo(&mut stream);
        });
        let mut client = Client::connect(&name, TIMEOUT).unwrap();
        let error = client
            .request(&lookup("おそい"), Duration::from_millis(50))
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TimedOut);
        drop(client);
        server.join().unwrap();
    }

    #[test]
    fn another_protocol_version_is_refused() {
        let name = unique_name();
        let mut listener = Listener::bind(&name).unwrap();
        let server = thread::spawn(move || {
            let mut stream = listener.accept().unwrap();
            greet(&mut stream, VERSION + 1);
        });
        let error = Client::connect(&name, TIMEOUT).err().unwrap();
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        server.join().unwrap();
    }
}
