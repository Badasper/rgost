//! `rgost` — оформление текстовых документов по ГОСТ Р 2.105-2019 с выводом в PDF.

use std::path::PathBuf;
use std::process::ExitCode;

mod watch;

use clap::{Parser, Subcommand, ValueEnum};
use miette::{IntoDiagnostic, Result};

#[derive(Debug, Parser)]
#[command(
    name = "rgost",
    version,
    about = "Оформление текстовых документов по ГОСТ Р 2.105-2019 с выводом в PDF"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Создать каркас документа
    Init {
        /// Вид документа
        #[arg(long, value_enum, default_value_t = DocKind::Tz)]
        kind: DocKind,
        /// Каталог, в котором создать документ
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Проверить документ на соответствие ГОСТ Р 2.105-2019
    Check {
        /// Исходник документа
        input: PathBuf,
        /// Формат вывода диагностик
        #[arg(long, value_enum, default_value_t = OutputFormat::Human)]
        format: OutputFormat,
    },
    /// Собрать PDF
    Build {
        /// Исходник документа
        input: PathBuf,
        /// Куда записать PDF
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Собрать, даже если check нашёл ошибки
        #[arg(long)]
        force: bool,
        /// Сохранить в PDF/A (2b, 2u, 3b) для архивного хранения
        #[arg(long, value_parser = parse_pdf_a)]
        pdf_a: Option<rgost::PdfA>,
        /// Движок вёрстки: typst (по умолчанию) или native (учебный)
        #[arg(long, value_parser = parse_engine, default_value = "typst")]
        engine: rgost::Engine,
    },
    /// Десктопный редактор (окно, без браузера)
    Desktop {
        /// Исходник документа; без него — выбор файла в окне
        input: Option<PathBuf>,
        /// Движок вёрстки: typst (по умолчанию) или native (учебный)
        #[arg(long, value_parser = parse_engine, default_value = "typst")]
        engine: rgost::Engine,
    },
    /// Редактор с живым предпросмотром в браузере
    Edit {
        /// Исходник документа
        input: PathBuf,
        /// Порт на 127.0.0.1 (0 — любой свободный)
        #[arg(long, default_value_t = 0)]
        port: u16,
        /// Не открывать браузер
        #[arg(long)]
        no_open: bool,
        /// Движок вёрстки: typst (по умолчанию) или native (учебный)
        #[arg(long, value_parser = parse_engine, default_value = "typst")]
        engine: rgost::Engine,
    },
    /// Пересобирать PDF при изменении файлов
    Watch {
        /// Исходник документа
        input: PathBuf,
        /// Куда записывать PDF
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Экспортировать в .docx (Word, LibreOffice)
    Export {
        /// Исходник документа
        input: PathBuf,
        /// Куда записать .docx
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Импортировать .docx из Word или LibreOffice в исходник rgost
    Import {
        /// Файл .docx
        input: PathBuf,
        /// Каталог для document.md и img/ (по умолчанию — рядом, по имени файла)
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Перезаписать существующий document.md
        #[arg(long)]
        force: bool,
    },
    /// Сохранить страницу документа в PNG
    RenderPage {
        /// Исходник документа
        input: PathBuf,
        /// Номер страницы, с 1
        #[arg(long, default_value_t = 1)]
        page: usize,
        /// Разрешение, пикселей на дюйм
        #[arg(long, default_value_t = 100.0)]
        ppi: f32,
        /// Куда записать PNG
        #[arg(short, long)]
        output: PathBuf,
        /// Движок вёрстки: typst (по умолчанию) или native (учебный)
        #[arg(long, value_parser = parse_engine, default_value = "typst")]
        engine: rgost::Engine,
    },
    /// Вывести сгенерированную разметку Typst (для отладки шаблона)
    Typst {
        /// Исходник документа
        input: PathBuf,
    },
    /// Вывести промежуточное представление документа
    DumpIr {
        /// Исходник документа
        input: PathBuf,
    },
    /// Перечислить правила проверки
    Rules,
    /// Показать действующий профиль оформления (JSON)
    Profile {
        /// TOML-профиль; без него — встроенный
        path: Option<PathBuf>,
    },
    /// Запустить MCP-сервер на stdio (для агентов)
    Mcp,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum DocKind {
    /// Техническое задание
    #[value(name = "ТЗ", alias = "tz")]
    Tz,
    /// Технические условия
    #[value(name = "ТУ", alias = "tu")]
    Tu,
    /// Пояснительная записка
    #[value(name = "ПЗ", alias = "pz")]
    Pz,
    /// Руководство по эксплуатации
    #[value(name = "РЭ", alias = "re")]
    Re,
    /// Программа и методика испытаний
    #[value(name = "ПМ", alias = "pm")]
    Pm,
}

impl From<DocKind> for rgost::DocKind {
    fn from(kind: DocKind) -> Self {
        match kind {
            DocKind::Tz => Self::Tz,
            DocKind::Tu => Self::Tu,
            DocKind::Pz => Self::Pz,
            DocKind::Re => Self::Re,
            DocKind::Pm => Self::Pm,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    /// Для человека, в стиле rustc
    Human,
    /// Для CI и редакторов
    Json,
}

fn main() -> Result<ExitCode> {
    let cli = Cli::parse();
    if let Command::Check { input, format } = &cli.command {
        return check(input, *format);
    }
    run(cli.command)?;
    Ok(ExitCode::SUCCESS)
}

/// `rgost check`: код возврата 1, если есть ошибки (предупреждения не мешают).
fn check(input: &std::path::Path, format: OutputFormat) -> Result<ExitCode> {
    let report = rgost::check(input).into_diagnostic()?;
    match format {
        OutputFormat::Json => println!("{}", report.to_json()),
        OutputFormat::Human => print_human(&report),
    }
    Ok(if report.errors() > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// Диагностики в стиле rustc: место, фрагмент исходника с подчёркнутым местом,
/// пункт стандарта и подсказка.
///
/// Рисуем сами, а не через miette: тот строит графический отчёт на каждое
/// замечание (рамка, две строки контекста, цвет), и на документе с полусотней
/// замечаний это дороже самого `check` — 35 мс против 2 мс у своей печати.
/// Формат при этом остаётся машинно-читаемым: `путь:строка:колонка:`.
fn human_report(report: &rgost::CheckReport) -> String {
    use std::fmt::Write as _;
    let index = rgost::LineIndex::new(&report.source);
    let mut out = String::new();
    for d in &report.diagnostics {
        let (line, col) = index.line_col(d.span.start);
        let (end_line, end_col) = index.line_col(d.span.end.max(d.span.start));
        let clause = d.clause.map(|c| format!(" ({c})")).unwrap_or_default();
        let _ = writeln!(
            out,
            "{}:{line}:{col}: {}[{}]: {}{clause}",
            report.path.display(),
            d.severity,
            d.code,
            d.message
        );
        if let Some(text) = report.source.lines().nth(line - 1) {
            let line_len = text.chars().count();
            // Подчёркивание — от начала места до его конца; у места на
            // несколько строк — до конца первой.
            let start = (col - 1).min(line_len);
            let end = if end_line == line {
                end_col.saturating_sub(1)
            } else {
                line_len
            };
            let end = end.clamp(start + 1, line_len.max(start + 1));
            let width = line.to_string().len();
            let _ = writeln!(out, "{line:>width$} | {text}");
            let _ = writeln!(
                out,
                "{:width$} | {}{}",
                "",
                " ".repeat(start),
                "^".repeat(end - start)
            );
        }
        if let Some(note) = &d.note {
            let _ = writeln!(out, "    подсказка: {note}");
        }
    }
    let _ = writeln!(out, "{}", report.summary());
    out
}

/// Печатает [`human_report`] в stderr: stdout у `check` — для машинных форматов.
fn print_human(report: &rgost::CheckReport) {
    eprint!("{}", human_report(report));
}

fn parse_engine(s: &str) -> std::result::Result<rgost::Engine, String> {
    rgost::Engine::parse(s)
        .ok_or_else(|| format!("неизвестный движок «{s}»: ожидается typst или native"))
}

fn parse_pdf_a(s: &str) -> std::result::Result<rgost::PdfA, String> {
    rgost::PdfA::parse(s)
        .ok_or_else(|| format!("неизвестный уровень PDF/A «{s}»: ожидается 2b, 2u или 3b"))
}

fn run(command: Command) -> Result<()> {
    match command {
        Command::Init { kind, dir } => {
            let path = rgost::init(&dir, kind.into()).into_diagnostic()?;
            eprintln!("создан {}", path.display());
            eprintln!("дальше: rgost check {0} && rgost build {0}", path.display());
            Ok(())
        }
        Command::Check { .. } => unreachable!("check обрабатывается в main"),
        Command::Rules => {
            for rule in rgost::rules() {
                println!("{:<24} {:<36} {}", rule.code, rule.clause, rule.summary);
            }
            Ok(())
        }
        Command::Build {
            input,
            output,
            force,
            pdf_a,
            engine,
        } => {
            let options = rgost::BuildOptions {
                force,
                pdf_a,
                engine,
            };
            let report = rgost::build(&input, output.as_deref(), options).into_diagnostic()?;
            eprint!("{}", report.diagnostics);
            let archival = report
                .pdf_a
                .map(|a| format!(", PDF/A-{}", a.as_str()))
                .unwrap_or_default();
            eprintln!(
                "готово: {} ({} стр.{archival})",
                report.pdf.display(),
                report.pages
            );
            Ok(())
        }
        Command::Export { input, output } => {
            let report = rgost::export_docx(&input, output.as_deref()).into_diagnostic()?;
            eprint!("{}", report.diagnostics);
            eprintln!("готово: {}", report.path.display());
            Ok(())
        }
        Command::Import {
            input,
            output,
            force,
        } => {
            let report = rgost::import_docx(&input, output.as_deref(), force).into_diagnostic()?;
            eprint!("{}", report.diagnostics);
            eprintln!(
                "создан {} (рисунков: {}); check: ошибок {}, предупреждений {}",
                report.path.display(),
                report.images,
                report.errors,
                report.warnings
            );
            eprintln!("дальше: rgost check {}", report.path.display());
            Ok(())
        }
        Command::RenderPage {
            input,
            page,
            ppi,
            output,
            engine,
        } => {
            let (png, pages) = rgost::render_page(&input, page, ppi, engine).into_diagnostic()?;
            std::fs::write(&output, png).into_diagnostic()?;
            eprintln!("страница {page} из {pages}: {}", output.display());
            Ok(())
        }
        Command::Typst { input } => {
            print!("{}", rgost::typst_markup(&input).into_diagnostic()?);
            Ok(())
        }
        Command::Desktop { input, engine } => rgost_desktop::run(input, engine)
            .map_err(|err| miette::miette!("окно редактора: {err}")),
        Command::Edit {
            input,
            port,
            no_open,
            engine,
        } => tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .into_diagnostic()?
            .block_on(async {
                let editor = rgost_edit::Editor::start(rgost_edit::EditOptions {
                    path: input,
                    port,
                    engine,
                })
                .await
                .into_diagnostic()?;
                let url = format!("http://{}/", editor.addr());
                eprintln!("редактор: {url} (Ctrl+C — выход)");
                if !no_open {
                    if let Err(err) = rgost_edit::open_browser(&url) {
                        eprintln!("не удалось открыть браузер: {err}");
                    }
                }
                editor.run().await.into_diagnostic()
            }),
        Command::Watch { input, output } => watch::watch(&input, output.as_deref()),
        Command::DumpIr { input } => {
            println!("{}", rgost::dump_ir(&input).into_diagnostic()?);
            Ok(())
        }
        Command::Profile { path } => {
            let profile = rgost::load_profile(path.as_deref()).into_diagnostic()?;
            let json = serde_json::to_string_pretty(&profile).into_diagnostic()?;
            println!("{json}");
            Ok(())
        }
        Command::Mcp => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .into_diagnostic()?
            .block_on(rgost_mcp::serve_stdio())
            .map_err(|err| miette::miette!("MCP-сервер: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    /// Человекочитаемый вывод: место `путь:строка:колонка`, фрагмент исходника с
    /// подчёркиванием, пункт стандарта, подсказка и итог.
    #[test]
    fn human_report_shows_place_snippet_and_clause() {
        let path = std::env::temp_dir().join(format!("rgost-cli-{}.md", std::process::id()));
        std::fs::write(
            &path,
            "+++\n[document]\ndesignation = \"А\"\ntitle = \"Т\"\n[layout]\nframe = false\n+++\n\n# Раздел.\n",
        )
        .unwrap();
        let report = rgost::check(&path).unwrap();
        let text = human_report(&report);
        let _ = std::fs::remove_file(&path);

        assert!(
            text.contains(
                ":9:1: ошибка[gost::heading-period]: точка в конце заголовка «Раздел.» (п. 6.6.2)"
            ),
            "{text}"
        );
        assert!(text.contains("9 | # Раздел."), "{text}");
        assert!(text.contains('^'), "место подчёркнуто: {text}");
        assert!(text.contains("    подсказка: уберите точку"), "{text}");
        assert!(
            text.ends_with("ошибок: 1, предупреждений: 0\n"),
            "итог последней строкой: {text}"
        );
    }

    #[test]
    fn russian_doc_kind_and_ascii_alias() {
        for arg in ["ТЗ", "tz"] {
            let cli = Cli::try_parse_from(["rgost", "init", "--kind", arg]).unwrap();
            assert!(matches!(
                cli.command,
                Command::Init {
                    kind: DocKind::Tz,
                    ..
                }
            ));
        }
    }
}
