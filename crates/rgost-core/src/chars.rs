//! Символы, которых не видно в тексте: управляющие, нулевой ширины,
//! переключатели направления письма, «битые».
//!
//! Нужны в двух местах: правила `text::*` находят такие символы в исходнике,
//! а [`visible`] заменяет их в сообщениях диагностик на `<U+XXXX>`, чтобы
//! замечание не ломало терминал и не прятало причину.

use std::borrow::Cow;

/// Чем плох символ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Управляющий C0, DEL или C1, кроме табуляции и переводов строк.
    Control,
    /// Перевод строки не из CommonMark: U+2028, U+2029.
    LineSeparator,
    /// Невидимый символ форматирования: нулевой ширины, мягкий перенос, BOM.
    Invisible,
    /// Переключатель направления письма: может переставить текст на экране.
    Bidi,
    /// Признак испорченного текста: U+FFFD, частная область, несимволы.
    Broken,
}

/// Класс символа; `None` — обычный видимый символ (табуляция и `\n`, `\r`
/// тоже обычные: это часть разметки).
pub fn kind(c: char) -> Option<Kind> {
    Some(match c {
        '\t' | '\n' | '\r' => return None,
        c if c.is_control() => Kind::Control,
        '\u{2028}' | '\u{2029}' => Kind::LineSeparator,
        '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{61c}' => {
            Kind::Bidi
        }
        '\u{ad}'
        | '\u{34f}'
        | '\u{180e}'
        | '\u{200b}'..='\u{200d}'
        | '\u{2060}'..='\u{2064}'
        | '\u{206a}'..='\u{206f}'
        | '\u{feff}'
        | '\u{fff9}'..='\u{fffb}'
        | '\u{e0000}'..='\u{e007f}' => Kind::Invisible,
        '\u{fffd}' | '\u{e000}'..='\u{f8ff}' | '\u{f0000}'.. | '\u{fdd0}'..='\u{fdef}' => {
            Kind::Broken
        }
        c if (c as u32) & 0xfffe == 0xfffe => Kind::Broken,
        _ => return None,
    })
}

/// Название символа для замечания: «пробел нулевой ширины (U+200B)»; у
/// символа без собственного имени — только код: «U+009B».
pub fn describe(c: char) -> String {
    let code = format!("U+{:04X}", c as u32);
    match name(c) {
        Some(name) => format!("{name} ({code})"),
        None => code,
    }
}

fn name(c: char) -> Option<&'static str> {
    Some(match c {
        '\0' => "нулевой символ NUL",
        '\x07' => "звонок BEL",
        '\x08' => "возврат на шаг BS",
        '\x0b' => "вертикальная табуляция",
        '\x0c' => "перевод страницы",
        '\x1b' => "escape-последовательность терминала",
        '\x7f' => "символ удаления DEL",
        '\u{85}' => "перевод строки NEL",
        '\u{2028}' => "разделитель строк",
        '\u{2029}' => "разделитель абзацев",
        '\u{ad}' => "мягкий перенос",
        '\u{200b}' => "пробел нулевой ширины",
        '\u{200c}' => "разъединитель нулевой ширины",
        '\u{200d}' => "соединитель нулевой ширины",
        '\u{2060}' => "невидимый неразрывный символ",
        '\u{feff}' => "метка порядка байтов (BOM)",
        '\u{200e}' => "LRM",
        '\u{200f}' => "RLM",
        '\u{61c}' => "ALM",
        '\u{202a}' => "LRE",
        '\u{202b}' => "RLE",
        '\u{202c}' => "PDF",
        '\u{202d}' => "LRO",
        '\u{202e}' => "RLO",
        '\u{2066}' => "LRI",
        '\u{2067}' => "RLI",
        '\u{2068}' => "FSI",
        '\u{2069}' => "PDI",
        _ => return None,
    })
}

/// Текст для сообщения: скрытые символы (и табуляция, и переводы строк)
/// заменены на `<U+XXXX>`. Обычный текст возвращается без копирования.
pub fn visible(s: &str) -> Cow<'_, str> {
    let hidden = |c: char| kind(c).is_some() || c.is_control();
    if !s.contains(hidden) {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        if hidden(c) {
            out.push_str(&format!("<U+{:04X}>", c as u32));
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies() {
        assert_eq!(kind('а'), None);
        assert_eq!(kind('\t'), None);
        assert_eq!(
            kind('\u{a0}'),
            None,
            "неразрывный пробел — обычная типографика"
        );
        assert_eq!(kind('\0'), Some(Kind::Control));
        assert_eq!(kind('\u{85}'), Some(Kind::Control));
        assert_eq!(kind('\u{2028}'), Some(Kind::LineSeparator));
        assert_eq!(kind('\u{200b}'), Some(Kind::Invisible));
        assert_eq!(kind('\u{202e}'), Some(Kind::Bidi));
        assert_eq!(kind('\u{fffd}'), Some(Kind::Broken));
        assert_eq!(kind('\u{10ffff}'), Some(Kind::Broken));
        assert_eq!(kind('\u{fffe}'), Some(Kind::Broken));
    }

    #[test]
    fn makes_visible() {
        assert!(matches!(visible("обычный текст"), Cow::Borrowed(_)));
        assert_eq!(
            visible("а\u{200b}б\x1b[0m\n"),
            "а<U+200B>б<U+001B>[0m<U+000A>"
        );
        assert_eq!(describe('\u{200b}'), "пробел нулевой ширины (U+200B)");
        assert_eq!(describe('\u{202e}'), "RLO (U+202E)");
        assert_eq!(describe('\u{1f}'), "U+001F");
    }
}
