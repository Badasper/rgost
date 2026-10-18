//! Импорт `.docx` в исходник rgost — PRD, 6.7, FR-31–34.
//!
//! Переносится структура и содержание, а не оформление: его задаёт rgost.
//! [`package`] читает WordprocessingML в модель, [`markdown`] угадывает по ней
//! заголовки, подписи, ссылки и метаданные. Что не перенеслось — в отчёте.

mod dom;
mod markdown;
mod omml;
mod package;

use rgost_core::diag::{Diagnostic, Span};

pub use package::PackageError as ImportError;

/// Результат импорта.
pub struct Imported {
    /// Текст `document.md`.
    pub markdown: String,
    /// Рисунки: путь относительно документа (`img/image1.png`) → байты.
    pub images: Vec<(String, Vec<u8>)>,
    /// Что не перенеслось или перенеслось с догадками (FR-34). Место в
    /// исходном `.docx` — в начале сообщения: «абзац 12: …».
    pub diagnostics: Vec<Diagnostic>,
}

/// Замечания импорта: место в `.docx` и сообщение.
#[derive(Default)]
pub(crate) struct Notes(Vec<(String, String)>);

impl Notes {
    fn warn(&mut self, place: String, message: impl Into<String>) {
        self.0.push((place, message.into()));
    }

    /// Одинаковые сообщения склеиваются: «абзацы 3, 7, 12: …».
    fn into_diagnostics(self) -> Vec<Diagnostic> {
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        for (place, message) in self.0 {
            match groups.iter_mut().find(|(m, _)| *m == message) {
                Some((_, places)) => {
                    if !places.contains(&place) {
                        places.push(place);
                    }
                }
                None => groups.push((message, vec![place])),
            }
        }
        groups
            .into_iter()
            .map(|(message, places)| {
                let shown: Vec<&str> = places.iter().take(6).map(String::as_str).collect();
                let more = places.len().saturating_sub(shown.len());
                let more = if more > 0 {
                    format!(" и ещё {more}")
                } else {
                    String::new()
                };
                Diagnostic::warning(
                    "docx::import",
                    format!("{}{more}: {message}", shown.join(", ")),
                    Span::default(),
                )
            })
            .collect()
    }
}

/// Переводит `.docx` в исходник rgost.
pub fn import(bytes: &[u8]) -> Result<Imported, ImportError> {
    let mut notes = Notes::default();
    let pkg = package::read(bytes, &mut notes)?;
    let converted = markdown::convert(&pkg, &mut notes);
    Ok(Imported {
        markdown: converted.markdown,
        images: converted.images,
        diagnostics: notes.into_diagnostics(),
    })
}
