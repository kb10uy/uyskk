use std::ptr;

use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, HMODULE},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            LibraryLoader::GetModuleFileNameW,
            Registry::{HKEY_LOCAL_MACHINE, REG_SZ, RegDeleteTreeW, RegSetKeyValueW},
        },
        UI::{
            Input::KeyboardAndMouse::HKL,
            TextServices::{
                CLSID_TF_CategoryMgr, CLSID_TF_InputProcessorProfiles, GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
                GUID_TFCAT_TIP_KEYBOARD, GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT, GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT,
                GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT, GUID_TFCAT_TIPCAP_UIELEMENTENABLED, ITfCategoryMgr,
                ITfInputProcessorProfileMgr,
            },
        },
    },
    core::{Error, GUID, HSTRING, PCWSTR, Result, h, w},
};

use crate::identity::{CLSID, DESCRIPTION, PROFILE};

const JAPANESE: u16 = 0x0411;
const MAX_PATH_UNITS: usize = 32768;
const CATEGORIES: [GUID; 6] = [
    GUID_TFCAT_TIP_KEYBOARD,
    GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER,
    GUID_TFCAT_TIPCAP_IMMERSIVESUPPORT,
    GUID_TFCAT_TIPCAP_INPUTMODECOMPARTMENT,
    GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT,
    GUID_TFCAT_TIPCAP_UIELEMENTENABLED,
];

fn class_key() -> String {
    format!(r"SOFTWARE\Classes\CLSID\{{{CLSID:?}}}")
}

fn module_path(module: HMODULE) -> Result<HSTRING> {
    let mut buffer = vec![0; MAX_PATH_UNITS];
    let length = unsafe { GetModuleFileNameW(Some(module), &mut buffer) } as usize;
    if length == 0 || length == buffer.len() {
        return Err(Error::from_thread());
    }
    Ok(HSTRING::from_wide(&buffer[..length]))
}

fn set_string(key: &str, name: PCWSTR, value: &HSTRING) -> Result<()> {
    let size = (value.len() + 1) * size_of::<u16>();
    unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(key),
            name,
            REG_SZ.0,
            Some(value.as_ptr().cast()),
            size as u32,
        )
    }
    .ok()
}

pub fn register(module: HMODULE) -> Result<()> {
    let description = HSTRING::from(DESCRIPTION);
    let class = class_key();
    let server = format!(r"{class}\InprocServer32");
    let path = module_path(module)?;
    set_string(&class, PCWSTR::null(), &description)?;
    set_string(&server, PCWSTR::null(), &path)?;
    set_string(&server, w!("ThreadingModel"), h!("Apartment"))?;

    unsafe {
        let profiles: ITfInputProcessorProfileMgr =
            CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)?;
        profiles.RegisterProfile(
            &CLSID,
            JAPANESE,
            &PROFILE,
            &description,
            &path,
            0,
            HKL(ptr::null_mut()),
            0,
            true,
            0,
        )?;
        let categories: ITfCategoryMgr = CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)?;
        for category in &CATEGORIES {
            categories.RegisterCategory(&CLSID, category, &CLSID)?;
        }
    }
    Ok(())
}

fn unregister_profile() -> Result<()> {
    unsafe {
        let profiles: ITfInputProcessorProfileMgr =
            CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)?;
        profiles.UnregisterProfile(&CLSID, JAPANESE, &PROFILE, 0)
    }
}

fn unregister_categories() -> Result<()> {
    unsafe {
        let categories: ITfCategoryMgr = CoCreateInstance(&CLSID_TF_CategoryMgr, None, CLSCTX_INPROC_SERVER)?;
        for category in &CATEGORIES {
            categories.UnregisterCategory(&CLSID, category, &CLSID)?;
        }
    }
    Ok(())
}

fn unregister_class() -> Result<()> {
    match unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(class_key())) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        error => error.ok(),
    }
}

pub fn unregister() -> Result<()> {
    let profile = unregister_profile();
    let categories = unregister_categories();
    profile.and(categories).and(unregister_class())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_key_uses_the_registry_form_of_the_clsid() {
        let key = class_key();
        let id = key.strip_prefix(r"SOFTWARE\Classes\CLSID\").unwrap();
        assert_eq!(id.len(), 38);
        assert!(id.starts_with('{') && id.ends_with('}'));
        assert_eq!(GUID::try_from(&id[1..37]).unwrap(), CLSID);
    }
}
