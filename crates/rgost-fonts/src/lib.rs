//! Шрифты, вшитые в бинарник rgost. Лицензия — `fonts/OFL.txt`.

/// Начертание.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Style {
    /// Прямое.
    Regular,
    /// Полужирное.
    Bold,
    /// Курсив.
    Italic,
    /// Полужирный курсив.
    BoldItalic,
}

impl Style {
    /// Все начертания.
    pub const ALL: [Style; 4] = [Self::Regular, Self::Bold, Self::Italic, Self::BoldItalic];

    /// Начертание с учётом полужирности и курсива.
    pub fn from_flags(bold: bool, italic: bool) -> Self {
        match (bold, italic) {
            (false, false) => Self::Regular,
            (true, false) => Self::Bold,
            (false, true) => Self::Italic,
            (true, true) => Self::BoldItalic,
        }
    }
}

/// Имя семейства основного шрифта.
pub const FAMILY: &str = "PT Astra Serif";

/// Файл начертания PT Astra Serif.
pub fn pt_astra_serif(style: Style) -> &'static [u8] {
    match style {
        Style::Regular => include_bytes!("../fonts/PTAstraSerif-Regular.ttf"),
        Style::Bold => include_bytes!("../fonts/PTAstraSerif-Bold.ttf"),
        Style::Italic => include_bytes!("../fonts/PTAstraSerif-Italic.ttf"),
        Style::BoldItalic => include_bytes!("../fonts/PTAstraSerif-BoldItalic.ttf"),
    }
}
