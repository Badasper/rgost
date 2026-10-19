//! Типографика текста перед выводом (общая для вёрстки и экспорта в Word).

use std::borrow::Cow;

/// Обозначения единиц, которые не отрывают от числа (п. 6.16.6).
const UNITS: &[&str] = &[
    "мм",
    "см",
    "дм",
    "м",
    "км",
    "мкм",
    "нм",
    "г",
    "кг",
    "т",
    "мг",
    "с",
    "мс",
    "мкс",
    "нс",
    "мин",
    "ч",
    "сут",
    "Гц",
    "кГц",
    "МГц",
    "ГГц",
    "В",
    "кВ",
    "мВ",
    "А",
    "мА",
    "кА",
    "Вт",
    "кВт",
    "МВт",
    "Ом",
    "кОм",
    "МОм",
    "Па",
    "кПа",
    "МПа",
    "ГПа",
    "Н",
    "кН",
    "Дж",
    "кДж",
    "л",
    "мл",
    "К",
    "°С",
    "°C",
    "%",
    "‰",
    "бит",
    "байт",
    "Кбайт",
    "Мбайт",
    "Гбайт",
    "Тбайт",
    "шт",
    "руб",
    "коп",
    "об",
    "дБ",
    "лм",
    "лк",
    "кд",
    "моль",
];

/// Неразрывный пробел между числом и единицей величины («5 мм», «15 %»),
/// а также после «№» и «§»: их нельзя переносить на разные строки или
/// страницы (п. 6.16.6).
pub fn bind_units(text: &str) -> Cow<'_, str> {
    let mut out: Option<String> = None;
    let mut prev: Option<char> = None;
    let mut rest = text;
    let mut pos = 0;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        let binds = c == ' '
            && match prev {
                Some('№' | '§') => after.starts_with(|n: char| n.is_ascii_digit()),
                Some(p) if p.is_ascii_digit() => starts_with_unit(after),
                _ => false,
            };
        if binds && out.is_none() {
            // Первая связка — заводим копию и переносим в неё всё до этого места.
            let mut buf = String::with_capacity(text.len() + 8);
            buf.push_str(&text[..pos]);
            out = Some(buf);
        }
        if let Some(buf) = out.as_mut() {
            buf.push(if binds { ' ' } else { c });
        }
        prev = Some(c);
        pos += c.len_utf8();
        rest = after;
    }
    match out {
        Some(buf) => Cow::Owned(buf),
        None => Cow::Borrowed(text),
    }
}

/// Текст начинается с обозначения единицы, за которым не идёт буква: «мм»,
/// «мм.», но не «минут» и не «машин».
fn starts_with_unit(s: &str) -> bool {
    UNITS.iter().any(|unit| {
        s.strip_prefix(unit)
            .is_some_and(|tail| !tail.starts_with(char::is_alphabetic))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_keep_their_units() {
        assert_eq!(
            bind_units("длиной 5 м и 15 %"),
            "длиной 5\u{a0}м и 15\u{a0}%"
        );
        assert_eq!(bind_units("от 0,5 до 2,0 мм."), "от 0,5 до 2,0\u{a0}мм.");
        assert_eq!(bind_units("№ 42 и § 3"), "№\u{a0}42 и §\u{a0}3");
    }

    #[test]
    fn copies_only_when_there_is_something_to_bind() {
        // Обычный текст не копируется: генератор разметки зовёт это на каждый
        // текстовый фрагмент.
        assert!(matches!(
            bind_units("обычный текст без чисел"),
            Cow::Borrowed(_)
        ));
        assert!(matches!(bind_units("длиной 5 мм"), Cow::Owned(_)));
    }

    #[test]
    fn ordinary_words_are_not_units() {
        assert_eq!(bind_units("5 машин и 3 минуты"), "5 машин и 3 минуты");
        assert_eq!(bind_units("в 2026 году"), "в 2026 году");
    }
}
