//! Рамка и основные надписи в колонтитулах, титульный лист.
//!
//! Рамка — VML-прямоугольник в верхнем колонтитуле (виден на всех листах
//! раздела). Формы 2 и 2а ГОСТ Р 2.104-2023 — таблицы в нижнем колонтитуле:
//! «особый первый лист» раздела получает форму 2, остальные — 2а. Номера листов —
//! поля PAGE и NUMPAGES, Word считает их сам.

use rgost_core::metadata::Metadata;

use crate::xml::{border_eighths, esc, tw};

/// Ячейка формы: текст, ширина в колонках сетки, вертикальное объединение.
struct Cell {
    text: String,
    span: u32,
    merge: Merge,
    size: u32,
    left: bool,
    field: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Merge {
    None,
    Start,
    Continue,
}

fn c(text: impl Into<String>) -> Cell {
    Cell {
        text: text.into(),
        span: 1,
        merge: Merge::None,
        size: 14,
        left: false,
        field: None,
    }
}

impl Cell {
    fn span(mut self, n: u32) -> Self {
        self.span = n;
        self
    }
    fn start(mut self) -> Self {
        self.merge = Merge::Start;
        self
    }
    fn cont(mut self) -> Self {
        self.merge = Merge::Continue;
        self
    }
    fn size(mut self, half_points: u32) -> Self {
        self.size = half_points;
        self
    }
    fn left(mut self) -> Self {
        self.left = true;
        self
    }
    fn field(mut self, instr: &'static str) -> Self {
        self.field = Some(instr);
        self
    }
}

/// Таблица формы шириной 185 мм, выдвинутая влево до линии рамки.
fn form_table(cols_mm: &[f64], rows: Vec<Vec<Cell>>, thick_top_row: Option<usize>) -> String {
    let thick = border_eighths(0.5);
    let thin = border_eighths(0.25);
    let cols: Vec<i64> = cols_mm.iter().map(|w| tw(*w)).collect();
    let width: i64 = cols.iter().sum();
    let mut x = format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="{width}" w:type="dxa"/><w:tblInd w:w="{ind}" w:type="dxa"/><w:tblLayout w:type="fixed"/><w:tblBorders><w:top w:val="single" w:sz="{thick}"/><w:left w:val="single" w:sz="{thick}"/><w:bottom w:val="single" w:sz="{thick}"/><w:right w:val="single" w:sz="{thick}"/><w:insideH w:val="single" w:sz="{thin}"/><w:insideV w:val="single" w:sz="{thick}"/></w:tblBorders><w:tblCellMar><w:left w:w="28" w:type="dxa"/><w:right w:w="28" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid>{grid}</w:tblGrid>"#,
        // Текст начинается в 5 мм правее рамки — таблица сдвинута на эти 5 мм влево.
        ind = -tw(5.0),
        grid = cols
            .iter()
            .map(|w| format!(r#"<w:gridCol w:w="{w}"/>"#))
            .collect::<String>()
    );
    let row_h = tw(5.0);
    for (r, row) in rows.into_iter().enumerate() {
        x.push_str(&format!(
            r#"<w:tr><w:trPr><w:trHeight w:val="{row_h}" w:hRule="exact"/></w:trPr>"#
        ));
        let mut col = 0usize;
        for cell in row {
            let w: i64 = cols[col..col + cell.span as usize].iter().sum();
            col += cell.span as usize;
            let span = if cell.span > 1 {
                format!(r#"<w:gridSpan w:val="{}"/>"#, cell.span)
            } else {
                String::new()
            };
            let merge = match cell.merge {
                Merge::None => "",
                Merge::Start => r#"<w:vMerge w:val="restart"/>"#,
                Merge::Continue => "<w:vMerge/>",
            };
            let top = if thick_top_row == Some(r) {
                format!(r#"<w:tcBorders><w:top w:val="single" w:sz="{thick}"/></w:tcBorders>"#)
            } else {
                String::new()
            };
            let jc = if cell.left { "left" } else { "center" };
            let content = match cell.field {
                Some(instr) => format!(
                    r#"<w:fldSimple w:instr=" {instr} "><w:r><w:rPr><w:sz w:val="{}"/></w:rPr><w:t>1</w:t></w:r></w:fldSimple>"#,
                    cell.size
                ),
                None => cell
                    .text
                    .split('\n')
                    .enumerate()
                    .map(|(i, line)| {
                        let br = if i > 0 { "<w:br/>" } else { "" };
                        format!(
                            r#"<w:r><w:rPr><w:sz w:val="{}"/><w:szCs w:val="{}"/></w:rPr>{br}<w:t xml:space="preserve">{}</w:t></w:r>"#,
                            cell.size,
                            cell.size,
                            esc(line)
                        )
                    })
                    .collect(),
            };
            x.push_str(&format!(
                r#"<w:tc><w:tcPr><w:tcW w:w="{w}" w:type="dxa"/>{span}{merge}{top}<w:vAlign w:val="center"/></w:tcPr><w:p><w:pPr><w:pStyle w:val="Stamp"/><w:jc w:val="{jc}"/></w:pPr>{content}</w:p></w:tc>"#
            ));
        }
        x.push_str("</w:tr>");
    }
    x.push_str("</w:tbl>");
    x
}

fn opt(v: &Option<String>) -> String {
    v.clone().unwrap_or_default()
}

const CHANGE_HEADERS: [&str; 5] = ["Изм.", "Лист", "№ докум.", "Подп.", "Дата"];

/// Форма 2 — первый лист, 185 × 40 мм.
fn form2(meta: &Metadata) -> String {
    let d = &meta.document;
    let s = &meta.signatures;
    let cols = [
        7.0, 10.0, 23.0, 15.0, 10.0, 70.0, 5.0, 5.0, 5.0, 15.0, 10.0, 10.0,
    ];
    let designation = || c(opt(&d.designation)).span(6).size(28);
    let blank5 = || (0..5).map(|_| c("")).collect::<Vec<_>>();
    let title = match (&d.title, &d.subtitle) {
        (Some(t), Some(st)) => format!("{t}\n{st}"),
        (t, st) => opt(t) + &opt(st),
    };
    let roles = [
        ("Разраб.", s.get("developer")),
        ("Пров.", s.get("checker")),
        (
            if s.contains_key("tech_control") {
                "Т. контр."
            } else {
                ""
            },
            s.get("tech_control"),
        ),
        ("Н. контр.", s.get("norm_control")),
        ("Утв.", s.get("approver")),
    ];
    let sign_row = |i: usize| {
        let (role, name) = roles[i];
        vec![
            c(role).span(2).left(),
            c(name.cloned().unwrap_or_default()).left(),
            c(""),
            c(""),
        ]
    };
    let mut rows = Vec::new();
    let mut r0 = blank5();
    r0.push(designation().start());
    r0.push(c("Вер.").size(12));
    rows.push(r0);
    let mut r1 = blank5();
    r1.push(designation().cont());
    r1.push(c(opt(&d.version)).start());
    rows.push(r1);
    let mut r2: Vec<_> = CHANGE_HEADERS.iter().map(|h| c(*h)).collect();
    r2.push(designation().cont());
    r2.push(c("").cont());
    rows.push(r2);
    let mut r3 = sign_row(0);
    r3.push(c(title).start().size(22));
    r3.extend([c("Лит.").span(3), c("Лист"), c("Листов").span(2)]);
    rows.push(r3);
    let mut r4 = sign_row(1);
    r4.push(c("").cont());
    r4.extend([
        c(opt(&d.litera)).size(18),
        c(""),
        c(""),
        c("").field("PAGE").size(18),
        c("").field("NUMPAGES").span(2).size(18),
    ]);
    rows.push(r4);
    for i in 2..5 {
        let mut r = sign_row(i);
        r.push(c("").cont());
        let org = c(opt(&d.organization)).span(6).size(20);
        r.push(if i == 2 { org.start() } else { org.cont() });
        rows.push(r);
    }
    form_table(&cols, rows, Some(3))
}

/// Форма 2а — последующие листы, 185 × 15 мм.
fn form2a(meta: &Metadata) -> String {
    let d = &meta.document;
    let cols = [7.0, 10.0, 23.0, 15.0, 10.0, 100.0, 10.0, 10.0];
    let blank5 = || (0..5).map(|_| c("")).collect::<Vec<_>>();
    let designation = || c(opt(&d.designation)).size(28);
    let mut r0 = blank5();
    r0.extend([designation().start(), c("Вер.").size(12), c("Лист")]);
    let mut r1 = blank5();
    r1.extend([
        designation().cont(),
        c(opt(&d.version)).start(),
        c("").field("PAGE").start().size(18),
    ]);
    let mut r2: Vec<_> = CHANGE_HEADERS.iter().map(|h| c(*h)).collect();
    r2.extend([designation().cont(), c("").cont(), c("").cont()]);
    form_table(&cols, vec![r0, r1, r2], None)
}

/// Крошечный завершающий абзац: колонтитул обязан кончаться абзацем, но он не
/// должен приподнимать таблицу над линией рамки.
const TAIL: &str = r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/></w:pPr><w:r><w:rPr><w:sz w:val="2"/></w:rPr></w:r></w:p>"#;

const HDR_NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office""#;

/// Верхний колонтитул с рамкой (20 мм слева, 5 мм с остальных сторон).
pub fn header_with_frame() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:hdr {HDR_NS}><w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/></w:pPr><w:r><w:pict><v:rect style="position:absolute;margin-left:20mm;margin-top:5mm;width:185mm;height:287mm;z-index:-251658240;mso-position-horizontal-relative:page;mso-position-vertical-relative:page" filled="f" strokeweight="1.42pt"/></w:pict></w:r></w:p></w:hdr>"#
    )
}

/// Верхний колонтитул альбомного листа: рамка книжного листа, повёрнутого по
/// часовой стрелке, — подшивка (20 мм) сверху, по 5 мм с остальных сторон.
pub fn header_with_landscape_frame() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:hdr {HDR_NS}><w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/></w:pPr><w:r><w:pict><v:rect style="position:absolute;margin-left:5mm;margin-top:20mm;width:287mm;height:185mm;z-index:-251658240;mso-position-horizontal-relative:page;mso-position-vertical-relative:page" filled="f" strokeweight="1.42pt"/></w:pict></w:r></w:p></w:hdr>"#
    )
}

/// Пустой нижний колонтитул (альбомный раздел — без основной надписи).
pub fn footer_empty() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr {HDR_NS}>{TAIL}</w:ftr>"#
    )
}

/// Нижний колонтитул формы 2 (`first`) или 2а.
pub fn footer_form(meta: &Metadata, first: bool) -> String {
    let table = if first { form2(meta) } else { form2a(meta) };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr {HDR_NS}>{table}{TAIL}</w:ftr>"#
    )
}

/// Нижний колонтитул без рамки: номер страницы по центру.
pub fn footer_page_number() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:ftr {HDR_NS}><w:p><w:pPr><w:pStyle w:val="TitleText"/></w:pPr><w:fldSimple w:instr=" PAGE "><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p></w:ftr>"#
    )
}

/// Титульный лист (упрощённо, как в PDF): «Утверждаю», организация,
/// наименование, вид и обозначение документа, «Разработал», год.
///
/// Подписи из основной надписи не повторяются (п. 8.9, поле 8): при рамке гриф
/// «Утверждаю» — из `title_approver`, «Разработал» не выводится.
pub fn title_page(meta: &Metadata, year: i32, frame: bool) -> String {
    let d = &meta.document;
    let s = &meta.signatures;
    let p = |text: &str, size: u32, bold: bool, before: i64| {
        let b = if bold { "<w:b/>" } else { "" };
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="TitleText"/><w:spacing w:before="{before}"/></w:pPr><w:r><w:rPr>{b}<w:sz w:val="{size}"/><w:szCs w:val="{size}"/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
            esc(text)
        )
    };
    let right = |text: &str| {
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="NoIndent"/><w:ind w:left="5103"/><w:jc w:val="left"/></w:pPr><w:r><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
            esc(text)
        )
    };
    let mut x = String::new();
    let approver = s
        .get("title_approver")
        .or_else(|| s.get("approver").filter(|_| !frame));
    if let Some(approver) = approver {
        x.push_str(&right("УТВЕРЖДАЮ"));
        if let Some(position) = s.get("title_approver_position") {
            x.push_str(&right(position));
        }
        x.push_str(&right(&format!("____________ {approver}")));
        x.push_str(&right(&format!("«___» ____________ {year} г.")));
    }
    x.push_str(&p(&opt(&d.organization), 24, false, 2400));
    x.push_str(&p(&opt(&d.title).to_uppercase(), 32, true, 1200));
    x.push_str(&p(&opt(&d.subtitle), 28, false, 360));
    x.push_str(&p(&opt(&d.designation), 28, false, 360));
    if let Some(developer) = s.get("developer").filter(|_| !frame) {
        x.push_str(
            r#"<w:p><w:pPr><w:pStyle w:val="NoIndent"/><w:spacing w:before="3000"/><w:ind w:left="5103"/></w:pPr><w:r><w:t>РАЗРАБОТАЛ</w:t></w:r></w:p>"#,
        );
        x.push_str(&right(&format!("____________ {developer}")));
    }
    x.push_str(&p(&year.to_string(), 24, false, 1800));
    x
}
