use std::slice;

use windows::Win32::{
    Foundation::HGLOBAL,
    System::{
        DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        Ole::CF_UNICODETEXT,
    },
};

pub fn text() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let text = read();
        let _ = CloseClipboard();
        text
    }
}

unsafe fn read() -> Option<String> {
    unsafe {
        let memory = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0.into()).ok()?.0);
        let units = GlobalLock(memory).cast::<u16>();
        if units.is_null() {
            return None;
        }
        let text = decode(slice::from_raw_parts(units, GlobalSize(memory) / size_of::<u16>()));
        let _ = GlobalUnlock(memory);
        Some(text)
    }
}

fn decode(units: &[u16]) -> String {
    let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_up_to_the_terminator() {
        let units: Vec<u16> = "漢字\0rest".encode_utf16().collect();
        assert_eq!(decode(&units), "漢字");
        assert_eq!(decode(&units[..1]), "漢");
        assert_eq!(decode(&[]), "");
    }
}
