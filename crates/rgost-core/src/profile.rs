//! Профиль оформления: все числовые параметры стандарта в одном месте.
//!
//! Встроенный профиль хранится в `profiles/gost-r-2.105-2019.toml` и
//! вшивается в бинарник. Пользователь может переопределить его своим TOML.

use serde::{Deserialize, Serialize};

use crate::units::{Mm, Pt};

/// Исходник встроенного профиля ГОСТ Р 2.105-2019.
pub const BUILTIN_GOST_R_2_105_2019: &str = include_str!("../profiles/gost-r-2.105-2019.toml");

/// Ошибка загрузки профиля.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    /// TOML не разобрался или не совпал со схемой профиля.
    #[error("некорректный профиль: {0}")]
    Toml(#[from] toml::de::Error),
}

/// Полный набор параметров оформления документа.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// Размер листа.
    pub page: PageSize,
    /// Отступы рамки от края листа.
    pub frame: Margins,
    /// Поля листа в режиме без рамки.
    pub frameless: Margins,
    /// Параметры основного текста.
    pub text: TextParams,
    /// Кегль шрифтов.
    pub font: FontParams,
    /// Оформление заголовков.
    pub headings: HeadingParams,
    /// Оформление таблиц.
    pub tables: TableParams,
    /// Нумерация таблиц, рисунков и формул.
    pub numbering: NumberingParams,
}

/// Размер листа.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageSize {
    /// Ширина.
    pub width: Mm,
    /// Высота.
    pub height: Mm,
}

/// Отступы с четырёх сторон.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Margins {
    /// Слева (поле подшивки).
    pub left: Mm,
    /// Справа.
    pub right: Mm,
    /// Сверху.
    pub top: Mm,
    /// Снизу.
    pub bottom: Mm,
}

/// Параметры основного текста.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextParams {
    /// Расстояние от рамки до начала и конца строк.
    pub inset_horizontal: Mm,
    /// Расстояние от рамки до верхней и нижней строки.
    pub inset_vertical: Mm,
    /// Абзацный отступ.
    pub paragraph_indent: Mm,
    /// Межстрочный интервал (множитель).
    pub line_spacing: f64,
}

/// Кегль шрифтов.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontParams {
    /// Основной текст.
    pub body_size: Pt,
    /// Таблицы, примечания, сноски, примеры, приложения.
    pub small_size: Pt,
    /// Заголовок раздела.
    pub section_heading_size: Pt,
    /// Заголовок подраздела.
    pub subsection_heading_size: Pt,
}

/// Оформление заголовков.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeadingParams {
    /// Отступ до и после заголовка.
    pub spacing: Pt,
    /// Начинать каждый раздел с новой страницы.
    pub section_new_page: bool,
}

/// Оформление таблиц.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableParams {
    /// Минимальная высота строки.
    pub min_row_height: Mm,
}

/// Нумерация таблиц, рисунков и формул.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumberingParams {
    /// Способ нумерации.
    pub objects: Numbering,
}

/// Способ нумерации таблиц, рисунков и формул.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Numbering {
    /// Сквозная по документу: «Таблица 3».
    Continuous,
    /// В пределах раздела: «Таблица 2.1».
    PerSection,
}

impl Profile {
    /// Разбирает профиль из TOML.
    pub fn from_toml_str(src: &str) -> Result<Self, ProfileError> {
        Ok(toml::from_str(src)?)
    }

    /// Встроенный профиль ГОСТ Р 2.105-2019.
    pub fn gost_r_2_105_2019() -> Self {
        Self::from_toml_str(BUILTIN_GOST_R_2_105_2019)
            .expect("встроенный профиль проверяется тестами")
    }
}

impl Default for Profile {
    fn default() -> Self {
        Self::gost_r_2_105_2019()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_profile_parses() {
        Profile::from_toml_str(BUILTIN_GOST_R_2_105_2019).unwrap();
    }

    #[test]
    fn builtin_profile_matches_prd() {
        let p = Profile::default();
        assert_eq!(p.frame.left, Mm(20.0));
        assert_eq!(p.text.paragraph_indent, Mm(12.5));
        assert_eq!(p.text.line_spacing, 1.5);
        assert_eq!(p.font.body_size, Pt(12.0));
        assert_eq!(p.numbering.objects, Numbering::Continuous);
    }

    #[test]
    fn unknown_field_is_rejected() {
        let src = BUILTIN_GOST_R_2_105_2019.replace("[tables]", "[tables]\ntypo = 1.0");
        assert!(Profile::from_toml_str(&src).is_err());
    }
}
