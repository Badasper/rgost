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
pub use rgost_core::output::{Paged, RenderError, Renderer};
use typst::WorldExt;
use typst::diag::SourceDiagnostic;
use typst::foundations::{Datetime, Smart};
use typst::syntax::DiagSpanKind;
use typst_layout::PagedDocument;

use world::GostWorld;

const ENGINE: &str = "Typst";

fn engine_error(message: impl Into<String>) -> RenderError {
    RenderError::Engine {
        engine: ENGINE,
        message: message.into(),
    }
}

/// Вывод через Typst.
#[derive(Debug, Default, Clone, Copy)]
pub struct TypstRenderer;

impl TypstRenderer {
    /// Вёрстка с конкретным типом результата (для тестов и отладки).
    pub fn render_typst(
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
                ident,
                date: today,
            }),
            Err(errors) => Err(engine_error(
                errors
                    .iter()
                    .map(|e| describe(&world, e))
                    .collect::<Vec<_>>()
                    .join("\n"),
            )),
        }
    }
}

impl Renderer for TypstRenderer {
    fn render(
        &self,
        doc: &Document<'_>,
        profile: &Profile,
        root: &Path,
    ) -> Result<Box<dyn Paged>, RenderError> {
        Ok(Box::new(self.render_typst(doc, profile, root)?))
    }
}

/// Документ, свёрстанный Typst.
pub struct Rendered {
    document: PagedDocument,
    /// Сгенерированная разметка Typst — для отладки.
    pub markup: String,
    diagnostics: Vec<Diagnostic>,
    ident: String,
    date: Datetime,
}

impl Paged for Rendered {
    fn page_count(&self) -> usize {
        self.document.pages().len()
    }

    fn pdf(&self, pdf_a: Option<PdfA>) -> Result<Vec<u8>, RenderError> {
        let standards = match pdf_a {
            None => typst_pdf::PdfStandards::default(),
            Some(level) => {
                let standard = match level {
                    PdfA::A2b => typst_pdf::PdfStandard::A_2b,
                    PdfA::A2u => typst_pdf::PdfStandard::A_2u,
                    PdfA::A3b => typst_pdf::PdfStandard::A_3b,
                };
                typst_pdf::PdfStandards::new(&[standard])
                    .map_err(|e| engine_error(e.message().to_string()))?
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
            engine_error(
                errors
                    .iter()
                    .map(|e| e.message.to_string())
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        })
    }

    fn page_png(&self, page: usize, ppi: f32) -> Result<Vec<u8>, RenderError> {
        self.pixmap(page, ppi)?
            .encode_png()
            .map_err(|e| RenderError::Png(e.to_string()))
    }

    fn page_rgba(&self, page: usize, ppi: f32) -> Result<rgost_core::output::Pixels, RenderError> {
        let pixmap = self.pixmap(page, ppi)?;
        Ok(rgost_core::output::Pixels {
            width: pixmap.width(),
            height: pixmap.height(),
            rgba: pixmap.take(),
        })
    }

    fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }
}

impl Rendered {
    fn pixmap(&self, page: usize, ppi: f32) -> Result<tiny_skia::Pixmap, RenderError> {
        let index = rgost_core::output::page_index(page, self.page_count())?;
        let options = typst_render::RenderOptions {
            pixel_per_pt: (f64::from(ppi) / 72.0).into(),
            ..Default::default()
        };
        Ok(typst_render::render(
            &self.document.pages()[index],
            &options,
        ))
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
