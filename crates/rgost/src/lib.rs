//! Фасад rgost: операции над документом, которые вызывают и CLI, и MCP-сервер.
//!
//! Правило: у каждой команды CLI и каждого инструмента MCP за спиной ровно одна
//! функция отсюда. Так агент через MCP проверяет тот же код, что запускает
//! пользователь.

use std::path::{Path, PathBuf};

pub use rgost_core::diag::{Diagnostic, LineIndex, Severity};
pub use rgost_core::{Mm, Profile, ProfileError, Pt};
pub use rgost_render::RenderError;

use rgost_core::ir::Document;
use rgost_render::{Renderer, TypstRenderer};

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
    /// Не удалось записать файл.
    #[error("не удалось записать {path}")]
    Write {
        /// Путь к файлу.
        path: PathBuf,
        /// Исходная ошибка.
        #[source]
        source: std::io::Error,
    },
    /// В документе есть ошибки; сборка остановлена (FR-12).
    #[error("в документе есть ошибки, PDF не собран (--force — собрать всё равно):\n{report}")]
    HasErrors {
        /// Диагностики в виде `путь:строка:колонка: …`.
        report: String,
    },
    /// Ошибка вёрстки.
    #[error(transparent)]
    Render(#[from] RenderError),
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

/// Читает, разбирает и нумерует документ, затем передаёт его в `f`.
///
/// Документ заимствует текст исходника, поэтому живёт только внутри `f`.
fn with_document<T>(
    input: &Path,
    f: impl FnOnce(&str, Document<'_>, Vec<Diagnostic>) -> Result<T>,
) -> Result<T> {
    let src = read(input)?;
    let mut parsed = rgost_parse::parse(&src);
    let numbering = rgost_core::numbering::number(&mut parsed.document, &Profile::default());
    parsed.diagnostics.extend(numbering);
    f(&src, parsed.document, parsed.diagnostics)
}

/// Каталог исходника: относительно него ищутся изображения.
fn base_dir(input: &Path) -> &Path {
    input
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Выводит промежуточное представление документа (IR) в текстовом виде,
/// а после него — диагностики разбора и нумерации.
pub fn dump_ir(input: &Path) -> Result<String> {
    with_document(input, |src, doc, diags| {
        let mut out = doc.dump();
        if !diags.is_empty() {
            out.push_str("\nдиагностики:\n");
            out.push_str(&format_diagnostics(input, src, &diags));
        }
        Ok(out)
    })
}

/// Итог сборки PDF.
#[derive(Debug, Clone)]
pub struct BuildReport {
    /// Куда записан PDF.
    pub pdf: PathBuf,
    /// Число страниц.
    pub pages: usize,
    /// Предупреждения (и ошибки при `force`) в виде `путь:строка:колонка: …`.
    pub diagnostics: String,
}

/// Собирает PDF. При ошибках в документе не собирает, если не задан `force`.
pub fn build(input: &Path, output: Option<&Path>, force: bool) -> Result<BuildReport> {
    with_document(input, |src, doc, mut diags| {
        let has_errors = diags.iter().any(|d| d.severity == Severity::Error);
        if has_errors && !force {
            return Err(Error::HasErrors {
                report: format_diagnostics(input, src, &diags),
            });
        }
        let rendered = TypstRenderer.render(&doc, &Profile::default(), base_dir(input))?;
        diags.extend(rendered.diagnostics.iter().cloned());
        let pdf = rendered.pdf()?;
        let path = output
            .map(Path::to_owned)
            .unwrap_or_else(|| input.with_extension("pdf"));
        std::fs::write(&path, pdf).map_err(|source| Error::Write {
            path: path.clone(),
            source,
        })?;
        Ok(BuildReport {
            pdf: path,
            pages: rendered.page_count(),
            diagnostics: format_diagnostics(input, src, &diags),
        })
    })
}

/// Сгенерированная разметка Typst — для отладки шаблона и генератора.
pub fn typst_markup(input: &Path) -> Result<String> {
    with_document(input, |_, doc, _| {
        let year = rgost_render::world::today().year().unwrap_or(1970);
        let generated =
            rgost_render::codegen::generate(&doc, &Profile::default(), base_dir(input), year);
        Ok(generated.markup)
    })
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

/// Страница документа (с 1) в PNG — для визуальной проверки вёрстки агентом.
/// Возвращает изображение и общее число страниц. Ошибки в документе не мешают.
pub fn render_page(input: &Path, page: usize, ppi: f32) -> Result<(Vec<u8>, usize)> {
    with_document(input, |_, doc, _| {
        let rendered = TypstRenderer.render(&doc, &Profile::default(), base_dir(input))?;
        Ok((rendered.page_png(page, ppi)?, rendered.page_count()))
    })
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
