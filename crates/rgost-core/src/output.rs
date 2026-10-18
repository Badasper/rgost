//! Общий интерфейс движков вёрстки: Typst и собственного (`rgost-layout`).
//!
//! Фасад выбирает движок во время выполнения и дальше работает с
//! `Box<dyn Paged>`, не зная, кто свёрстал документ.

use std::path::Path;

use crate::Profile;
use crate::diag::Diagnostic;
use crate::ir::Document;
use crate::metadata::PdfA;

/// Ошибка вёрстки или вывода.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// Движок не смог свёрстать документ. Обычно это ошибка в rgost, а не в документе.
    #[error("{engine} не собрал документ:\n{message}")]
    Engine {
        /// Имя движка.
        engine: &'static str,
        /// Подробности.
        message: String,
    },
    /// Запрошена страница, которой нет.
    #[error("в документе {count} стр., страницы {page} нет")]
    PageOutOfRange {
        /// Запрошенная страница (с 1).
        page: usize,
        /// Всего страниц.
        count: usize,
    },
    /// Не удалось закодировать PNG.
    #[error("не удалось закодировать PNG: {0}")]
    Png(String),
    /// Движок этого не умеет.
    #[error("{engine}: {what} не поддерживается")]
    Unsupported {
        /// Имя движка.
        engine: &'static str,
        /// Чего не умеет.
        what: String,
    },
}

/// Пиксели страницы: RGBA с premultiplied alpha, построчно сверху вниз.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    /// Ширина, пикселей.
    pub width: u32,
    /// Высота, пикселей.
    pub height: u32,
    /// `width * height * 4` байтов.
    pub rgba: Vec<u8>,
}

/// Где на странице оказался блок исходника — для связи «исходник → страница»
/// в редакторе (FR-28). Координаты — в пунктах от левого верхнего угла листа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    /// Начало блока в исходнике, байт.
    pub offset: usize,
    /// Страница, с 1.
    pub page: usize,
    /// Верх блока.
    pub top: f32,
    /// Низ блока: начало следующего на той же странице или низ поля набора.
    pub bottom: f32,
    /// Левый край поля набора.
    pub left: f32,
    /// Правый край поля набора.
    pub right: f32,
}

/// Блок, в котором стоит курсор `offset`: последний, начавшийся не позже него.
pub fn anchor_at(anchors: &[Anchor], offset: usize) -> Option<&Anchor> {
    anchors
        .iter()
        .filter(|a| a.offset <= offset)
        .max_by_key(|a| a.offset)
}

/// Свёрстанный документ. `Send + Sync`: редактор держит его между задачами
/// tokio и рисует страницы из разных потоков.
pub trait Paged: Send + Sync {
    /// Число страниц.
    fn page_count(&self) -> usize;

    /// PDF; `pdf_a` — уровень PDF/A, если нужен архивный формат.
    fn pdf(&self, pdf_a: Option<PdfA>) -> Result<Vec<u8>, RenderError>;

    /// Страница `page` (с 1) в PNG; `ppi` — пикселей на дюйм.
    fn page_png(&self, page: usize, ppi: f32) -> Result<Vec<u8>, RenderError>;

    /// Страница `page` (с 1) как пиксели — для окна, без кодирования в PNG.
    fn page_rgba(&self, page: usize, ppi: f32) -> Result<Pixels, RenderError>;

    /// Предупреждения вёрстки.
    fn diagnostics(&self) -> &[Diagnostic];

    /// Положение блоков исходника на страницах, по порядку документа. Движок,
    /// который этого не умеет, отдаёт пустой список.
    fn anchors(&self) -> &[Anchor] {
        &[]
    }
}

/// Движок вёрстки.
pub trait Renderer {
    /// Вёрстка документа; `root` — каталог исходника (для изображений).
    fn render(
        &self,
        doc: &Document<'_>,
        profile: &Profile,
        root: &Path,
    ) -> Result<Box<dyn Paged>, RenderError>;
}

/// Проверяет номер страницы и переводит его в индекс (с 0).
pub fn page_index(page: usize, count: usize) -> Result<usize, RenderError> {
    page.checked_sub(1)
        .filter(|&i| i < count)
        .ok_or(RenderError::PageOutOfRange { page, count })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(offset: usize, page: usize) -> Anchor {
        Anchor {
            offset,
            page,
            top: 0.0,
            bottom: 0.0,
            left: 0.0,
            right: 0.0,
        }
    }

    #[test]
    fn cursor_finds_enclosing_block() {
        let anchors = [at(10, 1), at(40, 1), at(90, 2)];
        assert_eq!(anchor_at(&anchors, 5), None);
        assert_eq!(anchor_at(&anchors, 10).map(|a| a.offset), Some(10));
        assert_eq!(anchor_at(&anchors, 89).map(|a| a.offset), Some(40));
        assert_eq!(anchor_at(&anchors, 500).map(|a| a.page), Some(2));
    }
}
