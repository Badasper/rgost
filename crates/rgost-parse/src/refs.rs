//! Перекрёстные ссылки в тексте: `@tbl:orders`, `@sec:intro` и т. п.

use std::borrow::Cow;

use rgost_core::diag::Span;
use rgost_core::ir::{Inline, Label, Ref};

use crate::attrs::sub_cow;

/// Префиксы меток, на которые бывают ссылки.
pub const PREFIXES: [&str; 5] = ["sec", "app", "tbl", "fig", "eq"];

/// Режет текст на куски `Text` и `Ref`.
///
/// `span` — положение текста в исходнике; если `exact`, байты текста совпадают
/// с исходником и у ссылок будут точные позиции, иначе — позиция всего текста.
pub fn split<'src>(text: Cow<'src, str>, span: Span, exact: bool, out: &mut Vec<Inline<'src>>) {
    let mut last = 0;
    let mut search = 0;
    while let Some(rel) = text[search..].find('@') {
        let at = search + rel;
        search = at + 1;
        let prev_ok = text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let Some(len) = prev_ok.then(|| label_len(&text[at + 1..])).flatten() else {
            continue;
        };
        if at > last {
            out.push(Inline::Text(sub_cow(&text, last..at)));
        }
        let end = at + 1 + len;
        let ref_span = if exact {
            Span::new(span.start + at, span.start + end)
        } else {
            span
        };
        out.push(Inline::Ref(Ref {
            label: Label(sub_cow(&text, at + 1..end)),
            target: None,
            span: ref_span,
        }));
        last = end;
        search = end;
    }
    if last == 0 {
        out.push(Inline::Text(text));
    } else if last < text.len() {
        out.push(Inline::Text(sub_cow(&text, last..text.len())));
    }
}

/// Длина метки `prefix:name` в начале `s`, если она там есть.
///
/// Имя — буквы, цифры, `_`, `-` и `.`; точка в конце (конец предложения) в
/// метку не входит.
fn label_len(s: &str) -> Option<usize> {
    let colon = s.find(':')?;
    if !PREFIXES.contains(&&s[..colon]) {
        return None;
    }
    let name = &s[colon + 1..];
    let mut len = name
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.')))
        .unwrap_or(name.len());
    len -= name[..len].len() - name[..len].trim_end_matches(['.', '-']).len();
    (len > 0).then_some(colon + 1 + len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &str) -> Vec<String> {
        let mut out = Vec::new();
        split(
            Cow::Borrowed(s),
            Span::new(100, 100 + s.len()),
            true,
            &mut out,
        );
        out.iter()
            .map(|i| match i {
                Inline::Text(t) => format!("T({t})"),
                Inline::Ref(r) => {
                    // Позиция ссылки указывает на её `@` в исходнике.
                    assert_eq!(
                        &s[r.span.start - 100..r.span.end - 100],
                        format!("@{}", r.label.as_str())
                    );
                    format!("R({})", r.label.as_str())
                }
                _ => unreachable!(),
            })
            .collect()
    }

    #[test]
    fn finds_refs_and_trims_sentence_dot() {
        assert_eq!(
            run("см. таблицу @tbl:orders и 3.2 (@sec:a-b.c)."),
            [
                "T(см. таблицу )",
                "R(tbl:orders)",
                "T( и 3.2 ()",
                "R(sec:a-b.c)",
                "T().)",
            ]
        );
    }

    #[test]
    fn ignores_emails_and_unknown_prefixes() {
        assert_eq!(run("mail@sec:x и @foo:bar"), ["T(mail@sec:x и @foo:bar)"]);
    }
}
