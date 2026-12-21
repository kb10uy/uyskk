const FULLWIDTH: &str = "ァアィイゥウェエォオカキクケコサシスセソタチッツテトナニヌネノハヒフヘホマミムメモャヤュユョヨラリルレロワヲンー。、「」・゛゜";
const HALFWIDTH: &str = "ｧｱｨｲｩｳｪｴｫｵｶｷｸｹｺｻｼｽｾｿﾀﾁｯﾂﾃﾄﾅﾆﾇﾈﾉﾊﾋﾌﾍﾎﾏﾐﾑﾒﾓｬﾔｭﾕｮﾖﾗﾘﾙﾚﾛﾜｦﾝｰ｡､｢｣･ﾞﾟ";
const VOICED: &str = "ガギグゲゴザジズゼゾダヂヅデドバビブベボヴ";
const VOICED_BASE: &str = "ｶｷｸｹｺｻｼｽｾｿﾀﾁﾂﾃﾄﾊﾋﾌﾍﾎｳ";
const SEMI_VOICED: &str = "パピプペポ";
const SEMI_VOICED_BASE: &str = "ﾊﾋﾌﾍﾎ";

pub fn to_katakana(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            'ぁ'..='ゖ' | 'ゝ' | 'ゞ' => char::from_u32(ch as u32 + 0x60).unwrap_or(ch),
            _ => ch,
        })
        .collect()
}

pub fn to_halfwidth_katakana(text: &str) -> String {
    let mut result = String::new();
    for ch in to_katakana(text).chars() {
        if let Some(half) = translate(FULLWIDTH, HALFWIDTH, ch) {
            result.push(half);
        } else if let Some(base) = translate(VOICED, VOICED_BASE, ch) {
            result.push(base);
            result.push('ﾞ');
        } else if let Some(base) = translate(SEMI_VOICED, SEMI_VOICED_BASE, ch) {
            result.push(base);
            result.push('ﾟ');
        } else {
            result.push(ch);
        }
    }
    result
}

pub fn to_fullwidth_ascii(ch: char) -> char {
    match ch {
        ' ' => '\u{3000}',
        '!'..='~' => char::from_u32(ch as u32 + 0xFEE0).unwrap_or(ch),
        _ => ch,
    }
}

fn translate(from: &str, to: &str, ch: char) -> Option<char> {
    let index = from.chars().position(|candidate| candidate == ch)?;
    to.chars().nth(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_aligned() {
        assert_eq!(FULLWIDTH.chars().count(), HALFWIDTH.chars().count());
        assert_eq!(VOICED.chars().count(), VOICED_BASE.chars().count());
        assert_eq!(SEMI_VOICED.chars().count(), SEMI_VOICED_BASE.chars().count());
    }

    #[test]
    fn converts_hiragana_to_katakana() {
        assert_eq!(
            to_katakana("きょうはゔぁいおりん、ぁゖゞ"),
            "キョウハヴァイオリン、ァヶヾ"
        );
        assert_eq!(to_katakana("カナ漢字abc→"), "カナ漢字abc→");
    }

    #[test]
    fn converts_to_halfwidth_katakana() {
        assert_eq!(to_halfwidth_katakana("がっこうのぱーてぃー。"), "ｶﾞｯｺｳﾉﾊﾟｰﾃｨｰ｡");
        assert_eq!(to_halfwidth_katakana("「ゔ」、ヲン・"), "｢ｳﾞ｣､ｦﾝ･");
        assert_eq!(to_halfwidth_katakana("漢字a→"), "漢字a→");
    }

    #[test]
    fn converts_ascii_to_fullwidth() {
        assert_eq!(to_fullwidth_ascii('a'), 'ａ');
        assert_eq!(to_fullwidth_ascii('~'), '～');
        assert_eq!(to_fullwidth_ascii('!'), '！');
        assert_eq!(to_fullwidth_ascii(' '), '　');
        assert_eq!(to_fullwidth_ascii('あ'), 'あ');
    }
}
