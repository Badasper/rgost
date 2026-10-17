//! `rgost init`: каркас нового документа с метаданными и типовыми разделами.

use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// Вид документа (код по ГОСТ 2.102).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    /// Техническое задание.
    Tz,
    /// Технические условия.
    Tu,
    /// Пояснительная записка.
    Pz,
    /// Руководство по эксплуатации.
    Re,
    /// Программа и методика испытаний.
    Pm,
}

impl DocKind {
    /// Все виды.
    pub const ALL: [DocKind; 5] = [Self::Tz, Self::Tu, Self::Pz, Self::Re, Self::Pm];

    /// Код документа: `ТЗ`, `ТУ` …
    pub fn code(self) -> &'static str {
        match self {
            Self::Tz => "ТЗ",
            Self::Tu => "ТУ",
            Self::Pz => "ПЗ",
            Self::Re => "РЭ",
            Self::Pm => "ПМ",
        }
    }

    /// Наименование документа для титульного листа.
    pub fn title(self) -> &'static str {
        match self {
            Self::Tz => "Техническое задание",
            Self::Tu => "Технические условия",
            Self::Pz => "Пояснительная записка",
            Self::Re => "Руководство по эксплуатации",
            Self::Pm => "Программа и методика испытаний",
        }
    }

    /// Разбирает код (`ТЗ`) или его латинский вариант (`tz`).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_lowercase();
        Self::ALL
            .into_iter()
            .find(|k| k.code().to_lowercase() == s || k.latin() == s)
    }

    fn latin(self) -> &'static str {
        match self {
            Self::Tz => "tz",
            Self::Tu => "tu",
            Self::Pz => "pz",
            Self::Re => "re",
            Self::Pm => "pm",
        }
    }

    /// Типовые разделы. Это ориентир: состав конкретного документа задают
    /// стандарты на его вид (ГОСТ 15.016, 2.114, 2.610 и др.) — сверьте.
    fn sections(self) -> &'static [&'static str] {
        match self {
            Self::Tz => &[
                "Наименование и область применения",
                "Основание для разработки",
                "Цель и назначение разработки",
                "Технические требования",
                "Требования к документации",
                "Порядок выполнения и приёмки этапов работ",
            ],
            Self::Tu => &[
                "Технические требования",
                "Требования безопасности",
                "Требования охраны окружающей среды",
                "Правила приёмки",
                "Методы контроля",
                "Транспортирование и хранение",
                "Указания по эксплуатации",
                "Гарантии изготовителя",
            ],
            Self::Pz => &[
                "Назначение и область применения",
                "Техническая характеристика",
                "Описание и обоснование выбранной конструкции",
                "Расчёты, подтверждающие работоспособность и надёжность",
                "Ожидаемые технико-экономические показатели",
            ],
            Self::Re => &[
                "Описание и работа",
                "Использование по назначению",
                "Техническое обслуживание",
                "Хранение",
                "Транспортирование",
                "Утилизация",
            ],
            Self::Pm => &[
                "Объект испытаний",
                "Цель испытаний",
                "Общие положения",
                "Объём испытаний",
                "Условия и порядок проведения испытаний",
                "Материально-техническое обеспечение испытаний",
                "Отчётность",
            ],
        }
    }
}

/// Имя файла, который создаёт `init`.
pub const DOCUMENT_FILE: &str = "document.md";

/// Текст каркаса документа.
pub fn skeleton(kind: DocKind) -> String {
    let mut out = format!(
        r#"+++
[document]
designation = "АБВГ.000000.000 {code}"
title = "Наименование изделия"
subtitle = "{title}"
organization = "Наименование организации"
litera = ""

[signatures]
developer = "Фамилия И. О."
checker = "Фамилия И. О."
norm_control = "Фамилия И. О."
approver = "Фамилия И. О."
+++

# Содержание {{.unnumbered}}
"#,
        code = kind.code(),
        title = kind.title(),
    );
    for section in kind.sections() {
        out.push_str(&format!("\n# {section}\n\nТекст раздела.\n"));
    }
    out.push_str("\n# Лист регистрации изменений {.unnumbered}\n");
    out
}

/// Создаёт `dir/document.md`; существующий файл не перезаписывает.
pub fn init(dir: &Path, kind: DocKind) -> Result<PathBuf> {
    let path = dir.join(DOCUMENT_FILE);
    if path.exists() {
        return Err(Error::Exists(path));
    }
    std::fs::create_dir_all(dir).map_err(|source| Error::Write {
        path: dir.to_owned(),
        source,
    })?;
    std::fs::write(&path, skeleton(kind)).map_err(|source| Error::Write {
        path: path.clone(),
        source,
    })?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codes_and_latin() {
        assert_eq!(DocKind::parse("ТЗ"), Some(DocKind::Tz));
        assert_eq!(DocKind::parse("рэ"), Some(DocKind::Re));
        assert_eq!(DocKind::parse("pm"), Some(DocKind::Pm));
        assert_eq!(DocKind::parse("XX"), None);
    }

    #[test]
    fn every_skeleton_passes_check_and_builds() {
        let dir = std::env::temp_dir().join(format!("rgost-init-{}", std::process::id()));
        for kind in DocKind::ALL {
            let sub = dir.join(kind.latin());
            let path = init(&sub, kind).unwrap();
            let report = crate::check(&path).unwrap();
            assert_eq!(report.errors(), 0, "{kind:?}:\n{}", report.to_text());
            assert_eq!(report.warnings(), 0, "{kind:?}:\n{}", report.to_text());
            // повторный init не перезаписывает файл
            assert!(matches!(init(&sub, kind), Err(Error::Exists(_))));
        }
        let built = crate::build(
            &dir.join("tz").join(DOCUMENT_FILE),
            None,
            Default::default(),
        )
        .unwrap();
        assert!(
            built.pages >= 4,
            "титульный, содержание, разделы, лист регистрации"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
