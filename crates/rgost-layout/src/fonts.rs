//! Начертания PT Astra Serif и их метрики.

use std::sync::LazyLock;

use rgost_fonts::Style;
use rustybuzz::Face;

/// Разобранное начертание.
pub struct FontFace {
    /// Начертание.
    pub style: Style,
    /// Байты файла (для встраивания в PDF).
    pub data: &'static [u8],
    /// Шрифт для шейпинга и контуров.
    pub face: Face<'static>,
    /// Единиц на кегль.
    pub upem: f32,
}

impl FontFace {
    /// Высота над базовой линией при кегле `size` (пт).
    pub fn ascender(&self, size: f32) -> f32 {
        f32::from(self.face.ascender()) / self.upem * size
    }

    /// Глубина под базовой линией (положительная), пт.
    pub fn descender(&self, size: f32) -> f32 {
        -f32::from(self.face.descender()) / self.upem * size
    }

    /// Высота строки шрифта: от верхнего выносного до нижнего, пт.
    pub fn line_height(&self, size: f32) -> f32 {
        self.ascender(size) + self.descender(size)
    }

    /// Ширина глифа по таблице hmtx в тысячных кегля — для PDF.
    pub fn advance_1000(&self, gid: u16) -> f32 {
        let advance = self
            .face
            .glyph_hor_advance(rustybuzz::ttf_parser::GlyphId(gid))
            .unwrap_or(0);
        f32::from(advance) / self.upem * 1000.0
    }
}

static FACES: LazyLock<[FontFace; 4]> = LazyLock::new(|| {
    Style::ALL.map(|style| {
        let data = rgost_fonts::pt_astra_serif(style);
        let face = Face::from_slice(data, 0).expect("вшитый шрифт корректен");
        FontFace {
            style,
            data,
            upem: f32::from(face.units_per_em() as u16),
            face,
        }
    })
});

/// Начертание по стилю.
pub fn face(style: Style) -> &'static FontFace {
    let index = Style::ALL
        .iter()
        .position(|s| *s == style)
        .expect("все стили есть в ALL");
    &FACES[index]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_are_sane() {
        let f = face(Style::Regular);
        let h = f.line_height(12.0);
        assert!((12.0..16.0).contains(&h), "высота строки 12 пт кегля: {h}");
    }
}
