//! Якоря блоков для страницы редактора (FR-28): смещения переводятся из
//! байтов UTF-8 в единицы UTF-16 — так считает позиции `textarea` в браузере.

use rgost::Anchor;
use serde::Serialize;

/// Блок исходника на странице. `start..end` — исходник блока в единицах
/// UTF-16 (до начала следующего блока, без хвостовых пустых строк);
/// координаты — пункты от левого верхнего угла листа.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct BlockAnchor {
    /// Начало блока.
    pub start: usize,
    /// Конец блока.
    pub end: usize,
    /// Страница, с 1.
    pub page: usize,
    /// Верх блока.
    pub top: f32,
    /// Низ блока.
    pub bottom: f32,
    /// Левый край поля набора.
    pub left: f32,
    /// Правый край поля набора.
    pub right: f32,
}

/// Якоря вёрстки текста `text` в виде для страницы.
pub fn block_anchors(text: &str, anchors: &[Anchor]) -> Vec<BlockAnchor> {
    let mut starts: Vec<usize> = anchors.iter().map(|a| floor(text, a.offset)).collect();
    starts.sort_unstable();
    starts.dedup();
    // Конец блока — начало следующего, без хвостовых пробелов и пустых строк.
    let end_of = |start: usize| {
        let next = starts
            .iter()
            .copied()
            .find(|&s| s > start)
            .unwrap_or(text.len());
        start + text[start..next].trim_end().len()
    };
    let bytes: Vec<usize> = starts.iter().flat_map(|&s| [s, end_of(s)]).collect();
    let units = Utf16::new(text, bytes);
    anchors
        .iter()
        .map(|a| {
            let start = floor(text, a.offset);
            BlockAnchor {
                start: units.at(start),
                end: units.at(end_of(start)),
                page: a.page,
                top: a.top,
                bottom: a.bottom,
                left: a.left,
                right: a.right,
            }
        })
        .collect()
}

/// Ближайшая назад граница символа; смещение за концом текста — конец.
fn floor(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

/// Позиции UTF-16 для набора байтовых границ, найденные за один проход.
struct Utf16(Vec<(usize, usize)>);

impl Utf16 {
    fn new(text: &str, mut bytes: Vec<usize>) -> Self {
        bytes.sort_unstable();
        bytes.dedup();
        let mut wanted = bytes.into_iter().peekable();
        let mut found = Vec::new();
        let mut units = 0;
        for (byte, ch) in text.char_indices().chain([(text.len(), '\0')]) {
            while let Some(b) = wanted.next_if(|&b| b <= byte) {
                found.push((b, units));
            }
            units += ch.len_utf16();
        }
        Self(found)
    }

    fn at(&self, byte: usize) -> usize {
        let i = self
            .0
            .binary_search_by_key(&byte, |&(b, _)| b)
            .expect("позиция запрошена при построении");
        self.0[i].1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(offset: usize, page: usize) -> Anchor {
        Anchor {
            offset,
            page,
            top: 0.0,
            bottom: 1.0,
            left: 0.0,
            right: 1.0,
        }
    }

    #[test]
    fn offsets_become_utf16_blocks() {
        // «Р» — 2 байта и 1 единица UTF-16, «😀» — 4 байта и 2 единицы.
        let text = "# Раздел\n\n😀 Текст.\n\n";
        let para = text.find('😀').unwrap();
        let blocks = block_anchors(text, &[at(para, 2), at(0, 1)]);
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let slice = |b: &BlockAnchor| String::from_utf16(&utf16[b.start..b.end]).unwrap();
        assert_eq!(slice(&blocks[1]), "# Раздел", "заголовок без пустой строки");
        assert_eq!(slice(&blocks[0]), "😀 Текст.");
        assert_eq!(blocks[0].page, 2, "порядок и страницы якорей сохраняются");
    }

    #[test]
    fn stale_offsets_are_clamped() {
        // Байт 3 — середина «Р»: к её началу; смещение за концом — конец текста.
        let text = "# Раздел";
        let blocks = block_anchors(text, &[at(3, 1), at(99, 1)]);
        assert_eq!((blocks[0].start, blocks[0].end), (2, 8));
        assert_eq!((blocks[1].start, blocks[1].end), (8, 8));
    }
}
