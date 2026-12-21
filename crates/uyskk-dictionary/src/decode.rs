use std::{
    borrow::Cow,
    io::{self, ErrorKind::InvalidData},
};

use encoding_rs::{EUC_JP, Encoding};

fn magic_line(bytes: &[u8]) -> Option<&str> {
    let first = bytes.split(|&b| b == b'\n').next()?;
    let line = std::str::from_utf8(first).ok()?.strip_prefix(";;")?;
    let (_, rest) = line.split_once("-*-")?;
    let (fields, _) = rest.split_once("-*-")?;
    fields.split(';').find_map(|field| {
        let (key, value) = field.split_once(':')?;
        key.trim().eq_ignore_ascii_case("coding").then(|| value.trim())
    })
}

pub fn decode<'a>(bytes: &'a [u8], label: Option<&str>) -> io::Result<Cow<'a, str>> {
    let bom = Encoding::for_bom(bytes);
    let encoding = if let Some(label) = label.or_else(|| if bom.is_none() { magic_line(bytes) } else { None }) {
        Encoding::for_label(label.as_bytes())
            .ok_or_else(|| io::Error::new(InvalidData, format!("unknown encoding: {label}")))?
    } else if let Some((encoding, _)) = bom {
        encoding
    } else if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok(Cow::Borrowed(text));
    } else {
        EUC_JP
    };
    let bytes = match bom {
        Some((detected, len)) if detected == encoding => &bytes[len..],
        _ => bytes,
    };
    encoding
        .decode_without_bom_handling_and_without_replacement(bytes)
        .ok_or_else(|| io::Error::new(InvalidData, format!("invalid {} data", encoding.name())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use encoding_rs::SHIFT_JIS;

    #[test]
    fn detects_encodings_in_priority_order() {
        let text = ";; -*- mode: fundamental; coding: shift_jis -*-\r\nかな /仮名/";
        let (sjis, _, _) = SHIFT_JIS.encode(text);
        assert_eq!(decode(&sjis, None).unwrap(), text);
        assert_eq!(decode(text.as_bytes(), Some("utf-8")).unwrap(), text);
        assert_eq!(decode(format!("\u{feff}{text}").as_bytes(), None).unwrap(), text);
        let (euc, _, _) = EUC_JP.encode("かな");
        assert_eq!(decode(&euc, None).unwrap(), "かな");
        assert_eq!(decode("かな".as_bytes(), None).unwrap(), "かな");
    }

    #[test]
    fn rejects_unknown_encodings_and_invalid_data() {
        assert!(decode(b";; -*- coding: unknown -*-", None).is_err());
        assert!(decode(&[0xff], None).is_err());
        assert!(decode(&[0xa4, 0xab], Some("utf-8")).is_err());
    }
}
