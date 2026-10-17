//! Список отображения: что и где нарисовать на странице.
//!
//! Координаты — в пунктах, начало — левый верхний угол страницы, ось y вниз.
//! PDF и PNG рисуются из одного и того же списка.

use crate::shape::Shaped;

/// Цвет RGB, компоненты 0..1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color(pub f32, pub f32, pub f32);

impl Color {
    /// Чёрный.
    pub const BLACK: Color = Color(0.0, 0.0, 0.0);
    /// Серый — для заглушек неподдерживаемых блоков.
    pub const GRAY: Color = Color(0.55, 0.55, 0.55);
}

/// Элемент страницы.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// Текст: `x` — начало, `baseline` — базовая линия.
    ///
    /// Повёрнутый текст (`rotated`) идёт снизу вверх: (`x`, `baseline`) —
    /// начало базовой линии, она направлена вверх по странице.
    Text {
        /// Левый край, пт.
        x: f32,
        /// Базовая линия, пт.
        baseline: f32,
        /// Глифы.
        run: Shaped,
        /// Цвет.
        color: Color,
        /// Повёрнут на 90° против часовой стрелки.
        rotated: bool,
    },
    /// Отрезок.
    Line {
        /// Начало.
        from: (f32, f32),
        /// Конец.
        to: (f32, f32),
        /// Толщина, пт.
        width: f32,
    },
    /// Прямоугольник без заливки.
    Rect {
        /// Левый верхний угол.
        origin: (f32, f32),
        /// Ширина и высота.
        size: (f32, f32),
        /// Толщина линии, пт.
        width: f32,
    },
}

/// Страница.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// Ширина, пт.
    pub width: f32,
    /// Высота, пт.
    pub height: f32,
    /// Элементы в порядке рисования.
    pub items: Vec<Item>,
}

impl Item {
    /// Горизонтальный чёрный текст.
    pub fn text(x: f32, baseline: f32, run: Shaped) -> Self {
        Self::Text {
            x,
            baseline,
            run,
            color: Color::BLACK,
            rotated: false,
        }
    }
}

impl Page {
    /// Пустая страница.
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            items: Vec::new(),
        }
    }

    /// Весь текст страницы — для тестов.
    pub fn text(&self) -> String {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Text { run, .. } => Some(run.text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}
