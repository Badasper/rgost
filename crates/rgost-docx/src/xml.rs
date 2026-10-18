//! Мелочи для записи WordprocessingML: экранирование и единицы измерения.

use rgost_core::{Mm, Pt};

/// Экранирует текст для XML.
pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // Управляющие символы XML 1.0 не допускает.
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

/// Твипы — 1/20 пункта: единица отступов и размеров в Word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Twips(pub i64);

impl From<Mm> for Twips {
    fn from(mm: Mm) -> Self {
        Twips((mm.0 * 1440.0 / 25.4).round() as i64)
    }
}

impl From<Pt> for Twips {
    fn from(pt: Pt) -> Self {
        Twips((pt.0 * 20.0).round() as i64)
    }
}

/// Половины пункта — единица кегля (`w:sz`).
pub fn half_points(pt: Pt) -> i64 {
    (pt.0 * 2.0).round() as i64
}

/// Восьмые доли пункта — единица толщины границ (`w:sz` у `w:top` и т. п.).
pub fn border_eighths(mm: f64) -> i64 {
    (mm * 72.0 / 25.4 * 8.0).round() as i64
}

/// EMU — единица размеров рисунков: 36 000 на миллиметр.
pub fn emu(mm: f64) -> i64 {
    (mm * 36_000.0).round() as i64
}

/// Мм → твипы как число.
pub fn tw(mm: f64) -> i64 {
    Twips::from(Mm(mm)).0
}

/// Прогон текста: `w:r` с начертанием.
pub fn run(text: &str, bold: bool, italic: bool) -> String {
    let mut props = String::new();
    if bold {
        props.push_str("<w:b/>");
    }
    if italic {
        props.push_str("<w:i/>");
    }
    let rpr = if props.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{props}</w:rPr>")
    };
    format!(
        r#"<w:r>{rpr}<w:t xml:space="preserve">{}</w:t></w:r>"#,
        esc(text)
    )
}

/// Абзац стиля `style` с готовыми прогонами.
pub fn para(style: &str, runs: &str) -> String {
    format!(r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr>{runs}</w:p>"#)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units() {
        assert_eq!(Twips::from(Mm(25.4)).0, 1440);
        assert_eq!(Twips::from(Pt(12.0)).0, 240);
        assert_eq!(half_points(Pt(14.0)), 28);
        assert_eq!(emu(1.0), 36_000);
        assert_eq!(border_eighths(0.5), 11);
    }

    #[test]
    fn escapes() {
        assert_eq!(esc("a<b & \"c\"\u{1}"), "a&lt;b &amp; &quot;c&quot;");
    }
}
