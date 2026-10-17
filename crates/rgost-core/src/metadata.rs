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
