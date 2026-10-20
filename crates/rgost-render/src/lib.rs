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
pub use rgost_core::output::{Anchor, Paged, RenderError, RenderOptions, Renderer};
use typst::WorldExt;
use typst::diag::SourceDiagnostic;
use typst::foundations::{Datetime, Smart};
use typst::layout::Transform;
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
    /// Вёрстка с конкретным типом результата (для тестов и отладки) — со всеми
    /// метками блоков, как для редактора.
    pub fn render_typst(
        &self,
        doc: &Document<'_>,
        profile: &Profile,
        root: &Path,
    ) -> Result<Rendered, RenderError> {
        self.render_typst_with(doc, profile, root, RenderOptions::FULL)
    }

    /// То же, но с выбором дополнительных результатов: без меток блоков вёрстка
    /// дешевле (см. [`RenderOptions`]).
    pub fn render_typst_with(
        &self,
        doc: &Document<'_>,
        profile: &Profile,
        root: &Path,
        options: RenderOptions,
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
        let generated = codegen::generate(doc, profile, root, year, options.anchors);
        let world = GostWorld::new(generated.markup.clone(), root.to_owned(), today);
        let warned = typst::compile::<PagedDocument>(&world);
        // Кэш comemo (шрифты, глифы, раскладка, картинки) между вёрстками растёт,
        // а сам не вытесняется: в редакторе это сотни правок без перезапуска.
        // 30 — как у CLI самого Typst: брошенное 30 вёрсток назад освобождается.
        comemo::evict(30);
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
                anchors: if options.anchors {
                    anchors(&document, &Margins::new(doc, profile))
                } else {
                    Vec::new()
                },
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

    fn render_with(
        &self,
        doc: &Document<'_>,
        profile: &Profile,
        root: &Path,
        options: RenderOptions,
    ) -> Result<Box<dyn Paged>, RenderError> {
        Ok(Box::new(
            self.render_typst_with(doc, profile, root, options)?,
        ))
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
    anchors: Vec<Anchor>,
}

impl Paged for Rendered {
    fn page_count(&self) -> usize {
        self.document.pages().len()
    }

    fn page_size(&self, page: usize) -> (f32, f32) {
        match page
            .checked_sub(1)
            .and_then(|i| self.document.pages().get(i))
        {
            Some(p) => {
                let size = p.frame.size();
                (size.x.to_pt() as f32, size.y.to_pt() as f32)
            }
            None => (595.28, 841.89),
        }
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
        let pixmap = self.pixmap(page, ppi)?;
        let (width, height) = (pixmap.width(), pixmap.height());
        encode_png(width, height, &pixmap.take_demultiplied())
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

    fn anchors(&self) -> &[Anchor] {
        &self.anchors
    }
}

/// Поле набора на листе, пункты: границы подсветки блока.
#[derive(Clone, Copy)]
struct TextArea {
    left: f32,
    right: f32,
    bottom: f32,
}

/// Поля книжного листа, пункты: из них — поле набора любого листа.
struct Margins {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl Margins {
    fn new(doc: &Document<'_>, profile: &Profile) -> Self {
        let pt = |mm: f64| (mm * 72.0 / 25.4) as f32;
        if doc.meta.layout.frame.unwrap_or(true) {
            let (f, t) = (&profile.frame, &profile.text);
            // Снизу — над основной надписью формы 2а (15 мм).
            Self {
                left: pt(f.left.0 + t.inset_horizontal.0),
                right: pt(f.right.0 + t.inset_horizontal.0),
                top: pt(f.top.0 + t.inset_vertical.0),
                bottom: pt(f.bottom.0 + 15.0 + t.inset_vertical.0),
            }
        } else {
            let m = &profile.frameless;
            Self {
                left: pt(m.left.0),
                right: pt(m.right.0),
                top: pt(m.top.0),
                bottom: pt(m.bottom.0),
            }
        }
    }

    /// Поле набора листа `width` × `height`. Альбомный лист — книжный,
    /// повёрнутый по часовой стрелке: его левое поле — нижнее книжного, правое —
    /// верхнее, нижнее — правое (см. `landscape_margin` в генераторе).
    fn area(&self, width: f32, height: f32) -> TextArea {
        if width > height {
            TextArea {
                left: self.bottom,
                right: width - self.top,
                bottom: height - self.right,
            }
        } else {
            TextArea {
                left: self.left,
                right: width - self.right,
                bottom: height - self.bottom,
            }
        }
    }
}

/// Положения меток `rgost-src` (см. `codegen::ANCHOR_LABEL`). Метка заголовка
/// есть и в содержании — по каждому смещению берётся последняя.
fn anchors(document: &PagedDocument, margins: &Margins) -> Vec<Anchor> {
    use typst::foundations::{Label, Selector, Value};
    use typst::introspection::{Introspector, MetadataElem};
    use typst::utils::PicoStr;

    let Some(label) = Label::new(PicoStr::intern(codegen::ANCHOR_LABEL)) else {
        return Vec::new();
    };
    let introspector = document.introspector();
    let mut found: Vec<(usize, usize, f32)> = Vec::new();
    for content in introspector.query(&Selector::Label(label)) {
        let Some(meta) = content.to_packed::<MetadataElem>() else {
            continue;
        };
        let Value::Int(offset) = meta.value else {
            continue;
        };
        let Some(pos) = content.location().and_then(|l| introspector.position(l)) else {
            continue;
        };
        let offset = usize::try_from(offset).unwrap_or(0);
        found.retain(|(o, ..)| *o != offset);
        found.push((offset, pos.page.get(), pos.point.y.to_pt() as f32));
    }
    // Точка метки — верх строки у абзаца, но базовая линия внутри заголовка;
    // поэтому полоса подгоняется к настоящим строкам и картинкам листа.
    // Поле набора — своё у каждого листа: альбомные повёрнуты.
    let areas: Vec<TextArea> = document
        .pages()
        .iter()
        .map(|page| {
            let size = page.frame.size();
            margins.area(size.x.to_pt() as f32, size.y.to_pt() as f32)
        })
        .collect();
    let area_of = |page: usize| areas.get(page - 1).copied().unwrap_or(areas[0]);
    let ink: Vec<Vec<Ink>> = document
        .pages()
        .iter()
        .zip(&areas)
        .map(|(page, area)| {
            let mut boxes = Vec::new();
            collect_ink(&page.frame, Transform::identity(), area, &mut boxes);
            boxes
        })
        .collect();
    let page_ink = |page: usize| ink.get(page - 1).map(Vec::as_slice).unwrap_or(&[]);
    let mut placed: Vec<(usize, usize, f32)> = found
        .into_iter()
        .map(|(offset, page, y)| (offset, page, line_top(page_ink(page), y)))
        .collect();
    placed.sort_by(|a, b| {
        (a.1, a.2)
            .partial_cmp(&(b.1, b.2))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    const PAD: f32 = 2.0;
    (0..placed.len())
        .map(|i| {
            let (offset, page, top) = placed[i];
            let area = area_of(page);
            let next = placed
                .get(i + 1)
                .filter(|next| next.1 == page && next.2 > top)
                .map_or(area.bottom, |next| next.2);
            // Низ — последняя строка до следующего блока; пустое место под
            // заголовком в подсветку не входит.
            let bottom = page_ink(page)
                .iter()
                .filter(|b| b.top >= top - 0.5 && b.bottom <= next + 0.5)
                .map(|b| b.bottom)
                .fold(None, |acc: Option<f32>, b| {
                    Some(acc.map_or(b, |a| a.max(b)))
                })
                .unwrap_or(next - PAD);
            Anchor {
                offset,
                page,
                top: top - PAD,
                bottom: (bottom + PAD).max(top + PAD),
                left: area.left,
                right: area.right,
            }
        })
        .collect()
}

/// Прямоугольник строки текста или картинки на листе, пункты по вертикали.
#[derive(Debug, Clone, Copy)]
struct Ink {
    top: f32,
    bottom: f32,
}

/// Строки и картинки внутри поля набора (без основной надписи и граф на
/// поле подшивки).
fn collect_ink(frame: &typst::layout::Frame, ts: Transform, area: &TextArea, out: &mut Vec<Ink>) {
    use typst::layout::{FrameItem, Point};
    for (pos, item) in frame.items() {
        let at = |dy: typst::layout::Abs| Point::new(pos.x, pos.y + dy).transform(ts);
        let (top, bottom) = match item {
            FrameItem::Group(group) => {
                let inner = ts
                    .pre_concat(Transform::translate(pos.x, pos.y))
                    .pre_concat(group.transform);
                collect_ink(&group.frame, inner, area, out);
                continue;
            }
            // Текст стоит на базовой линии: вверх — высота прописных, вниз — выносные.
            FrameItem::Text(text) => (at(-text.size * 0.8), at(text.size * 0.25)),
            FrameItem::Image(_, size, _) => (at(typst::layout::Abs::zero()), at(size.y)),
            _ => continue,
        };
        let x = top.x.to_pt() as f32;
        let (top, bottom) = (top.y.to_pt() as f32, bottom.y.to_pt() as f32);
        if x >= area.left - 6.0 && x <= area.right && bottom <= area.bottom + 6.0 {
            out.push(Ink { top, bottom });
        }
    }
}

/// Верх строки, в которой стоит точка метки `y`; если строки нет — точка.
fn line_top(ink: &[Ink], y: f32) -> f32 {
    ink.iter()
        .filter(|b| b.top <= y + 4.0 && b.bottom >= y - 1.0)
        .map(|b| b.top)
        .fold(None, |acc: Option<f32>, t| {
            Some(acc.map_or(t, |a| a.min(t)))
        })
        .unwrap_or(y)
}

/// PNG страницы для предпросмотра.
///
/// Страницы редакторы рисуют на каждую правку, поэтому сжатие здесь быстрое
/// (`Fast` + фильтр `Sub`), а не «как получится у tiny-skia»: на A4 при 110 ppi
/// это 1–2 мс вместо 12–25 мс ценой файла втрое больше (≈130 КБ вместо 40 КБ).
/// Для `render-page` и редакторов обмен выгодный.
fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, RenderError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_filter(png::Filter::Sub);
        let mut writer = encoder
            .write_header()
            .map_err(|e| RenderError::Png(e.to_string()))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| RenderError::Png(e.to_string()))?;
    }
    Ok(out)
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
