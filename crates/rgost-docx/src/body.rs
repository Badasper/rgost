//! IR → тело `word/document.xml`, сноски и рисунки.
//!
//! Номера разделов, таблиц, рисунков и формул уже посчитаны в rgost и пишутся
//! текстом: так документ в Word выглядит ровно как PDF, а заголовки остаются
//! заголовками (уровни структуры для содержания и навигации).

use std::collections::HashMap;
use std::path::Path;

use rgost_core::Profile;
use rgost_core::diag::{Diagnostic, Span};
use rgost_core::ir::{
    Block, Container, Document, Figure, Formula, Inline, List, Section, SectionKind, Table,
    plain_text,
};
use rgost_core::typography::bind_units;

use crate::styles::text_width_twips;
use crate::xml::{border_eighths, emu, esc, para, run, tw};

/// Картинка для `word/media`.
pub struct Media {
    /// Имя файла в пакете: `image1.png`.
    pub name: String,
    /// Id связи в `document.xml.rels`.
    pub rel_id: String,
    /// Содержимое.
    pub bytes: Vec<u8>,
}

/// Маркеры границ альбомного блока в `Body::xml`: сборка пакета заменяет их
/// абзацами со свойствами раздела (`lib.rs`). Управляющих символов в тексте
/// XML не бывает — маркер не спутать с содержимым.
pub const LANDSCAPE_START: &str = "\u{1}rgost-landscape-start\u{1}";
/// Конец альбомного блока.
pub const LANDSCAPE_END: &str = "\u{1}rgost-landscape-end\u{1}";

/// Результат перевода тела.
pub struct Body {
    /// Абзацы и таблицы тела (без `w:sectPr` последнего раздела).
    pub xml: String,
    /// Тексты сносок по номерам (с 1).
    pub footnotes: Vec<String>,
    /// Картинки.
    pub media: Vec<Media>,
    /// Предупреждения: что не перенеслось.
    pub diagnostics: Vec<Diagnostic>,
    /// Есть альбомные блоки — нужны колонтитулы альбомного раздела.
    pub landscape: bool,
}

/// Переводит тело документа.
pub fn body(doc: &Document<'_>, profile: &Profile, root: &Path) -> Body {
    let mut footnote_defs = HashMap::new();
    collect_footnotes(&doc.body, &mut footnote_defs);
    let mut b = Builder {
        profile,
        root,
        out: String::new(),
        footnote_defs,
        footnotes: Vec::new(),
        media: Vec::new(),
        diags: Vec::new(),
        started: false,
        span: Span::default(),
        in_landscape: false,
        landscape: false,
        frame: doc.meta.layout.frame.unwrap_or(true),
    };
    b.blocks(&doc.body, 1, 0);
    Body {
        xml: b.out,
        footnotes: b.footnotes,
        media: b.media,
        diagnostics: b.diags,
        landscape: b.landscape,
    }
}

struct Builder<'a, 'src> {
    profile: &'a Profile,
    root: &'a Path,
    out: String,
    footnote_defs: HashMap<&'a str, &'a [Block<'src>]>,
    footnotes: Vec<String>,
    media: Vec<Media>,
    diags: Vec<Diagnostic>,
    started: bool,
    span: Span,
    /// Сейчас выводится альбомный блок: ширина набора — от альбомного листа.
    in_landscape: bool,
    /// Альбомные блоки были.
    landscape: bool,
    /// С рамкой и основной надписью.
    frame: bool,
}

fn collect_footnotes<'a, 'src>(
    blocks: &'a [Block<'src>],
    out: &mut HashMap<&'a str, &'a [Block<'src>]>,
) {
    for block in blocks {
        match block {
            Block::Footnote(f) => {
                out.insert(f.name.as_ref(), f.blocks.as_slice());
            }
            Block::Section(s) => collect_footnotes(&s.children, out),
            Block::Note(c) | Block::Where(c) | Block::Landscape(c) => {
                collect_footnotes(&c.children, out)
            }
            Block::List(l) => {
                for item in &l.items {
                    collect_footnotes(&item.blocks, out);
                }
            }
            _ => {}
        }
    }
}

impl<'a, 'src> Builder<'a, 'src> {
    fn warn(&mut self, message: impl Into<String>) {
        self.diags
            .push(Diagnostic::warning("docx::export", message, self.span));
    }

    fn blocks(&mut self, blocks: &'a [Block<'src>], depth: u8, list_depth: usize) {
        let mut iter = blocks.iter().peekable();
        while let Some(block) = iter.next() {
            // Подрисуночный текст — между рисунком и подписью (п. 6.9.4).
            match (block, iter.peek()) {
                (Block::Figure(f), Some(Block::Where(c))) => {
                    self.figure_image(f);
                    self.where_block(c, depth, list_depth);
                    self.figure_caption(f);
                    iter.next();
                }
                _ => self.block(block, depth, list_depth),
            }
            if depth == 1 {
                self.started = true;
            }
        }
    }

    fn where_block(&mut self, c: &'a Container<'src>, depth: u8, list_depth: usize) {
        for child in &c.children {
            match child {
                Block::Paragraph(p) => {
                    let runs = self.inlines(&p.content, false, false);
                    self.out.push_str(&para("NoIndent", &runs));
                }
                other => self.block(other, depth, list_depth),
            }
        }
    }

    fn block(&mut self, block: &'a Block<'src>, depth: u8, list_depth: usize) {
        match block {
            Block::Section(s) => self.section(s, depth),
            Block::Paragraph(p) => {
                self.span = p.span;
                let runs = self.inlines(&p.content, false, false);
                self.out.push_str(&para("Normal", &runs));
            }
            Block::List(l) => self.list(l, list_depth),
            Block::Table(t) => self.table(t),
            Block::Figure(f) => {
                self.figure_image(f);
                self.figure_caption(f);
            }
            Block::Formula(f) => self.formula(f),
            Block::Note(c) => self.note(c),
            Block::Where(c) => self.where_block(c, depth, list_depth),
            Block::Code(c) => {
                for line in c.text.lines() {
                    self.out.push_str(&para("Code", &run(line, false, false)));
                }
            }
            Block::Footnote(_) => {} // текст — в footnotes.xml по месту ссылки
            Block::PageBreak(_) => self
                .out
                .push_str(r#"<w:p><w:pPr><w:pStyle w:val="NoIndent"/></w:pPr><w:r><w:br w:type="page"/></w:r></w:p>"#),
            Block::Landscape(c) => self.landscape(c, depth, list_depth),
        }
    }

    fn section(&mut self, s: &'a Section<'src>, depth: u8) {
        self.span = s.span;
        let new_page = depth == 1 && self.started && self.profile.headings.section_new_page;
        let page_break = if new_page { "<w:pageBreakBefore/>" } else { "" };
        let title = self.inlines(&s.title, false, false);
        match s.kind {
            SectionKind::Regular => {
                let level = depth.clamp(1, 3);
                let number = s
                    .number
                    .as_ref()
                    .map(|n| run(&format!("{n} "), false, false))
                    .unwrap_or_default();
                self.out.push_str(&format!(
                    r#"<w:p><w:pPr><w:pStyle w:val="Heading{level}"/>{page_break}</w:pPr>{number}{title}</w:p>"#
                ));
            }
            SectionKind::Unnumbered => {
                let name = plain_text(&s.title).trim().to_lowercase();
                self.out.push_str(&format!(
                    r#"<w:p><w:pPr><w:pStyle w:val="Unnumbered"/>{page_break}</w:pPr>{title}</w:p>"#
                ));
                if s.children.is_empty() && name == "содержание" {
                    self.toc();
                } else if s.children.is_empty() && name == "лист регистрации изменений"
                {
                    self.change_log();
                }
            }
            SectionKind::Appendix(status) => {
                let designation = s.number.as_ref().map(|n| n.to_string()).unwrap_or_default();
                let status = status
                    .map(|st| {
                        format!(
                            "<w:r><w:br/></w:r>{}",
                            run(&format!("({})", st.as_str()), false, false)
                        )
                    })
                    .unwrap_or_default();
                // Один абзац-заголовок: в содержании «Приложение А …», на странице — три строки.
                self.out.push_str(&format!(
                    r#"<w:p><w:pPr><w:pStyle w:val="AppendixHeading"/></w:pPr>{}{status}<w:r><w:br/></w:r>{title}</w:p>"#,
                    run(&format!("Приложение {designation}"), false, false)
                ));
            }
        }
        self.blocks(&s.children, depth + 1, 0);
    }

    /// Поле содержания: Word строит его при открытии (`updateFields` в settings).
    fn toc(&mut self) {
        self.out.push_str(
            r#"<w:p><w:pPr><w:pStyle w:val="NoIndent"/></w:pPr><w:r><w:fldChar w:fldCharType="begin" w:dirty="true"/></w:r><w:r><w:instrText xml:space="preserve"> TOC \o "1-3" \h \z \u </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>Содержание строится при открытии документа (или F9).</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#,
        );
    }

    /// Лист регистрации изменений по форме 3 ГОСТ Р 2.503-2023.
    fn change_log(&mut self) {
        let widths = [52, 73, 72, 61, 81, 92, 89, 145, 83, 53];
        let total: i64 = widths.iter().sum();
        let full = text_width_twips(self.profile);
        let cols: Vec<i64> = widths.iter().map(|w| w * full / total).collect();
        let thin = border_eighths(0.25);
        let cell = |w: i64, text: &str, extra: &str| {
            format!(
                r#"<w:tc><w:tcPr><w:tcW w:w="{w}" w:type="dxa"/>{extra}<w:vAlign w:val="center"/></w:tcPr><w:p><w:pPr><w:pStyle w:val="TableText"/><w:jc w:val="center"/></w:pPr>{}</w:p></w:tc>"#,
                run(text, false, false)
            )
        };
        let mut x = format!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="{full}" w:type="dxa"/><w:tblLayout w:type="fixed"/><w:tblBorders><w:top w:val="single" w:sz="{thin}"/><w:left w:val="single" w:sz="{thin}"/><w:bottom w:val="single" w:sz="{thin}"/><w:right w:val="single" w:sz="{thin}"/><w:insideH w:val="single" w:sz="{thin}"/><w:insideV w:val="single" w:sz="{thin}"/></w:tblBorders></w:tblPr><w:tblGrid>{}</w:tblGrid>"#,
            cols.iter()
                .map(|w| format!(r#"<w:gridCol w:w="{w}"/>"#))
                .collect::<String>()
        );
        let span = |n: u32| format!(r#"<w:gridSpan w:val="{n}"/>"#);
        x.push_str(&format!(
            r#"<w:tr><w:trPr><w:tblHeader/></w:trPr>{}</w:tr>"#,
            cell(full, "Лист регистрации изменений", &span(10))
        ));
        let restart = r#"<w:vMerge w:val="restart"/>"#;
        let cont = "<w:vMerge/>";
        x.push_str(&format!(
            "<w:tr><w:trPr><w:tblHeader/></w:trPr>{}{}{}{}{}{}{}</w:tr>",
            cell(cols[0], "Изм.", restart),
            cell(cols[1..5].iter().sum(), "Номера листов (страниц)", &span(4)),
            cell(cols[5], "Всего листов (страниц) в документе", restart),
            cell(cols[6], "Номер документа", restart),
            cell(
                cols[7],
                "Входящий номер сопроводительного документа и дата",
                restart
            ),
            cell(cols[8], "Подпись", restart),
            cell(cols[9], "Дата", restart),
        ));
        x.push_str(&format!(
            "<w:tr><w:trPr><w:tblHeader/></w:trPr>{}{}{}{}{}{}{}{}{}{}</w:tr>",
            cell(cols[0], "", cont),
            cell(cols[1], "изменённых", ""),
            cell(cols[2], "заменённых", ""),
            cell(cols[3], "новых", ""),
            cell(cols[4], "аннулированных", ""),
            cell(cols[5], "", cont),
            cell(cols[6], "", cont),
            cell(cols[7], "", cont),
            cell(cols[8], "", cont),
            cell(cols[9], "", cont),
        ));
        let row_h = tw(8.0);
        for _ in 0..24 {
            x.push_str(&format!(
                r#"<w:tr><w:trPr><w:trHeight w:val="{row_h}" w:hRule="exact"/></w:trPr>"#
            ));
            for w in &cols {
                x.push_str(&cell(*w, "", ""));
            }
            x.push_str("</w:tr>");
        }
        x.push_str("</w:tbl>");
        self.out.push_str(&x);
    }

    fn list(&mut self, l: &'a List<'src>, list_depth: usize) {
        let indent = tw(self.profile.text.paragraph_indent.0) * (list_depth as i64 + 1);
        for item in &l.items {
            let marker = item.marker.as_deref().unwrap_or("-");
            let (first, rest) = match item.blocks.split_first() {
                Some((Block::Paragraph(p), rest)) => (self.inlines(&p.content, false, false), rest),
                _ => (String::new(), item.blocks.as_slice()),
            };
            self.out.push_str(&format!(
                r#"<w:p><w:pPr><w:pStyle w:val="Normal"/><w:ind w:firstLine="{indent}"/></w:pPr>{}{first}</w:p>"#,
                run(&format!("{marker} "), false, false)
            ));
            for block in rest {
                match block {
                    Block::List(nested) => self.list(nested, list_depth + 1),
                    other => self.block(other, 2, list_depth),
                }
            }
        }
    }

    fn table(&mut self, t: &'a Table<'src>) {
        self.span = t.span;
        let number = t.number.as_ref().map(|n| n.to_string()).unwrap_or_default();
        let caption = match &t.caption {
            Some(c) => format!(" — {}", plain_text(c)),
            None => String::new(),
        };
        // «Таблица» — разреженным шрифтом (п. 6.8.2).
        self.out.push_str(&para(
            "TableCaption",
            &format!(
                r#"<w:r><w:rPr><w:spacing w:val="40"/></w:rPr><w:t>Таблица</w:t></w:r>{}"#,
                run(&format!(" {number}{caption}"), false, false)
            ),
        ));
        let columns = t
            .header
            .len()
            .max(t.rows.iter().map(Vec::len).max().unwrap_or(0))
            .max(1);
        let full = self.text_width();
        let col = full / columns as i64;
        let thin = border_eighths(0.25);
        let mut x = format!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="{full}" w:type="dxa"/><w:tblLayout w:type="fixed"/><w:tblBorders><w:top w:val="single" w:sz="{thin}"/><w:left w:val="single" w:sz="{thin}"/><w:bottom w:val="single" w:sz="{thin}"/><w:right w:val="single" w:sz="{thin}"/><w:insideH w:val="single" w:sz="{thin}"/><w:insideV w:val="single" w:sz="{thin}"/></w:tblBorders></w:tblPr><w:tblGrid>{}</w:tblGrid>"#,
            format!(r#"<w:gridCol w:w="{col}"/>"#).repeat(columns)
        );
        // Высота строк не менее 8 мм (п. 6.8.5).
        let min_h = tw(self.profile.tables.min_row_height.0);
        let header_row: Vec<_> = (0..columns).map(|i| t.header.get(i)).collect();
        x.push_str(&format!(r#"<w:tr><w:trPr><w:tblHeader/><w:trHeight w:val="{min_h}" w:hRule="atLeast"/></w:trPr>"#));
        for cell in header_row {
            let runs = cell
                .map(|c| self.inlines(c, false, false))
                .unwrap_or_default();
            // Головка отделена двойной линией (п. 6.8.5).
            x.push_str(&format!(
                r#"<w:tc><w:tcPr><w:tcW w:w="{col}" w:type="dxa"/><w:tcBorders><w:bottom w:val="double" w:sz="{thin}"/></w:tcBorders><w:vAlign w:val="center"/></w:tcPr><w:p><w:pPr><w:pStyle w:val="TableText"/><w:jc w:val="center"/></w:pPr>{runs}</w:p></w:tc>"#
            ));
        }
        x.push_str("</w:tr>");
        for row in &t.rows {
            x.push_str(&format!(
                r#"<w:tr><w:trPr><w:trHeight w:val="{min_h}" w:hRule="atLeast"/></w:trPr>"#
            ));
            for i in 0..columns {
                let runs = row
                    .get(i)
                    .map(|c| self.inlines(c, false, false))
                    .unwrap_or_default();
                // Значения — по центру графы, боковик — слева (п. 6.8.22).
                let jc = if i == 0 && columns > 1 {
                    "left"
                } else {
                    "center"
                };
                x.push_str(&format!(
                    r#"<w:tc><w:tcPr><w:tcW w:w="{col}" w:type="dxa"/><w:vAlign w:val="center"/></w:tcPr><w:p><w:pPr><w:pStyle w:val="TableText"/><w:jc w:val="{jc}"/></w:pPr>{runs}</w:p></w:tc>"#
                ));
            }
            x.push_str("</w:tr>");
        }
        x.push_str("</w:tbl>");
        self.out.push_str(&x);
        // Пустой абзац после таблицы — иначе Word склеит соседние таблицы.
        self.out
            .push_str(r#"<w:p><w:pPr><w:pStyle w:val="NoIndent"/></w:pPr></w:p>"#);
    }

    fn figure_caption(&mut self, f: &'a Figure<'src>) {
        let number = f.number.as_ref().map(|n| n.to_string()).unwrap_or_default();
        let caption = plain_text(&f.caption);
        self.out.push_str(&para(
            "FigureCaption",
            &run(&format!("Рисунок {number} — {caption}"), false, false),
        ));
    }

    fn figure_image(&mut self, f: &'a Figure<'src>) {
        self.span = f.span;
        let caption = plain_text(&f.caption);
        let path = self.root.join(f.src.as_ref());
        let file = std::fs::read(&path).ok();
        // SVG Word без PNG-заменителя не показывает — растеризуем.
        let file = match file {
            Some(bytes) if f.src.to_lowercase().ends_with(".svg") => svg_to_png(&bytes),
            other => other,
        };
        let picture = match file.and_then(|b| image_size(&b).map(|s| (b, s))) {
            Some((bytes, (w, h, ext))) => {
                let index = self.media.len() + 1;
                let rel_id = format!("rIdImg{index}");
                // Ширина — из атрибута `width` или 75 % набора, как в PDF; высота —
                // по пропорциям, но не выше листа (230 мм — поле набора без подписи).
                let text_mm = self.text_width() as f64 * 25.4 / 1440.0;
                let mut width_mm = f
                    .width
                    .map_or(text_mm * 0.75, |w| w.mm(text_mm))
                    .min(text_mm);
                let mut height_mm = width_mm * h as f64 / w as f64;
                const MAX_HEIGHT_MM: f64 = 230.0;
                if height_mm > MAX_HEIGHT_MM {
                    width_mm *= MAX_HEIGHT_MM / height_mm;
                    height_mm = MAX_HEIGHT_MM;
                }
                let drawing = drawing(&rel_id, index, &caption, emu(width_mm), emu(height_mm));
                self.media.push(Media {
                    name: format!("image{index}.{ext}"),
                    rel_id,
                    bytes,
                });
                drawing
            }
            None => {
                self.warn(format!(
                    "рисунок {} не перенесён: файл не найден или формат не PNG, JPEG, GIF, SVG",
                    f.src
                ));
                run(&format!("[рисунок: {}]", f.src), false, true)
            }
        };
        self.out.push_str(&para("Figure", &picture));
    }

    /// Формула текстом по центру и номер у правого края (табуляции стиля).
    fn formula(&mut self, f: &'a Formula<'src>) {
        self.span = f.span;
        let number = f
            .number
            .as_ref()
            .map(|n| format!("({n})"))
            .unwrap_or_default();
        self.warn("формулы переносятся в Word текстом LaTeX (редактор формул Word — позже)");
        self.out.push_str(&format!(
            r#"<w:p><w:pPr><w:pStyle w:val="Formula"/></w:pPr><w:r><w:tab/></w:r>{}<w:r><w:tab/></w:r>{}</w:p>"#,
            run(f.tex.trim(), false, true),
            run(&number, false, false)
        ));
    }

    /// Ширина набора, твипы: у альбомного листа — между повёрнутыми полями.
    fn text_width(&self) -> i64 {
        if !self.in_landscape {
            return text_width_twips(self.profile);
        }
        // Альбомный лист шириной в высоту книжного: слева — нижнее поле книжного
        // (основная надпись), справа — верхнее.
        let (_, _, top, bottom) = crate::portrait_margins(self.profile, self.frame);
        crate::xml::tw(self.profile.page.height.0 - top - bottom)
    }

    /// Альбомные листы — отдельный раздел Word с альбомной ориентацией; границы
    /// раздела ставит сборка пакета по маркерам.
    fn landscape(&mut self, c: &'a Container<'src>, depth: u8, list_depth: usize) {
        if !self.landscape {
            self.span = c.span;
            self.warn("в .docx у альбомных листов рамка без основной надписи: таблицу колонтитула Word не поворачивает");
        }
        self.landscape = true;
        self.out.push_str(LANDSCAPE_START);
        let saved = std::mem::replace(&mut self.in_landscape, true);
        self.blocks(&c.children, depth, list_depth);
        self.in_landscape = saved;
        self.out.push_str(LANDSCAPE_END);
    }

    fn note(&mut self, c: &'a Container<'src>) {
        self.span = c.span;
        let paragraphs: Vec<_> = c
            .children
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(p),
                _ => None,
            })
            .collect();
        // «Примечание» вразрядку (п. 6.12.2).
        let word = |w: &str| {
            format!(
                r#"<w:r><w:rPr><w:spacing w:val="40"/></w:rPr><w:t>{}</w:t></w:r>"#,
                esc(w)
            )
        };
        if paragraphs.len() == 1 {
            let runs = self.inlines(&paragraphs[0].content, false, false);
            self.out.push_str(&para(
                "Note",
                &format!("{}{}{runs}", word("Примечание"), run(" — ", false, false)),
            ));
        } else {
            self.out.push_str(&para("Note", &word("Примечания")));
            for (i, p) in paragraphs.into_iter().enumerate() {
                let runs = self.inlines(&p.content, false, false);
                self.out.push_str(&para(
                    "Note",
                    &format!("{}{runs}", run(&format!("{} ", i + 1), false, false)),
                ));
            }
        }
    }

    fn inlines(&mut self, items: &'a [Inline<'src>], bold: bool, italic: bool) -> String {
        let mut out = String::new();
        for item in items {
            match item {
                Inline::Text(t) => out.push_str(&run(&bind_units(t), bold, italic)),
                Inline::Emph(c) => out.push_str(&self.inlines(c, bold, true)),
                Inline::Strong(c) => out.push_str(&self.inlines(c, true, italic)),
                Inline::Sub(c) | Inline::Sup(c) => {
                    let pos = if matches!(item, Inline::Sub(_)) { "subscript" } else { "superscript" };
                    let inner = self.inlines(c, bold, italic);
                    out.push_str(&inner.replace("<w:r>", &format!(r#"<w:r><w:rPr><w:vertAlign w:val="{pos}"/></w:rPr>"#)));
                }
                Inline::Code(t) => out.push_str(&format!(
                    r#"<w:r><w:rPr><w:rFonts w:ascii="Courier New" w:hAnsi="Courier New"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r>"#,
                    esc(t)
                )),
                Inline::Math(t) => out.push_str(&run(t, bold, true)),
                Inline::Link { content, .. } => out.push_str(&self.inlines(content, bold, italic)),
                Inline::Ref(r) => {
                    let text = r
                        .target
                        .as_ref()
                        .map(|t| t.text.clone())
                        .unwrap_or_else(|| format!("??{}", r.label.as_str()));
                    out.push_str(&run(&text, bold, italic));
                }
                Inline::FootnoteRef(name) => match self.footnote_defs.get(name.as_ref()).copied() {
                    Some(blocks) => {
                        let saved = std::mem::take(&mut self.out);
                        self.blocks(blocks, 2, 0);
                        let text = std::mem::replace(&mut self.out, saved);
                        self.footnotes.push(text.replace(
                            r#"<w:pStyle w:val="Normal"/>"#,
                            r#"<w:pStyle w:val="FootnoteText"/>"#,
                        ));
                        let id = self.footnotes.len();
                        out.push_str(&format!(
                            r#"<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteReference w:id="{id}"/></w:r>"#
                        ));
                    }
                    None => self.warn(format!("нет текста сноски [^{name}]")),
                },
                Inline::SoftBreak => out.push_str(&run(" ", bold, italic)),
                Inline::HardBreak => out.push_str("<w:r><w:br/></w:r>"),
            }
        }
        out
    }
}

/// Рисунок в строке: `wp:inline` с картинкой из `word/media`.
fn drawing(rel_id: &str, index: usize, name: &str, cx: i64, cy: i64) -> String {
    let name = esc(name);
    format!(
        r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{index}" name="Рисунок {index}" descr="{name}"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{index}" name="image{index}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rel_id}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
    )
}

/// Шрифты для SVG собираются один раз на процесс: системные — это сотни файлов.
static SVG_FONTS: std::sync::LazyLock<std::sync::Arc<resvg::usvg::fontdb::Database>> =
    std::sync::LazyLock::new(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        for style in rgost_fonts::Style::ALL {
            db.load_font_data(rgost_fonts::pt_astra_serif(style).to_vec());
        }
        std::sync::Arc::new(db)
    });

/// SVG → PNG шириной около 1600 пикселей. Шрифты — системные плюс PT Astra
/// Serif, чтобы кириллица в подписях схем выводилась всегда.
pub fn svg_to_png(svg: &[u8]) -> Option<Vec<u8>> {
    let opt = resvg::usvg::Options {
        fontdb: std::sync::Arc::clone(&SVG_FONTS),
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_data(svg, &opt).ok()?;
    let size = tree.size();
    let scale = 1600.0 / size.width().max(1.0);
    let (w, h) = (
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().ok()
}

/// Размер картинки в пикселях и расширение — по заголовку файла.
pub fn image_size(bytes: &[u8]) -> Option<(u32, u32, &'static str)> {
    let be32 = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let be16 = |b: &[u8]| u32::from(u16::from_be_bytes([b[0], b[1]]));
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() >= 24 {
        return Some((be32(&bytes[16..20]), be32(&bytes[20..24]), "png"));
    }
    if bytes.starts_with(b"GIF8") && bytes.len() >= 10 {
        let w = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
        let h = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]));
        return Some((w, h, "gif"));
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        // Ищем маркер SOFn: там высота и ширина.
        let mut i = 2;
        while i + 9 < bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = bytes[i + 1];
            let len = be16(&bytes[i + 2..i + 4]) as usize;
            if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
                return Some((
                    be16(&bytes[i + 7..i + 9]),
                    be16(&bytes[i + 5..i + 7]),
                    "jpg",
                ));
            }
            i += 2 + len;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_and_gif_sizes() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&400u32.to_be_bytes());
        png.extend_from_slice(&200u32.to_be_bytes());
        assert_eq!(image_size(&png), Some((400, 200, "png")));
        let gif = [b'G', b'I', b'F', b'8', b'9', b'a', 10, 0, 20, 0];
        assert_eq!(image_size(&gif), Some((10, 20, "gif")));
        assert_eq!(image_size(b"<svg/>"), None);
    }
}
