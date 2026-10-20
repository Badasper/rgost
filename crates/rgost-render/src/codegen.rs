//! IR → разметка Typst (`main.typ`), которая вызывает функции шаблона `gost.typ`.
//!
//! Текст документа всегда экранируется: всё, что в Typst имеет особый смысл
//! (`#`, `*`, `_`, `$`, `@`, `//` …), выводится буквально.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;

use rgost_core::diag::{Diagnostic, Span};
use rgost_core::ir::{
    Block, Container, Document, Figure, FigureWidth, Inline, List, Section, SectionKind, Table,
    plain_text,
};
use rgost_core::typography::bind_units;
use rgost_core::{Mm, Profile, Pt};

use crate::math;
use crate::world::TEMPLATE_PATH;

/// Сгенерированная разметка и предупреждения генерации.
#[derive(Debug)]
pub struct Generated {
    /// Исходник `main.typ`.
    pub markup: String,
    /// Отсутствующие изображения, непереведённые формулы и т. п.
    pub diagnostics: Vec<Diagnostic>,
}

/// Метка начала блока исходника: невидимый `metadata` с байтом начала блока.
/// После вёрстки по ней узнают страницу и место блока (FR-28).
pub const ANCHOR_LABEL: &str = "rgost-src";

fn anchor(span: Span) -> String {
    format!("#metadata({})<{ANCHOR_LABEL}>", span.start)
}

/// Высота строки шрифта относительно кегля; для межстрочного интервала.
const LINE_HEIGHT_EM: f64 = 1.15;

/// Генерирует `main.typ`. `root` — каталог исходника (для поиска изображений),
/// `anchors` — размечать ли блоки метками `<rgost-src>` (FR-28).
pub fn generate(
    doc: &Document<'_>,
    profile: &Profile,
    root: &Path,
    year: i32,
    anchors: bool,
) -> Generated {
    let mut footnotes = HashMap::new();
    collect_footnotes(&doc.body, &mut footnotes);
    let mut g = Gen {
        out: String::new(),
        diags: Vec::new(),
        footnotes,
        root,
        new_page_sections: profile.headings.section_new_page,
        started: false,
        span: Span::default(),
        anchors,
        landscape_margin: landscape_margin(profile, doc.meta.layout.frame.unwrap_or(true)),
    };

    let layout = &doc.meta.layout;
    let frame = layout.frame.unwrap_or(true);
    let title_page = layout.title_page.unwrap_or(true);
    let _ = writeln!(g.out, "#import \"{TEMPLATE_PATH}\": *");
    let _ = writeln!(
        g.out,
        "#show: gost.with(\n  profile: {},\n  meta: {},\n  frame: {frame},\n  title-page: {title_page},\n  year: {year},\n)\n",
        profile_dict(profile),
        meta_dict(doc),
    );
    g.blocks(&doc.body, 1);
    Generated {
        markup: g.out,
        diagnostics: g.diags,
    }
}

struct Gen<'a, 'src> {
    out: String,
    diags: Vec<Diagnostic>,
    footnotes: HashMap<&'a str, &'a [Block<'src>]>,
    root: &'a Path,
    new_page_sections: bool,
    /// Выведен ли уже хоть один блок верхнего уровня (первый раздел — без разрыва страницы).
    started: bool,
    /// Положение текущего блока — для предупреждений о строчных элементах.
    span: Span,
    /// Ставить ли метки `<rgost-src>` перед блоками (FR-28).
    anchors: bool,
    /// Поля альбомного листа — словарь Typst.
    landscape_margin: String,
}

/// Поля альбомного листа: книжный лист, повёрнутый по часовой стрелке, — его
/// левое поле (подшивка) становится верхним, нижнее (основная надпись формы 2а)
/// — левым, верхнее — правым, правое — нижним.
fn landscape_margin(p: &Profile, frame: bool) -> String {
    let (left, right, top, bottom) = if frame {
        let (f, t) = (&p.frame, &p.text);
        (
            f.left.0 + t.inset_horizontal.0,
            f.right.0 + t.inset_horizontal.0,
            f.top.0 + t.inset_vertical.0,
            // форма 2а — 15 мм, как у книжных листов (см. `gost` в шаблоне)
            f.bottom.0 + 15.0 + t.inset_vertical.0,
        )
    } else {
        let m = &p.frameless;
        (m.left.0, m.right.0, m.top.0, m.bottom.0)
    };
    format!("(top: {left}mm, right: {top}mm, bottom: {right}mm, left: {bottom}mm)")
}

impl<'a, 'src> Gen<'a, 'src> {
    /// Метка начала блока перед выводимым содержимым; пусто, если метки не нужны.
    fn anchor(&self, span: Span) -> String {
        if self.anchors {
            anchor(span)
        } else {
            String::new()
        }
    }

    fn blocks(&mut self, blocks: &'a [Block<'src>], depth: usize) {
        let mut iter = blocks.iter().peekable();
        while let Some(block) = iter.next() {
            // Пояснения сразу за рисунком — подрисуночный текст: он стоит
            // между рисунком и словом «Рисунок» (п. 6.9.4).
            match (block, iter.peek()) {
                (Block::Figure(f), Some(Block::Where(c))) => {
                    self.figure(f, Some(c), depth);
                    iter.next();
                }
                _ => self.block(block, depth),
            }
            self.out.push('\n');
            if depth == 1 {
                self.started = true;
            }
        }
    }

    fn figure(
        &mut self,
        f: &'a Figure<'src>,
        explanation: Option<&'a Container<'src>>,
        depth: usize,
    ) {
        self.span = f.span;
        let caption = self.inlines(&f.caption);
        let number = str_lit(&number_text(f.number.as_ref()));
        let width = match f.width {
            None => "75%".to_owned(),
            Some(FigureWidth::Fraction(part)) => format!("{:.1}%", part * 100.0),
            Some(FigureWidth::Absolute(mm)) => format!("{:.1}mm", mm.0),
        };
        let image = if self.root.join(f.src.as_ref()).is_file() {
            format!("fit-image({}, {width})", str_lit(&f.src))
        } else {
            self.diags.push(Diagnostic::warning(
                "render::missing-image",
                format!("файл изображения не найден: {}", f.src),
                f.span,
            ));
            format!("missing-image({})", str_lit(&f.src))
        };
        let explanation = match explanation {
            Some(c) => {
                let saved = std::mem::take(&mut self.out);
                self.blocks(&c.children, depth + 1);
                let text = std::mem::replace(&mut self.out, saved);
                format!("[\n{text}]")
            }
            None => "none".to_owned(),
        };
        let _ = writeln!(
            self.out,
            "#gost-figure(number: {number}, caption: [{caption}], explanation: {explanation})[{}#{image}]",
            self.anchor(f.span)
        );
    }

    fn block(&mut self, block: &'a Block<'src>, depth: usize) {
        match block {
            Block::Section(s) => self.section(s, depth),
            Block::Paragraph(p) => {
                self.span = p.span;
                let mark = self.anchor(p.span);
                let text = self.inlines(&p.content);
                self.out.push_str(&mark);
                self.out.push_str(&text);
                self.out.push('\n');
            }
            Block::List(l) => self.list(l, 0),
            Block::Table(t) => self.table(t),
            Block::Figure(f) => self.figure(f, None, depth),
            Block::Formula(f) => {
                let converted = math::latex_to_typst(&f.tex);
                for w in converted.warnings {
                    self.diags.push(Diagnostic::warning(
                        "render::math",
                        format!("формула: {w}"),
                        f.span,
                    ));
                }
                let number = str_lit(&number_text(f.number.as_ref()));
                let _ = writeln!(
                    self.out,
                    "#gost-formula(number: {number})[{}$ {} $]",
                    self.anchor(f.span),
                    converted.typst
                );
            }
            Block::Note(c) => self.note(c, depth),
            Block::Where(c) => {
                self.out.push_str("#gost-where[\n");
                self.blocks(&c.children, depth + 1);
                self.out.push_str("]\n");
            }
            Block::Code(c) => {
                let lang = c
                    .lang
                    .as_deref()
                    .map(str_lit)
                    .unwrap_or_else(|| "none".to_owned());
                let _ = writeln!(
                    self.out,
                    "{}\n#code(lang: {lang}, {})",
                    self.anchor(c.span),
                    str_lit(&c.text)
                );
            }
            // Текст сноски выводится там, где на неё ссылаются.
            Block::Footnote(_) => {}
            Block::PageBreak(_) => self.out.push_str("#pagebreak(weak: true)\n"),
            Block::Landscape(c) => {
                let _ = writeln!(self.out, "#landscape(margin: {})[", self.landscape_margin);
                self.blocks(&c.children, depth + 1);
                self.out.push_str("]\n");
            }
        }
    }

    fn section(&mut self, s: &'a Section<'src>, depth: usize) {
        self.span = s.span;
        // Метка уходит и в содержание (копия заголовка) — в `Rendered` берётся
        // последняя, то есть сам заголовок.
        let mark = self.anchor(s.span);
        let title = format!("{}{}", mark, self.inlines(&s.title));
        let new_page = depth == 1 && self.started && self.new_page_sections;
        match s.kind {
            SectionKind::Appendix(status) => {
                let designation = s.number.as_ref().map(|n| n.to_string()).unwrap_or_default();
                let status = status
                    .map(|st| str_lit(st.as_str()))
                    .unwrap_or_else(|| "none".to_owned());
                let _ = writeln!(
                    self.out,
                    "#appendix({}, {status}, [{title}])",
                    str_lit(&designation)
                );
            }
            SectionKind::Unnumbered if is_placeholder(s, "содержание") => {
                let _ = writeln!(self.out, "#toc(new-page: {new_page})[{title}]");
            }
            SectionKind::Unnumbered if is_placeholder(s, "лист регистрации изменений") =>
            {
                let _ = writeln!(self.out, "#change-log(new-page: {new_page})[{title}]");
            }
            SectionKind::Unnumbered => {
                let _ = writeln!(self.out, "#unnumbered(new-page: {new_page})[{title}]");
            }
            SectionKind::Regular => {
                let number = s
                    .number
                    .as_ref()
                    .map(|n| format!("{n} "))
                    .unwrap_or_default();
                let _ = writeln!(
                    self.out,
                    "#section(level: {depth}, new-page: {new_page})[{}{title}]",
                    escape(&number)
                );
            }
        }
        self.out.push('\n');
        // Внутри раздела отсчёт «первого блока» не нужен: разрывы только у разделов верхнего уровня.
        self.blocks(&s.children, depth + 1);
    }

    fn list(&mut self, l: &'a List<'src>, depth: usize) {
        self.span = l.span;
        for item in &l.items {
            let marker = str_lit(item.marker.as_deref().unwrap_or("-"));
            let (first, rest) = match item.blocks.split_first() {
                Some((Block::Paragraph(p), rest)) => {
                    let mark = self.anchor(p.span);
                    (format!("{}{}", mark, self.inlines(&p.content)), rest)
                }
                _ => (String::new(), item.blocks.as_slice()),
            };
            let _ = writeln!(self.out, "#item({marker}, depth: {depth})[{first}]\n");
            for block in rest {
                match block {
                    Block::List(nested) => self.list(nested, depth + 1),
                    other => self.block(other, 2),
                }
                self.out.push('\n');
            }
        }
    }

    fn table(&mut self, t: &'a Table<'src>) {
        self.span = t.span;
        let number = str_lit(&number_text(t.number.as_ref()));
        let mark = self.anchor(t.span);
        let caption = match &t.caption {
            Some(c) => format!("[{}{}]", mark, self.inlines(c)),
            None => {
                let _ = writeln!(self.out, "{mark}");
                "none".to_owned()
            }
        };
        let columns = t
            .header
            .len()
            .max(t.rows.iter().map(Vec::len).max().unwrap_or(0))
            .max(1);
        let header = self.cells(&t.header, columns);
        let rows: Vec<String> = t
            .rows
            .iter()
            .map(|r| format!("({})", self.cells(r, columns)))
            .collect();
        let _ = writeln!(
            self.out,
            "#gost-table(\n  number: {number},\n  caption: {caption},\n  columns: {columns},\n  header: ({header}),\n  rows: ({}),\n)",
            rows.iter().map(|r| format!("{r},")).collect::<String>()
        );
    }

    /// Ячейки строки, дополненные пустыми до `columns`; всегда с запятой в
    /// конце, чтобы одна ячейка тоже была массивом.
    fn cells(&mut self, cells: &'a [Vec<Inline<'src>>], columns: usize) -> String {
        let mut out = String::new();
        for i in 0..columns {
            let content = cells.get(i).map(|c| self.inlines(c)).unwrap_or_default();
            let _ = write!(out, "[{content}],");
        }
        out
    }

    fn note(&mut self, c: &'a Container<'src>, depth: usize) {
        self.span = c.span;
        let mut items = Vec::new();
        for block in &c.children {
            let item = match block {
                Block::Paragraph(p) => self.inlines(&p.content),
                other => {
                    let saved = std::mem::take(&mut self.out);
                    self.block(other, depth + 1);
                    std::mem::replace(&mut self.out, saved)
                }
            };
            let mark = if items.is_empty() {
                self.anchor(c.span)
            } else {
                String::new()
            };
            items.push(format!("[{mark}{item}]"));
        }
        let _ = writeln!(self.out, "#note({})", items.join(", "));
    }

    fn inlines(&mut self, items: &'a [Inline<'src>]) -> String {
        let mut out = String::new();
        for item in items {
            match item {
                Inline::Text(t) => escape_into(&mut out, &bind_units(t)),
                Inline::Emph(c) => {
                    let _ = write!(out, "#emph[{}];", self.inlines(c));
                }
                Inline::Strong(c) => {
                    let _ = write!(out, "#strong[{}];", self.inlines(c));
                }
                Inline::Sub(c) => {
                    let _ = write!(out, "#sub[{}];", self.inlines(c));
                }
                Inline::Sup(c) => {
                    let _ = write!(out, "#super[{}];", self.inlines(c));
                }
                Inline::Code(t) => {
                    let _ = write!(out, "#raw({});", str_lit(t));
                }
                Inline::Math(t) => {
                    let converted = math::latex_to_typst(t);
                    for w in converted.warnings {
                        self.diags.push(Diagnostic::warning(
                            "render::math",
                            format!("формула в тексте: {w}"),
                            self.span,
                        ));
                    }
                    let _ = write!(out, "${}$", converted.typst);
                }
                Inline::Link { url, content } => {
                    let _ = write!(out, "#link({})[{}];", str_lit(url), self.inlines(content));
                }
                Inline::Ref(r) => match &r.target {
                    Some(target) => escape_into(&mut out, &target.text),
                    None => {
                        let _ = write!(out, "#unresolved({});", str_lit(r.label.as_str()));
                    }
                },
                Inline::FootnoteRef(name) => match self.footnotes.get(name.as_ref()).copied() {
                    Some(blocks) => {
                        let saved = std::mem::take(&mut self.out);
                        self.blocks(blocks, 2);
                        let body = std::mem::replace(&mut self.out, saved);
                        let _ = write!(out, "#footnote[{}];", body.trim());
                    }
                    None => {
                        self.diags.push(Diagnostic::warning(
                            "render::footnote",
                            format!("нет текста сноски [^{name}]"),
                            self.span,
                        ));
                    }
                },
                Inline::SoftBreak => out.push(' '),
                Inline::HardBreak => out.push_str("#linebreak();"),
            }
        }
        out
    }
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

/// Пустой раздел без номера с заданным заголовком — место для содержимого,
/// которое rgost генерирует сам («Содержание», «Лист регистрации изменений»).
fn is_placeholder(s: &Section<'_>, title: &str) -> bool {
    s.children.is_empty() && plain_text(&s.title).trim().to_lowercase() == title
}

fn number_text(n: Option<&impl ToString>) -> String {
    n.map(ToString::to_string).unwrap_or_default()
}

/// Экранирует текст для разметки Typst.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    escape_into(&mut out, text);
    out
}

/// То же, но дописывает в готовый буфер: разметка собирается в один `String`,
/// и промежуточная строка на каждый текстовый фрагмент не нужна.
pub fn escape_into(out: &mut String, text: &str) {
    let start = out.len();
    for c in text.chars() {
        match c {
            '\\' | '#' | '$' | '*' | '_' | '`' | '<' | '>' | '@' | '[' | ']' | '=' | '-' | '+'
            | '/' | '~' | '\'' | '"' => {
                out.push('\\');
                out.push(c);
            }
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    // «1. текст» в начале строки Typst принял бы за нумерованный список.
    if let Some(dot) = out[start..].find(". ") {
        if dot > 0 && out[start..start + dot].chars().all(|c| c.is_ascii_digit()) {
            out.insert(start + dot, '\\');
        }
    }
}

/// Строковый литерал Typst.
pub fn str_lit(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn mm(v: Mm) -> String {
    format!("{}mm", v.0)
}

fn pt(v: Pt) -> String {
    format!("{}pt", v.0)
}

fn profile_dict(p: &Profile) -> String {
    let margins = |m: &rgost_core::profile::Margins| {
        format!(
            "(left: {}, right: {}, top: {}, bottom: {})",
            mm(m.left),
            mm(m.right),
            mm(m.top),
            mm(m.bottom)
        )
    };
    let leading = (p.text.line_spacing - 1.0) * LINE_HEIGHT_EM;
    format!(
        "(\n    page: (width: {}, height: {}),\n    frame: {},\n    frameless: {},\n    text: (inset_horizontal: {}, inset_vertical: {}, paragraph_indent: {}, leading: {leading:.3}em),\n    font: (body_size: {}, small_size: {}, section_heading_size: {}, subsection_heading_size: {}),\n    headings: (spacing: {}),\n  )",
        mm(p.page.width),
        mm(p.page.height),
        margins(&p.frame),
        margins(&p.frameless),
        mm(p.text.inset_horizontal),
        mm(p.text.inset_vertical),
        mm(p.text.paragraph_indent),
        pt(p.font.body_size),
        pt(p.font.small_size),
        pt(p.font.section_heading_size),
        pt(p.font.subsection_heading_size),
        pt(p.headings.spacing),
    )
}

fn meta_dict(doc: &Document<'_>) -> String {
    let d = &doc.meta.document;
    let opt = |v: &Option<String>| v.as_deref().map(str_lit).unwrap_or_else(|| "none".into());
    let signatures: String = doc
        .meta
        .signatures
        .iter()
        .map(|(role, name)| format!("{}: {}, ", str_lit(role), str_lit(name)))
        .collect();
    format!(
        "(\n    designation: {},\n    title: {},\n    subtitle: {},\n    organization: {},\n    litera: {},\n    version: {},\n    signatures: ({}),\n  )",
        opt(&d.designation),
        opt(&d.title),
        opt(&d.subtitle),
        opt(&d.organization),
        opt(&d.litera),
        opt(&d.version),
        if signatures.is_empty() {
            ":".to_owned()
        } else {
            signatures
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup() {
        assert_eq!(escape("a*b_c #x // y"), r"a\*b\_c \#x \/\/ y");
        assert_eq!(escape("1. пункт"), r"1\. пункт");
        assert_eq!(escape("см. 1.2"), "см. 1.2");
    }

    #[test]
    fn string_literal() {
        assert_eq!(str_lit("a\"b\\c"), r#""a\"b\\c""#);
    }
}
