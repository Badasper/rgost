//! Правила гигиены текста: `text::*`.
//!
//! Это не требования ГОСТ Р 2.105-2019, а защита от мусора, который попадает
//! в исходник при копировании из Word, терминала и браузера: управляющие и
//! невидимые символы, переключатели направления письма, испорченная
//! кодировка, чужие переводы строк, латиница в русских словах. Такой мусор не
//! виден в редакторе, но ломает разбор, поиск, переносы и печать. Поэтому
//! правила отделены префиксом `text::`, а в пункте указано FR-41, а не ГОСТ.
//! Все они — предупреждения: сборку не останавливают.

use rgost_core::chars::{self, Kind, describe};
use rgost_core::diag::{Diagnostic, Span};
use rgost_core::ir::Block;

use crate::rules::{locate, texts};
use crate::walk;
use crate::{Context, Rule};

/// Пункт для всех правил гигиены.
const CLAUSE: &str = "FR-41 (гигиена текста, не ГОСТ)";

/// Сколько мест одного правила показывать по отдельности; остальные
/// сводятся в одно замечание «и ещё N».
const MAX_REPORTS: usize = 20;

/// Подряд идущие одинаковые символы исходника: место, символ, сколько раз подряд.
type Run = (Span, char, usize);

/// Что нашлось в исходнике за один проход — для правил `text::*`.
///
/// Раньше каждое правило обходило исходник заново (`runs` на правило, всего
/// семь проходов): на документе в 60 страниц это было почти всё время `check`.
pub(crate) struct Findings {
    control: Vec<Run>,
    invisible: Vec<Run>,
    bidi: Vec<Run>,
    broken: Vec<Run>,
    line_separator: Vec<Run>,
    lone_combining: Vec<Run>,
}

impl Findings {
    /// Один проход по исходнику: раскладывает «мусорные» символы по видам.
    pub(crate) fn scan(src: &str) -> Self {
        let mut f = Self {
            control: Vec::new(),
            invisible: Vec::new(),
            bidi: Vec::new(),
            broken: Vec::new(),
            line_separator: Vec::new(),
            lone_combining: Vec::new(),
        };
        let mut prev: Option<char> = None;
        for (start, c) in src.char_indices() {
            let end = start + c.len_utf8();
            match chars::kind(c) {
                Some(Kind::Control) => push_run(&mut f.control, start, end, c),
                // BOM в начале файла законен: его оставляют редакторы Windows.
                Some(Kind::Invisible) if !(start == 0 && c == '\u{feff}') => {
                    push_run(&mut f.invisible, start, end, c);
                }
                Some(Kind::Bidi) => push_run(&mut f.bidi, start, end, c),
                Some(Kind::Broken) => push_run(&mut f.broken, start, end, c),
                Some(Kind::LineSeparator) => push_run(&mut f.line_separator, start, end, c),
                Some(Kind::Invisible) | None => {}
            }
            if is_combining(c) {
                let attached = prev.is_some_and(|p| is_letter_or_digit(p) || is_combining(p));
                if !attached {
                    push_run(&mut f.lone_combining, start, end, c);
                }
            }
            prev = Some(c);
        }
        f
    }
}

/// Дописывает место в набор, приклеивая его к предыдущему, если символ тот же
/// и стоит вплотную.
fn push_run(out: &mut Vec<Run>, start: usize, end: usize, c: char) {
    match out.last_mut() {
        Some((span, prev, n)) if *prev == c && span.end == start => {
            span.end = end;
            *n += 1;
        }
        _ => out.push((Span::new(start, end), c, 1)),
    }
}

/// Дописывает замечания по местам, не больше [`MAX_REPORTS`] штук.
fn push_capped<T>(
    out: &mut Vec<Diagnostic>,
    code: &'static str,
    found: &[T],
    span: impl Fn(&T) -> Span,
    make: impl Fn(&T) -> Diagnostic,
) {
    for (i, item) in found.iter().enumerate() {
        if i == MAX_REPORTS {
            out.push(Diagnostic::warning(
                code,
                format!("и ещё {} таких мест", found.len() - MAX_REPORTS),
                span(item),
            ));
            break;
        }
        out.push(make(item));
    }
}

/// «пробел нулевой ширины (U+200B)», для повторов — «… ×3».
fn what(c: char, n: usize) -> String {
    match n {
        1 => describe(c),
        n => format!("{} ×{n}", describe(c)),
    }
}

/// Правило «символы такого-то вида в исходнике» по готовому набору мест.
fn report_runs(
    out: &mut Vec<Diagnostic>,
    code: &'static str,
    found: &[Run],
    message: &str,
    note: impl Fn(char) -> &'static str,
) {
    push_capped(
        out,
        code,
        found,
        |(span, ..)| *span,
        |&(span, c, n)| {
            Diagnostic::warning(code, format!("{message}: {}", what(c, n)), span).with_note(note(c))
        },
    );
}

/// Управляющие символы C0 и C1, кроме табуляции и переводов строк.
pub struct ControlChar;

impl Rule for ControlChar {
    fn code(&self) -> &'static str {
        "text::control-char"
    }
    fn clause(&self) -> &'static str {
        CLAUSE
    }
    fn summary(&self) -> &'static str {
        "в исходнике нет управляющих символов (NUL, ESC, DEL, C1, вертикальной табуляции, перевода страницы)"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        report_runs(
            out,
            self.code(),
            &cx.findings().control,
            "управляющий символ",
            |c| match c {
                '\x0b' | '\x0c' => {
                    "в Markdown это не перевод строки и не разрыв страницы: удалите символ"
                }
                '\u{85}' => "Markdown не считает его переводом строки: замените обычным",
                '\x1b' => "это код цвета терминала, попавший при копировании вывода: удалите его",
                _ => "в PDF его не видно, а текст вокруг может разорваться: удалите его",
            },
        );
    }
}

/// Невидимые символы форматирования: нулевой ширины, мягкий перенос, BOM.
pub struct InvisibleChar;

impl Rule for InvisibleChar {
    fn code(&self) -> &'static str {
        "text::invisible-char"
    }
    fn clause(&self) -> &'static str {
        CLAUSE
    }
    fn summary(&self) -> &'static str {
        "в исходнике нет невидимых символов: нулевой ширины, мягкого переноса, BOM не в начале файла"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        report_runs(
            out,
            self.code(),
            &cx.findings().invisible,
            "невидимый символ",
            |c| match c {
                '\u{ad}' => {
                    "rgost расставляет переносы сам; если это намеренная подсказка переноса, \
                     отключите правило: <!-- rgost-allow: text::invisible-char -->"
                }
                '\u{feff}' => {
                    "BOM бывает только в начале файла, здесь он остался от склейки текстов: удалите его"
                }
                _ => {
                    "его не видно, но он мешает поиску, переносам и проверке орфографии: удалите его"
                }
            },
        );
    }
}

/// Переключатели направления письма (Trojan Source).
pub struct Bidi;

impl Rule for Bidi {
    fn code(&self) -> &'static str {
        "text::bidi"
    }
    fn clause(&self) -> &'static str {
        CLAUSE
    }
    fn summary(&self) -> &'static str {
        "в исходнике нет переключателей направления письма (U+202A–U+202E, U+2066–U+2069, U+200E, U+200F)"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        report_runs(
            out,
            self.code(),
            &cx.findings().bidi,
            "переключатель направления письма",
            |_| {
                "он переставляет текст на экране, и видимое расходится с напечатанным; \
                 в русском тексте он не нужен: удалите его"
            },
        );
    }
}

/// Признаки испорченного текста: U+FFFD, частная область, несимволы.
pub struct BrokenChar;

impl Rule for BrokenChar {
    fn code(&self) -> &'static str {
        "text::broken-char"
    }
    fn clause(&self) -> &'static str {
        CLAUSE
    }
    fn summary(&self) -> &'static str {
        "в исходнике нет символа замены U+FFFD, символов частной области и несимволов Юникода"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        push_capped(
            out,
            self.code(),
            &cx.findings().broken,
            |(span, ..)| *span,
            |&(span, c, n)| {
                let what = what(c, n);
                let (message, note) = match c {
                    '\u{fffd}' => (
                        format!("символ замены {what}: текст испорчен при перекодировке"),
                        "найдите исходный текст и вставьте его заново",
                    ),
                    '\u{e000}'..='\u{f8ff}' | '\u{f0000}'.. => (
                        format!(
                            "символ частной области {what}: его нет в шрифте, в PDF будет пустой квадрат"
                        ),
                        "обычно это значок шрифта Symbol или Wingdings из Word: замените его обычным символом",
                    ),
                    _ => (
                        format!("несимвол Юникода {what}: такого символа не существует"),
                        "удалите его",
                    ),
                };
                Diagnostic::warning(self.code(), message, span).with_note(note)
            },
        );
    }
}

/// Комбинирующий знак (ударение, тильда…) — без буквы перед ним.
pub struct LoneCombining;

impl Rule for LoneCombining {
    fn code(&self) -> &'static str {
        "text::lone-combining"
    }
    fn clause(&self) -> &'static str {
        CLAUSE
    }
    fn summary(&self) -> &'static str {
        "комбинирующие знаки (ударение и т. п.) стоят сразу после буквы"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        push_capped(
            out,
            self.code(),
            &cx.findings().lone_combining,
            |(span, ..)| *span,
            |&(span, c, _)| {
                Diagnostic::warning(
                    self.code(),
                    format!(
                        "комбинирующий знак {} без буквы: он сядет на пробел или знак рядом",
                        describe(c)
                    ),
                    span,
                )
                .with_note("удалите его или поставьте сразу после буквы")
            },
        );
    }
}

/// Буква алфавита, смесь которых ищет [`mixed_script`]: латиница (ASCII и
/// расширенная) и кириллица.
///
/// `char::is_alphabetic` для не-ASCII уходит в `lookup_slow` — на русском тексте
/// это треть времени `check`. Другие алфавиты в смесь не входят, поэтому для
/// остальных символов таблицы Юникода не нужны.
fn is_word_letter(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '\u{400}'..='\u{4ff}' | '\u{c0}'..='\u{24f}')
}

/// Буква или цифра прямо перед комбинирующим знаком: ударение «сядет» на неё.
/// Для латиницы и кириллицы — без таблиц Юникода, для прочих алфавитов — как есть.
fn is_letter_or_digit(c: char) -> bool {
    match c {
        c if c.is_ascii() => c.is_ascii_alphanumeric(),
        // кириллица: буквы U+0400–U+0482 и U+048A–U+052F
        '\u{400}'..='\u{482}' | '\u{48a}'..='\u{52f}' => true,
        // расширенная латиница, кроме знаков × (U+00D7) и ÷ (U+00F7)
        '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}' | '\u{f8}'..='\u{24f}' => true,
        c => c.is_alphanumeric(),
    }
}

/// Комбинирующие диакритические знаки.
fn is_combining(c: char) -> bool {
    matches!(c,
        '\u{300}'..='\u{36f}'
        | '\u{1ab0}'..='\u{1aff}'
        | '\u{1dc0}'..='\u{1dff}'
        | '\u{20d0}'..='\u{20ff}'
        | '\u{fe20}'..='\u{fe2f}')
}

/// Переводы строк: одиночный CR, смесь CRLF и LF, U+2028 и U+2029.
pub struct LineEnding;

impl Rule for LineEnding {
    fn code(&self) -> &'static str {
        "text::line-ending"
    }
    fn clause(&self) -> &'static str {
        CLAUSE
    }
    fn summary(&self) -> &'static str {
        "переводы строк одного вида (LF или CRLF), без одиночного CR и разделителей U+2028, U+2029"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        let code = self.code();
        let src = cx.src;
        let bytes = src.as_bytes();
        let (mut lf, mut crlf, mut lone_cr) = (Vec::new(), Vec::new(), Vec::new());
        for (i, &b) in bytes.iter().enumerate() {
            match b {
                b'\n' if i > 0 && bytes[i - 1] == b'\r' => crlf.push(i - 1),
                b'\n' => lf.push(i),
                b'\r' if bytes.get(i + 1) != Some(&b'\n') => lone_cr.push(i),
                _ => {}
            }
        }
        if let Some(&first) = lone_cr.first() {
            out.push(
                Diagnostic::warning(
                    code,
                    format!(
                        "одиночный CR (U+000D) вместо перевода строки — строк с ним: {}; \
                         с ним не распознаются метаданные `+++` и блоки `:::`",
                        lone_cr.len()
                    ),
                    Span::new(first, first + 1),
                )
                .with_note(
                    "так сохраняли файлы старые Mac OS: сохраните файл с переводами строк LF",
                ),
            );
        }
        if !lf.is_empty() && !crlf.is_empty() {
            // место — первая строка, отличная от большинства
            let (minority, len) = if crlf.len() < lf.len() {
                (&crlf, 2)
            } else {
                (&lf, 1)
            };
            let at = minority[0];
            out.push(
                Diagnostic::warning(
                    code,
                    format!(
                        "переводы строк смешаны: CRLF — {}, LF — {}",
                        crlf.len(),
                        lf.len()
                    ),
                    Span::new(at, at + len),
                )
                .with_note(
                    "разбору это не мешает, но git и редакторы покажут лишние правки: \
                     сохраните файл с одним видом переводов строк",
                ),
            );
        }
        report_runs(
            out,
            code,
            &cx.findings().line_separator,
            "Markdown не считает переводом строки",
            |_| "замените его обычным переводом строки (новый абзац — пустая строка)",
        );
    }
}

/// Латинские буквы в русском слове и наоборот: «Pаздел» с латинской P.
pub struct MixedScript;

impl Rule for MixedScript {
    fn code(&self) -> &'static str {
        "text::mixed-script"
    }
    fn clause(&self) -> &'static str {
        CLAUSE
    }
    fn summary(&self) -> &'static str {
        "в одном слове не смешаны кириллица и латиница (похожие буквы «а», «о», «р», «с» …)"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        let mut found = Vec::new();
        walk::inline_seqs(&cx.doc.body, &mut |seq, _, span| {
            let mut cursor = span.start;
            for text in texts(seq) {
                for word in text.split(|c: char| !is_word_letter(c)) {
                    if let Some(message) = mixed_script(word) {
                        found.push((locate(cx.src, span, word, &mut cursor), message));
                    }
                }
            }
        });
        push_capped(
            out,
            self.code(),
            &found,
            |(span, _)| *span,
            |(span, message)| {
                Diagnostic::warning(self.code(), message.clone(), *span).with_note(
                    "похожие буквы другого алфавита не видны глазу, но ломают поиск, \
                     переносы и проверку орфографии: наберите слово заново",
                )
            },
        );
    }
}

/// Сообщение для слова со смесью кириллицы и латиницы; `None` — смеси нет.
fn mixed_script(word: &str) -> Option<String> {
    let cyrillic = |c: char| matches!(c, '\u{400}'..='\u{4ff}');
    let latin = |c: char| c.is_ascii_alphabetic() || matches!(c, '\u{c0}'..='\u{24f}');
    let n_cyr = word.chars().filter(|&c| cyrillic(c)).count();
    let n_lat = word.chars().filter(|&c| latin(c)).count();
    if n_cyr == 0 || n_lat == 0 {
        return None;
    }
    let (which, is_minor): (&str, &dyn Fn(char) -> bool) = if n_lat <= n_cyr {
        ("латинские буквы среди русских", &latin)
    } else {
        ("русские буквы среди латинских", &cyrillic)
    };
    let mut letters: Vec<char> = word.chars().filter(|&c| is_minor(c)).collect();
    letters.dedup();
    let letters: Vec<String> = letters.iter().map(|c| format!("«{c}»")).collect();
    Some(format!("в слове «{word}» {which}: {}", letters.join(", ")))
}

/// Строка с отступом в 4 пробела или табуляцией — в Markdown это листинг.
pub struct IndentedCode;

impl Rule for IndentedCode {
    fn code(&self) -> &'static str {
        "text::indented-code"
    }
    fn clause(&self) -> &'static str {
        CLAUSE
    }
    fn summary(&self) -> &'static str {
        "листинги оформлены явно (```), а не отступом в 4 пробела или табуляцией"
    }
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>) {
        let mut found = Vec::new();
        walk::blocks(&cx.doc.body, &mut |block| {
            let Block::Code(code) = block else { return };
            let text = cx.src.get(code.span.start..code.span.end).unwrap_or("");
            let fenced = ["```", "~~~"]
                .iter()
                .any(|f| text.trim_start().starts_with(f));
            if !fenced {
                found.push(code.span);
            }
        });
        push_capped(
            out,
            self.code(),
            &found,
            |span| *span,
            |&span| {
                Diagnostic::warning(
                    self.code(),
                    "строка с отступом в 4 пробела или табуляцией стала листингом, а не абзацем",
                    span,
                )
                .with_note(
                    "уберите отступ — абзацный отступ rgost ставит сам; \
                 если это и правда листинг, оформите его явно: ```",
                )
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use rgost_core::Profile;

    /// Замечания правил `text::*` для документа (кода и сообщения).
    fn diags(body: &str) -> Vec<rgost_core::diag::Diagnostic> {
        let mut parsed = rgost_parse::parse(body);
        rgost_core::numbering::number(&mut parsed.document, &Profile::default());
        crate::lint(&parsed.document, body)
            .into_iter()
            .filter(|d| d.code.starts_with("text::"))
            .collect()
    }

    fn codes(body: &str) -> Vec<&'static str> {
        let mut codes: Vec<_> = diags(body).into_iter().map(|d| d.code).collect();
        codes.dedup();
        codes
    }

    fn assert_clean(body: &str) {
        assert_eq!(codes(body), Vec::<&str>::new(), "{body:?}");
    }

    /// Обычный русский текст с законной типографикой: неразрывные и узкие
    /// пробелы, ударение, табуляция в листинге, CRLF во всём файле.
    const GOOD: &str = "# Раздел\n\nНе менее 10\u{a0}%, № 42, 5\u{202f}мм, за\u{301}мок, PDF-файл, Wi-Fi.\n\n```\n\tкод\n```\n";

    #[test]
    fn control_char() {
        let d = diags("# Раздел\n\nТекст\x1b[31m красный\x07.\n");
        assert_eq!(d.len(), 2, "{d:?}");
        assert_eq!(d[0].code, "text::control-char");
        assert!(d[0].message.contains("U+001B"), "{}", d[0].message);
        assert_eq!(
            codes("# Раздел\n\nА\x0bБ\u{85}\0\n"),
            ["text::control-char"]
        );
        assert_clean(GOOD);
    }

    #[test]
    fn invisible_char() {
        assert_eq!(
            codes("# Раз\u{200b}дел\n\nТекст\u{2060} и мяг\u{ad}кий\u{feff}.\n"),
            ["text::invisible-char"]
        );
        // BOM в начале файла — норма
        assert_clean(&format!("\u{feff}{GOOD}"));
    }

    #[test]
    fn repeated_chars_are_one_place() {
        let d = diags(&format!("# Раздел\n\nТекст{}.\n", "\u{200b}".repeat(5)));
        assert_eq!(d.len(), 1);
        assert!(d[0].message.ends_with("×5"), "{}", d[0].message);
    }

    #[test]
    fn many_places_are_capped() {
        let body = format!("# Раздел\n\n{}\n", "а\u{200b} ".repeat(50));
        let d = diags(&body);
        assert_eq!(d.len(), super::MAX_REPORTS + 1);
        assert_eq!(d.last().unwrap().message, "и ещё 30 таких мест");
    }

    #[test]
    fn bidi() {
        assert_eq!(
            codes("# Раздел\n\nЦена \u{202e}001\u{202c} руб.\n"),
            ["text::bidi"]
        );
        assert_eq!(codes("# Раздел\n\n\u{2067}текст\u{2069}\n"), ["text::bidi"]);
        assert_clean(GOOD);
    }

    #[test]
    fn broken_char() {
        assert_eq!(
            codes("# Раздел\n\nКодировка \u{fffd}\u{fffd} сломана.\n"),
            ["text::broken-char"]
        );
        assert_eq!(
            codes("# Раздел\n\nЗначок \u{f0b7} из Word.\n"),
            ["text::broken-char"]
        );
        assert_clean(GOOD);
    }

    #[test]
    fn lone_combining() {
        assert_eq!(
            codes("# Раздел\n\nУдарение \u{301}отдельно.\n"),
            ["text::lone-combining"]
        );
        assert_clean(GOOD);
    }

    #[test]
    fn line_ending() {
        assert_eq!(codes("# Раздел\r\rТекст.\r"), ["text::line-ending"]);
        assert_eq!(codes("# Раздел\r\n\nТекст.\n"), ["text::line-ending"]);
        assert_eq!(
            codes("# Раздел\n\nСтрока\u{2028}ещё.\n"),
            ["text::line-ending"]
        );
        assert_clean(&GOOD.replace('\n', "\r\n"));
        assert_clean(GOOD);
    }

    #[test]
    fn mixed_script() {
        // латинская P и латинская o
        let d = diags("# Pаздел\n\nСoстав данных.\n");
        assert_eq!(d.len(), 2, "{d:?}");
        assert_eq!(
            d[0].message,
            "в слове «Pаздел» латинские буквы среди русских: «P»"
        );
        assert_eq!(
            &"# Pаздел\n\nСoстав данных.\n"[d[1].span.start..d[1].span.end],
            "Сoстав"
        );
        assert_eq!(codes("# Раздел\n\nФайл Wоrd.\n"), ["text::mixed-script"]);
        // в коде и формулах смесь не ищется
        assert_clean("# Раздел\n\nКод `Pаздел` и $x_а$.\n");
        assert_clean(GOOD);
    }

    #[test]
    fn indented_code() {
        assert_eq!(
            codes("# Раздел\n\n\tАбзац с табуляцией.\n"),
            ["text::indented-code"]
        );
        assert_eq!(
            codes("# Раздел\n\n    Абзац с отступом.\n"),
            ["text::indented-code"]
        );
        assert_clean(GOOD);
    }
}
