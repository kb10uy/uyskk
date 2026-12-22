#![cfg(windows)]

mod identity;
mod text_service;
mod thread_bound;

use std::{
    ffi::c_void,
    panic::{self, AssertUnwindSafe},
    ptr,
};

use windows::{
    Win32::{
        Foundation::{CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER, E_UNEXPECTED, S_FALSE},
        System::{
            Com::{IClassFactory, IClassFactory_Impl},
            Diagnostics::Debug::OutputDebugStringW,
        },
    },
    core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, Ref, Result, implement},
};

use crate::text_service::TextService;

fn log(message: &str) {
    unsafe { OutputDebugStringW(&HSTRING::from(format!("uySKK: {message}\n"))) };
}

fn guard<T>(body: impl FnOnce() -> Result<T>) -> Result<T> {
    panic::catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|payload| {
        let message = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
            .unwrap_or("unknown payload");
        log(&format!("panic: {message}"));
        Err(E_UNEXPECTED.into())
    })
}

#[implement(IClassFactory)]
struct ClassFactory;

impl IClassFactory_Impl for ClassFactory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, iid: *const GUID, object: *mut *mut c_void) -> Result<()> {
        guard(|| {
            if iid.is_null() || object.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe { *object = ptr::null_mut() };
            if !outer.is_null() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let service: IUnknown = TextService::new().into();
            unsafe { service.query(iid, object) }.ok()
        })
    }

    fn LockServer(&self, _lock: BOOL) -> Result<()> {
        Ok(())
    }
}

#[unsafe(no_mangle)]
#[allow(non_snake_case)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

#[unsafe(no_mangle)]
#[allow(non_snake_case)]
unsafe extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, object: *mut *mut c_void) -> HRESULT {
    guard(|| {
        if clsid.is_null() || iid.is_null() || object.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *object = ptr::null_mut() };
        if unsafe { *clsid } != identity::CLSID {
            return Err(CLASS_E_CLASSNOTAVAILABLE.into());
        }
        let factory: IClassFactory = ClassFactory.into();
        unsafe { factory.query(iid, object) }.ok()
    })
    .into()
}
