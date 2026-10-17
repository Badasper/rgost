//! Метаданные документа из front matter (`+++ ... +++`, TOML).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::profile::Numbering;

/// Метаданные документа (FR-2).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metadata {
    /// Сведения о документе для титульного листа и основной надписи.
    #[serde(default)]
    pub document: DocumentMeta,
    /// Подписи: роль → фамилия и инициалы.
    #[serde(default)]
    pub signatures: BTreeMap<String, String>,
    /// Переопределения оформления для этого документа.
    #[serde(default)]
    pub layout: LayoutMeta,
    /// Настройки проверки `rgost check`.
    #[serde(default)]
    pub lint: LintMeta,
    /// Настройки выходного файла.
    #[serde(default)]
    pub output: OutputMeta,
}

/// Настройки выходного файла.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputMeta {
    /// Уровень соответствия PDF/A для архивного хранения.
    pub pdf_a: Option<PdfA>,
}

/// Уровень соответствия PDF/A (ISO 19005).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PdfA {
    /// PDF/A-2b: визуальное воспроизведение.
    #[serde(rename = "2b")]
    A2b,
    /// PDF/A-2u: плюс извлекаемый текст в Юникоде.
    #[serde(rename = "2u")]
    A2u,
    /// PDF/A-3b: как 2b, но с вложенными файлами.
    #[serde(rename = "3b")]
    A3b,
}

impl PdfA {
    /// Все поддерживаемые уровни.
    pub const ALL: [PdfA; 3] = [Self::A2b, Self::A2u, Self::A3b];

    /// Короткое имя: `2b`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::A2b => "2b",
            Self::A2u => "2u",
            Self::A3b => "3b",
        }
    }

    /// Разбирает `2b`, `a-2b`, `PDF/A-2b`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_lowercase();
        let s = s.trim_start_matches("pdf/").trim_start_matches("a-");
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }
}

/// Настройки проверки.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LintMeta {
    /// Коды диагностик, отключённых во всём документе (FR-9).
    #[serde(default)]
    pub allow: Vec<String>,
}

/// Сведения о документе.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentMeta {
    /// Обозначение по ГОСТ 2.201: `АБВГ.123456.001 ТЗ`.
    pub designation: Option<String>,
    /// Наименование изделия.
    pub title: Option<String>,
    /// Наименование документа: «Техническое задание».
    pub subtitle: Option<String>,
    /// Организация-разработчик.
    pub organization: Option<String>,
    /// Литера.
    pub litera: Option<String>,
    /// Версия документа (графа 35 основной надписи).
    pub version: Option<String>,
}

/// Переопределения оформления.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutMeta {
    /// Нумерация таблиц, рисунков и формул.
    pub numbering: Option<Numbering>,
    /// Рамка и основная надпись.
    pub frame: Option<bool>,
    /// Титульный лист.
    pub title_page: Option<bool>,
}
