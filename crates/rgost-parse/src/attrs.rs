//! Pandoc-атрибуты: `{#id .class key=value key="значение с пробелами"}`.

use std::borrow::Cow;

/// Разобранные атрибуты.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Attrs<'src> {
    pub id: Option<Cow<'src, str>>,
    pub classes: Vec<Cow<'src, str>>,
    pub pairs: Vec<(Cow<'src, str>, Cow<'src, str>)>,
}

impl Attrs<'_> {
    pub fn has_class(&self, class: &str) -> bool {
        self.classes.iter().any(|c| c == class)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_ref())
    }
}

/// Подстрока `Cow` с сохранением заимствования, если оно было.
pub fn sub_cow<'src>(s: &Cow<'src, str>, range: std::ops::Range<usize>) -> Cow<'src, str> {
    match s {
        Cow::Borrowed(b) => Cow::Borrowed(&b[range]),
        Cow::Owned(o) => Cow::Owned(o[range].to_owned()),
    }
}

/// Ищет блок атрибутов в конце текста.
///
/// Возвращает длину текста до блока (без хвостовых пробелов) и атрибуты.
/// `None` — если текст не заканчивается на `{...}`. `Some(Err)` — если
/// блок есть, но разобрать его не удалось.
pub fn split_trailing<'src>(text: &Cow<'src, str>) -> Option<(usize, Result<Attrs<'src>, String>)> {
    let trimmed = text.trim_end();
    if !trimmed.ends_with('}') {
        return None;
    }
    let open = trimmed.rfind('{')?;
    let inner = sub_cow(text, open + 1..trimmed.len() - 1);
    let before = text[..open].trim_end().len();
    Some((before, parse(&inner)))
}

/// Разбирает содержимое фигурных скобок (без самих скобок).
pub fn parse<'src>(inner: &Cow<'src, str>) -> Result<Attrs<'src>, String> {
    let mut attrs = Attrs::default();
    let s = inner.as_ref();
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().expect("i < len");
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        let word_end = i + rest.find(char::is_whitespace).unwrap_or(rest.len());
        match c {
            '#' => {
                if attrs.id.is_some() {
                    return Err("у элемента может быть только одна метка `#...`".into());
                }
                let id = sub_cow(inner, i + 1..word_end);
                if id.is_empty() {
                    return Err("пустая метка `#`".into());
                }
                attrs.id = Some(id);
                i = word_end;
            }
            '.' => {
                let class = sub_cow(inner, i + 1..word_end);
                if class.is_empty() {
                    return Err("пустой класс `.`".into());
                }
                attrs.classes.push(class);
                i = word_end;
            }
            _ => {
                let eq = rest
                    .find('=')
                    .map(|p| i + p)
                    .filter(|&p| p < word_end)
                    .ok_or_else(|| format!("непонятный атрибут `{}`", &s[i..word_end]))?;
                let key = sub_cow(inner, i..eq);
                let (value, next) = if s[eq + 1..].starts_with('"') {
                    let start = eq + 2;
                    let close = s[start..]
                        .find('"')
                        .ok_or_else(|| format!("не закрыта кавычка у `{key}`"))?;
                    (sub_cow(inner, start..start + close), start + close + 1)
                } else {
                    (sub_cow(inner, eq + 1..word_end), word_end)
                };
                attrs.pairs.push((key, value));
                i = next;
            }
        }
    }
    Ok(attrs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn borrowed(s: &str) -> Cow<'_, str> {
        Cow::Borrowed(s)
    }

    #[test]
    fn parses_id_classes_pairs() {
        let a = parse(&borrowed(
            r#"#app:schemes .appendix status=обязательное title="две части""#,
        ))
        .unwrap();
        assert_eq!(a.id.as_deref(), Some("app:schemes"));
        assert!(a.has_class("appendix"));
        assert_eq!(a.get("status"), Some("обязательное"));
        assert_eq!(a.get("title"), Some("две части"));
    }

    #[test]
    fn keeps_borrowing_from_source() {
        let src = String::from("#tbl:x");
        let a = parse(&Cow::Borrowed(src.as_str())).unwrap();
        assert!(matches!(a.id, Some(Cow::Borrowed(_))));
    }

    #[test]
    fn splits_trailing_block() {
        let text = borrowed("Перечень заказов  {#tbl:orders}");
        let (before, attrs) = split_trailing(&text).unwrap();
        assert_eq!(&text[..before], "Перечень заказов");
        assert_eq!(attrs.unwrap().id.as_deref(), Some("tbl:orders"));
        assert!(split_trailing(&borrowed("без атрибутов")).is_none());
    }

    #[test]
    fn reports_garbage() {
        assert!(parse(&borrowed("#a #b")).is_err());
        assert!(parse(&borrowed("мусор")).is_err());
        assert!(parse(&borrowed(r#"k="без конца"#)).is_err());
    }
}
