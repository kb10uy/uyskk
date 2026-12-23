mod jisx0213;

use std::{
    borrow::Cow,
    io::{self, ErrorKind::InvalidData},
};

use encoding_rs::{EUC_JP, Encoding};

use jisx0213::{PLANE1, PLANE2};

const JISX0213_LABELS: [&str; 2] = ["euc-jis-2004", "euc-jisx0213"];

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

fn jisx0213(plane: &[u32; 8836], lead: u8, trail: u8) -> Option<u32> {
    let index = |byte: u8| (0xa1..=0xfe).contains(&byte).then(|| usize::from(byte - 0xa1));
    Some(plane[index(lead)? * 94 + index(trail)?]).filter(|&cell| cell != 0)
}

fn euc_jis_2004(bytes: &[u8]) -> Option<String> {
    let mut text = String::with_capacity(bytes.len());
    let mut bytes = bytes.iter().copied();
    while let Some(byte) = bytes.next() {
        let cell = match byte {
            0x00..=0x7f => u32::from(byte),
            0x8e => match bytes.next()? {
                kana @ 0xa1..=0xdf => 0xfec0 + u32::from(kana),
                _ => return None,
            },
            0x8f => jisx0213(&PLANE2, bytes.next()?, bytes.next()?)?,
            _ => jisx0213(&PLANE1, byte, bytes.next()?)?,
        };
        text.push(char::from_u32(cell & 0x3ffff)?);
        if cell >> 18 != 0 {
            text.push(char::from_u32(cell >> 18)?);
        }
    }
    Some(text)
}

pub fn decode<'a>(bytes: &'a [u8], label: Option<&str>) -> io::Result<Cow<'a, str>> {
    let bom = Encoding::for_bom(bytes);
    let label = label.or_else(|| if bom.is_none() { magic_line(bytes) } else { None });
    if label.is_some_and(|label| JISX0213_LABELS.iter().any(|name| label.eq_ignore_ascii_case(name))) {
        return euc_jis_2004(bytes)
            .map(Cow::Owned)
            .ok_or_else(|| io::Error::new(InvalidData, "invalid EUC-JIS-2004 data"));
    }
    let encoding = if let Some(label) = label {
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
    fn decodes_euc_jis_2004() {
        let bytes = b";; -*- coding: euc-jis-2004 -*-\n\xa4\xab\xa9\xda\xa4\xf7\x8f\xa1\xa1\x8e\xb1";
        let text = ";; -*- coding: euc-jis-2004 -*-\nかä\u{304b}\u{309a}\u{20089}ｱ";
        assert_eq!(decode(bytes, None).unwrap(), text);
        assert_eq!(decode(b"\xa9\xda", Some("EUC-JISX0213")).unwrap(), "ä");
        for invalid in [
            &b"\xa9"[..],
            b"\xa9\xff",
            b"\xad\xf0",
            b"\x8f\xb0\xa1",
            b"\x8e\x20",
            b"\xff\xa1",
        ] {
            assert!(decode(invalid, Some("euc-jis-2004")).is_err(), "{invalid:x?}");
        }
    }

    #[test]
    fn decodes_jis_x_0208_like_euc_jp_except_windows_mappings() {
        let mut differences = Vec::new();
        for lead in (0xa1..=0xa8).chain(0xb0..=0xf4) {
            for trail in 0xa1..=0xfe {
                let bytes = [lead, trail];
                if let Some(euc_jp) = EUC_JP.decode_without_bom_handling_and_without_replacement(&bytes) {
                    let jisx0213 = euc_jis_2004(&bytes).unwrap();
                    if jisx0213 != euc_jp {
                        differences.push((euc_jp.into_owned(), jisx0213));
                    }
                }
            }
        }
        let expected = [
            ("～", "〜"),
            ("∥", "‖"),
            ("－", "−"),
            ("￠", "¢"),
            ("￡", "£"),
            ("￢", "¬"),
        ];
        assert_eq!(
            differences,
            expected.map(|(euc_jp, jisx0213)| (euc_jp.to_owned(), jisx0213.to_owned()))
        );
    }

    #[test]
    fn rejects_unknown_encodings_and_invalid_data() {
        assert!(decode(b";; -*- coding: unknown -*-", None).is_err());
        assert!(decode(&[0xff], None).is_err());
        assert!(decode(&[0xa4, 0xab], Some("utf-8")).is_err());
    }
}
