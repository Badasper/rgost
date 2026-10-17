//! Раскладка блоков IR по страницам.
//!
//! Геометрия листа та же, что у Typst-шаблона (рамка, место под основную
//! надпись, поля без рамки), поэтому число страниц у движков сопоставимо.

use rgost_core::diag::{Diagnostic, Span};
use rgost_core::ir::{Block, Container, Document, List, Section, SectionKind, plain_text};
use rgost_core::{Mm, Profile, Pt};
use rgost_fonts::Style;

use crate::fonts::face;
use crate::frame::{Color, Item, Page};
use crate::linebreak::{Align, Line, ParStyle, break_lines};
use crate::shape::shape;
use crate::text::{Run, runs, unsupported};

/// Миллиметры → пункты.
fn pt(mm: Mm) -> f32 {
    Pt::from(mm).0 as f32
}

/// Толщина основной линии рамки, пт (0,5 мм).
const THICK: f32 = 1.42;

/// Свёрстанный документ.
pub struct Laid {
    /// Страницы.
    pub pages: Vec<Page>,
    /// Предупреждения.
    pub diagnostics: Vec<Diagnostic>,
}

/// Верстает документ.
pub fn layout(doc: &Document<'_>, profile: &Profile, year: i32) -> Laid {
    let layout = &doc.meta.layout;
    let frame = layout.frame.unwrap_or(true);
    let title_page = layout.title_page.unwrap_or(true);
    let mut flow = Flow {
        p: profile,
        doc,
        frame,
        first_content: usize::from(title_page),
        pages: Vec::new(),
        y: 0.0,
        gap: 0.0,
        started: false,
        diags: Vec::new(),
    };
    if title_page {
        flow.title_page(year);
    }
    flow.new_page();
    flow.blocks(&doc.body, 1);
    flow.finish_pages();
    Laid {
        pages: flow.pages,
        diagnostics: flow.diags,
    }
}

struct Flow<'a, 'src> {
    p: &'a Profile,
    doc: &'a Document<'src>,
    frame: bool,
    /// Индекс первой страницы с текстом (после титульного листа).
    first_content: usize,
    pages: Vec<Page>,
    /// Верх свободного места на текущей странице.
    y: f32,
    /// Отложенный интервал после предыдущего блока. Соседние интервалы не
    /// складываются, а схлопываются в больший (как у Typst).
    gap: f32,
    /// Выведен ли уже какой-то блок верхнего уровня.
    started: bool,
    diags: Vec<Diagnostic>,
}

impl Flow<'_, '_> {
    fn page_size(&self) -> (f32, f32) {
        (pt(self.p.page.width), pt(self.p.page.height))
    }

    /// Левая граница, ширина набора, верх и низ текста на странице `index`.
    fn area(&self, index: usize) -> (f32, f32, f32, f32) {
        let (w, h) = self.page_size();
        if self.frame {
            let f = &self.p.frame;
            let t = &self.p.text;
            let left = pt(f.left + t.inset_horizontal);
            let right = pt(f.right + t.inset_horizontal);
            // форма 2а — 15 мм; на первом листе форма 2 — 40 мм
            let stamp = if index == self.first_content {
                40.0
            } else {
                15.0
            };
            let top = pt(f.top + t.inset_vertical);
            let bottom = h - pt(f.bottom + Mm(stamp) + t.inset_vertical);
            (left, w - left - right, top, bottom)
        } else {
            let m = &self.p.frameless;
            (
                pt(m.left),
                w - pt(m.left) - pt(m.right),
                pt(m.top),
                h - pt(m.bottom),
            )
        }
    }

    fn new_page(&mut self) {
        let (w, h) = self.page_size();
        self.pages.push(Page::new(w, h));
        self.y = self.area(self.pages.len() - 1).2;
        self.gap = 0.0;
    }

    /// Применяет отложенный интервал (не меньше `above`) перед новым блоком.
    fn space_before(&mut self, above: f32) {
        if !self.at_top() {
            self.y += self.gap.max(above);
        }
        self.gap = 0.0;
    }

    fn page(&mut self) -> &mut Page {
        self.pages
            .last_mut()
            .expect("страница создаётся до вёрстки")
    }

    fn at_top(&self) -> bool {
        self.y <= self.area(self.pages.len() - 1).2 + 0.01
    }

    fn body(&self) -> f32 {
        self.p.font.body_size.0 as f32
    }

    fn small(&self) -> f32 {
        self.p.font.small_size.0 as f32
    }

    fn indent(&self) -> f32 {
        pt(self.p.text.paragraph_indent)
    }

    /// Шаг строк для кегля: высота строки шрифта × межстрочный интервал.
    fn step(&self, size: f32) -> f32 {
        face(Style::Regular).line_height(size) * self.p.text.line_spacing as f32
    }

    fn par(&self, size: f32, indent: f32, align: Align, hyphenate: bool) -> ParStyle {
        let (_, width, _, _) = self.area(self.pages.len() - 1);
        ParStyle {
            size,
            width,
            first_indent: indent,
            align,
            hyphenate,
        }
    }

    /// Интерлиньяж: расстояние между низом одной строки и верхом следующей.
    fn leading(&self, size: f32) -> f32 {
        self.step(size) - face(Style::Regular).line_height(size)
    }

    /// Ставит строки, переходя на новую страницу, когда место кончилось.
    /// После вызова `y` — низ последней строки (без интерлиньяжа).
    fn place(&mut self, lines: Vec<Line>, size: f32, color: Color) {
        let ascender = face(Style::Regular).ascender(size);
        let height = face(Style::Regular).line_height(size);
        let mut top = self.y;
        for (i, line) in lines.into_iter().enumerate() {
            if i > 0 {
                top += self.step(size);
            }
            let (_, _, _, bottom) = self.area(self.pages.len() - 1);
            if top + height > bottom {
                self.new_page();
                top = self.y;
            }
            let (left, ..) = self.area(self.pages.len() - 1);
            for (x, run) in line.runs {
                self.page().items.push(Item::Text {
                    x: left + x,
                    baseline: top + ascender,
                    run,
                    color,
                });
            }
        }
        self.y = top + height;
    }

    fn paragraph(&mut self, content: Vec<Run>, size: f32, indent: f32) {
        // Между абзацами — обычный интерлиньяж, как между строками (п. 5.1.2).
        self.space_before(self.leading(self.body()));
        let lines = break_lines(&content, &self.par(size, indent, Align::Justify, true));
        self.place(lines, size, Color::BLACK);
    }

    /// Заголовок: отступы до и после, «висячий» заголовок переносится на
    /// следующую страницу вместе с двумя строками текста.
    fn heading(&mut self, content: Vec<Run>, size: f32, indent: f32, align: Align) {
        let spacing = self.p.headings.spacing.0 as f32;
        let lines = break_lines(&content, &self.par(size, indent, align, false));
        let need = spacing + lines.len() as f32 * self.step(size) + 2.0 * self.step(self.body());
        let (.., bottom) = self.area(self.pages.len() - 1);
        if self.y + need > bottom {
            self.new_page();
        }
        self.space_before(spacing);
        self.place(lines, size, Color::BLACK);
        self.gap = spacing;
    }

    fn blocks(&mut self, blocks: &[Block<'_>], depth: u8) {
        for block in blocks {
            self.block(block, depth, 0);
            if depth == 1 {
                self.started = true;
            }
        }
    }

    fn block(&mut self, block: &Block<'_>, depth: u8, list_depth: usize) {
        match block {
            Block::Section(s) => self.section(s, depth),
            Block::Paragraph(p) => {
                let content = self.runs(&p.content, Style::Regular, p.span);
                self.paragraph(content, self.body(), self.indent());
            }
            Block::List(l) => self.list(l, list_depth),
            Block::Note(c) => self.note(c),
            Block::Where(c) => {
                for child in &c.children {
                    match child {
                        Block::Paragraph(p) => {
                            let content = self.runs(&p.content, Style::Regular, p.span);
                            self.paragraph(content, self.body(), 0.0);
                        }
                        other => self.block(other, depth, list_depth),
                    }
                }
            }
            Block::Table(t) => {
                let caption = t
                    .caption
                    .as_ref()
                    .map(|c| plain_text(c))
                    .unwrap_or_default();
                let number = t.number.as_ref().map(|n| n.to_string()).unwrap_or_default();
                self.placeholder(&format!("таблица {number} «{caption}»"), "шаг N3", t.span);
            }
            Block::Figure(f) => {
                let number = f.number.as_ref().map(|n| n.to_string()).unwrap_or_default();
                let caption = plain_text(&f.caption);
                self.placeholder(&format!("рисунок {number} «{caption}»"), "шаг N4", f.span);
            }
            Block::Formula(f) => {
                let number = f
                    .number
                    .as_ref()
                    .map(|n| format!(" ({n})"))
                    .unwrap_or_default();
                self.placeholder(&format!("формула{number}"), "шаг N5", f.span);
            }
            Block::Code(c) => self.placeholder("блок кода", "шаг N4", c.span),
            // Текст сносок выводится вместе со сносками (шаг N4).
            Block::Footnote(_) => {}
        }
    }

    /// Серая строка на месте блока, который движок пока не умеет.
    fn placeholder(&mut self, what: &str, step: &str, span: Span) {
        self.diags
            .push(unsupported(&format!("{what} ({step})"), span));
        let content = vec![Run::Text(
            format!("[{what} — движок native пока не выводит]"),
            Style::Italic,
        )];
        let lines = break_lines(&content, &self.par(self.small(), 0.0, Align::Center, false));
        self.space_before(self.leading(self.body()));
        self.place(lines, self.small(), Color::GRAY);
    }

    fn runs(
        &mut self,
        inlines: &[rgost_core::ir::Inline<'_>],
        style: Style,
        span: Span,
    ) -> Vec<Run> {
        let mut out = Vec::new();
        runs(inlines, style, span, &mut out, &mut self.diags);
        out
    }

    fn section(&mut self, s: &Section<'_>, depth: u8) {
        let new_page = depth == 1 && self.started && self.p.headings.section_new_page;
        let title = self.runs(&s.title, Style::Bold, s.span);
        match s.kind {
            SectionKind::Regular => {
                if new_page {
                    self.new_page();
                }
                let size = match depth {
                    1 => self.p.font.section_heading_size.0 as f32,
                    2 => self.p.font.subsection_heading_size.0 as f32,
                    _ => self.body(),
                };
                let mut content = Vec::new();
                if let Some(n) = &s.number {
                    content.push(Run::Text(format!("{n} "), Style::Bold));
                }
                content.extend(title);
                self.heading(content, size, self.indent(), Align::Left);
            }
            SectionKind::Unnumbered => {
                if new_page {
                    self.new_page();
                }
                let name = plain_text(&s.title).trim().to_lowercase();
                if s.children.is_empty()
                    && (name == "содержание" || name == "лист регистрации изменений")
                {
                    self.diags.push(unsupported(
                        &format!("«{}» (шаги N3, N5)", plain_text(&s.title).trim()),
                        s.span,
                    ));
                }
                let size = self.p.font.section_heading_size.0 as f32;
                self.heading(title, size, 0.0, Align::Center);
            }
            SectionKind::Appendix(status) => {
                if self.started {
                    self.new_page();
                }
                let size = self.p.font.section_heading_size.0 as f32;
                let designation = s.number.as_ref().map(|n| n.to_string()).unwrap_or_default();
                let mut head = vec![Run::Text(format!("Приложение {designation}"), Style::Bold)];
                if let Some(st) = status {
                    head.push(Run::Break);
                    head.push(Run::Text(format!("({})", st.as_str()), Style::Regular));
                }
                head.push(Run::Break);
                head.extend(title);
                self.heading(head, size, 0.0, Align::Center);
            }
        }
        self.blocks(&s.children, depth + 1);
    }

    fn list(&mut self, l: &List<'_>, list_depth: usize) {
        for item in &l.items {
            let marker = item.marker.as_deref().unwrap_or("-");
            let mut content = vec![Run::Text(format!("{marker} "), Style::Regular)];
            let rest = match item.blocks.split_first() {
                Some((Block::Paragraph(p), rest)) => {
                    content.extend(self.runs(&p.content, Style::Regular, p.span));
                    rest
                }
                _ => item.blocks.as_slice(),
            };
            let indent = self.indent() * (list_depth + 1) as f32;
            self.paragraph(content, self.body(), indent);
            for block in rest {
                match block {
                    Block::List(nested) => self.list(nested, list_depth + 1),
                    other => self.block(other, 2, list_depth),
                }
            }
        }
    }

    /// Примечание (п. 6.12): мельче основного текста, «Примечание — …» или
    /// «Примечания» и нумерованный перечень.
    fn note(&mut self, c: &Container<'_>) {
        let size = self.small();
        let paragraphs: Vec<_> = c
            .children
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(p),
                _ => None,
            })
            .collect();
        if paragraphs.len() == 1 {
            let p = paragraphs[0];
            let mut content = vec![Run::Text("Примечание — ".into(), Style::Regular)];
            content.extend(self.runs(&p.content, Style::Regular, p.span));
            self.paragraph(content, size, self.indent());
        } else {
            self.paragraph(
                vec![Run::Text("Примечания".into(), Style::Regular)],
                size,
                self.indent(),
            );
            for (i, p) in paragraphs.into_iter().enumerate() {
                let mut content = vec![Run::Text(format!("{} ", i + 1), Style::Regular)];
                content.extend(self.runs(&p.content, Style::Regular, p.span));
                self.paragraph(content, size, self.indent());
            }
        }
    }

    /// Титульный лист (упрощённо): организация, наименование, вид и
    /// обозначение документа, год.
    fn title_page(&mut self, year: i32) {
        self.new_page();
        let d = &self.doc.meta.document;
        let (w, h) = self.page_size();
        let m = &self.p.frameless;
        let width = w - pt(m.left) - pt(m.right);
        let mut y = h * 0.35;
        // `y` передаётся явно: замыкание, захватившее его по `&mut`, не дало бы
        // переставить `y` к низу листа для года.
        let center =
            |text: &str, style: Style, size: f32, gap: f32, y: &mut f32, page: &mut Page| {
                let run = shape(text, style, size);
                let x = pt(m.left) + (width - run.width) / 2.0;
                *y += face(style).ascender(size);
                page.items.push(Item::Text {
                    x,
                    baseline: *y,
                    run,
                    color: Color::BLACK,
                });
                *y += face(style).descender(size) + gap;
            };
        let page = self.pages.last_mut().expect("только что создана");
        if let Some(org) = &d.organization {
            center(org, Style::Regular, 12.0, 40.0, &mut y, page);
        }
        let title = d.title.as_deref().unwrap_or("").to_uppercase();
        center(&title, Style::Bold, 16.0, 18.0, &mut y, page);
        if let Some(sub) = &d.subtitle {
            center(sub, Style::Regular, 14.0, 18.0, &mut y, page);
        }
        if let Some(des) = &d.designation {
            center(des, Style::Regular, 14.0, 18.0, &mut y, page);
        }
        y = h - pt(m.bottom) - 20.0;
        center(&year.to_string(), Style::Regular, 12.0, 0.0, &mut y, page);
    }

    /// Рамки и упрощённые основные надписи (шаг N2) или номера страниц.
    fn finish_pages(&mut self) {
        let total = self.pages.len();
        for index in self.first_content..total {
            let (w, h) = self.page_size();
            if self.frame {
                let f = &self.p.frame;
                let (fl, fr, ft, fb) = (pt(f.left), pt(f.right), pt(f.top), pt(f.bottom));
                let stamp_h = if index == self.first_content {
                    40.0
                } else {
                    15.0
                };
                let (sw, sh) = (pt(Mm(185.0)), pt(Mm(stamp_h)));
                let designation = self
                    .doc
                    .meta
                    .document
                    .designation
                    .clone()
                    .unwrap_or_default();
                let page = &mut self.pages[index];
                page.items.push(Item::Rect {
                    origin: (fl, ft),
                    size: (w - fl - fr, h - ft - fb),
                    width: THICK,
                });
                let stamp_x = w - fr - sw;
                let stamp_y = h - fb - sh;
                page.items.push(Item::Rect {
                    origin: (stamp_x, stamp_y),
                    size: (sw, sh),
                    width: THICK,
                });
                // Обозначение и номер листа — чтобы страницы различались до шага N2.
                let des = shape(&designation, Style::Regular, 14.0);
                page.items.push(Item::Text {
                    x: stamp_x + (sw - des.width) / 2.0,
                    baseline: stamp_y + pt(Mm(10.0)),
                    run: des,
                    color: Color::BLACK,
                });
                let num = shape(&(index + 1).to_string(), Style::Regular, 10.0);
                page.items.push(Item::Text {
                    x: stamp_x + sw - pt(Mm(5.0)) - num.width / 2.0,
                    baseline: stamp_y + pt(Mm(10.0)),
                    run: num,
                    color: Color::BLACK,
                });
            } else {
                let num = shape(&(index + 1).to_string(), Style::Regular, self.body());
                let baseline = h - pt(self.p.frameless.bottom) / 2.0;
                let page = &mut self.pages[index];
                page.items.push(Item::Text {
                    x: (w - num.width) / 2.0,
                    baseline,
                    run: num,
                    color: Color::BLACK,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laid(body: &str) -> Laid {
        let src = format!("+++\n[layout]\nframe = false\ntitle_page = false\n+++\n\n{body}");
        let mut parsed = rgost_parse::parse(&src);
        rgost_core::numbering::number(&mut parsed.document, &Profile::default());
        layout(&parsed.document, &Profile::default(), 2026)
    }

    #[test]
    fn numbered_headings_and_page_numbers() {
        let l = laid("# Первый\n\nТекст.\n\n## Подраздел\n\n# Второй\n");
        assert_eq!(l.pages.len(), 2, "второй раздел — с новой страницы");
        let first = l.pages[0].text();
        assert!(
            first.contains("1 Первый") && first.contains("1.1 Подраздел"),
            "{first}"
        );
        assert!(l.pages[1].text().contains("2 Второй"));
        assert!(l.pages[1].text().ends_with('2'), "номер страницы внизу");
    }

    #[test]
    fn long_text_flows_to_next_page() {
        let para = "Длинный абзац для проверки переноса на следующую страницу. ".repeat(40);
        let body = format!("# Раздел\n\n{para}\n\n{para}\n\n{para}\n");
        let l = laid(&body);
        assert!(l.pages.len() >= 2, "{}", l.pages.len());
        // строки не залезают за нижнее поле
        let bottom = l.pages[0].height - pt(Profile::default().frameless.bottom);
        for item in &l.pages[0].items {
            if let Item::Text { baseline, run, .. } = item {
                if run.text.chars().all(|c| c.is_ascii_digit()) {
                    continue; // номер страницы — в поле
                }
                assert!(*baseline <= bottom, "{baseline} > {bottom}");
            }
        }
    }

    #[test]
    fn heading_is_not_left_alone_at_page_bottom() {
        let para = "Строка текста для заполнения страницы почти до конца. ".repeat(38);
        let l = laid(&format!(
            "# Раздел\n\n{para}\n\n## Подраздел в конце\n\nТекст после.\n"
        ));
        let page = l
            .pages
            .iter()
            .position(|p| p.text().contains("1.1 Подраздел"))
            .unwrap();
        assert!(
            l.pages[page].text().contains("Текст после."),
            "заголовок и текст на одной странице"
        );
    }
}
