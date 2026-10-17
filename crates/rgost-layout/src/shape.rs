//! Шейпинг: строка текста → глифы с ширинами (rustybuzz).

use rgost_fonts::Style;

use crate::fonts::face;

/// Глиф после шейпинга.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    /// Номер глифа в шрифте.
    pub id: u16,
    /// Ширина с учётом кернинга, пт.
    pub advance: f32,
    /// Байтовый диапазон кластера в тексте — для ToUnicode в PDF.
    pub cluster: (u32, u32),
}

/// Свёрстанная строка одного начертания и кегля.
#[derive(Debug, Clone, PartialEq)]
pub struct Shaped {
    /// Исходный текст.
    pub text: String,
    /// Начертание.
    pub style: Style,
    /// Кегль, пт.
    pub size: f32,
    /// Глифы.
    pub glyphs: Vec<Glyph>,
    /// Общая ширина, пт.
    pub width: f32,
}

impl Shaped {
    /// Текст кластера глифа.
    pub fn glyph_text(&self, g: &Glyph) -> &str {
        &self.text[g.cluster.0 as usize..g.cluster.1 as usize]
    }
}

/// Шейпит текст.
pub fn shape(text: &str, style: Style, size: f32) -> Shaped {
    let f = face(style);
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.set_direction(rustybuzz::Direction::LeftToRight);
    let output = rustybuzz::shape(&f.face, &[], buffer);
    let scale = size / f.upem;
    let infos = output.glyph_infos();
    let positions = output.glyph_positions();

    let mut glyphs = Vec::with_capacity(infos.len());
    for (i, (info, pos)) in infos.iter().zip(positions).enumerate() {
        let start = info.cluster;
        let end = infos[i + 1..]
            .iter()
            .map(|n| n.cluster)
            .find(|&c| c != start)
            .unwrap_or(text.len() as u32);
        glyphs.push(Glyph {
            id: info.glyph_id as u16,
            advance: pos.x_advance as f32 * scale,
            cluster: (start, end),
        });
    }
    let width = glyphs.iter().map(|g| g.advance).sum();
    Shaped {
        text: text.to_owned(),
        style,
        size,
        glyphs,
        width,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_cyrillic_with_clusters() {
        let s = shape("Абв", Style::Regular, 12.0);
        assert_eq!(s.glyphs.len(), 3);
        assert!(
            s.glyphs.iter().all(|g| g.id != 0),
            "в шрифте есть кириллица"
        );
        assert_eq!(s.glyph_text(&s.glyphs[1]), "б");
        assert!(s.width > 12.0 && s.width < 30.0, "{}", s.width);
    }

    #[test]
    fn width_scales_with_size() {
        let a = shape("текст", Style::Regular, 10.0).width;
        let b = shape("текст", Style::Regular, 20.0).width;
        assert!((b / a - 2.0).abs() < 1e-3);
    }
}
