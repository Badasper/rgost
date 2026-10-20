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

/// Блок под точкой страницы `page` на высоте `y` (пункты от верха листа) —
/// для щелчка по странице. Выше первого блока страницы — первый блок.
pub fn anchor_at_point(anchors: &[Anchor], page: usize, y: f32) -> Option<&Anchor> {
    let on_page = || anchors.iter().filter(move |a| a.page == page);
    on_page()
        .filter(|a| a.top <= y)
        .max_by(|a, b| a.top.total_cmp(&b.top))
        .or_else(|| on_page().min_by(|a, b| a.top.total_cmp(&b.top)))
}

/// Свёрстанный документ. `Send + Sync`: редактор держит его между задачами
/// tokio и рисует страницы из разных потоков.
pub trait Paged: Send + Sync {
    /// Число страниц.
    fn page_count(&self) -> usize;

    /// Размер страницы `page` (с 1) в пунктах: ширина и высота. Альбомный лист
    /// шире, чем выше. По умолчанию — A4 книжный.
    fn page_size(&self, page: usize) -> (f32, f32) {
        let _ = page;
        (595.28, 841.89)
    }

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

/// Что нужно от вёрстки помимо страниц.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderOptions {
    /// Размечать блоки исходника метками `<rgost-src>` (FR-28).
    ///
    /// Метки нужны только редакторам: каждая заставляет интроспектор Typst
    /// следить за положением блока и заметно удорожает вёрстку. Поэтому для
    /// `build`, `render-page` и прочих выводов без связи «страница ↔ исходник»
    /// их не ставят.
    pub anchors: bool,
}

impl RenderOptions {
    /// Всё, что умеет движок: метки блоков, которые нужны редакторам.
    pub const FULL: Self = Self { anchors: true };

    /// Ничего дополнительного — самая быстрая вёрстка.
    pub const MINIMAL: Self = Self { anchors: false };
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

    /// Вёрстка с выбором дополнительных результатов (сейчас — метки блоков).
    /// Движок, которому это безразлично, вёрстает как обычно.
    fn render_with(
        &self,
        doc: &Document<'_>,
        profile: &Profile,
        root: &Path,
        _options: RenderOptions,
    ) -> Result<Box<dyn Paged>, RenderError> {
        self.render(doc, profile, root)
    }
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
        at_y(offset, page, 0.0)
    }

    fn at_y(offset: usize, page: usize, top: f32) -> Anchor {
        Anchor {
            offset,
            page,
            top,
            bottom: top + 10.0,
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

    #[test]
    fn click_finds_block_on_page() {
        let anchors = [at_y(10, 1, 100.0), at_y(40, 1, 300.0), at_y(90, 2, 80.0)];
        let hit = |page, y| anchor_at_point(&anchors, page, y).map(|a| a.offset);
        assert_eq!(hit(1, 150.0), Some(10));
        assert_eq!(hit(1, 700.0), Some(40), "ниже последнего блока — последний");
        assert_eq!(hit(1, 20.0), Some(10), "над первым блоком — первый");
        assert_eq!(hit(2, 500.0), Some(90));
        assert_eq!(hit(3, 100.0), None);
    }
}
