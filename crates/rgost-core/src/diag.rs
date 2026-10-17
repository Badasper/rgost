//! Диагностики: ошибки и предупреждения с привязкой к месту в исходнике.

use std::fmt;

/// Диапазон байтов в исходнике: `start..end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    /// Начало (включительно).
    pub start: usize,
    /// Конец (не включительно).
    pub end: usize,
}

impl Span {
    /// Создаёт диапазон.
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Сдвигает диапазон на `offset` байтов — для кусков, разобранных отдельно.
    pub fn shift(self, offset: usize) -> Self {
        Self::new(self.start + offset, self.end + offset)
    }
}

impl From<std::ops::Range<usize>> for Span {
    fn from(r: std::ops::Range<usize>) -> Self {
        Self::new(r.start, r.end)
    }
}

/// Серьёзность диагностики.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Предупреждение: документ собирается, но, вероятно, с ошибкой.
    Warning,
    /// Ошибка: результат заведомо неверен.
    Error,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Warning => "предупреждение",
            Self::Error => "ошибка",
        })
    }
}

/// Диагностика.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Серьёзность.
    pub severity: Severity,
    /// Стабильный код: `parse::unclosed-div`, `ref::unresolved` и т. п.
    pub code: &'static str,
    /// Сообщение для человека.
    pub message: String,
    /// Место в исходнике.
    pub span: Span,
    /// Пункт стандарта, которого касается диагностика: `п. 6.6.2`.
    pub clause: Option<&'static str>,
    /// Подсказка, как исправить.
    pub note: Option<String>,
}

impl Diagnostic {
    /// Ошибка.
    pub fn error(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self::new(Severity::Error, code, message, span)
    }

    /// Предупреждение.
    pub fn warning(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self::new(Severity::Warning, code, message, span)
    }

    /// Диагностика заданной серьёзности.
    pub fn new(
        severity: Severity,
        code: &'static str,
        message: impl Into<String>,
        span: Span,
    ) -> Self {
        Self {
            severity,
            code,
            message: message.into(),
            span,
            clause: None,
            note: None,
        }
    }

    /// Указывает пункт стандарта.
    pub fn with_clause(mut self, clause: &'static str) -> Self {
        self.clause = Some(clause);
        self
    }

    /// Добавляет подсказку.
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

/// Директива `<!-- rgost-allow: код, код -->`: отключает диагностики с этими
/// кодами на строке комментария и на следующей за ней (FR-9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allow {
    /// Отключаемые коды.
    pub codes: Vec<String>,
    /// Положение комментария.
    pub span: Span,
}

impl Allow {
    /// Разбирает HTML-комментарий; `None` — если это не директива rgost.
    pub fn parse(comment: &str, span: Span) -> Option<Self> {
        let body = comment
            .trim()
            .strip_prefix("<!--")?
            .trim_end()
            .strip_suffix("-->")?
            .trim();
        let codes = body.strip_prefix("rgost-allow:")?;
        let codes: Vec<String> = codes
            .split([',', ' '])
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(str::to_owned)
            .collect();
        (!codes.is_empty()).then_some(Self { codes, span })
    }
}

/// Перевод байтовых смещений в номера строк и колонок (с 1, колонки — в символах).
#[derive(Debug, Clone)]
pub struct LineIndex<'src> {
    src: &'src str,
    line_starts: Vec<usize>,
}

impl<'src> LineIndex<'src> {
    /// Строит индекс по исходнику.
    pub fn new(src: &'src str) -> Self {
        let line_starts = std::iter::once(0)
            .chain(src.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self { src, line_starts }
    }

    /// Строка и колонка для байтового смещения.
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let line = self.line_starts.partition_point(|&s| s <= offset) - 1;
        let line_start = self.line_starts[line];
        let col = self.src[line_start..offset.min(self.src.len())]
            .chars()
            .count();
        (line + 1, col + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_allow_directive() {
        let a = Allow::parse(
            "<!-- rgost-allow: gost::ref-word, gost::table-ref -->",
            Span::default(),
        )
        .unwrap();
        assert_eq!(a.codes, ["gost::ref-word", "gost::table-ref"]);
        assert!(Allow::parse("<!-- обычный комментарий -->", Span::default()).is_none());
    }

    #[test]
    fn line_col_counts_chars_not_bytes() {
        let idx = LineIndex::new("ab\nпривет мир\n");
        assert_eq!(idx.line_col(0), (1, 1));
        assert_eq!(idx.line_col(3), (2, 1));
        // «мир» начинается после «привет » — 7 символов, 13 байт
        assert_eq!(idx.line_col(3 + "привет ".len()), (2, 8));
    }
}
