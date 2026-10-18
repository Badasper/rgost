//! MCP-сервер rgost.
//!
//! Через него агент (Claude Code и др.) сам проверяет работу rgost: собирает
//! документ, получает диагностики `check`, смотрит IR и PNG страниц PDF.
//! Каждый инструмент — тонкая обёртка над функцией из крейта [`rgost`].
//!
//! Транспорт — stdio: stdout занят протоколом, поэтому печатать в него нельзя.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ErrorData, ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;

const INSTRUCTIONS: &str = "\
Инструменты rgost — утилиты оформления текстовых документов по ГОСТ Р 2.105-2019. \
Используй их, чтобы проверять результат изменений в коде rgost: build → render_page \
(по исходнику .md) для визуальной проверки страниц, typst_markup — если вёрстка неверна, check — для диагностик, dump_ir — для отладки разбора. \
Относительные пути считаются от корня репозитория. \
Сервер запускается через `cargo run`, поэтому после правок кода его нужно переподключить.";

/// Параметры инструмента `profile`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ProfileParams {
    /// Путь к TOML-профилю. Без него — встроенный ГОСТ Р 2.105-2019.
    pub path: Option<String>,
}

/// Параметры инструментов, работающих с исходником документа.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct InputParams {
    /// Путь к исходнику документа (.md).
    pub input: String,
}

/// Формат отчёта `check`.
#[derive(Debug, Default, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ReportFormat {
    /// `путь:строка:колонка: …` и итоговая строка.
    #[default]
    Text,
    /// JSON для разбора программой.
    Json,
}

/// Параметры инструмента `check`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CheckParams {
    /// Путь к исходнику документа (.md).
    pub input: String,
    /// Формат отчёта: text (по умолчанию) или json.
    #[serde(default)]
    pub format: ReportFormat,
}

/// Параметры инструмента `init`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct InitParams {
    /// Каталог, в котором создать document.md (создаётся при необходимости).
    pub dir: String,
    /// Вид документа: ТЗ, ТУ, ПЗ, РЭ или ПМ (по умолчанию ТЗ).
    pub kind: Option<String>,
}

/// Параметры инструмента `build`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct BuildParams {
    /// Путь к исходнику документа (.md).
    pub input: String,
    /// Куда записать PDF. По умолчанию — рядом с исходником.
    pub output: Option<String>,
    /// Собрать, даже если в документе есть ошибки.
    #[serde(default)]
    pub force: bool,
    /// PDF/A для архивного хранения: 2b, 2u или 3b.
    pub pdf_a: Option<String>,
    /// Движок вёрстки: typst (по умолчанию) или native (учебный).
    pub engine: Option<String>,
}

/// Параметры инструмента `import_docx`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ImportParams {
    /// Путь к .docx.
    pub input: String,
    /// Каталог для document.md и img/. По умолчанию — рядом с .docx, по имени файла.
    pub output_dir: Option<String>,
    /// Перезаписать существующий document.md.
    #[serde(default)]
    pub force: bool,
}

/// Параметры инструмента `render_page`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RenderPageParams {
    /// Путь к исходнику документа (.md).
    pub input: String,
    /// Номер страницы, начиная с 1.
    pub page: usize,
    /// Разрешение, пикселей на дюйм (по умолчанию 100; 150 — для мелких деталей штампа).
    pub ppi: Option<f32>,
    /// Движок вёрстки: typst (по умолчанию) или native (учебный).
    pub engine: Option<String>,
}

/// MCP-сервер rgost.
#[derive(Debug, Clone)]
pub struct RgostServer {
    tool_router: ToolRouter<Self>,
}

impl Default for RgostServer {
    fn default() -> Self {
        Self::new()
    }
}

#[tool_router(router = tool_router)]
impl RgostServer {
    /// Создаёт сервер со всеми инструментами.
    pub fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
        }
    }

    /// Действующий профиль оформления (поля, кегль, интервалы) в JSON.
    #[tool(name = "profile")]
    async fn profile(
        &self,
        Parameters(p): Parameters<ProfileParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let path = p.path.map(PathBuf::from);
        Ok(respond(rgost::load_profile(path.as_deref()), |profile| {
            let json = serde_json::to_string_pretty(&profile)
                .expect("профиль всегда сериализуется в JSON");
            vec![ContentBlock::text(json)]
        }))
    }

    /// Проверяет документ на соответствие ГОСТ Р 2.105-2019: диагностики с местом,
    /// пунктом стандарта и подсказкой. Найденные нарушения — не ошибка инструмента.
    #[tool(name = "check")]
    async fn check(
        &self,
        Parameters(p): Parameters<CheckParams>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(respond(rgost::check(Path::new(&p.input)), |report| {
            let body = match p.format {
                ReportFormat::Text => report.to_text(),
                ReportFormat::Json => report.to_json(),
            };
            vec![ContentBlock::text(body)]
        }))
    }

    /// Создаёт каркас документа (document.md) с метаданными и типовыми разделами.
    /// Существующий файл не перезаписывает.
    #[tool(name = "init")]
    async fn init(
        &self,
        Parameters(p): Parameters<InitParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let code = p.kind.as_deref().unwrap_or("ТЗ");
        let Some(kind) = rgost::DocKind::parse(code) else {
            return Err(ErrorData::invalid_params(
                format!("неизвестный вид документа «{code}»: ожидается ТЗ, ТУ, ПЗ, РЭ или ПМ"),
                None,
            ));
        };
        Ok(respond(rgost::init(Path::new(&p.dir), kind), |path| {
            vec![ContentBlock::text(format!("создан {}", path.display()))]
        }))
    }

    /// Правила проверки: код (для `rgost-allow`), пункт стандарта, что проверяет.
    #[tool(name = "rules")]
    async fn rules(&self) -> Result<CallToolResult, ErrorData> {
        let json =
            serde_json::to_string_pretty(&rgost::rules()).expect("описания правил сериализуются");
        Ok(CallToolResult::success(vec![ContentBlock::text(json)]))
    }

    /// Собирает PDF из исходника: путь к файлу, число страниц и предупреждения.
    #[tool(name = "build")]
    async fn build(
        &self,
        Parameters(p): Parameters<BuildParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let output = p.output.map(PathBuf::from);
        let pdf_a = match p.pdf_a.as_deref().map(|s| (s, rgost::PdfA::parse(s))) {
            None => None,
            Some((_, Some(level))) => Some(level),
            Some((s, None)) => {
                return Err(ErrorData::invalid_params(
                    format!("неизвестный уровень PDF/A «{s}»: ожидается 2b, 2u или 3b"),
                    None,
                ));
            }
        };
        let options = rgost::BuildOptions {
            force: p.force,
            pdf_a,
            engine: engine(p.engine.as_deref())?,
        };
        Ok(respond(
            rgost::build(Path::new(&p.input), output.as_deref(), options),
            |report| {
                vec![ContentBlock::text(format!(
                    "PDF: {}\nстраниц: {}\n{}",
                    report.pdf.display(),
                    report.pages,
                    report.diagnostics
                ))]
            },
        ))
    }

    /// Экспортирует документ в .docx для Word и LibreOffice: путь к файлу и что
    /// перенеслось упрощённо.
    #[tool(name = "export_docx")]
    async fn export_docx(
        &self,
        Parameters(p): Parameters<BuildParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let output = p.output.map(PathBuf::from);
        Ok(respond(
            rgost::export_docx(Path::new(&p.input), output.as_deref()),
            |report| {
                vec![ContentBlock::text(format!(
                    "DOCX: {}\n{}",
                    report.path.display(),
                    report.diagnostics
                ))]
            },
        ))
    }

    /// Импортирует .docx из Word или LibreOffice в document.md и img/: путь,
    /// что перенеслось с догадками и итог check получившегося документа.
    #[tool(name = "import_docx")]
    async fn import_docx(
        &self,
        Parameters(p): Parameters<ImportParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let dir = p.output_dir.map(PathBuf::from);
        Ok(respond(
            rgost::import_docx(Path::new(&p.input), dir.as_deref(), p.force),
            |report| {
                vec![ContentBlock::text(format!(
                    "MD: {}\nрисунков: {}\ncheck: ошибок {}, предупреждений {}\n{}",
                    report.path.display(),
                    report.images,
                    report.errors,
                    report.warnings,
                    report.diagnostics
                ))]
            },
        ))
    }

    /// Сгенерированная разметка Typst — чтобы отлаживать шаблон и генератор.
    #[tool(name = "typst_markup")]
    async fn typst_markup(
        &self,
        Parameters(p): Parameters<InputParams>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(respond(
            rgost::typst_markup(Path::new(&p.input)),
            |markup| vec![ContentBlock::text(markup)],
        ))
    }

    /// Промежуточное представление документа (IR) — нумерация, метки, ссылки.
    #[tool(name = "dump_ir")]
    async fn dump_ir(
        &self,
        Parameters(p): Parameters<InputParams>,
    ) -> Result<CallToolResult, ErrorData> {
        Ok(respond(rgost::dump_ir(Path::new(&p.input)), |ir| {
            vec![ContentBlock::text(ir)]
        }))
    }

    /// Страница документа как PNG — чтобы увидеть вёрстку глазами.
    #[tool(name = "render_page")]
    async fn render_page(
        &self,
        Parameters(p): Parameters<RenderPageParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let page = p.page;
        let engine = engine(p.engine.as_deref())?;
        Ok(respond(
            rgost::render_page(Path::new(&p.input), page, p.ppi.unwrap_or(100.0), engine),
            |(png, pages)| {
                let data = base64::engine::general_purpose::STANDARD.encode(png);
                vec![
                    ContentBlock::text(format!("страница {page} из {pages}")),
                    ContentBlock::image(data, "image/png"),
                ]
            },
        ))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for RgostServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("rgost", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

/// Движок из параметра; неизвестное имя — ошибка параметров.
fn engine(name: Option<&str>) -> Result<rgost::Engine, ErrorData> {
    match name {
        None => Ok(rgost::Engine::default()),
        Some(n) => rgost::Engine::parse(n).ok_or_else(|| {
            ErrorData::invalid_params(
                format!("неизвестный движок «{n}»: ожидается typst или native"),
                None,
            )
        }),
    }
}

/// Ошибки rgost — это результат инструмента (агент его видит и чинит),
/// а не ошибка протокола MCP.
fn respond<T>(result: rgost::Result<T>, ok: impl FnOnce(T) -> Vec<ContentBlock>) -> CallToolResult {
    match result {
        Ok(value) => CallToolResult::success(ok(value)),
        Err(err) => CallToolResult::error(vec![ContentBlock::text(error_chain(&err))]),
    }
}

/// Сообщение ошибки вместе со всеми причинами: «A: B: C».
fn error_chain(err: &dyn std::error::Error) -> String {
    let mut msg = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        msg.push_str(": ");
        msg.push_str(&cause.to_string());
        source = cause.source();
    }
    msg
}

/// Запускает сервер на stdin/stdout и ждёт, пока клиент отключится.
pub async fn serve_stdio() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let service = RgostServer::new().serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}
