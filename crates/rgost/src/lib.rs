//! Фасад rgost: операции над документом, которые вызывают и CLI, и MCP-сервер.
//!
//! Правило: у каждой команды CLI и каждого инструмента MCP за спиной ровно одна
//! функция отсюда. Так агент через MCP проверяет тот же код, что запускает
//! пользователь.

pub mod allow;
pub mod format;
mod init;
mod paste;

use std::path::{Path, PathBuf};

pub use init::{DOCUMENT_FILE, DocKind, init, skeleton};
pub use paste::{
    IMAGE_DIR, PLACEHOLDER_CAPTION, PastedImage, image_extension, insert_block, save_pasted_image,
};

pub use rgost_core::diag::{Allow, Diagnostic, LineIndex, Severity, Span};
pub use rgost_core::metadata::PdfA;
pub use rgost_core::output::RenderError;
pub use rgost_core::{Mm, Profile, ProfileError, Pt};

use rgost_core::ir::Document;
use rgost_core::output::Renderer;
pub use rgost_core::output::{Anchor, Paged, Pixels, RenderOptions, anchor_at, anchor_at_point};
use rgost_layout::NativeRenderer;
use rgost_render::TypstRenderer;

/// Движок вёрстки.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Engine {
    /// Typst — полный, по умолчанию.
    #[default]
    Typst,
    /// Собственный, учебный (docs/native-engine.md).
    Native,
}

impl Engine {
    /// Разбирает `typst` или `native`.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "typst" => Some(Self::Typst),
            "native" => Some(Self::Native),
            _ => None,
        }
    }

    fn renderer(self) -> &'static dyn Renderer {
        match self {
            Self::Typst => &TypstRenderer,
            Self::Native => &NativeRenderer,
        }
    }
}

/// Верстает документ выбранным движком.
fn render(
    engine: Engine,
    doc: &Document<'_>,
    input: &Path,
    options: RenderOptions,
) -> Result<Box<dyn Paged>> {
    Ok(engine
        .renderer()
        .render_with(doc, &Profile::default(), base_dir(input), options)?)
}

/// Ошибка операции rgost.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Не удалось прочитать файл.
    #[error("не удалось прочитать {path}")]
    Io {
        /// Путь к файлу.
        path: PathBuf,
        /// Исходная ошибка.
        #[source]
        source: std::io::Error,
    },
    /// Файл уже существует, перезаписывать его нельзя.
    #[error("{0} уже существует — rgost не перезаписывает файлы (у import есть --force)")]
    Exists(PathBuf),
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
    /// Ошибка экспорта в .docx.
    #[error(transparent)]
    Docx(#[from] rgost_docx::ExportError),
    /// Файл .docx не прочитался.
    #[error("не удалось импортировать {path}")]
    Import {
        /// Путь к .docx.
        path: PathBuf,
        /// Исходная ошибка.
        #[source]
        source: rgost_docx::ImportError,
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

/// Читает документ и прогоняет конвейер: разбор → нумерация → правила
/// `check` → отключения `rgost-allow`. Документ передаётся в `f` вместе с
/// диагностиками (по порядку в исходнике).
///
/// Документ заимствует текст исходника, поэтому живёт только внутри `f`.
fn with_document<T>(
    input: &Path,
    f: impl FnOnce(&str, Document<'_>, Vec<Diagnostic>) -> Result<T>,
) -> Result<T> {
    let src = read(input)?;
    with_source(&src, f)
}

/// То же для текста, которого ещё нет на диске (редактор).
fn with_source<T>(
    src: &str,
    f: impl FnOnce(&str, Document<'_>, Vec<Diagnostic>) -> Result<T>,
) -> Result<T> {
    let mut parsed = rgost_parse::parse(src);
    let numbering = rgost_core::numbering::number(&mut parsed.document, &Profile::default());
    parsed.diagnostics.extend(numbering);
    parsed
        .diagnostics
        .extend(rgost_lint::lint(&parsed.document, src));
    let diags = apply_allows(src, &parsed.document, &parsed.allows, parsed.diagnostics);
    f(src, parsed.document, diags)
}

/// Убирает диагностики, отключённые в метаданных (`[lint] allow`) или
/// комментарием `<!-- rgost-allow: ... -->`. Комментарий отдельной строкой
/// действует на свою строку и следующую; в конце строки с текстом — только
/// на свою (иначе он заглушил бы и соседний пункт списка).
fn apply_allows(
    src: &str,
    doc: &Document<'_>,
    allows: &[Allow],
    mut diags: Vec<Diagnostic>,
) -> Vec<Diagnostic> {
    let index = LineIndex::new(src);
    let global = &doc.meta.lint.allow;
    let local: Vec<(usize, usize, &[String])> = allows
        .iter()
        .map(|a| {
            let line = index.line_col(a.span.start).0;
            let line_start = src[..a.span.start].rfind('\n').map_or(0, |i| i + 1);
            let trailing = !src[line_start..a.span.start].trim().is_empty();
            let last = if trailing { line } else { line + 1 };
            (line, last, a.codes.as_slice())
        })
        .collect();
    diags.retain(|d| {
        if global.iter().any(|c| c == d.code) {
            return false;
        }
        let line = index.line_col(d.span.start).0;
        !local.iter().any(|(first, last, codes)| {
            (*first..=*last).contains(&line) && codes.iter().any(|c| c == d.code)
        })
    });
    diags.sort_by_key(|d| (d.span.start, d.code));
    diags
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
    /// Уровень PDF/A, если он был включён.
    pub pdf_a: Option<PdfA>,
}

/// Параметры сборки.
#[derive(Debug, Clone, Copy, Default)]
pub struct BuildOptions {
    /// Собирать, даже если в документе есть ошибки.
    pub force: bool,
    /// PDF/A; переопределяет `[output] pdf_a` из метаданных.
    pub pdf_a: Option<PdfA>,
    /// Движок вёрстки.
    pub engine: Engine,
}

/// Собирает PDF. При ошибках в документе не собирает, если не задан `force`.
pub fn build(input: &Path, output: Option<&Path>, options: BuildOptions) -> Result<BuildReport> {
    let BuildOptions {
        force,
        pdf_a,
        engine,
    } = options;
    with_document(input, |src, doc, mut diags| {
        let has_errors = diags.iter().any(|d| d.severity == Severity::Error);
        if has_errors && !force {
            return Err(Error::HasErrors {
                report: format_diagnostics(input, src, &diags),
            });
        }
        let rendered = render(engine, &doc, input, RenderOptions::MINIMAL)?;
        let pdf_a = pdf_a.or(doc.meta.output.pdf_a);
        diags.extend(rendered.diagnostics().iter().cloned());
        let pdf = rendered.pdf(pdf_a)?;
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
            pdf_a,
        })
    })
}

/// Итог экспорта в .docx.
#[derive(Debug, Clone)]
pub struct ExportReport {
    /// Куда записан файл.
    pub path: PathBuf,
    /// Что не перенеслось или перенеслось упрощённо, в виде `путь:строка:колонка: …`.
    pub diagnostics: String,
}

/// Экспортирует документ в .docx для Word и LibreOffice (PRD, FR-35, 36).
/// Ошибки `check` экспорт не останавливают: документ для правки, не для сдачи.
pub fn export_docx(input: &Path, output: Option<&Path>) -> Result<ExportReport> {
    with_document(input, |src, doc, _| {
        let exported = rgost_docx::export(&doc, &Profile::default(), base_dir(input))?;
        let path = output
            .map(Path::to_owned)
            .unwrap_or_else(|| input.with_extension("docx"));
        std::fs::write(&path, &exported.bytes).map_err(|source| Error::Write {
            path: path.clone(),
            source,
        })?;
        // Общие замечания (например, про формулы) — по одному разу.
        let mut seen = std::collections::HashSet::new();
        let diags: Vec<_> = exported
            .diagnostics
            .into_iter()
            .filter(|d| !d.message.starts_with("формулы") || seen.insert(d.message.clone()))
            .collect();
        Ok(ExportReport {
            path,
            diagnostics: format_diagnostics(input, src, &diags),
        })
    })
}

/// Итог импорта из .docx.
#[derive(Debug, Clone)]
pub struct ImportReport {
    /// Созданный исходник.
    pub path: PathBuf,
    /// Сколько рисунков сохранено в `img/`.
    pub images: usize,
    /// Что не перенеслось или перенеслось с догадками (FR-34), по строке на замечание.
    pub diagnostics: String,
    /// Ошибок `check` в получившемся документе.
    pub errors: usize,
    /// Предупреждений `check` в получившемся документе.
    pub warnings: usize,
}

/// Импортирует .docx (Word, LibreOffice) в `dir/document.md` и `dir/img/`
/// (PRD, FR-31–34). По умолчанию `dir` — каталог с именем файла рядом с ним.
/// Существующий `document.md` перезаписывается только с `force`.
pub fn import_docx(input: &Path, dir: Option<&Path>, force: bool) -> Result<ImportReport> {
    let bytes = std::fs::read(input).map_err(|source| Error::Io {
        path: input.to_owned(),
        source,
    })?;
    let imported = rgost_docx::import(&bytes).map_err(|source| Error::Import {
        path: input.to_owned(),
        source,
    })?;
    let dir = dir
        .map(Path::to_owned)
        .unwrap_or_else(|| input.with_extension(""));
    let path = dir.join(init::DOCUMENT_FILE);
    if path.exists() && !force {
        return Err(Error::Exists(path));
    }
    let write = |file: &Path, bytes: &[u8]| {
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|source| Error::Write {
                path: parent.to_owned(),
                source,
            })?;
        }
        std::fs::write(file, bytes).map_err(|source| Error::Write {
            path: file.to_owned(),
            source,
        })
    };
    for (name, bytes) in &imported.images {
        write(&dir.join(name), bytes)?;
    }
    write(&path, imported.markdown.as_bytes())?;
    let diagnostics = imported
        .diagnostics
        .iter()
        .map(|d| {
            format!(
                "{}: {}[{}]: {}\n",
                input.display(),
                d.severity,
                d.code,
                d.message
            )
        })
        .collect();
    let checked = check(&path)?;
    Ok(ImportReport {
        path,
        images: imported.images.len(),
        diagnostics,
        errors: checked.errors(),
        warnings: checked.warnings(),
    })
}

/// Сгенерированная разметка Typst — для отладки шаблона и генератора.
pub fn typst_markup(input: &Path) -> Result<String> {
    with_document(input, |_, doc, _| {
        let year = rgost_render::world::today().year().unwrap_or(1970);
        let generated =
            rgost_render::codegen::generate(&doc, &Profile::default(), base_dir(input), year, true);
        Ok(generated.markup)
    })
}

/// Диагностики в виде `путь:строка:колонка: серьёзность[код]: сообщение (пункт)`
/// с подсказкой на следующей строке, по порядку в исходнике.
pub fn format_diagnostics(path: &Path, src: &str, diags: &[Diagnostic]) -> String {
    let index = LineIndex::new(src);
    let mut sorted: Vec<&Diagnostic> = diags.iter().collect();
    sorted.sort_by_key(|d| (d.span.start, d.code));
    let mut out = String::new();
    for d in sorted {
        let (line, col) = index.line_col(d.span.start);
        let clause = d.clause.map(|c| format!(" ({c})")).unwrap_or_default();
        out.push_str(&format!(
            "{}:{line}:{col}: {}[{}]: {}{clause}\n",
            path.display(),
            d.severity,
            d.code,
            d.message
        ));
        if let Some(note) = &d.note {
            out.push_str(&format!("    подсказка: {note}\n"));
        }
    }
    out
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

/// Страница документа (с 1) в PNG — для визуальной проверки вёрстки агентом.
/// Возвращает изображение и общее число страниц. Ошибки в документе не мешают.
pub fn render_page(
    input: &Path,
    page: usize,
    ppi: f32,
    engine: Engine,
) -> Result<(Vec<u8>, usize)> {
    with_document(input, |_, doc, _| {
        let rendered = render(engine, &doc, input, RenderOptions::MINIMAL)?;
        Ok((rendered.page_png(page, ppi)?, rendered.page_count()))
    })
}

/// Итог проверки документа.
#[derive(Debug, Clone)]
pub struct CheckReport {
    /// Проверенный файл.
    pub path: PathBuf,
    /// Его текст — для вывода фрагментов в диагностиках.
    pub source: String,
    /// Диагностики по порядку в исходнике.
    pub diagnostics: Vec<Diagnostic>,
}

impl CheckReport {
    /// Число ошибок.
    pub fn errors(&self) -> usize {
        self.count(Severity::Error)
    }

    /// Число предупреждений.
    pub fn warnings(&self) -> usize {
        self.count(Severity::Warning)
    }

    fn count(&self, severity: Severity) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == severity)
            .count()
    }

    /// Итоговая строка.
    pub fn summary(&self) -> String {
        format!(
            "ошибок: {}, предупреждений: {}",
            self.errors(),
            self.warnings()
        )
    }

    /// Текстовый отчёт: диагностики и итоговая строка.
    pub fn to_text(&self) -> String {
        let mut out = format_diagnostics(&self.path, &self.source, &self.diagnostics);
        out.push_str(&self.summary());
        out.push('\n');
        out
    }

    /// Отчёт в JSON — для CI и редакторов (FR-10).
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(&self.json_value())
            .expect("JSON из json! всегда сериализуется")
    }

    /// Отчёт как значение JSON: `{errors, warnings, diagnostics: [...]}`.
    pub fn json_value(&self) -> serde_json::Value {
        let index = LineIndex::new(&self.source);
        let items: Vec<serde_json::Value> = self
            .diagnostics
            .iter()
            .map(|d| {
                let (line, column) = index.line_col(d.span.start);
                let (end_line, end_column) = index.line_col(d.span.end);
                serde_json::json!({
                    "file": self.path.display().to_string(),
                    "line": line,
                    "column": column,
                    "end_line": end_line,
                    "end_column": end_column,
                    "severity": match d.severity {
                        Severity::Error => "error",
                        Severity::Warning => "warning",
                    },
                    "code": d.code,
                    "message": d.message,
                    "clause": d.clause,
                    "note": d.note,
                })
            })
            .collect();
        let report = serde_json::json!({
            "errors": self.errors(),
            "warnings": self.warnings(),
            "diagnostics": items,
        });
        report
    }
}

/// Проверяет документ на соответствие ГОСТ Р 2.105-2019.
pub fn check(input: &Path) -> Result<CheckReport> {
    Ok(check_source(input, &read(input)?))
}

/// То же для текста в памяти; `input` — путь для сообщений.
pub fn check_source(input: &Path, src: &str) -> CheckReport {
    let report = with_source(src, |src, _, diagnostics| {
        Ok(CheckReport {
            path: input.to_owned(),
            source: src.to_owned(),
            diagnostics,
        })
    });
    report.expect("разбор и проверка не возвращают ошибок")
}

/// Свёрстанный текст, которого может ещё не быть на диске, и его проверка.
pub struct Preview {
    /// Страницы.
    pub paged: Box<dyn Paged>,
    /// Замечания `check` и вёрстки.
    pub report: CheckReport,
}

/// Верстает и проверяет текст документа в памяти — для редактора.
/// `input` — путь файла: от него считаются пути к изображениям и в сообщениях.
/// Ошибки в документе сборку не останавливают: редактор показывает их рядом.
pub fn preview(input: &Path, src: &str, engine: Engine) -> Result<Preview> {
    with_source(src, |src, doc, mut diagnostics| {
        let paged = render(engine, &doc, input, RenderOptions::FULL)?;
        diagnostics.extend(paged.diagnostics().iter().cloned());
        diagnostics.sort_by_key(|d| (d.span.start, d.code));
        Ok(Preview {
            paged,
            report: CheckReport {
                path: input.to_owned(),
                source: src.to_owned(),
                diagnostics,
            },
        })
    })
}

/// Описание правила проверки.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RuleInfo {
    /// Код — по нему правило отключают.
    pub code: &'static str,
    /// Пункт стандарта.
    pub clause: &'static str,
    /// Что проверяет.
    pub summary: &'static str,
}

/// Все правила `check`.
pub fn rules() -> Vec<RuleInfo> {
    rgost_lint::all_rules()
        .iter()
        .map(|r| RuleInfo {
            code: r.code(),
            clause: r.clause(),
            summary: r.summary(),
        })
        .collect()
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

    /// Временный файл, удаляемый в конце теста.
    struct TempDoc(PathBuf);

    impl TempDoc {
        fn new(name: &str, body: &str) -> Self {
            let path = std::env::temp_dir().join(format!("rgost-{}-{name}.md", std::process::id()));
            std::fs::write(&path, body).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDoc {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    const META: &str =
        "+++\n[document]\ndesignation = \"А\"\ntitle = \"Т\"\n[layout]\nframe = false\n+++\n\n";

    #[test]
    fn check_reports_rules_with_clause_and_note() {
        let doc = TempDoc::new("check", &format!("{META}# Раздел.\n"));
        let report = check(&doc.0).unwrap();
        assert_eq!((report.errors(), report.warnings()), (1, 0));
        let text = report.to_text();
        assert!(
            text.contains(
                ":9:1: ошибка[gost::heading-period]: точка в конце заголовка «Раздел.» (п. 6.6.2)"
            ),
            "{text}"
        );
        assert!(text.contains("    подсказка: уберите точку"), "{text}");
        assert!(text.ends_with("ошибок: 1, предупреждений: 0\n"));

        let json: serde_json::Value = serde_json::from_str(&report.to_json()).unwrap();
        assert_eq!(json["errors"], 1);
        assert_eq!(json["diagnostics"][0]["code"], "gost::heading-period");
        assert_eq!(json["diagnostics"][0]["line"], 9);
        assert_eq!(json["diagnostics"][0]["clause"], "п. 6.6.2");
    }

    #[test]
    fn allow_comment_and_metadata() {
        let local = TempDoc::new(
            "allow-local",
            &format!("{META}<!-- rgost-allow: gost::heading-period -->\n# Раздел.\n\n# Ещё.\n"),
        );
        let report = check(&local.0).unwrap();
        assert_eq!(
            report.errors(),
            1,
            "отключена только строка под комментарием"
        );

        let global = TempDoc::new(
            "allow-global",
            "+++\n[document]\ndesignation = \"А\"\ntitle = \"Т\"\n[layout]\nframe = false\n[lint]\nallow = [\"gost::heading-period\"]\n+++\n\n# Раздел.\n\n# Ещё.\n",
        );
        assert_eq!(check(&global.0).unwrap().errors(), 0);
    }

    #[test]
    fn build_stops_on_errors_unless_forced() {
        let doc = TempDoc::new("build", &format!("{META}# Раздел.\n"));
        let pdf = doc.0.with_extension("pdf");
        let err = build(&doc.0, Some(&pdf), BuildOptions::default()).unwrap_err();
        assert!(matches!(err, Error::HasErrors { .. }));
        assert!(!pdf.exists());

        let forced = BuildOptions {
            force: true,
            ..Default::default()
        };
        let report = build(&doc.0, Some(&pdf), forced).unwrap();
        assert_eq!(report.pages, 2, "титульный лист и страница текста");
        assert!(report.diagnostics.contains("gost::heading-period"));
        let _ = std::fs::remove_file(&pdf);
    }

    /// FR-14: одинаковый вход — побайтно одинаковый PDF, в том числе PDF/A.
    #[test]
    fn build_is_deterministic_and_supports_pdf_a() {
        let doc = TempDoc::new("determinism", &format!("{META}# Раздел\n\nТекст.\n"));
        let pdf = |name: &str, pdf_a| {
            let path = doc
                .0
                .with_file_name(format!("rgost-{}-{name}.pdf", std::process::id()));
            let options = BuildOptions {
                pdf_a,
                ..Default::default()
            };
            let report = build(&doc.0, Some(&path), options).unwrap();
            assert_eq!(report.pdf_a, pdf_a);
            let bytes = std::fs::read(&path).unwrap();
            let _ = std::fs::remove_file(&path);
            bytes
        };
        assert_eq!(pdf("a", None), pdf("b", None));
        let archival = pdf("c", Some(PdfA::A2b));
        assert_eq!(archival, pdf("d", Some(PdfA::A2b)));
        let text = String::from_utf8_lossy(&archival);
        assert!(text.contains("pdfaid:part"), "в XMP есть отметка PDF/A");
    }

    #[test]
    fn every_rule_has_code_and_clause() {
        let rules = rules();
        assert!(rules.len() >= 10);
        // gost:: — требования стандарта, text:: — гигиена текста (FR-41)
        assert!(rules.iter().all(|r| {
            (r.code.starts_with("gost::") || r.code.starts_with("text::")) && !r.clause.is_empty()
        }));
        assert!(
            rules
                .iter()
                .filter(|r| r.code.starts_with("text::"))
                .all(|r| r.clause.contains("не ГОСТ")),
            "гигиенические правила честно помечены как не из стандарта"
        );
    }
}
