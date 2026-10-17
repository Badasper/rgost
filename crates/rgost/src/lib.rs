//! Фасад rgost: операции над документом, которые вызывают и CLI, и MCP-сервер.
//!
//! Правило: у каждой команды CLI и каждого инструмента MCP за спиной ровно одна
//! функция отсюда. Так агент через MCP проверяет тот же код, что запускает
//! пользователь.

use std::path::{Path, PathBuf};

pub use rgost_core::diag::{Diagnostic, LineIndex, Severity};
pub use rgost_core::{Mm, Profile, ProfileError, Pt};

/// Ошибка операции rgost.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Операция запланирована, но ещё не реализована.
    #[error("`{operation}` ещё не реализовано (этап {stage} в docs/PRD.md)")]
    NotImplemented {
        /// Имя операции.
        operation: &'static str,
        /// Этап плана, на котором она появится.
        stage: &'static str,
    },
    /// Не удалось прочитать файл.
    #[error("не удалось прочитать {path}")]
    Io {
        /// Путь к файлу.
        path: PathBuf,
        /// Исходная ошибка.
        #[source]
        source: std::io::Error,
    },
    /// Файл профиля не разобрался.
    #[error("ошибка в профиле {path}")]
    Profile {
        /// Путь к профилю.
        path: PathBuf,
        /// Исходная ошибка.
        #[source]
        source: ProfileError,
    },
}

/// Результат операции rgost.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Загружает профиль из TOML-файла или возвращает встроенный ГОСТ Р 2.105-2019.
pub fn load_profile(path: Option<&Path>) -> Result<Profile> {
    let Some(path) = path else {
        return Ok(Profile::default());
    };
    let src = read(path)?;
    Profile::from_toml_str(&src).map_err(|source| Error::Profile {
        path: path.to_owned(),
        source,
    })
}

/// Выводит промежуточное представление документа (IR) в текстовом виде,
/// а после него — диагностики разбора и нумерации.
pub fn dump_ir(input: &Path) -> Result<String> {
    let src = read(input)?;
    let mut parsed = rgost_parse::parse(&src);
    let profile = Profile::default();
    let numbering = rgost_core::numbering::number(&mut parsed.document, &profile);
    parsed.diagnostics.extend(numbering);

    let mut out = parsed.document.dump();
    if !parsed.diagnostics.is_empty() {
        out.push_str("\nдиагностики:\n");
        out.push_str(&format_diagnostics(input, &src, &parsed.diagnostics));
    }
    Ok(out)
}

/// Диагностики в виде `путь:строка:колонка: серьёзность[код]: сообщение`,
/// по порядку в исходнике.
pub fn format_diagnostics(path: &Path, src: &str, diags: &[Diagnostic]) -> String {
    let index = LineIndex::new(src);
    let mut sorted: Vec<&Diagnostic> = diags.iter().collect();
    sorted.sort_by_key(|d| (d.span.start, d.code));
    sorted
        .into_iter()
        .map(|d| {
            let (line, col) = index.line_col(d.span.start);
            format!(
                "{}:{line}:{col}: {}[{}]: {}\n",
                path.display(),
                d.severity,
                d.code,
                d.message
            )
        })
        .collect()
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

/// Собирает PDF и возвращает путь к нему.
pub fn build(_input: &Path, _output: Option<&Path>) -> Result<PathBuf> {
    Err(not_implemented("build", "M2"))
}

/// Растеризует страницу PDF (нумерация с 1) в PNG — для визуальной проверки агентом.
pub fn render_page(_pdf: &Path, _page: usize) -> Result<Vec<u8>> {
    Err(not_implemented("render-page", "M2"))
}

/// Проверяет документ на соответствие стандарту.
pub fn check(_input: &Path) -> Result<()> {
    Err(not_implemented("check", "M3"))
}

fn not_implemented(operation: &'static str, stage: &'static str) -> Error {
    Error::NotImplemented { operation, stage }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_profile_without_path() {
        assert_eq!(load_profile(None).unwrap(), Profile::default());
    }

    #[test]
    fn missing_profile_file_is_io_error() {
        let err = load_profile(Some(Path::new("нет-такого.toml"))).unwrap_err();
        assert!(matches!(err, Error::Io { .. }));
    }

    #[test]
    fn stubs_name_their_stage() {
        let err = check(Path::new("doc.md")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "`check` ещё не реализовано (этап M3 в docs/PRD.md)"
        );
    }
}
