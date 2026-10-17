//! Вывод документа в PDF через Typst.
//!
//! IR → разметка Typst ([`codegen`]) → компиляция в процессе ([`world`]) →
//! PDF или PNG отдельной страницы. Шаблон оформления — `typst/gost.typ`.

pub mod codegen;
pub mod math;
pub mod world;

use std::path::Path;

use rgost_core::Profile;
use rgost_core::diag::Diagnostic;
use rgost_core::ir::Document;
use rgost_core::metadata::PdfA;
use typst::WorldExt;
use typst::diag::SourceDiagnostic;
use typst::foundations::{Datetime, Smart};
use typst::syntax::DiagSpanKind;
use typst_layout::PagedDocument;

use world::GostWorld;

/// Ошибка вывода.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// Typst не смог собрать документ. Обычно это ошибка в rgost, а не в документе.
    #[error("Typst не собрал документ:\n{0}")]
    Typst(String),
    /// Запрошена страница, которой нет.
    #[error("в документе {count} стр., страницы {page} нет")]
    PageOutOfRange {
        /// Запрошенная страница (с 1).
        page: usize,
        /// Всего страниц.
        count: usize,
    },
    /// Не удалось закодировать PNG.
    #[error("не удалось закодировать PNG: {0}")]
    Png(String),
}

/// Способ вывода документа (PRD, 8.1): сейчас — Typst, позже — свой движок.
pub trait Renderer {
    /// Свёрстанный документ.
    type Output;

    /// Вёрстка документа; `root` — каталог исходника.
    fn render(
        &self,
        doc: &Document<'_>,
        profile: &Profile,
        root: &Path,
    ) -> Result<Self::Output, RenderError>;
}

/// Вывод через Typst.
#[derive(Debug, Default, Clone, Copy)]
pub struct TypstRenderer;

impl Renderer for TypstRenderer {
    type Output = Rendered;

    fn render(
        &self,
        doc: &Document<'_>,
        profile: &Profile,
        root: &Path,
    ) -> Result<Rendered, RenderError> {
        let today = world::today();
        // Идентификатор PDF — из обозначения документа: одинаковый вход даёт
        // побайтно одинаковый файл (FR-14).
        let d = &doc.meta.document;
        let ident = d
            .designation
            .clone()
            .or_else(|| d.title.clone())
            .unwrap_or_else(|| "rgost".to_owned());
        let pdf_a = doc.meta.output.pdf_a;
        let year = today.year().unwrap_or(1970);
        let generated = codegen::generate(doc, profile, root, year);
        let world = GostWorld::new(generated.markup.clone(), root.to_owned(), today);
        let warned = typst::compile::<PagedDocument>(&world);
        let mut diagnostics = generated.diagnostics;
        // Предупреждения Typst — признак ошибки в шаблоне или генераторе.
        for w in &warned.warnings {
            diagnostics.push(Diagnostic::warning(
                "render::typst",
                describe(&world, w),
                Default::default(),
            ));
        }
        match warned.output {
            Ok(document) => Ok(Rendered {
                document,
                markup: generated.markup,
                diagnostics,
                pdf_a,
                ident,
                date: today,
            }),
            Err(errors) => Err(RenderError::Typst(
                errors
                    .iter()
                    .map(|e| describe(&world, e))
                    .collect::<Vec<_>>()
                    .join("\n"),
            )),
        }
    }
}

/// Свёрстанный документ.
pub struct Rendered {
    document: PagedDocument,
    /// Сгенерированная разметка Typst — для отладки.
    pub markup: String,
    /// Предупреждения вывода.
    pub diagnostics: Vec<Diagnostic>,
    /// Уровень PDF/A; по умолчанию — из метаданных документа.
    pub pdf_a: Option<PdfA>,
    ident: String,
    date: Datetime,
}

impl Rendered {
    /// Число страниц.
    pub fn page_count(&self) -> usize {
        self.document.pages().len()
    }

    /// PDF.
    pub fn pdf(&self) -> Result<Vec<u8>, RenderError> {
        let standards = match self.pdf_a {
            None => typst_pdf::PdfStandards::default(),
            Some(level) => {
                let standard = match level {
                    PdfA::A2b => typst_pdf::PdfStandard::A_2b,
                    PdfA::A2u => typst_pdf::PdfStandard::A_2u,
                    PdfA::A3b => typst_pdf::PdfStandard::A_3b,
                };
                typst_pdf::PdfStandards::new(&[standard])
                    .map_err(|e| RenderError::Typst(e.message().to_string()))?
            }
        };
        let timestamp = Datetime::from_ymd_hms(
            self.date.year().unwrap_or(1970),
            self.date.month().unwrap_or(1),
            self.date.day().unwrap_or(1),
            0,
            0,
            0,
        )
        .map(typst_pdf::Timestamp::new_utc);
        let options = typst_pdf::PdfOptions {
            ident: Smart::Custom(self.ident.clone()),
            creator: Smart::Custom(Some(format!("rgost {}", env!("CARGO_PKG_VERSION")))),
            timestamp,
            standards,
            ..Default::default()
        };
        typst_pdf::pdf(&self.document, &options).map_err(|errors| {
            RenderError::Typst(
                errors
                    .iter()
                    .map(|e| e.message.to_string())
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        })
    }

    /// Страница `page` (с 1) в PNG; `ppi` — пикселей на дюйм.
    pub fn page_png(&self, page: usize, ppi: f32) -> Result<Vec<u8>, RenderError> {
        let count = self.page_count();
        let index = page
            .checked_sub(1)
            .filter(|&i| i < count)
            .ok_or(RenderError::PageOutOfRange { page, count })?;
        let options = typst_render::RenderOptions {
            pixel_per_pt: (f64::from(ppi) / 72.0).into(),
            ..Default::default()
        };
        let pixmap = typst_render::render(&self.document.pages()[index], &options);
        pixmap
            .encode_png()
            .map_err(|e| RenderError::Png(e.to_string()))
    }
}

/// Сообщение Typst с местом: `main.typ:12: …` и строкой разметки.
fn describe(world: &GostWorld, diag: &SourceDiagnostic) -> String {
    let mut msg = diag.message.to_string();
    let file = match diag.span.get() {
        DiagSpanKind::Number { id, .. } | DiagSpanKind::Range { id, .. } => Some(id),
        DiagSpanKind::Detached => None,
    };
    let source = match file {
        Some(id) if id == world.main_source().id() => Some(("main.typ", world.main_source())),
        Some(id) if id == world.template_source().id() => {
            Some(("gost.typ", world.template_source()))
        }
        _ => None,
    };
    if let (Some((name, source)), Some(range)) = (source, world.range(diag.span)) {
        if let Some(line) = source.lines().byte_to_line(range.start) {
            let text = source.text().lines().nth(line).unwrap_or("").trim();
            msg = format!("{name}:{}: {msg}\n    {text}", line + 1);
        }
    }
    for hint in &diag.hints {
        msg.push_str("\n    подсказка: ");
        msg.push_str(&hint.v);
    }
    msg
}
