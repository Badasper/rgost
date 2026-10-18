//! Собственный движок вёрстки rgost (учебный). См. docs/native-engine.md.
//!
//! IR → [`flow`] (строки и страницы) → список отображения [`frame`] →
//! [`pdf`] или [`raster`].

pub mod flow;
pub mod fonts;
pub mod frame;
pub mod linebreak;
pub mod pdf;
pub mod raster;
pub mod shape;
pub mod stamp;
pub mod text;

use std::path::Path;

use rgost_core::Profile;
use rgost_core::diag::Diagnostic;
use rgost_core::ir::Document;
use rgost_core::metadata::PdfA;
use rgost_core::output::{Paged, RenderError, Renderer, page_index};

const ENGINE: &str = "native";

/// Собственный движок.
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeRenderer;

impl Renderer for NativeRenderer {
    fn render(
        &self,
        doc: &Document<'_>,
        profile: &Profile,
        _root: &Path,
    ) -> Result<Box<dyn Paged>, RenderError> {
        let (year, ..) = rgost_core::date::today();
        let laid = flow::layout(doc, profile, year);
        Ok(Box::new(NativeDoc {
            pages: laid.pages,
            diagnostics: laid.diagnostics,
            title: doc.meta.document.title.clone(),
        }))
    }
}

/// Документ, свёрстанный собственным движком.
pub struct NativeDoc {
    /// Страницы.
    pub pages: Vec<frame::Page>,
    diagnostics: Vec<Diagnostic>,
    title: Option<String>,
}

impl Paged for NativeDoc {
    fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn pdf(&self, pdf_a: Option<PdfA>) -> Result<Vec<u8>, RenderError> {
        if let Some(level) = pdf_a {
            return Err(RenderError::Unsupported {
                engine: ENGINE,
                what: format!("PDF/A-{}", level.as_str()),
            });
        }
        pdf::write(&self.pages, self.title.as_deref()).map_err(|e| RenderError::Engine {
            engine: ENGINE,
            message: e.to_string(),
        })
    }

    fn page_png(&self, page: usize, ppi: f32) -> Result<Vec<u8>, RenderError> {
        let index = page_index(page, self.page_count())?;
        raster::render(&self.pages[index], ppi).map_err(RenderError::Png)
    }

    fn page_rgba(&self, page: usize, ppi: f32) -> Result<rgost_core::output::Pixels, RenderError> {
        let index = page_index(page, self.page_count())?;
        let pixmap = raster::draw(&self.pages[index], ppi).map_err(RenderError::Png)?;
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
