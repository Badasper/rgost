//! Проверка документа на соответствие ГОСТ Р 2.105-2019 (`rgost check`).
//!
//! Каждое правило — отдельный тип с трейтом [`Rule`]: стабильный код (по нему
//! правило отключают), пункт стандарта и проверка над пронумерованным IR.
//! Коды `gost::*` — требования стандарта, `text::*` — гигиена текста
//! (невидимые символы, переводы строк и т. п.), которой в ГОСТ нет.

mod lists;
mod rules;
mod text;
mod walk;

use rgost_core::diag::Diagnostic;
use rgost_core::ir::Document;

pub use rules::all_rules;

/// Что видит правило.
pub struct Context<'a, 'src> {
    /// Пронумерованный документ со разрешёнными ссылками.
    pub doc: &'a Document<'src>,
    /// Исходник — чтобы указывать точное место внутри абзаца.
    pub src: &'a str,
    /// Мусорные символы исходника, найденные за один проход (правила `text::*`).
    findings: text::Findings,
}

impl<'a, 'src> Context<'a, 'src> {
    /// Контекст правила: один обход исходника на весь набор правил.
    pub fn new(doc: &'a Document<'src>, src: &'a str) -> Self {
        Self {
            doc,
            src,
            findings: text::Findings::scan(src),
        }
    }

    /// Находки правил гигиены текста.
    pub(crate) fn findings(&self) -> &text::Findings {
        &self.findings
    }
}

/// Правило проверки.
pub trait Rule {
    /// Стабильный код: `gost::heading-period`.
    fn code(&self) -> &'static str;

    /// Пункт стандарта или решение PRD, на котором основано правило.
    fn clause(&self) -> &'static str;

    /// Что проверяет правило — для `rgost rules`.
    fn summary(&self) -> &'static str;

    /// Проверяет документ и дописывает найденное в `out`.
    fn check(&self, cx: &Context<'_, '_>, out: &mut Vec<Diagnostic>);
}

/// Прогоняет все правила. Пункт стандарта проставляется автоматически.
pub fn lint(doc: &Document<'_>, src: &str) -> Vec<Diagnostic> {
    let cx = Context::new(doc, src);
    let mut out = Vec::new();
    for rule in all_rules() {
        let start = out.len();
        rule.check(&cx, &mut out);
        for d in &mut out[start..] {
            d.clause.get_or_insert(rule.clause());
        }
    }
    out
}
