//! Подсветка исходника: управляющие конструкции rgost и Markdown разными
//! цветами, парные открывающие и закрывающие элементы. Без egui — цвета
//! назначает окно по [`Kind`].

use std::ops::Range;

/// Вид куска исходника.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Управляющее: `#` заголовка, `:::`, `+++`, `\newpage`, `Table:`.
    Keyword,
    /// Текст заголовка.
    Heading,
    /// Класс блока `::: note`, `::: where`, `::: landscape`.
    Class,
    /// Атрибуты `{#tbl:x width=40%}`.
    Attr,
    /// Ссылка `@tbl:x`.
    Ref,
    /// Формула `$…$`, `$$…$$`.
    Math,
    /// Код `` `…` `` и блоки кода.
    Code,
    /// Маркеры: `*`, `**`, `~`, `^`, `- ` и `1. ` перечислений.
    Marker,
    /// Сноска `[^x]`.
    Footnote,
    /// Адрес картинки или ссылки `(img/a.svg)`.
    Link,
    /// Комментарий `<!-- … -->`, в TOML — `# …`.
    Comment,
    /// Скобки, `|` таблиц, экранирование `\[`.
    Punct,
    /// Раздел TOML `[document]`.
    Section,
    /// Ключ TOML.
    Key,
    /// Строка TOML.
    Str,
}

/// Подсвеченный исходник: куски по порядку (не пересекаются) и парные
/// элементы.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Highlight {
    /// Куски исходника (байты) и их вид.
    pub spans: Vec<(Range<usize>, Kind)>,
    /// Открывающий и закрывающий элементы: `:::`, `+++`, `$$`, `` ` ``, `**`…
    pub pairs: Vec<(Range<usize>, Range<usize>)>,
}

/// Префиксы меток, на которые бывают ссылки (как в `rgost-parse`).
const REF_PREFIXES: [&str; 5] = ["sec:", "app:", "tbl:", "fig:", "eq:"];

/// Разбирает исходник.
pub fn highlight(text: &str) -> Highlight {
    let mut h = Highlight::default();
    let mut divs: Vec<Range<usize>> = Vec::new();
    let mut state = State::Text;
    let mut offset = 0;
    for (n, raw) in text.split_inclusive('\n').enumerate() {
        let start = offset;
        offset += raw.len();
        let line = raw.trim_end_matches(['\n', '\r']);
        let end = start + line.len();
        let indent = line.len() - line.trim_start().len();
        let body = line.trim();
        let body_at = start + indent;
        let body_range = body_at..body_at + body.len();
        match state.clone() {
            State::Front(open) => {
                if body == "+++" {
                    h.spans.push((body_range.clone(), Kind::Keyword));
                    h.pairs.push((open, body_range));
                    state = State::Text;
                } else {
                    toml_line(line, start, &mut h.spans);
                }
                continue;
            }
            State::Fence(open, ch, len) => {
                let run = run_len(body, ch);
                if run >= len && body[run..].trim().is_empty() {
                    h.spans.push((body_range.clone(), Kind::Code));
                    h.pairs.push((open, body_range));
                    state = State::Text;
                } else if !line.is_empty() {
                    h.spans.push((start..end, Kind::Code));
                }
                continue;
            }
            State::Math(open) => match line.find("$$") {
                Some(at) => {
                    let close = start + at..start + at + 2;
                    if at > 0 {
                        h.spans.push((start..close.start, Kind::Math));
                    }
                    h.spans.push((close.clone(), Kind::Math));
                    h.pairs.push((open, close.clone()));
                    inline(text, close.end, end, &mut h);
                    state = State::Text;
                    continue;
                }
                None => {
                    if !line.is_empty() {
                        h.spans.push((start..end, Kind::Math));
                    }
                    continue;
                }
            },
            State::Comment(open) => {
                match line.find("-->") {
                    Some(at) => {
                        let close = start + at..start + at + 3;
                        comment(text, start..close.start, &mut h.spans);
                        h.spans.push((close.clone(), Kind::Comment));
                        h.pairs.push((open, close.clone()));
                        inline(text, close.end, end, &mut h);
                        state = State::Text;
                    }
                    None => comment(text, start..end, &mut h.spans),
                }
                continue;
            }
            State::Text => {}
        }
        if n == 0 && body == "+++" {
            h.spans.push((body_range.clone(), Kind::Keyword));
            state = State::Front(body_range);
            continue;
        }
        if let Some(ch) = ['`', '~'].into_iter().find(|&c| run_len(body, c) >= 3) {
            h.spans.push((body_range.clone(), Kind::Code));
            state = State::Fence(body_range, ch, run_len(body, ch));
            continue;
        }
        let colons = run_len(body, ':');
        if colons >= 3 {
            let fence = body_at..body_at + colons;
            h.spans.push((fence.clone(), Kind::Keyword));
            let info = body[colons..].trim_start();
            let info_at = body_range.end - info.len();
            if info.is_empty() {
                if let Some(open) = divs.pop() {
                    h.pairs.push((open, fence));
                }
            } else {
                divs.push(fence);
                if info.starts_with('{') {
                    h.spans.push((info_at..body_range.end, Kind::Attr));
                } else {
                    let word = info.split_whitespace().next().unwrap_or("");
                    h.spans.push((info_at..info_at + word.len(), Kind::Class));
                    inline(text, info_at + word.len(), body_range.end, &mut h);
                }
            }
            continue;
        }
        if matches!(body, "\\newpage" | "\\pagebreak") {
            h.spans.push((body_range, Kind::Keyword));
            continue;
        }
        if let Some(rest) = body.strip_prefix("$$") {
            let open = body_at..body_at + 2;
            h.spans.push((open.clone(), Kind::Math));
            match rest.find("$$") {
                Some(at) => {
                    let close_at = open.end + at;
                    if at > 0 {
                        h.spans.push((open.end..close_at, Kind::Math));
                    }
                    let close = close_at..close_at + 2;
                    h.spans.push((close.clone(), Kind::Math));
                    h.pairs.push((open, close.clone()));
                    inline(text, close.end, end, &mut h);
                }
                None => {
                    if !rest.is_empty() {
                        h.spans.push((open.end..body_range.end, Kind::Math));
                    }
                    state = State::Math(open);
                }
            }
            continue;
        }
        if let Some(rest) = body.strip_prefix("<!--") {
            let open = body_at..body_at + 4;
            h.spans.push((open.clone(), Kind::Comment));
            match rest.find("-->") {
                Some(at) => {
                    let close_at = open.end + at;
                    comment(text, open.end..close_at, &mut h.spans);
                    let close = close_at..close_at + 3;
                    h.spans.push((close.clone(), Kind::Comment));
                    h.pairs.push((open, close.clone()));
                    inline(text, close.end, end, &mut h);
                }
                None => {
                    comment(text, open.end..end, &mut h.spans);
                    state = State::Comment(open);
                }
            }
            continue;
        }
        let hashes = run_len(body, '#');
        if (1..=6).contains(&hashes) && body[hashes..].starts_with(' ') {
            h.spans.push((body_at..body_at + hashes, Kind::Keyword));
            let (title_end, attr) = trailing_attr(body).map_or((body_range.end, None), |a| {
                (body_at + a, Some(body_at + a..body_range.end))
            });
            let title = body_at + hashes..title_end;
            if !title.is_empty() {
                h.spans.push((title, Kind::Heading));
            }
            if let Some(attr) = attr {
                h.spans.push((attr, Kind::Attr));
            }
            continue;
        }
        if let Some(prefix) = ["Table:", "Таблица:"]
            .into_iter()
            .find(|p| body.starts_with(p))
        {
            let kw = body_at..body_at + prefix.len();
            h.spans.push((kw.clone(), Kind::Keyword));
            inline(text, kw.end, end, &mut h);
            continue;
        }
        if body.starts_with('|') {
            // Строка таблицы; разделитель головки — целиком знаками.
            if body.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
                h.spans.push((body_range, Kind::Punct));
            } else {
                inline(text, start, end, &mut h);
            }
            continue;
        }
        let mut from = start;
        if let Some(len) = list_marker(body) {
            h.spans.push((body_at..body_at + len, Kind::Marker));
            from = body_at + len;
        }
        inline(text, from, end, &mut h);
    }
    h
}

#[derive(Clone)]
enum State {
    Text,
    Front(Range<usize>),
    Fence(Range<usize>, char, usize),
    Math(Range<usize>),
    Comment(Range<usize>),
}

/// Строчные конструкции в `text[from..to]` (одна строка).
fn inline(text: &str, from: usize, to: usize, h: &mut Highlight) {
    let s = &text[from..to];
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < s.len() {
        let at = from + i;
        let rest = &s[i..];
        let c = bytes[i];
        let prev = s[..i].chars().next_back();
        match c {
            b'\\' => {
                let next = rest[1..].chars().next();
                match next {
                    Some(n) if n.is_ascii_alphabetic() => {
                        let len = 1 + rest[1..]
                            .find(|ch: char| !ch.is_ascii_alphabetic())
                            .unwrap_or(rest.len() - 1);
                        h.spans.push((at..at + len, Kind::Keyword));
                        i += len;
                    }
                    Some(n) if n.is_ascii_punctuation() => {
                        h.spans.push((at..at + 2, Kind::Punct));
                        i += 2;
                    }
                    _ => i += 1,
                }
            }
            b'`' => {
                let run = run_len(rest, '`');
                let close = rest[run..].find(&rest[..run]).map(|p| run + p);
                match close {
                    Some(p) => {
                        h.spans.push((at..at + p + run, Kind::Code));
                        h.pairs.push((at..at + run, at + p..at + p + run));
                        i += p + run;
                    }
                    None => i += run,
                }
            }
            b'$' => match rest[1..].find('$') {
                Some(p) if p > 0 => {
                    let close = at + 1 + p;
                    h.spans.push((at..close + 1, Kind::Math));
                    h.pairs.push((at..at + 1, close..close + 1));
                    i += p + 2;
                }
                _ => i += 1,
            },
            b'@' if prev.is_none_or(|p| !p.is_alphanumeric()) => {
                match REF_PREFIXES.iter().find(|p| rest[1..].starts_with(*p)) {
                    Some(p) => {
                        let name = &rest[1 + p.len()..];
                        let mut len = name
                            .find(|ch: char| !(ch.is_alphanumeric() || "_-.".contains(ch)))
                            .unwrap_or(name.len());
                        // Точка в конце — конец предложения, не метка.
                        while name[..len].ends_with('.') {
                            len -= 1;
                        }
                        let end = 1 + p.len() + len;
                        h.spans.push((at..at + end, Kind::Ref));
                        i += end;
                    }
                    None => i += 1,
                }
            }
            b'[' if rest.starts_with("[^") => match rest.find(']') {
                Some(p) => {
                    h.spans.push((at..at + p + 1, Kind::Footnote));
                    i += p + 1;
                }
                None => i += 1,
            },
            b'{' if rest[1..].starts_with(['#', '.']) || rest[1..].starts_with("width") => {
                match rest.find('}') {
                    Some(p) => {
                        h.spans.push((at..at + p + 1, Kind::Attr));
                        h.pairs.push((at..at + 1, at + p..at + p + 1));
                        i += p + 1;
                    }
                    None => i += 1,
                }
            }
            b']' if rest[1..].starts_with('(') => {
                h.spans.push((at..at + 2, Kind::Punct));
                match rest[2..].find(')') {
                    Some(p) => {
                        if p > 0 {
                            h.spans.push((at + 2..at + 2 + p, Kind::Link));
                        }
                        h.spans.push((at + 2 + p..at + 3 + p, Kind::Punct));
                        i += p + 3;
                    }
                    None => i += 2,
                }
            }
            b'!' if rest[1..].starts_with('[') => {
                h.spans.push((at..at + 2, Kind::Punct));
                i += 2;
            }
            b'[' | b'|' => {
                h.spans.push((at..at + 1, Kind::Punct));
                i += 1;
            }
            b'<' if rest.starts_with("<!--") => {
                let close = rest.find("-->").map_or(rest.len(), |p| p + 3);
                comment(text, at..at + close, &mut h.spans);
                if close >= 7 && rest[..close].ends_with("-->") {
                    h.pairs.push((at..at + 4, at + close - 3..at + close));
                }
                i += close;
            }
            b'*' | b'~' | b'^' => {
                let ch = c as char;
                let run = run_len(rest, ch).min(2);
                let delim = &rest[..run];
                // Закрывающий — тот же маркер дальше в строке, не сразу после.
                let close = rest[run..].find(delim).filter(|&p| p > 0).map(|p| run + p);
                match close {
                    Some(p) if !rest[run..].starts_with(' ') => {
                        h.spans.push((at..at + run, Kind::Marker));
                        h.spans.push((at + p..at + p + run, Kind::Marker));
                        h.pairs.push((at..at + run, at + p..at + p + run));
                        // Содержимое — дальше обычным разбором (там бывают ссылки).
                        let inner_end = at + p;
                        let mut inner = Highlight::default();
                        inline(text, at + run, inner_end, &mut inner);
                        let marker = h.spans.pop().expect("закрывающий маркер");
                        h.spans.extend(inner.spans);
                        h.spans.push(marker);
                        h.pairs.extend(inner.pairs);
                        i += p + run;
                    }
                    _ => i += run,
                }
            }
            _ => i += rest.chars().next().map_or(1, char::len_utf8),
        }
    }
}

/// Комментарий; `rgost-allow` в нём — управляющее слово.
fn comment(text: &str, range: Range<usize>, spans: &mut Vec<(Range<usize>, Kind)>) {
    if range.is_empty() {
        return;
    }
    let s = &text[range.clone()];
    match s.find("rgost-allow") {
        Some(p) => {
            let kw = range.start + p..range.start + p + "rgost-allow".len();
            if p > 0 {
                spans.push((range.start..kw.start, Kind::Comment));
            }
            spans.push((kw.clone(), Kind::Keyword));
            if kw.end < range.end {
                spans.push((kw.end..range.end, Kind::Comment));
            }
        }
        None => spans.push((range, Kind::Comment)),
    }
}

/// Строка TOML метаданных: `[раздел]`, `ключ = "строка"`, `# комментарий`.
fn toml_line(line: &str, start: usize, spans: &mut Vec<(Range<usize>, Kind)>) {
    let indent = line.len() - line.trim_start().len();
    let body = line.trim();
    let at = start + indent;
    if body.is_empty() {
        return;
    }
    if body.starts_with('#') {
        spans.push((at..at + body.len(), Kind::Comment));
        return;
    }
    if body.starts_with('[') {
        spans.push((at..at + body.len(), Kind::Section));
        return;
    }
    let Some(eq) = body.find('=') else {
        return;
    };
    let key = body[..eq].trim_end();
    spans.push((at..at + key.len(), Kind::Key));
    let value = &body[eq + 1..];
    let mut i = 0;
    let base = at + eq + 1;
    while i < value.len() {
        let rest = &value[i..];
        if let Some(quoted) = rest.strip_prefix('"') {
            let len = quoted.find('"').map_or(rest.len(), |p| p + 2);
            spans.push((base + i..base + i + len, Kind::Str));
            i += len;
        } else if rest.starts_with('#') {
            spans.push((base + i..base + value.len(), Kind::Comment));
            break;
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
}

/// Позиция `{` атрибутов в конце заголовка, если они там есть.
fn trailing_attr(body: &str) -> Option<usize> {
    if !body.ends_with('}') {
        return None;
    }
    let open = body.rfind('{')?;
    body[open + 1..].starts_with(['#', '.']).then_some(open)
}

/// Длина маркера перечисления в начале строки: `- `, `* `, `+ `, `1. `, `1) `.
fn list_marker(body: &str) -> Option<usize> {
    if let Some(c) = body.chars().next()
        && "-*+".contains(c)
        && body[1..].starts_with(' ')
    {
        return Some(2);
    }
    let digits = body.chars().take_while(char::is_ascii_digit).count();
    (digits > 0 && (body[digits..].starts_with(". ") || body[digits..].starts_with(") ")))
        .then_some(digits + 2)
}

fn run_len(s: &str, ch: char) -> usize {
    s.chars().take_while(|&c| c == ch).count() * ch.len_utf8()
}

/// Пара под курсором `cursor` (байт): курсор внутри открывающего или
/// закрывающего элемента или сразу за ним. Скобки `()`, `[]`, `{}` ищутся
/// по тексту с учётом вложенности.
pub fn pair_at(h: &Highlight, text: &str, cursor: usize) -> Option<(Range<usize>, Range<usize>)> {
    let touches = |r: &Range<usize>| r.start <= cursor && cursor <= r.end;
    if let Some(p) = h
        .pairs
        .iter()
        .filter(|(a, b)| touches(a) || touches(b))
        .min_by_key(|(a, b)| b.end - a.start)
    {
        return Some(p.clone());
    }
    bracket_pair(text, cursor)
}

/// Парная скобка к скобке у курсора (слева от него, иначе справа — как в
/// редакторах кода).
fn bracket_pair(text: &str, cursor: usize) -> Option<(Range<usize>, Range<usize>)> {
    // Дальше этого не ищем: скобки в Markdown — на строку-другую.
    const REACH: usize = 4096;
    let bytes = text.as_bytes();
    let at = [cursor.checked_sub(1), Some(cursor)]
        .into_iter()
        .flatten()
        .find(|&i| i < bytes.len() && b"()[]{}".contains(&bytes[i]))?;
    let (open, close, forward) = match bytes[at] {
        b'(' => (b'(', b')', true),
        b'[' => (b'[', b']', true),
        b'{' => (b'{', b'}', true),
        b')' => (b'(', b')', false),
        b']' => (b'[', b']', false),
        _ => (b'{', b'}', false),
    };
    let mut depth = 0usize;
    if forward {
        for (i, &b) in bytes.iter().enumerate().skip(at).take(REACH) {
            if b == open {
                depth += 1;
            } else if b == close {
                depth -= 1;
                if depth == 0 {
                    return Some((at..at + 1, i..i + 1));
                }
            }
        }
    } else {
        let from = at.saturating_sub(REACH);
        for i in (from..=at).rev() {
            let b = bytes[i];
            if b == close {
                depth += 1;
            } else if b == open {
                depth -= 1;
                if depth == 0 {
                    return Some((i..i + 1, at..at + 1));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds<'a>(text: &'a str, h: &Highlight) -> Vec<(&'a str, Kind)> {
        h.spans
            .iter()
            .map(|(r, k)| (&text[r.clone()], *k))
            .collect()
    }

    #[test]
    fn spans_are_ordered_and_inside_text() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/reference/document.md"
        ))
        .unwrap();
        let h = highlight(&text);
        let mut last = 0;
        for (r, k) in &h.spans {
            assert!(
                r.start >= last && r.start < r.end,
                "{r:?} {k:?} после {last}"
            );
            assert!(text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
            last = r.end;
        }
        assert!(last <= text.len());
    }

    #[test]
    fn rgost_constructs_get_their_kinds() {
        let text = "+++\n[document]\ntitle = \"Т\" # имя\n+++\n\n## Раздел {#sec:a}\n\nСм. @tbl:x, $v = 1$ и `код`[^n].\n\n::: note\nТекст.\n:::\n\nTable: Порты {#tbl:x}\n\n- пункт;\n\n\\newpage\n\n![Схема](img/a.svg){width=40%}\n";
        let h = highlight(text);
        let k = kinds(text, &h);
        for want in [
            ("+++", Kind::Keyword),
            ("[document]", Kind::Section),
            ("title", Kind::Key),
            ("\"Т\"", Kind::Str),
            ("# имя", Kind::Comment),
            ("##", Kind::Keyword),
            (" Раздел ", Kind::Heading),
            ("{#sec:a}", Kind::Attr),
            ("@tbl:x", Kind::Ref),
            ("$v = 1$", Kind::Math),
            ("`код`", Kind::Code),
            ("[^n]", Kind::Footnote),
            (":::", Kind::Keyword),
            ("note", Kind::Class),
            ("Table:", Kind::Keyword),
            ("- ", Kind::Marker),
            ("\\newpage", Kind::Keyword),
            ("img/a.svg", Kind::Link),
            ("{width=40%}", Kind::Attr),
        ] {
            assert!(k.contains(&want), "нет {want:?} в {k:?}");
        }
        // Точка после ссылки — конец предложения.
        assert!(!k.contains(&("@tbl:x.", Kind::Ref)));
    }

    /// Курсор на `:::` открытия — пара с закрывающим; вложенные блоки — свои
    /// пары; на `**` — второй `**`; на скобке — парная скобка.
    #[test]
    fn pairs_under_cursor() {
        let text = "::: landscape\n::: note\nА **б** (в [г]).\n:::\n:::\n";
        let h = highlight(text);
        let at = |s: &str| text.find(s).unwrap();
        let sub = |r: Range<usize>| &text[r];
        let (a, b) = pair_at(&h, text, 1).unwrap();
        assert_eq!((a.start, b.start), (0, text.rfind(":::").unwrap()));
        let note = at("::: note");
        let (_, b) = pair_at(&h, text, note + 1).unwrap();
        assert_eq!(
            b.start,
            text[..text.rfind(":::").unwrap()].rfind(":::").unwrap()
        );
        let (a, b) = pair_at(&h, text, at("**")).unwrap();
        assert_eq!((sub(a), sub(b.clone())), ("**", "**"));
        assert!(b.start > at("**"));
        let (a, b) = pair_at(&h, text, at("(")).unwrap();
        assert_eq!((sub(a), sub(b)), ("(", ")"));
        let close = at("]") + 1;
        let (a, _) = pair_at(&h, text, close).unwrap();
        assert_eq!(sub(a), "[");
        assert!(pair_at(&h, text, at("А")).is_none());
    }

    #[test]
    fn display_math_and_comments_pair_across_lines() {
        let text = "$$\nx = 1\n$$ {#eq:x}\n\n<!-- rgost-allow:\ngost::x -->\n";
        let h = highlight(text);
        let k = kinds(text, &h);
        assert!(k.contains(&("x = 1", Kind::Math)), "{k:?}");
        assert!(k.contains(&("{#eq:x}", Kind::Attr)), "{k:?}");
        assert!(k.contains(&("rgost-allow", Kind::Keyword)), "{k:?}");
        let (_, b) = pair_at(&h, text, 0).unwrap();
        assert_eq!(&text[b.clone()], "$$");
        assert!(b.start > 3);
        let (_, b) = pair_at(&h, text, text.find("<!--").unwrap()).unwrap();
        assert_eq!(&text[b], "-->");
    }
}
