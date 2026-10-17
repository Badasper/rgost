//! Рамка, основные надписи и дополнительные графы по ГОСТ Р 2.104-2023
//! (приложение Б, формы 2 и 2а).
//!
//! Формы описаны данными: отрезки и ячейки в миллиметрах от левого верхнего
//! угла формы. Один отрисовщик выводит любую форму.

use rgost_core::metadata::Metadata;
use rgost_core::{Mm, Profile, Pt};
use rgost_fonts::Style;

use crate::fonts::face;
use crate::frame::{Color, Item, Page};
use crate::shape::shape;

/// Миллиметры → пункты.
fn pt(mm: f32) -> f32 {
    Pt::from(Mm(f64::from(mm))).0 as f32
}

/// Основная линия (ГОСТ 2.303): 0,5 мм.
const THICK: f32 = 0.5;
/// Тонкая линия: 0,25 мм.
const THIN: f32 = 0.25;

/// Отрезок формы, мм.
#[derive(Debug, Clone, Copy)]
struct Seg {
    from: (f32, f32),
    to: (f32, f32),
    thick: bool,
}

/// Горизонтальный отрезок на высоте `y` от `x1` до `x2`.
fn h(y: f32, x1: f32, x2: f32, thick: bool) -> Seg {
    Seg {
        from: (x1, y),
        to: (x2, y),
        thick,
    }
}

/// Вертикальный отрезок на `x` от `y1` до `y2`.
fn v(x: f32, y1: f32, y2: f32, thick: bool) -> Seg {
    Seg {
        from: (x, y1),
        to: (x, y2),
        thick,
    }
}

/// Выравнивание текста в ячейке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Halign {
    Left,
    Center,
}

/// Ячейка с текстом, мм. Несколько строк — через `\n`.
#[derive(Debug, Clone)]
struct Cell {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    text: String,
    size: f32,
    align: Halign,
    rotated: bool,
}

fn cell(x: f32, y: f32, w: f32, h: f32, text: impl Into<String>, size: f32) -> Cell {
    Cell {
        x,
        y,
        w,
        h,
        text: text.into(),
        size,
        align: Halign::Center,
        rotated: false,
    }
}

/// Форма: размеры, линии и ячейки.
struct Form {
    width: f32,
    height: f32,
    segs: Vec<Seg>,
    cells: Vec<Cell>,
}

impl Form {
    fn new(width: f32, height: f32) -> Self {
        let segs = vec![
            h(0.0, 0.0, width, true),
            h(height, 0.0, width, true),
            v(0.0, 0.0, height, true),
            v(width, 0.0, height, true),
        ];
        Self {
            width,
            height,
            segs,
            cells: Vec::new(),
        }
    }
}

const CHANGE_HEADERS: [(&str, f32, f32); 5] = [
    ("Изм.", 0.0, 7.0),
    ("Лист", 7.0, 17.0),
    ("№ докум.", 17.0, 40.0),
    ("Подп.", 40.0, 55.0),
    ("Дата", 55.0, 65.0),
];

/// Левая часть форм: графы изменений 14–18 (три строки по 5 мм с `y0`).
fn change_part(f: &mut Form, y0: f32) {
    for (label, x1, x2) in CHANGE_HEADERS {
        f.cells.push(cell(x1, y0 + 10.0, x2 - x1, 5.0, label, 7.0));
    }
    f.segs.push(h(y0 + 5.0, 0.0, 65.0, false));
    f.segs.push(h(y0 + 10.0, 0.0, 65.0, false));
}

fn opt(v: &Option<String>) -> String {
    v.clone().unwrap_or_default()
}

/// Форма 2 — первый (заглавный) лист текстового документа, 185 × 40 мм.
fn form2(meta: &Metadata, sheet: usize, sheets: usize) -> Form {
    let d = &meta.document;
    let s = &meta.signatures;
    let mut f = Form::new(185.0, 40.0);
    change_part(&mut f, 0.0);
    // Вертикали левой части: «Изм.|Лист» только в строках изменений.
    f.segs.push(v(7.0, 0.0, 15.0, true));
    for x in [17.0, 40.0, 55.0, 65.0] {
        f.segs.push(v(x, 0.0, 40.0, true));
    }
    f.segs.push(h(15.0, 0.0, 185.0, true));
    for y in [20.0, 25.0, 30.0, 35.0] {
        f.segs.push(h(y, 0.0, 65.0, false));
    }
    // Графы 10–11: роли и фамилии.
    let tech = s.get("tech_control").map(|_| "Т. контр.").unwrap_or("");
    let roles = [
        ("Разраб.", s.get("developer")),
        ("Пров.", s.get("checker")),
        (tech, s.get("tech_control")),
        ("Н. контр.", s.get("norm_control")),
        ("Утв.", s.get("approver")),
    ];
    for (i, (role, name)) in roles.into_iter().enumerate() {
        let y = 15.0 + 5.0 * i as f32;
        let mut r = cell(0.5, y, 16.5, 5.0, role, 7.0);
        r.align = Halign::Left;
        f.cells.push(r);
        let mut n = cell(17.5, y, 22.5, 5.0, name.cloned().unwrap_or_default(), 7.0);
        n.align = Halign::Left;
        f.cells.push(n);
    }
    // Графа 2 — обозначение; графа 35 — версия.
    f.cells
        .push(cell(65.0, 0.0, 110.0, 15.0, opt(&d.designation), 14.0));
    f.segs.push(v(175.0, 0.0, 15.0, false));
    f.segs.push(h(5.0, 175.0, 185.0, false));
    f.cells.push(cell(175.0, 0.0, 10.0, 5.0, "Вер.", 6.0));
    f.cells
        .push(cell(175.0, 5.0, 10.0, 10.0, opt(&d.version), 9.0));
    // Графа 1 — наименование.
    let title = match (&d.title, &d.subtitle) {
        (Some(t), Some(s)) => format!("{t}\n{s}"),
        (t, s) => opt(t) + &opt(s),
    };
    f.cells.push(cell(65.0, 15.0, 70.0, 25.0, title, 11.0));
    f.segs.push(v(135.0, 15.0, 40.0, true));
    // Графы 4, 7, 8.
    f.segs.push(v(140.0, 20.0, 25.0, false));
    f.segs.push(v(145.0, 20.0, 25.0, false));
    f.segs.push(v(150.0, 15.0, 25.0, true));
    f.segs.push(v(165.0, 15.0, 25.0, true));
    f.segs.push(h(20.0, 135.0, 185.0, false));
    f.segs.push(h(25.0, 135.0, 185.0, true));
    f.cells.push(cell(135.0, 15.0, 15.0, 5.0, "Лит.", 7.0));
    f.cells.push(cell(150.0, 15.0, 15.0, 5.0, "Лист", 7.0));
    f.cells.push(cell(165.0, 15.0, 20.0, 5.0, "Листов", 7.0));
    f.cells
        .push(cell(135.0, 20.0, 5.0, 5.0, opt(&d.litera), 9.0));
    f.cells
        .push(cell(150.0, 20.0, 15.0, 5.0, sheet.to_string(), 9.0));
    f.cells
        .push(cell(165.0, 20.0, 20.0, 5.0, sheets.to_string(), 9.0));
    // Графа 9 — организация.
    f.cells
        .push(cell(135.0, 25.0, 50.0, 15.0, opt(&d.organization), 10.0));
    f
}

/// Форма 2а — последующие листы, 185 × 15 мм.
fn form2a(meta: &Metadata, sheet: usize) -> Form {
    let d = &meta.document;
    let mut f = Form::new(185.0, 15.0);
    change_part(&mut f, 0.0);
    for x in [7.0, 17.0, 40.0, 55.0, 65.0, 165.0, 175.0] {
        f.segs.push(v(x, 0.0, 15.0, true));
    }
    f.segs.push(h(5.0, 165.0, 185.0, false));
    f.cells
        .push(cell(65.0, 0.0, 100.0, 15.0, opt(&d.designation), 14.0));
    f.cells.push(cell(165.0, 0.0, 10.0, 5.0, "Вер.", 6.0));
    f.cells
        .push(cell(165.0, 5.0, 10.0, 10.0, opt(&d.version), 9.0));
    f.cells.push(cell(175.0, 0.0, 10.0, 5.0, "Лист", 7.0));
    f.cells
        .push(cell(175.0, 5.0, 10.0, 10.0, sheet.to_string(), 9.0));
    f
}

/// Дополнительные графы на поле подшивки: столбец подписей 5 мм (текст
/// снизу вверх) и столбец значений 7 мм; `rows` — сверху вниз.
fn side_graphs(rows: &[(&str, f32)]) -> Form {
    let height: f32 = rows.iter().map(|(_, h)| h).sum();
    let mut f = Form::new(12.0, height);
    f.segs.push(v(5.0, 0.0, height, true));
    let mut y = 0.0;
    for (label, hgt) in rows {
        let mut c = cell(0.0, y, 5.0, *hgt, *label, 6.5);
        c.rotated = true;
        f.cells.push(c);
        y += hgt;
        if y < height {
            f.segs.push(h(y, 0.0, 12.0, true));
        }
    }
    f
}

/// Рисует форму с левым верхним углом в (`x`, `y`), пт.
fn draw(form: &Form, x: f32, y: f32, page: &mut Page) {
    for seg in &form.segs {
        page.items.push(Item::Line {
            from: (x + pt(seg.from.0), y + pt(seg.from.1)),
            to: (x + pt(seg.to.0), y + pt(seg.to.1)),
            width: pt(if seg.thick { THICK } else { THIN }),
        });
    }
    for c in &form.cells {
        draw_cell(c, x + pt(c.x), y + pt(c.y), page);
    }
}

/// Текст ячейки: по центру по вертикали, уменьшается, если не влезает.
fn draw_cell(c: &Cell, x: f32, y: f32, page: &mut Page) {
    if c.text.is_empty() {
        return;
    }
    let (w, hgt) = (pt(c.w), pt(c.h));
    // Вдоль строки у повёрнутого текста — высота ячейки.
    let (along, across) = if c.rotated { (hgt, w) } else { (w, hgt) };
    let lines: Vec<&str> = c.text.lines().collect();
    let mut size = c.size;
    let fits = |size: f32| {
        let widest = lines
            .iter()
            .map(|l| shape(l, Style::Regular, size).width)
            .fold(0.0, f32::max);
        let tall = face(Style::Regular).line_height(size) * lines.len() as f32;
        widest <= along - 1.0 && tall <= across
    };
    while size > 4.0 && !fits(size) {
        size -= 0.5;
    }
    let f = face(Style::Regular);
    let line_h = f.line_height(size);
    let block = line_h * lines.len() as f32;
    for (i, text) in lines.into_iter().enumerate() {
        let run = shape(text, Style::Regular, size);
        let offset = match c.align {
            Halign::Center => (along - run.width) / 2.0,
            Halign::Left => 0.0,
        };
        // Расстояние от края ячейки «поперёк» строки до базовой линии.
        let base = (across - block) / 2.0 + line_h * i as f32 + f.ascender(size);
        let item = if c.rotated {
            Item::Text {
                x: x + base,
                baseline: y + hgt - offset,
                run,
                color: Color::BLACK,
                rotated: true,
            }
        } else {
            Item::text(x + offset, y + base, run)
        };
        page.items.push(item);
    }
}

/// Рамка, основная надпись и дополнительные графы листа.
///
/// `first` — первый лист с основной надписью (форма 2 и графы 24–25).
pub fn decorate(
    page: &mut Page,
    profile: &Profile,
    meta: &Metadata,
    sheet: usize,
    sheets: usize,
    first: bool,
) {
    let fr = &profile.frame;
    let to_pt = |m: Mm| Pt::from(m).0 as f32;
    let (left, right, top, bottom) = (
        to_pt(fr.left),
        to_pt(fr.right),
        to_pt(fr.top),
        to_pt(fr.bottom),
    );
    let (w, hgt) = (page.width, page.height);
    page.items.push(Item::Rect {
        origin: (left, top),
        size: (w - left - right, hgt - top - bottom),
        width: pt(THICK),
    });

    let form = if first {
        form2(meta, sheet, sheets)
    } else {
        form2a(meta, sheet)
    };
    let (fx, fy) = (w - right - pt(form.width), hgt - bottom - pt(form.height));
    draw(&form, fx, fy, page);

    // Графы 19–23 прижаты к нижней линии рамки, 24–25 — к верхней (первый лист).
    let side_x = left - pt(12.0);
    let lower = side_graphs(&[
        ("Подп. и дата", 35.0),
        ("Инв. № дубл.", 25.0),
        ("Взам. инв. №", 25.0),
        ("Подп. и дата", 35.0),
        ("Инв. № подл.", 25.0),
    ]);
    draw(&lower, side_x, hgt - bottom - pt(lower.height), page);
    if first {
        let upper = side_graphs(&[("Перв. примен.", 60.0), ("Справ. №", 60.0)]);
        draw(&upper, side_x, top, page);
    }

    // Графы 31 и 32 — под рамкой.
    let small = |text: &str| shape(text, Style::Regular, 7.0);
    let copied = small("Копировал");
    let baseline = hgt - bottom + face(Style::Regular).ascender(7.0) + 1.0;
    page.items
        .push(Item::text(fx + pt(125.0) - copied.width, baseline, copied));
    let format = small("Формат А4");
    page.items.push(Item::text(
        fx + pt(160.0) - format.width / 2.0,
        baseline,
        format,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(page: &Page) -> Vec<String> {
        page.items
            .iter()
            .filter_map(|i| match i {
                Item::Text { run, .. } => Some(run.text.clone()),
                _ => None,
            })
            .collect()
    }

    fn meta() -> Metadata {
        let mut m = Metadata::default();
        m.document.designation = Some("АБВГ.123456.001 ТЗ".into());
        m.document.title = Some("Изделие".into());
        m.signatures
            .insert("developer".into(), "Иванов И. И.".into());
        m
    }

    #[test]
    fn form2_has_graphs_and_numbers() {
        let mut page = Page::new(595.0, 842.0);
        decorate(&mut page, &Profile::default(), &meta(), 2, 6, true);
        let t = texts(&page);
        for expected in [
            "АБВГ.123456.001 ТЗ",
            "Изделие",
            "Разраб.",
            "Иванов И. И.",
            "Листов",
            "2",
            "6",
            "Перв. примен.",
            "Инв. № подл.",
            "Копировал",
        ] {
            assert!(t.iter().any(|s| s == expected), "нет «{expected}» в {t:?}");
        }
        // без tech_control третья строка подписей пустая
        assert!(!t.iter().any(|s| s == "Т. контр."));
    }

    #[test]
    fn form2a_is_compact_and_has_no_upper_graphs() {
        let mut page = Page::new(595.0, 842.0);
        decorate(&mut page, &Profile::default(), &meta(), 3, 6, false);
        let t = texts(&page);
        assert!(t.iter().any(|s| s == "3"));
        assert!(!t.iter().any(|s| s == "Перв. примен." || s == "Листов"));
        assert!(t.iter().any(|s| s == "Подп. и дата"));
    }

    #[test]
    fn long_text_shrinks_to_fit_cell() {
        let c = cell(0.0, 0.0, 20.0, 5.0, "Очень длинное обозначение", 14.0);
        let mut page = Page::new(100.0, 100.0);
        draw_cell(&c, 0.0, 0.0, &mut page);
        let Item::Text { run, .. } = &page.items[0] else {
            panic!()
        };
        assert!(run.size < 14.0 && run.width <= pt(20.0));
    }
}
