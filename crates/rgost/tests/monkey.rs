//! «Глупая обезьяна»: мусор во входе не роняет rgost, а замечания `check`
//! остаются читаемыми.
//!
//! Генератор детерминированный (SplitMix64 с фиксированным зерном): упавший
//! случай воспроизводится по номеру, без новых зависимостей. proptest дал бы
//! сжатие примеров, но мутации здесь короткие и печатаются целиком — сжимать
//! нечего, а лишняя зависимость тяжелее пользы.

use std::path::Path;

use rgost::{CheckReport, Engine, LineIndex};

const REFERENCE: &str = include_str!("../../../tests/reference/document.md");

/// Путь для сообщений и поиска изображений: рисунок эталона находится.
const PATH: &str = "../../tests/reference/document.md";

/// SplitMix64: маленький и с хорошим распределением, для тестов хватает.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Число из `0..n`.
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// Мусор по классам: управляющие символы, переводы строк, невидимые и
/// «похожие» символы, обрывки разметки.
const GARBAGE: &[&str] = &[
    // C0, DEL, C1
    "\0",
    "\x07",
    "\x1b[31m",
    "\x7f",
    "\u{80}",
    "\u{85}",
    "\u{9b}",
    "\u{9f}",
    "\t",
    "\t\t#",
    // переводы строк
    "\r\n",
    "\r",
    "\n\r",
    "\u{2028}",
    "\u{2029}",
    "\x0b",
    "\x0c",
    // невидимые и похожие
    "\u{feff}",
    "\u{200b}",
    "\u{200c}",
    "\u{200d}",
    "\u{2060}",
    "\u{ad}",
    "\u{a0}",
    "\u{202f}",
    "\u{2009}",
    "\u{202a}",
    "\u{202b}",
    "\u{202c}",
    "\u{202d}",
    "\u{202e}",
    "\u{2066}",
    "\u{2067}",
    "\u{2068}",
    "\u{2069}",
    "\u{fffd}",
    "\u{e000}",
    "\u{f8ff}",
    "\u{10ffff}",
    "\u{301}",
    " \u{301}\u{302}\u{303}",
    "Pаздел",
    "сoстав",
    // обрывки разметки
    "+++",
    "\n+++\n",
    "+++\n[document\n",
    "$",
    "$$",
    "\n$$ x \n",
    "```",
    "\n```rust\n",
    "~~~",
    "[",
    "](",
    "![",
    "![](",
    "{#",
    "{#}",
    "{.}",
    "{#a #b}",
    "{k=\"",
    "{.appendix status=}",
    "@",
    "@tbl:",
    "@eq:нет",
    "[^",
    "[^x]",
    "[^x]:",
    "\n:::\n",
    "\n::: note\n",
    "\n::::::::: {.where\n",
    "<!--",
    "<!-- rgost-allow: -->",
    "<div>",
    "\n# \n",
    "\n######## Слишком глубоко\n",
    "\n| a |\n|",
    "\n|---|\n",
    "\nTable:\n",
    "\nTable: {#tbl:}\n",
    "*",
    "**",
    "_",
    "^",
    "~",
    "\\",
    "`",
    "\n> > > >\n",
    "\n1. \n   - \n     1. \n",
    "&#0;",
    "&#x202e;",
    "&nbsp;",
];

/// Вставить мусор в случайное место (по границе символа).
fn insert(rng: &mut Rng, src: &mut String, piece: &str) {
    let at = char_boundary(src, rng.below(src.len() + 1));
    src.insert_str(at, piece);
}

fn char_boundary(s: &str, mut i: usize) -> usize {
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Одна случайная мутация документа.
fn mutate(rng: &mut Rng, src: &mut String) {
    match rng.below(8) {
        0..=3 => {
            let piece = *rng.pick(GARBAGE);
            insert(rng, src, piece);
        }
        4 => {
            // заменить переводы строк
            let to = *rng.pick(&["\r\n", "\r", "\u{2028}", "\u{85}", "\n\n"]);
            *src = src.replace('\n', to);
        }
        5 => {
            // вырезать кусок
            let a = char_boundary(src, rng.below(src.len() + 1));
            let b = char_boundary(src, (a + rng.below(64)).min(src.len()));
            src.replace_range(a..b, "");
        }
        6 => {
            // повторить случайный символ или кусок мусора много раз
            let piece = rng.pick(GARBAGE).repeat(1 + rng.below(200));
            insert(rng, src, &piece);
        }
        _ => {
            // обрезать документ
            let at = char_boundary(src, rng.below(src.len() + 1));
            src.truncate(at);
        }
    }
}

/// Символы, которых не должно быть в тексте замечаний: их не видно,
/// они ломают вывод терминала или переставляют текст.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{fffd}'
            | '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..)
}

/// Инварианты отчёта: места в пределах исходника, строки и столбцы
/// существуют, в сообщениях нет скрытых символов.
fn assert_readable(case: &str, report: &CheckReport) {
    let src = report.source.as_str();
    let index = LineIndex::new(src);
    let lines = index.line_count();
    for d in &report.diagnostics {
        let span = d.span;
        assert!(
            span.start <= span.end && span.end <= src.len(),
            "{case}: место {span:?} вне исходника ({} байт): {d:?}",
            src.len()
        );
        assert!(
            src.is_char_boundary(span.start) && src.is_char_boundary(span.end),
            "{case}: место {span:?} режет символ: {d:?}"
        );
        for offset in [span.start, span.end] {
            let (line, col) = index.line_col(offset);
            assert!(
                (1..=lines).contains(&line),
                "{case}: строка {line} из {lines}: {d:?}"
            );
            assert!(
                col >= 1 && col <= index.line_len(line) + 1,
                "{case}: столбец {col} в строке {line}: {d:?}"
            );
        }
        for text in std::iter::once(&d.message).chain(&d.note) {
            assert!(!text.is_empty(), "{case}: пустое сообщение: {d:?}");
            if let Some(c) = text.chars().find(|&c| hidden(c)) {
                panic!(
                    "{case}: в замечании скрытый символ U+{:04X}: {d:?}",
                    c as u32
                );
            }
        }
    }
    // отчёты целиком тоже собираются
    let _ = report.to_text();
    let _ = report.to_json();
}

fn check(case: &str, src: &str) -> CheckReport {
    let report = rgost::check_source(Path::new(PATH), src);
    assert_readable(case, &report);
    report
}

/// Вёрстка обоими движками: без паники, замечания вёрстки тоже читаемы.
fn render(case: &str, src: &str) {
    for engine in [Engine::Typst, Engine::Native] {
        if let Ok(preview) = rgost::preview(Path::new(PATH), src, engine) {
            assert_readable(&format!("{case} ({engine:?})"), &preview.report);
            assert!(preview.paged.page_count() > 0, "{case}: нет страниц");
        }
    }
}

#[test]
fn reference_is_clean() {
    let report = check("эталон", REFERENCE);
    assert_eq!(report.summary(), "ошибок: 0, предупреждений: 0");
}

/// Каждый кусок мусора по отдельности — в начале, в середине абзаца, в
/// заголовке, в метаданных и в конце.
#[test]
fn each_garbage_piece_alone() {
    let anchors = [
        0,
        REFERENCE.find("Полное наименование").unwrap(),
        REFERENCE.find("Общие положения").unwrap(),
        REFERENCE.find("Система учёта").unwrap(),
        REFERENCE.find("| Номер").unwrap(),
        REFERENCE.find("C = ").unwrap(),
        REFERENCE.len(),
    ];
    for (i, piece) in GARBAGE.iter().enumerate() {
        for &at in &anchors {
            let mut src = REFERENCE.to_owned();
            src.insert_str(at, piece);
            check(&format!("мусор #{i} {piece:?} @{at}"), &src);
        }
    }
}

/// Документы целиком из мусора.
#[test]
fn degenerate_documents() {
    let deep_list: String = (0..300)
        .map(|i| format!("{}- п\n", "  ".repeat(i)))
        .collect();
    let deep_quote = format!("{} цитата\n", ">".repeat(500));
    let deep_div = "::: note\n".repeat(300);
    let long_line = "слово ".repeat(20_000);
    let long_word = "ы".repeat(5_000);
    let cases: Vec<(&str, String)> = vec![
        ("пустой", String::new()),
        ("пробелы", "   \t  \n \n\t".into()),
        ("переводы строк", "\n\r\n\r\u{2028}\u{2029}\u{85}".into()),
        ("только BOM", "\u{feff}".into()),
        ("BOM и метаданные", format!("\u{feff}{REFERENCE}")),
        ("нулевые байты", "\0".repeat(1000)),
        ("C1", ('\u{80}'..='\u{9f}').collect()),
        ("только +++", "+++".into()),
        (
            "незакрытые метаданные",
            "+++\n[document]\ntitle = \"".into(),
        ),
        ("незакрытый код", "# Р\n\n```\nкод".into()),
        ("незакрытая формула", "# Р\n\n$$ x = ".into()),
        ("глубокий список", deep_list),
        ("глубокая цитата", deep_quote),
        ("глубокие блоки", deep_div),
        ("длинная строка", long_line),
        ("длинное слово", long_word),
        ("длинная строка для вёрстки", "слово ".repeat(1_500)),
        ("CRLF", REFERENCE.replace('\n', "\r\n")),
        ("CR", REFERENCE.replace('\n', "\r")),
        ("смешанные", mixed_line_endings()),
    ];
    for (name, src) in &cases {
        check(name, src);
        // абзац в сотню килобайт Typst верстает десятки секунд: это не
        // зависание, но для теста слишком долго
        if src.len() <= 20_000 {
            render(name, src);
        }
    }
}

fn mixed_line_endings() -> String {
    REFERENCE
        .split_inclusive('\n')
        .enumerate()
        .map(|(i, line)| match i % 3 {
            0 => line.replace('\n', "\r\n"),
            _ => line.to_owned(),
        })
        .collect()
}

/// Случайные смеси мутаций эталона. Номер случая в сообщении — зерно для
/// воспроизведения.
#[test]
fn random_mutations() {
    const CASES: u64 = 600;
    for case in 0..CASES {
        let mut rng = Rng(0x5EED_0000 + case);
        let mut src = REFERENCE.to_owned();
        for _ in 0..1 + rng.below(6) {
            mutate(&mut rng, &mut src);
        }
        let name = format!("случай {case}");
        check(&name, &src);
        // вёрстка медленнее разбора: каждый десятый случай
        if case % 10 == 0 {
            render(&name, &src);
        }
    }
}
