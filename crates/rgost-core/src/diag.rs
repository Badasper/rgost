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
}

impl Diagnostic {
    /// Ошибка.
    pub fn error(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self {
            severity: Severity::Error,
            code,
            message: message.into(),
            span,
        }
    }

    /// Предупреждение.
    pub fn warning(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self {
            severity: Severity::Warning,
            code,
            message: message.into(),
            span,
        }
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
    fn line_col_counts_chars_not_bytes() {
        let idx = LineIndex::new("ab\nпривет мир\n");
        assert_eq!(idx.line_col(0), (1, 1));
        assert_eq!(idx.line_col(3), (2, 1));
        // «мир» начинается после «привет » — 7 символов, 13 байт
        assert_eq!(idx.line_col(3 + "привет ".len()), (2, 8));
    }
}
