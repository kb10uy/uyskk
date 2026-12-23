use std::{ptr, slice};

use windows::{
    Win32::{
        System::Com::CoTaskMemFree,
        UI::TextServices::{
            GUID_PROP_INPUTSCOPE, IS_ALPHANUMERIC_PIN, IS_ALPHANUMERIC_PIN_SET, IS_NUMERIC_PASSWORD, IS_NUMERIC_PIN,
            IS_PASSWORD, IS_PRIVATE, ITfContext, ITfInputScope, ITfRange, InputScope,
        },
    },
    core::{IUnknown, Interface},
};

const SECRET: [InputScope; 5] = [
    IS_PASSWORD,
    IS_NUMERIC_PASSWORD,
    IS_NUMERIC_PIN,
    IS_ALPHANUMERIC_PIN,
    IS_ALPHANUMERIC_PIN_SET,
];

pub fn is_secret(scopes: &[InputScope]) -> bool {
    scopes.iter().any(|scope| SECRET.contains(scope))
}

pub fn is_private(scopes: &[InputScope]) -> bool {
    scopes.contains(&IS_PRIVATE)
}

pub fn scopes(cookie: u32, context: &ITfContext, range: &ITfRange) -> Option<Vec<InputScope>> {
    unsafe {
        let value = context
            .GetAppProperty(&GUID_PROP_INPUTSCOPE)
            .ok()?
            .GetValue(cookie, range)
            .ok()?;
        let scope: ITfInputScope = IUnknown::try_from(&value).ok()?.cast().ok()?;
        let mut items = ptr::null_mut();
        let mut count = 0;
        scope.GetInputScopes(&mut items, &mut count).ok()?;
        if items.is_null() {
            return None;
        }
        let scopes = slice::from_raw_parts(items, count as usize).to_vec();
        CoTaskMemFree(Some(items.cast()));
        Some(scopes)
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::TextServices::{IS_DEFAULT, IS_URL};

    use super::*;

    #[test]
    fn passwords_and_pins_are_secret() {
        assert!(is_secret(&[IS_PASSWORD]));
        assert!(is_secret(&[IS_DEFAULT, IS_NUMERIC_PIN]));
        assert!(!is_secret(&[IS_DEFAULT, IS_URL]));
        assert!(!is_secret(&[]));
        assert!(!is_secret(&[IS_PRIVATE]));
    }

    #[test]
    fn private_input_is_not_secret_but_is_told_apart() {
        assert!(is_private(&[IS_DEFAULT, IS_PRIVATE]));
        assert!(!is_private(&[IS_PASSWORD]));
    }
}
