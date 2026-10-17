//! Список отображения → PDF (pdf-writer).
//!
//! Каждое начертание встраивается подмножеством глифов как шрифт Type0 с
//! потомком CIDFontType2 и кодировкой Identity-H: в тексте пишутся двухбайтные
//! номера глифов. Таблица ToUnicode позволяет копировать и искать текст.

use std::collections::{BTreeMap, HashMap};

use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};
use rgost_fonts::Style;
use subsetter::GlyphRemapper;

use crate::fonts::face;
use crate::frame::{Item, Page};

/// Ошибка записи PDF.
#[derive(Debug, thiserror::Error)]
#[error("не удалось встроить шрифт {style:?}: {message}")]
pub struct PdfError {
    style: Style,
    message: String,
}

/// Используемые глифы одного начертания: старый номер → текст кластера.
#[derive(Default)]
struct UsedFont {
    glyphs: BTreeMap<u16, String>,
    remapper: GlyphRemapper,
}

/// Счётчик номеров объектов PDF.
struct Ids(i32);

impl Ids {
    fn next(&mut self) -> Ref {
        self.0 += 1;
        Ref::new(self.0)
    }
}

/// Пишет PDF.
pub fn write(pages: &[Page], title: Option<&str>) -> Result<Vec<u8>, PdfError> {
    // Проход 1: какие глифы каких начертаний нужны.
    let mut used: HashMap<Style, UsedFont> = HashMap::new();
    for page in pages {
        for item in &page.items {
            if let Item::Text { run, .. } = item {
                let font = used.entry(run.style).or_default();
                for g in &run.glyphs {
                    font.glyphs
                        .entry(g.id)
                        .or_insert_with(|| run.glyph_text(g).to_owned());
                }
            }
        }
    }
    // Новые номера: 0 (.notdef) первым, остальные по возрастанию — детерминированно.
    for font in used.values_mut() {
        font.remapper.remap(0);
        for &gid in font.glyphs.keys() {
            font.remapper.remap(gid);
        }
    }
    let mut styles: Vec<Style> = used.keys().copied().collect();
    styles.sort_by_key(|s| Style::ALL.iter().position(|x| x == s));

    let mut pdf = Pdf::new();
    let mut ids = Ids(0);
    let catalog_id = ids.next();
    let pages_id = ids.next();
    let info_id = ids.next();
    let font_ids: HashMap<Style, Ref> = styles.iter().map(|s| (*s, ids.next())).collect();
    let page_ids: Vec<(Ref, Ref)> = pages.iter().map(|_| (ids.next(), ids.next())).collect();

    pdf.catalog(catalog_id).pages(pages_id);
    pdf.pages(pages_id)
        .kids(page_ids.iter().map(|(page, _)| *page))
        .count(pages.len() as i32);
    let mut info = pdf.document_info(info_id);
    info.creator(pdf_writer::TextStr(&format!(
        "rgost {} (native)",
        env!("CARGO_PKG_VERSION")
    )));
    if let Some(title) = title {
        info.title(pdf_writer::TextStr(title));
    }
    info.finish();

    for (page, (page_id, content_id)) in pages.iter().zip(&page_ids) {
        let content = content(page, &used);
        let mut p = pdf.page(*page_id);
        p.media_box(Rect::new(0.0, 0.0, page.width, page.height))
            .parent(pages_id)
            .contents(*content_id);
        let mut resources = p.resources();
        let mut fonts = resources.fonts();
        for style in &styles {
            fonts.pair(font_name(*style), font_ids[style]);
        }
        fonts.finish();
        resources.finish();
        p.finish();
        pdf.stream(*content_id, &content);
    }

    for style in &styles {
        embed(&mut pdf, &mut ids, *style, font_ids[style], &used[style])?;
    }
    Ok(pdf.finish())
}

fn font_name(style: Style) -> Name<'static> {
    match style {
        Style::Regular => Name(b"F0"),
        Style::Bold => Name(b"F1"),
        Style::Italic => Name(b"F2"),
        Style::BoldItalic => Name(b"F3"),
    }
}

fn postscript_name(style: Style) -> &'static str {
    match style {
        Style::Regular => "PTAstraSerif-Regular",
        Style::Bold => "PTAstraSerif-Bold",
        Style::Italic => "PTAstraSerif-Italic",
        Style::BoldItalic => "PTAstraSerif-BoldItalic",
    }
}

/// Поток содержимого страницы. y переворачивается: в PDF ось вверх.
fn content(page: &Page, used: &HashMap<Style, UsedFont>) -> Vec<u8> {
    let mut c = Content::new();
    for item in &page.items {
        match item {
            Item::Text {
                x,
                baseline,
                run,
                color,
                rotated,
            } => {
                let font = face(run.style);
                let remapper = &used[&run.style].remapper;
                c.set_fill_rgb(color.0, color.1, color.2);
                c.begin_text();
                c.set_font(font_name(run.style), run.size);
                // Поворот на 90° против часовой: ось x текста смотрит вверх.
                let (a, b, cc, d) = if *rotated {
                    (0.0, 1.0, -1.0, 0.0)
                } else {
                    (1.0, 0.0, 0.0, 1.0)
                };
                c.set_text_matrix([a, b, cc, d, *x, page.height - baseline]);
                let mut shown = c.show_positioned();
                let mut items = shown.items();
                let mut chunk: Vec<u8> = Vec::new();
                for g in &run.glyphs {
                    let new = remapper.get(g.id).expect("глиф учтён в проходе 1");
                    chunk.extend_from_slice(&new.to_be_bytes());
                    // Разница между шириной из шейпинга (кернинг) и шириной в PDF.
                    let pdf_advance = font.advance_1000(g.id) * run.size / 1000.0;
                    let delta = g.advance - pdf_advance;
                    if delta.abs() > 0.001 {
                        items.show(Str(&chunk));
                        chunk.clear();
                        items.adjust(-delta * 1000.0 / run.size);
                    }
                }
                if !chunk.is_empty() {
                    items.show(Str(&chunk));
                }
                items.finish();
                shown.finish();
                c.end_text();
            }
            Item::Line { from, to, width } => {
                c.set_line_width(*width);
                c.move_to(from.0, page.height - from.1);
                c.line_to(to.0, page.height - to.1);
                c.stroke();
            }
            Item::Rect {
                origin,
                size,
                width,
            } => {
                c.set_line_width(*width);
                c.rect(origin.0, page.height - origin.1 - size.1, size.0, size.1);
                c.stroke();
            }
        }
    }
    c.finish().into_vec()
}

/// Встраивает подмножество начертания.
fn embed(
    pdf: &mut Pdf,
    ids: &mut Ids,
    style: Style,
    type0_id: Ref,
    used: &UsedFont,
) -> Result<(), PdfError> {
    let font = face(style);
    let subset = subsetter::subset(font.data, 0, &used.remapper).map_err(|e| PdfError {
        style,
        message: e.to_string(),
    })?;
    let cid_id = ids.next();
    let descriptor_id = ids.next();
    let file_id = ids.next();
    let cmap_id = ids.next();
    // Метка подмножества — детерминированная, из начертания.
    // Метка подмножества: ровно 6 заглавных латинских букв (ISO 32000, 9.6.4).
    let base = format!("RGOST{}+{}", style_tag(style), postscript_name(style));
    let base = Name(base.as_bytes());
    let system_info = SystemInfo {
        registry: Str(b"Adobe"),
        ordering: Str(b"Identity"),
        supplement: 0,
    };

    pdf.type0_font(type0_id)
        .base_font(base)
        .encoding_predefined(Name(b"Identity-H"))
        .descendant_font(cid_id)
        .to_unicode(cmap_id);

    // Ширины по новым номерам глифов.
    let mut widths = vec![0.0; usize::from(used.remapper.num_gids())];
    for &old in std::iter::once(&0).chain(used.glyphs.keys()) {
        if let Some(new) = used.remapper.get(old) {
            widths[usize::from(new)] = font.advance_1000(old);
        }
    }
    let mut cid = pdf.cid_font(cid_id);
    cid.subtype(CidFontType::Type2)
        .base_font(base)
        .system_info(system_info)
        .font_descriptor(descriptor_id)
        .default_width(0.0)
        .cid_to_gid_map_predefined(Name(b"Identity"));
    cid.widths().consecutive(0, widths);
    cid.finish();

    let ttf = &font.face;
    let scale = 1000.0 / font.upem;
    let bbox = ttf.global_bounding_box();
    let mut flags = FontFlags::SERIF | FontFlags::NON_SYMBOLIC;
    if matches!(style, Style::Italic | Style::BoldItalic) {
        flags |= FontFlags::ITALIC;
    }
    pdf.font_descriptor(descriptor_id)
        .name(base)
        .flags(flags)
        .bbox(Rect::new(
            f32::from(bbox.x_min) * scale,
            f32::from(bbox.y_min) * scale,
            f32::from(bbox.x_max) * scale,
            f32::from(bbox.y_max) * scale,
        ))
        .italic_angle(ttf.italic_angle())
        .ascent(f32::from(ttf.ascender()) * scale)
        .descent(f32::from(ttf.descender()) * scale)
        .cap_height(f32::from(ttf.capital_height().unwrap_or(ttf.ascender())) * scale)
        .stem_v(if matches!(style, Style::Bold | Style::BoldItalic) {
            140.0
        } else {
            80.0
        })
        .font_file2(file_id);

    pdf.stream(file_id, &subset)
        .pair(Name(b"Length1"), subset.len() as i32);

    let mut cmap = UnicodeCmap::new(Name(b"Custom"), system_info);
    for (old, text) in &used.glyphs {
        if let Some(new) = used.remapper.get(*old) {
            cmap.pair_with_multiple(new, text.chars());
        }
    }
    pdf.cmap(cmap_id, &cmap.finish());
    Ok(())
}

fn style_tag(style: Style) -> char {
    match style {
        Style::Regular => 'R',
        Style::Bold => 'B',
        Style::Italic => 'I',
        Style::BoldItalic => 'J',
    }
}
