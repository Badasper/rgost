//! Перечисления — п. 6.7 ГОСТ Р 2.105-2019 (в редакции Изм. № 2).
//!
//! 6.7.1: перед списком — формулировка с двоеточием; перечисление начинается со
//! строчной буквы и оканчивается «;», последнее — «.»; в списке не менее двух
//! перечислений. 6.7.4: маркированный (дефисный) список не применяют, если
//! перечисление подразделяется на другой список.

use rgost_core::diag::{Diagnostic, Span};
use rgost_core::ir::{Block, List, ListItem, ListStyle, Paragraph, plain_text};

use crate::{Context, Rule};

/// Список и абзац перед ним (вводная формулировка), если он есть.
struct Found<'a, 'src> {
    list: &'a List<'src>,
    intro: Option<&'a Paragraph<'src>>,
}

/// Все списки документа, вложенные тоже, по порядку.
fn lists<'a, 'src>(blocks: &'a [Block<'src>], out: &mut Vec<Found<'a, 'src>>) {
    for (i, block) in blocks.iter().enumerate() {
        match block {
            Block::List(list) => {
                let intro = match i.checked_sub(1).map(|j| &blocks[j]) {
                    Some(Block::Paragraph(p)) => Some(p),
                    _ => None,
                };
                out.push(Found { list, intro });
                for item in &list.items {
                    lists(&item.blocks, out);
                }
            }
            Block::Section(s) => lists(&s.children, out),
            Block::Note(c) | Block::Where(c) | Block::Landscape(c) => lists(&c.children, out),
            Block::Footnote(f) => lists(&f.blocks, out),
            _ => {}
        }
    }
}

fn all<'a, 'src>(cx: &'a Context<'_, 'src>) -> Vec<Found<'a, 'src>> {
    let mut out = Vec::new();
    lists(&cx.doc.body, &mut out);
    out
}

/// Абзацы перечисления без вложенных списков.
fn paragraphs<'a, 'src>(item: &'a ListItem<'src>) -> impl Iterator<Item = &'a Paragraph<'src>> {
    item.blocks.iter().filter_map(|b| match b {
        Block::Paragraph(p) => Some(p),
        _ => None,
    })
}

fn has_sublist(item: &ListItem<'_>) -> bool {
    item.blocks.iter().any(|b| matches!(b, Block::List(_)))
}

/// Первое слово в куске исходника — для замечания о прописной букве.
fn first_word(src: &str, span: Span) -> Span {
    let Some(text) = src.get(span.start..span.end) else {
        return span;
    };
    let Some(start) = text.find(char::is_alphabetic) else {
        return span;
    };
    let len = text[start..]
        .find(|c: char| !c.is_alphabetic())
        .unwrap_or(text.len() - start);
    Span::new(span.start + start, span.start + start + len)
}

/// Последний знак куска исходника — для замечаний о знаке в конце.
fn last_char(src: &str, span: Span) -> Span {
    let Some(text) = src.get(span.start..span.end) else {
        return span;
    };
    let trimmed = text.trim_end();
    match trimmed.chars().next_back() {
        Some(c) => Span::new(
            span.start + trimmed.len() - c.len_utf8(),
            span.start + trimmed.len(),
        ),
        None => span,
    }
}

fn list_span(list: &List<'_>) -> Span {
    list.items
        .first()
        .and_then(|i| paragraphs(i).next())
        .map_or(list.span, |p| p.span)
}

/// Перед списком — формулировка с двоеточием (п. 6.7.1).
pub struct ListIntro;

impl Rule for ListIntro {
    fn code(&self) -> &'static str {
        "gost::list-intro"
    }
    fn clause(&self) -> &'static str {
        "п. 6.7.1"
    }
    fn summary(&self) -> &'static str {
        "перед перечислениями — формулировка, которая кончается двоеточием"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        for found in all(cx) {
            let intro = found.intro.map(|p| plain_text(&p.content));
            let ok = intro
                .as_deref()
                .is_some_and(|t| t.trim_end().ends_with(':'));
            if ok {
                continue;
            }
            let (message, span) = match (intro, found.intro) {
                (Some(_), Some(p)) => (
                    "формулировка перед перечислениями должна кончаться двоеточием".to_owned(),
                    last_char(cx.src, p.span),
                ),
                _ => (
                    "перед перечислениями нет формулировки с двоеточием".to_owned(),
                    list_span(found.list),
                ),
            };
            out.push(
                Diagnostic::warning(self.code(), message, span)
                    .with_note("например: «Система обеспечивает:» — а затем список"),
            );
        }
    }
}

/// Перечисление начинается со строчной буквы (п. 6.7.1).
pub struct ListItemCase;

impl Rule for ListItemCase {
    fn code(&self) -> &'static str {
        "gost::list-item-case"
    }
    fn clause(&self) -> &'static str {
        "п. 6.7.1"
    }
    fn summary(&self) -> &'static str {
        "перечисление начинается со строчной буквы, если прописная не обязательна"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        for found in all(cx) {
            for item in &found.list.items {
                let Some(p) = paragraphs(item).next() else {
                    continue;
                };
                let text = plain_text(&p.content);
                let word: String = text
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_alphabetic())
                    .collect();
                let mut letters = word.chars();
                let Some(first) = letters.next() else {
                    continue;
                };
                // Кириллическое слово с прописной, остальные строчные: «Система».
                // Аббревиатуры («СУБД») и латиница (имена программ) — не трогаем.
                let cyrillic = matches!(first, 'А'..='Я' | 'Ё');
                let rest_lower = letters.clone().all(char::is_lowercase) && letters.count() > 0;
                if cyrillic && rest_lower {
                    out.push(
                        Diagnostic::warning(
                            self.code(),
                            format!("перечисление начинается с прописной буквы: «{word}»"),
                            first_word(cx.src, p.span),
                        )
                        .with_note("пишите со строчной; если прописная обязательна (имя собственное) — <!-- rgost-allow: gost::list-item-case -->"),
                    );
                }
            }
        }
    }
}

/// Перечисление оканчивается «;», последнее — «.» (п. 6.7.1).
pub struct ListItemEnd;

impl Rule for ListItemEnd {
    fn code(&self) -> &'static str {
        "gost::list-item-end"
    }
    fn clause(&self) -> &'static str {
        "п. 6.7.1"
    }
    fn summary(&self) -> &'static str {
        "перечисление кончается «;», последнее в списке — «.»"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        for found in all(cx) {
            let count = found.list.items.len();
            for (i, item) in found.list.items.iter().enumerate() {
                // Перечисление с вложенным списком кончается двоеточием — это
                // проверяет `gost::list-intro` для вложенного списка.
                if has_sublist(item) {
                    continue;
                }
                let Some(p) = paragraphs(item).last() else {
                    continue;
                };
                let text = plain_text(&p.content);
                let last = text.trim_end().chars().last();
                let want = if i + 1 == count { '.' } else { ';' };
                if last != Some(want) {
                    let message = if want == '.' {
                        "последнее перечисление в списке должно кончаться точкой"
                    } else {
                        "перечисление должно кончаться точкой с запятой"
                    };
                    out.push(Diagnostic::warning(self.code(), message, last_char(cx.src, p.span)).with_note(
                        "в одном перечислении может быть несколько предложений: внутри — точки, в конце — «;», у последнего перечисления — «.»",
                    ));
                }
            }
        }
    }
}

/// Не менее двух перечислений в списке (п. 6.7.1).
pub struct ListMinItems;

impl Rule for ListMinItems {
    fn code(&self) -> &'static str {
        "gost::list-min-items"
    }
    fn clause(&self) -> &'static str {
        "п. 6.7.1"
    }
    fn summary(&self) -> &'static str {
        "в списке не менее двух перечислений"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        for found in all(cx) {
            if found.list.items.len() < 2 {
                out.push(
                    Diagnostic::warning(
                        self.code(),
                        "список из одного перечисления",
                        list_span(found.list),
                    )
                    .with_note("добавьте перечисления или напишите текст обычным абзацем"),
                );
            }
        }
    }
}

/// Дефисный список не делят на вложенные списки (п. 6.7.4).
pub struct ListNestedHyphen;

impl Rule for ListNestedHyphen {
    fn code(&self) -> &'static str {
        "gost::list-nested-hyphen"
    }
    fn clause(&self) -> &'static str {
        "п. 6.7.4"
    }
    fn summary(&self) -> &'static str {
        "маркированный (дефисный) список не применяют, если перечисление делится на другой список"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        for found in all(cx) {
            if found.list.style != ListStyle::Hyphen {
                continue;
            }
            for item in found.list.items.iter().filter(|i| has_sublist(i)) {
                let span = paragraphs(item).next().map_or(found.list.span, |p| p.span);
                out.push(
                    Diagnostic::error(
                        self.code(),
                        "перечисление дефисного списка делится на другой список",
                        span,
                    )
                    .with_note("сделайте внешний список буквенным: `1.` вместо `-` (в документе — «а)», «б)»…)"),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rgost_core::Profile;

    fn codes(body: &str) -> Vec<&'static str> {
        let src = format!(
            "+++\n[document]\ndesignation = \"А.1\"\ntitle = \"Т\"\n[signatures]\ndeveloper = \"а\"\nchecker = \"б\"\nnorm_control = \"в\"\napprover = \"г\"\n+++\n\n{body}"
        );
        let mut parsed = rgost_parse::parse(&src);
        rgost_core::numbering::number(&mut parsed.document, &Profile::default());
        let mut codes: Vec<_> = crate::lint(&parsed.document, &src)
            .into_iter()
            .map(|d| d.code)
            .filter(|c| c.starts_with("gost::list"))
            .collect();
        codes.sort_unstable();
        codes.dedup();
        codes
    }

    #[test]
    fn correct_lists_pass() {
        let doc = "Система обеспечивает:\n\n1. создание заказа;\n2. изменение заказа:\n   1. до оплаты;\n   2. после оплаты.\n3. отмену заказа. Отмену подтверждают по СМС.\n\nДополнительно:\n\n- журналирование;\n- резервное копирование.\n";
        assert_eq!(codes(doc), Vec::<&str>::new());
    }

    #[test]
    fn intro_needs_colon() {
        assert_eq!(codes("Список\n\n- а;\n- б.\n"), ["gost::list-intro"]);
        assert_eq!(codes("# Раздел\n\n- а;\n- б.\n"), ["gost::list-intro"]);
    }

    #[test]
    fn items_start_lowercase_except_abbreviations() {
        assert_eq!(
            codes("Есть:\n\n- Система;\n- база.\n"),
            ["gost::list-item-case"]
        );
        assert_eq!(
            codes("Есть:\n\n- СУБД PostgreSQL;\n- Docker.\n"),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn items_end_with_semicolon_and_last_with_period() {
        assert_eq!(codes("Есть:\n\n- а.\n- б.\n"), ["gost::list-item-end"]);
        assert_eq!(codes("Есть:\n\n- а;\n- б;\n"), ["gost::list-item-end"]);
        // Последнее вложенное — тоже точкой, даже если внешний список продолжается.
        assert_eq!(
            codes("Есть:\n\n1. а:\n   1. б;\n   2. в;\n2. г.\n"),
            ["gost::list-item-end"]
        );
    }

    #[test]
    fn single_item_list() {
        assert_eq!(codes("Есть:\n\n- одно.\n"), ["gost::list-min-items"]);
    }

    #[test]
    fn diagnostics_point_at_word_and_last_sign_not_marker() {
        let body = "Есть:\n\n- Система;\n- база;\n";
        let src = format!("+++\n[document]\ndesignation = \"А.1\"\ntitle = \"Т\"\n+++\n\n{body}");
        let mut parsed = rgost_parse::parse(&src);
        rgost_core::numbering::number(&mut parsed.document, &Profile::default());
        for d in crate::lint(&parsed.document, &src) {
            let at = &src[d.span.start..d.span.end];
            match d.code {
                "gost::list-item-case" => assert_eq!(at, "Система"),
                "gost::list-item-end" => assert_eq!(at, ";"),
                _ => {}
            }
        }
    }

    #[test]
    fn hyphen_list_cannot_nest() {
        assert_eq!(
            codes("Есть:\n\n- а:\n   1. б;\n   2. в.\n- г.\n"),
            ["gost::list-nested-hyphen"]
        );
    }
}
