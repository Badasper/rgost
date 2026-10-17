//! `rgost` — оформление текстовых документов по ГОСТ Р 2.105-2019 с выводом в PDF.

use std::path::PathBuf;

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
    },
    /// Пересобирать PDF при изменении файлов
    Watch {
        /// Исходник документа
        input: PathBuf,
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

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    /// Для человека, в стиле rustc
    Human,
    /// Для CI и редакторов
    Json,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Init { .. } => Err(miette::miette!(
            "`init` ещё не реализовано (этап M4 в docs/PRD.md)"
        )),
        Command::Check { input, format: _ } => Ok(rgost::check(&input).into_diagnostic()?),
        Command::Build {
            input,
            output,
            force,
        } => {
            let report = rgost::build(&input, output.as_deref(), force).into_diagnostic()?;
            eprint!("{}", report.diagnostics);
            eprintln!("готово: {} ({} стр.)", report.pdf.display(), report.pages);
            Ok(())
        }
        Command::RenderPage {
            input,
            page,
            ppi,
            output,
        } => {
            let (png, pages) = rgost::render_page(&input, page, ppi).into_diagnostic()?;
            std::fs::write(&output, png).into_diagnostic()?;
            eprintln!("страница {page} из {pages}: {}", output.display());
            Ok(())
        }
        Command::Typst { input } => {
            print!("{}", rgost::typst_markup(&input).into_diagnostic()?);
            Ok(())
        }
        Command::Watch { .. } => Err(miette::miette!(
            "`watch` ещё не реализовано (этап M4 в docs/PRD.md)"
        )),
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
