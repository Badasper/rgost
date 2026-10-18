//! Правила проверки. Добавить правило: тип + `impl Rule` + строка в [`all_rules`]
//! + позитивный и негативный тест внизу файла.
//!
//! Правила гигиены текста (`text::*`, не из ГОСТ) — в [`crate::text`].

use std::collections::{HashMap, HashSet};

use rgost_core::diag::{Diagnostic, Span};
use rgost_core::ir::{Block, Inline, ObjectKind, SectionKind, plain_text};

use crate::lists;
use crate::text;
use crate::walk::{self, Place};
use crate::{Context, Rule};

/// Все правила в порядке вывода.
pub fn all_rules() -> Vec<Box<dyn Rule>> {
    vec![
        Box::new(Metadata),
        Box::new(HeadingPeriod),
        Box::new(HeadingCapital),
        Box::new(HeadingLevel),
        Box::new(TableRef),
        Box::new(TableSize),
        Box::new(FigureRef),
        Box::new(AppendixRef),
        Box::new(AppendixOrder),
        Box::new(RefWord),
        Box::new(UnusedLabel),
        Box::new(MathSign),
        Box::new(ChangeLogLast),
        Box::new(lists::ListIntro),
        Box::new(lists::ListItemCase),
        Box::new(lists::ListItemEnd),
        Box::new(lists::ListMinItems),
        Box::new(lists::ListNestedHyphen),
        Box::new(text::ControlChar),
        Box::new(text::InvisibleChar),
        Box::new(text::Bidi),
        Box::new(text::BrokenChar),
        Box::new(text::LoneCombining),
        Box::new(text::LineEnding),
        Box::new(text::MixedScript),
        Box::new(text::IndentedCode),
    ]
}

/// Обязательные для основной надписи и титульного листа метаданные.
struct Metadata;

impl Rule for Metadata {
    fn code(&self) -> &'static str {
        "gost::metadata"
    }
    fn clause(&self) -> &'static str {
        "ГОСТ Р 2.104-2023; раздел 8 ГОСТ Р 2.105-2019"
    }
    fn summary(&self) -> &'static str {
        "заполнены обозначение, наименование и подписи для основной надписи и титульного листа"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        let meta = &cx.doc.meta;
        let frame = meta.layout.frame.unwrap_or(true);
        let title_page = meta.layout.title_page.unwrap_or(true);
        if !frame && !title_page {
            return;
        }
        let at = Span::default();
        let d = &meta.document;
        for (value, name) in [(&d.designation, "designation"), (&d.title, "title")] {
            if value.is_none() {
                out.push(
                    Diagnostic::error(
                        self.code(),
                        format!("не указано [document] {name}: оно выводится в основной надписи и на титульном листе"),
                        at,
                    )
                    .with_note(format!("добавьте `{name} = \"...\"` в раздел [document] метаданных `+++`")),
                );
            }
        }
        if frame {
            let missing: Vec<_> = ["developer", "checker", "norm_control", "approver"]
                .into_iter()
                .filter(|role| !meta.signatures.contains_key(*role))
                .collect();
            if !missing.is_empty() {
                out.push(
                    Diagnostic::warning(
                        self.code(),
                        format!(
                            "в основной надписи не будет подписей: {}",
                            missing.join(", ")
                        ),
                        at,
                    )
                    .with_note("добавьте их в раздел [signatures] метаданных"),
                );
            }
        }
    }
}

/// Заголовки без точки в конце (п. 6.6.2).
struct HeadingPeriod;

impl Rule for HeadingPeriod {
    fn code(&self) -> &'static str {
        "gost::heading-period"
    }
    fn clause(&self) -> &'static str {
        "п. 6.6.2"
    }
    fn summary(&self) -> &'static str {
        "заголовки пишут без точки в конце"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        walk::sections(&cx.doc.body, None, &mut |s, _| {
            let title = plain_text(&s.title);
            let title = title.trim_end();
            if title.ends_with('.') && !title.ends_with("..") {
                out.push(
                    Diagnostic::error(self.code(), format!("точка в конце заголовка «{title}»"), s.span)
                        .with_note("уберите точку; если заголовок из двух предложений, точка ставится только между ними"),
                );
            }
        });
    }
}

/// Заголовки с прописной буквы (п. 6.6.2).
struct HeadingCapital;

impl Rule for HeadingCapital {
    fn code(&self) -> &'static str {
        "gost::heading-capital"
    }
    fn clause(&self) -> &'static str {
        "п. 6.6.2"
    }
    fn summary(&self) -> &'static str {
        "заголовки начинают с прописной буквы"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        walk::sections(&cx.doc.body, None, &mut |s, _| {
            let title = plain_text(&s.title);
            if title
                .chars()
                .find(|c| c.is_alphabetic())
                .is_some_and(char::is_lowercase)
            {
                out.push(Diagnostic::error(
                    self.code(),
                    format!("заголовок «{}» начинается со строчной буквы", title.trim()),
                    s.span,
                ));
            }
        });
    }
}

/// Уровни разделов идут без пропусков (п. 6.5).
struct HeadingLevel;

impl Rule for HeadingLevel {
    fn code(&self) -> &'static str {
        "gost::heading-level"
    }
    fn clause(&self) -> &'static str {
        "пп. 6.5.4–6.5.9"
    }
    fn summary(&self) -> &'static str {
        "раздел → подраздел → пункт → подпункт без пропуска уровней"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        walk::sections(&cx.doc.body, None, &mut |s, parent| {
            let expected = parent.map_or(1, |p| p.level + 1);
            if s.level > expected {
                let hashes = |n: u8| "#".repeat(n.into());
                out.push(
                    Diagnostic::error(
                        self.code(),
                        format!(
                            "пропущен уровень: заголовок `{}` там, где ожидается `{}`",
                            hashes(s.level),
                            hashes(expected)
                        ),
                        s.span,
                    )
                    .with_note("номер такого раздела не будет соответствовать структуре документа"),
                );
            }
        });
    }
}

/// Метки, на которые есть ссылки.
fn referenced(cx: &Context<'_, '_>) -> HashSet<String> {
    walk::refs(&cx.doc.body)
        .into_iter()
        .map(|r| r.label.as_str().to_owned())
        .collect()
}

/// На каждую таблицу есть ссылка в тексте (п. 6.8.3).
struct TableRef;

impl Rule for TableRef {
    fn code(&self) -> &'static str {
        "gost::table-ref"
    }
    fn clause(&self) -> &'static str {
        "п. 6.8.3"
    }
    fn summary(&self) -> &'static str {
        "на все таблицы даны ссылки в тексте"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        let used = referenced(cx);
        walk::blocks(&cx.doc.body, &mut |block| {
            let Block::Table(t) = block else { return };
            let number = t.number.as_ref().map(|n| n.to_string()).unwrap_or_default();
            match &t.label {
                Some(label) if used.contains(label.as_str()) => {}
                Some(label) => out.push(
                    Diagnostic::warning(
                        self.code(),
                        format!("на таблицу {number} нет ссылки в тексте"),
                        t.span,
                    )
                    .with_note(format!("сошлитесь на неё: «в таблице @{}»", label.as_str())),
                ),
                None => out.push(
                    Diagnostic::warning(
                        self.code(),
                        format!("на таблицу {number} нет ссылки: у неё нет метки"),
                        t.span,
                    )
                    .with_note("добавьте метку в подпись: `Table: Наименование {#tbl:имя}` и сошлитесь на неё"),
                ),
            }
        });
    }
}

/// Не менее двух граф и двух строк в таблице (п. 6.8.1, Изм. № 2).
struct TableSize;

impl Rule for TableSize {
    fn code(&self) -> &'static str {
        "gost::table-size"
    }
    fn clause(&self) -> &'static str {
        "п. 6.8.1"
    }
    fn summary(&self) -> &'static str {
        "в таблице не менее двух граф и не менее двух строк"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        walk::blocks(&cx.doc.body, &mut |block| {
            let Block::Table(t) = block else { return };
            let columns = t
                .header
                .len()
                .max(t.rows.iter().map(Vec::len).max().unwrap_or(0));
            let rows = t.rows.len();
            if columns >= 2 && rows >= 2 {
                return;
            }
            let number = t.number.as_ref().map(|n| n.to_string()).unwrap_or_default();
            out.push(
                Diagnostic::warning(
                    self.code(),
                    format!(
                        "в таблице {number} граф: {columns}, строк: {rows} — нужно не менее двух"
                    ),
                    t.span,
                )
                .with_note("малый цифровой материал дают текстом, колонками (п. 6.8.26)"),
            );
        });
    }
}

/// На каждый рисунок есть ссылка (п. 6.9.3).
struct FigureRef;

impl Rule for FigureRef {
    fn code(&self) -> &'static str {
        "gost::figure-ref"
    }
    fn clause(&self) -> &'static str {
        "п. 6.9.3"
    }
    fn summary(&self) -> &'static str {
        "на все нумерованные рисунки даны ссылки в тексте"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        let used = referenced(cx);
        walk::blocks(&cx.doc.body, &mut |block| {
            let Block::Figure(f) = block else { return };
            let number = f.number.as_ref().map(|n| n.to_string()).unwrap_or_default();
            let note = match &f.label {
                Some(label) if used.contains(label.as_str()) => return,
                Some(label) => format!("сошлитесь на него: «на рисунке @{}»", label.as_str()),
                None => "добавьте метку: `![Наименование](файл){#fig:имя}` и сошлитесь на неё"
                    .to_owned(),
            };
            out.push(
                Diagnostic::warning(
                    self.code(),
                    format!("на рисунок {number} нет ссылки в тексте"),
                    f.span,
                )
                .with_note(note),
            );
        });
    }
}

/// На каждое приложение есть ссылка (п. 6.3.3).
struct AppendixRef;

impl Rule for AppendixRef {
    fn code(&self) -> &'static str {
        "gost::appendix-ref"
    }
    fn clause(&self) -> &'static str {
        "п. 6.3.3"
    }
    fn summary(&self) -> &'static str {
        "на все приложения даны ссылки в тексте"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        let used = referenced(cx);
        walk::sections(&cx.doc.body, None, &mut |s, _| {
            if !matches!(s.kind, SectionKind::Appendix(_)) {
                return;
            }
            let designation = s.number.as_ref().map(|n| n.to_string()).unwrap_or_default();
            if !s.label.as_ref().is_some_and(|l| used.contains(l.as_str())) {
                out.push(
                    Diagnostic::warning(
                        self.code(),
                        format!("на приложение {designation} нет ссылки в тексте"),
                        s.span,
                    )
                    .with_note("дайте приложению метку `{.appendix ... #app:имя}` и сошлитесь: «в приложении @app:имя»"),
                );
            }
        });
    }
}

/// Приложения идут в порядке ссылок на них (п. 6.3.3).
struct AppendixOrder;

impl Rule for AppendixOrder {
    fn code(&self) -> &'static str {
        "gost::appendix-order"
    }
    fn clause(&self) -> &'static str {
        "п. 6.3.3"
    }
    fn summary(&self) -> &'static str {
        "приложения расположены в порядке первых ссылок на них"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        let mut first_ref: HashMap<&str, usize> = HashMap::new();
        for r in walk::refs(&cx.doc.body) {
            first_ref.entry(r.label.as_str()).or_insert(r.span.start);
        }
        // Приложения с ссылками — в порядке документа.
        let mut appendices = Vec::new();
        walk::sections(&cx.doc.body, None, &mut |s, _| {
            if let (SectionKind::Appendix(_), Some(label)) = (s.kind, &s.label) {
                if let Some(&pos) = first_ref.get(label.as_str()) {
                    appendices.push((s, pos));
                }
            }
        });
        for pair in appendices.windows(2) {
            let ((a, a_ref), (b, b_ref)) = (pair[0], pair[1]);
            if b_ref < a_ref {
                let name = |s: &rgost_core::ir::Section<'_>| {
                    s.number.as_ref().map(|n| n.to_string()).unwrap_or_default()
                };
                out.push(
                    Diagnostic::warning(
                        self.code(),
                        format!(
                            "на приложение {} ссылаются раньше, чем на приложение {}, а расположено оно позже",
                            name(b),
                            name(a)
                        ),
                        b.span,
                    )
                    .with_note("переставьте приложения в порядке первых ссылок на них"),
                );
            }
        }
    }
}

/// Перед ссылкой стоит слово: «таблице @tbl:x» (решение Q10 в PRD).
struct RefWord;

impl Rule for RefWord {
    fn code(&self) -> &'static str {
        "gost::ref-word"
    }
    fn clause(&self) -> &'static str {
        "пп. 6.8.3, 6.9.3, 6.10.4; PRD Q10"
    }
    fn summary(&self) -> &'static str {
        "перед ссылкой на таблицу, рисунок, формулу, приложение стоит соответствующее слово"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        walk::inline_seqs(&cx.doc.body, &mut |seq, _, _| {
            for (i, inline) in seq.iter().enumerate() {
                let Inline::Ref(r) = inline else { continue };
                let Some(target) = &r.target else { continue };
                let (stem, word) = match target.kind {
                    ObjectKind::Table => ("табл", "таблица"),
                    ObjectKind::Figure => ("рис", "рисунок"),
                    ObjectKind::Formula => ("формул", "формула"),
                    ObjectKind::Appendix => ("прилож", "приложение"),
                    ObjectKind::Section => continue,
                };
                let before = plain_text(&seq[..i]).to_lowercase();
                let window: String = before
                    .chars()
                    .rev()
                    .take(40)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                if !window.contains(stem) {
                    out.push(
                        Diagnostic::warning(
                            self.code(),
                            format!(
                                "ссылка @{} подставит только «{}»: перед ней нет слова «{word}»",
                                r.label.as_str(),
                                target.text
                            ),
                            r.span,
                        )
                        .with_note(format!(
                            "напишите слово в нужном падеже: «в {} @{}»",
                            word_case(target.kind),
                            r.label.as_str()
                        )),
                    );
                }
            }
        });
    }
}

fn word_case(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Table => "таблице",
        ObjectKind::Figure => "соответствии с рисунком",
        ObjectKind::Formula => "формуле",
        ObjectKind::Appendix => "приложении",
        ObjectKind::Section => "",
    }
}

/// Метки, на которые никто не ссылается.
struct UnusedLabel;

impl Rule for UnusedLabel {
    fn code(&self) -> &'static str {
        "gost::unused-label"
    }
    fn clause(&self) -> &'static str {
        "FR-8"
    }
    fn summary(&self) -> &'static str {
        "у каждой метки разделов, рисунков и формул есть ссылка (таблицы и приложения проверяют свои правила)"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        let used = referenced(cx);
        let mut report = |label: &str, span: Span| {
            if !used.contains(label) {
                out.push(Diagnostic::warning(
                    self.code(),
                    format!("на метку #{label} нет ссылок"),
                    span,
                ));
            }
        };
        walk::blocks(&cx.doc.body, &mut |block| match block {
            Block::Section(s) if !matches!(s.kind, SectionKind::Appendix(_)) => {
                if let Some(l) = &s.label {
                    report(l.as_str(), s.span);
                }
            }
            Block::Figure(f) => {
                if let Some(l) = &f.label {
                    report(l.as_str(), f.span);
                }
            }
            Block::Formula(f) => {
                if let Some(l) = &f.label {
                    report(l.as_str(), f.span);
                }
            }
            _ => {}
        });
    }
}

/// Математические знаки в тексте (п. 5.2.4).
struct MathSign;

impl Rule for MathSign {
    fn code(&self) -> &'static str {
        "gost::math-sign"
    }
    fn clause(&self) -> &'static str {
        "п. 5.2.4"
    }
    fn summary(&self) -> &'static str {
        "в тексте (кроме формул и таблиц) нет «-5», «+5», знаков сравнения без чисел, «%» и «№» без чисел, «⌀»"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        walk::inline_seqs(&cx.doc.body, &mut |seq, place, span| {
            if place != Place::Text {
                return;
            }
            let mut cursor = span.start;
            for text in texts(seq) {
                for (needle, message) in math_signs(text) {
                    let at = locate(cx.src, span, &needle, &mut cursor);
                    out.push(Diagnostic::warning(self.code(), message, at));
                }
            }
        });
    }
}

/// Лист регистрации изменений — последним листом (п. Б.5 ГОСТ Р 2.503-2023).
struct ChangeLogLast;

impl Rule for ChangeLogLast {
    fn code(&self) -> &'static str {
        "gost::change-log-last"
    }
    fn clause(&self) -> &'static str {
        "п. 5.1.8; п. Б.5 ГОСТ Р 2.503-2023"
    }
    fn summary(&self) -> &'static str {
        "лист регистрации изменений помещают последним листом документа"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        let body = &cx.doc.body;
        let is_log = |b: &Block<'_>| {
            matches!(b, Block::Section(s)
                if plain_text(&s.title).trim().to_lowercase() == "лист регистрации изменений")
        };
        let Some(pos) = body.iter().position(is_log) else {
            return;
        };
        if pos + 1 != body.len() {
            let Block::Section(s) = &body[pos] else {
                unreachable!()
            };
            out.push(
                Diagnostic::warning(
                    self.code(),
                    "лист регистрации изменений должен быть последним листом документа",
                    s.span,
                )
                .with_note(
                    "перенесите раздел `# Лист регистрации изменений {.unnumbered}` в конец",
                ),
            );
        }
    }
}

/// Текстовые куски последовательности (без кода и формул).
pub(crate) fn texts<'a>(seq: &'a [Inline<'_>]) -> Vec<&'a str> {
    let mut out = Vec::new();
    for inline in seq {
        match inline {
            Inline::Text(t) => out.push(t.as_ref()),
            Inline::Emph(c) | Inline::Strong(c) | Inline::Link { content: c, .. } => {
                out.extend(texts(c));
            }
            _ => {}
        }
    }
    out
}

/// Находит нарушения п. 5.2.4 в тексте: (фрагмент, сообщение).
fn math_signs(text: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let prev = |i: usize| i.checked_sub(1).map(|j| chars[j]);
    let next_non_space = |i: usize| chars[i + 1..].iter().copied().find(|c| !c.is_whitespace());
    let prev_non_space = |i: usize| {
        chars[..i]
            .iter()
            .rev()
            .copied()
            .find(|c| !c.is_whitespace())
    };
    let word_start = |i: usize| prev(i).is_none_or(|p| p.is_whitespace() || p == '(');
    for (i, &c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied();
        let next_digit = next.is_some_and(|n| n.is_ascii_digit());
        let fragment = |len: usize| {
            chars[i..(i + len).min(chars.len())]
                .iter()
                .collect::<String>()
        };
        match c {
            '-' | '−' if next_digit && word_start(i) => found.push((
                fragment(2),
                "знак «−» перед отрицательным значением в тексте: пишите «минус»".to_owned(),
            )),
            '+' if next_digit && word_start(i) => found.push((
                fragment(2),
                "знак «+» перед положительным значением в тексте: пишите «плюс»".to_owned(),
            )),
            '≤' | '≥' | '≠' | '<' | '>' | '='
                if !next_non_space(i).is_some_and(|n| n.is_ascii_digit()) =>
            {
                found.push((
                    fragment(1),
                    format!("знак «{c}» без числового значения в тексте: напишите словами"),
                ))
            }
            '%' if !prev_non_space(i).is_some_and(|p| p.is_ascii_digit()) => found.push((
                fragment(1),
                "знак «%» без числового значения в тексте: пишите «процент»".to_owned(),
            )),
            '№' if !next_non_space(i).is_some_and(|n| n.is_ascii_digit()) => found.push((
                fragment(1),
                "знак «№» без числового значения в тексте: пишите «номер»".to_owned(),
            )),
            '⌀' | 'Ø' => found.push((
                fragment(1),
                "знак диаметра в тексте: пишите «диаметр»".to_owned(),
            )),
            _ => {}
        }
    }
    found
}

/// Точное место фрагмента в исходнике внутри блока; если не нашёлся
/// (текст в исходнике записан иначе) — весь блок.
pub(crate) fn locate(src: &str, block: Span, needle: &str, cursor: &mut usize) -> Span {
    let hay = src.get(*cursor..block.end).unwrap_or("");
    match hay.find(needle) {
        Some(rel) => {
            let start = *cursor + rel;
            *cursor = start + needle.len();
            Span::new(start, start + needle.len())
        }
        None => block,
    }
}

#[cfg(test)]
mod tests {
    use rgost_core::Profile;

    /// Коды диагностик правил для документа (метаданные заполнены, чтобы не шуметь).
    fn codes(body: &str) -> Vec<&'static str> {
        let src = format!(
            "+++\n[document]\ndesignation = \"А.1\"\ntitle = \"Т\"\n[signatures]\ndeveloper = \"а\"\nchecker = \"б\"\nnorm_control = \"в\"\napprover = \"г\"\n+++\n\n{body}"
        );
        let mut parsed = rgost_parse::parse(&src);
        rgost_core::numbering::number(&mut parsed.document, &Profile::default());
        let mut codes: Vec<_> = crate::lint(&parsed.document, &src)
            .into_iter()
            .map(|d| d.code)
            .collect();
        codes.dedup();
        codes
    }

    fn assert_clean(body: &str) {
        assert_eq!(codes(body), Vec::<&str>::new(), "{body}");
    }

    #[test]
    fn metadata() {
        let mut parsed = rgost_parse::parse("# Раздел\n");
        rgost_core::numbering::number(&mut parsed.document, &Profile::default());
        let diags = crate::lint(&parsed.document, "# Раздел\n");
        let meta: Vec<_> = diags
            .iter()
            .filter(|d| d.code == "gost::metadata")
            .collect();
        assert_eq!(meta.len(), 3, "designation, title, подписи: {meta:?}");
        assert_clean("# Раздел\n");
    }

    #[test]
    fn heading_period() {
        assert_eq!(codes("# Раздел.\n"), ["gost::heading-period"]);
        assert_clean("# Раздел. Второе предложение\n");
    }

    #[test]
    fn heading_capital() {
        assert_eq!(codes("# раздел\n"), ["gost::heading-capital"]);
        assert_clean("# 1С-интеграция\n");
    }

    #[test]
    fn heading_level() {
        assert_eq!(codes("# Раздел\n\n### Пункт\n"), ["gost::heading-level"]);
        assert_eq!(codes("## Сразу подраздел\n"), ["gost::heading-level"]);
        assert_clean("# Раздел\n\n## Подраздел\n\n### Пункт\n");
    }

    const TABLE: &str = "Table: Т {#tbl:t}\n\n| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n";

    #[test]
    fn table_ref() {
        assert_eq!(codes(&format!("# Р\n\n{TABLE}")), ["gost::table-ref"]);
        assert_eq!(
            codes("# Р\n\n| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n"),
            ["gost::table-ref"]
        );
        assert_clean(&format!("# Р\n\nСм. таблицу @tbl:t.\n\n{TABLE}"));
    }

    #[test]
    fn table_size() {
        assert_eq!(
            codes("# Р\n\nВ таблице @tbl:t.\n\nTable: Т {#tbl:t}\n\n| a |\n|---|\n| 1 |\n| 2 |\n"),
            ["gost::table-size"],
            "одна графа"
        );
        assert_eq!(
            codes(
                "# Р\n\nВ таблице @tbl:t.\n\nTable: Т {#tbl:t}\n\n| a | b |\n|---|---|\n| 1 | 2 |\n"
            ),
            ["gost::table-size"],
            "одна строка"
        );
        assert_clean(&format!("# Р\n\nВ таблице @tbl:t.\n\n{TABLE}"));
    }

    #[test]
    fn figure_ref() {
        assert_eq!(
            codes("# Р\n\n![Схема](a.png){#fig:a}\n"),
            ["gost::figure-ref", "gost::unused-label"]
        );
        assert_eq!(codes("# Р\n\n![Схема](a.png)\n"), ["gost::figure-ref"]);
        assert_clean("# Р\n\nНа рисунке @fig:a.\n\n![Схема](a.png){#fig:a}\n");
    }

    #[test]
    fn appendix_ref() {
        assert_eq!(
            codes("# Р\n\n# П {.appendix status=справочное #app:a}\n"),
            ["gost::appendix-ref"]
        );
        assert_clean("# Р\n\nВ приложении @app:a.\n\n# П {.appendix status=справочное #app:a}\n");
    }

    #[test]
    fn appendix_order() {
        let body = "# Р\n\nСм. приложение @app:b и приложение @app:a.\n\n\
            # А {.appendix status=справочное #app:a}\n\n# Б {.appendix status=справочное #app:b}\n";
        assert_eq!(codes(body), ["gost::appendix-order"]);
        assert_clean(
            "# Р\n\nСм. приложение @app:a и приложение @app:b.\n\n\
            # А {.appendix status=справочное #app:a}\n\n# Б {.appendix status=справочное #app:b}\n",
        );
    }

    #[test]
    fn ref_word() {
        assert_eq!(
            codes(&format!("# Р\n\nДанные в @tbl:t.\n\n{TABLE}")),
            ["gost::ref-word"]
        );
        // слово может стоять через одну ссылку: «в таблицах @tbl:a и @tbl:b»
        assert_clean(&format!(
            "# Р\n\nВ таблицах @tbl:t и @tbl:u.\n\n{TABLE}\nTable: У {{#tbl:u}}\n\n| b | c |\n|---|---|\n| 2 | 3 |\n| 4 | 5 |\n"
        ));
        // ссылка на раздел — без слова
        assert_clean("# Р {#sec:r}\n\nСм. @sec:r.\n");
    }

    #[test]
    fn unused_label() {
        assert_eq!(codes("# Р {#sec:r}\n"), ["gost::unused-label"]);
        assert_eq!(codes("# Р\n\n$$ a $$ {#eq:a}\n"), ["gost::unused-label"]);
        assert_clean("# Р {#sec:r}\n\nСм. @sec:r.\n");
    }

    #[test]
    fn math_sign() {
        for bad in [
            "Температура -5 °C.",
            "Давление +3 кПа.",
            "Если a > b.",
            "Доля в % от общего.",
            "Укажите № договора.",
            "Отверстие ⌀ 10.",
        ] {
            assert_eq!(
                codes(&format!("# Р\n\n{bad}\n")),
                ["gost::math-sign"],
                "{bad}"
            );
        }
        assert_clean(
            "# Р\n\nОт минус 5 до плюс 10, не менее 10 %, № 42, диапазон 10-20, $x > y$, `a = b`.\n",
        );
        // в таблицах знаки допустимы
        assert_clean(
            "# Р\n\nВ таблице @tbl:t.\n\nTable: Т {#tbl:t}\n\n| t | u |\n|---|---|\n| -5 | 1 |\n| 2 | 3 |\n",
        );
    }

    #[test]
    fn change_log_last() {
        let log = "# Лист регистрации изменений {.unnumbered}\n";
        assert_eq!(
            codes(&format!("{log}\n# Раздел\n")),
            ["gost::change-log-last"]
        );
        assert_clean(&format!("# Раздел\n\n{log}"));
    }

    #[test]
    fn math_sign_points_to_exact_place() {
        let body = "# Р\n\nНормально. Температура -5 °C.\n";
        let src = format!(
            "+++\n[document]\ndesignation = \"А\"\ntitle = \"Т\"\n[layout]\nframe = false\n+++\n\n{body}"
        );
        let mut parsed = rgost_parse::parse(&src);
        rgost_core::numbering::number(&mut parsed.document, &Profile::default());
        let d = crate::lint(&parsed.document, &src)
            .into_iter()
            .find(|d| d.code == "gost::math-sign")
            .unwrap();
        assert_eq!(&src[d.span.start..d.span.end], "-5");
        assert_eq!(d.clause, Some("п. 5.2.4"));
    }
}
