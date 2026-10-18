//! Вставка картинки из буфера обмена в документ (редакторы `edit` и `desktop`).

use std::path::{Path, PathBuf};

use crate::{Error, Result};

/// Каталог для вставленных картинок — рядом с документом.
pub const IMAGE_DIR: &str = "img";

/// Подпись-заготовка: её нужно заменить настоящим наименованием рисунка.
pub const PLACEHOLDER_CAPTION: &str = "Описание рисунка";

/// Сохранённая картинка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastedImage {
    /// Файл на диске.
    pub path: PathBuf,
    /// Путь относительно документа — для Markdown.
    pub relative: String,
    /// Абзац для вставки: `![Описание рисунка](img/…)`.
    pub markdown: String,
}

/// Расширение файла по типу MIME; `None` — формат, который вёрстка не берёт.
pub fn image_extension(mime: &str) -> Option<&'static str> {
    match mime.split(';').next().unwrap_or("").trim() {
        "image/png" => Some("png"),
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/svg+xml" => Some("svg"),
        _ => None,
    }
}

/// Сохраняет картинку в `img/pasted-<дата>-<время>.<ext>` рядом с документом.
/// Существующие файлы не перезаписываются: к имени добавляется номер.
pub fn save_pasted_image(doc: &Path, bytes: &[u8], ext: &str) -> Result<PastedImage> {
    let base = doc
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dir = base.join(IMAGE_DIR);
    std::fs::create_dir_all(&dir).map_err(|source| Error::Write {
        path: dir.clone(),
        source,
    })?;
    let (y, mo, d, h, mi, s) = rgost_core::date::now();
    let stem = format!("pasted-{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}");
    let (name, path) = (1..)
        .map(|n| {
            let name = if n == 1 {
                format!("{stem}.{ext}")
            } else {
                format!("{stem}-{n}.{ext}")
            };
            let path = dir.join(&name);
            (name, path)
        })
        .find(|(_, path)| !path.exists())
        .expect("свободное имя находится");
    std::fs::write(&path, bytes).map_err(|source| Error::Write {
        path: path.clone(),
        source,
    })?;
    let relative = format!("{IMAGE_DIR}/{name}");
    Ok(PastedImage {
        markdown: format!("![{PLACEHOLDER_CAPTION}]({relative})"),
        path,
        relative,
    })
}

/// Вставляет блок отдельным абзацем в позицию `at` (в символах): добавляет
/// пустые строки вокруг, если их нет. Возвращает новый текст и позицию курсора
/// сразу за вставленным блоком.
pub fn insert_block(text: &str, at: usize, block: &str) -> (String, usize) {
    let byte = text
        .char_indices()
        .nth(at)
        .map(|(i, _)| i)
        .unwrap_or(text.len());
    let (before, after) = text.split_at(byte);
    // Блок начинается с новой строки, отделённой пустой строкой от текста выше.
    let lead = if before.is_empty() || before.ends_with("\n\n") {
        ""
    } else if before.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let trail = if after.is_empty() || after.starts_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let inserted = format!("{lead}{block}{trail}");
    let cursor = before.chars().count() + lead.chars().count() + block.chars().count();
    (format!("{before}{inserted}{after}"), cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_without_overwriting() {
        let dir = std::env::temp_dir().join(format!("rgost-paste-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc = dir.join("document.md");
        let a = save_pasted_image(&doc, b"png-1", "png").unwrap();
        let b = save_pasted_image(&doc, b"png-2", "png").unwrap();
        assert_ne!(
            a.path, b.path,
            "вторая вставка в ту же секунду не затирает первую"
        );
        assert!(a.relative.starts_with("img/pasted-") && a.relative.ends_with(".png"));
        assert_eq!(std::fs::read(&b.path).unwrap(), b"png-2");
        assert_eq!(a.markdown, format!("![Описание рисунка]({})", a.relative));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inserts_as_separate_paragraph() {
        let block = "![x](img/a.png)";
        // в середине строки
        let (text, cur) = insert_block("Абзац текста.", 6, block);
        assert_eq!(text, "Абзац \n\n![x](img/a.png)\n\nтекста.");
        assert_eq!(text.chars().nth(cur), Some('\n'));
        // на пустой строке между абзацами
        let (text, _) = insert_block("Первый.\n\nВторой.", 9, block);
        assert_eq!(text, "Первый.\n\n![x](img/a.png)\n\nВторой.");
        // в конце документа
        let (text, _) = insert_block("Текст.\n", 7, block);
        assert_eq!(text, "Текст.\n\n![x](img/a.png)\n");
    }

    #[test]
    fn mime_types() {
        assert_eq!(image_extension("image/png"), Some("png"));
        assert_eq!(image_extension("image/jpeg"), Some("jpg"));
        assert_eq!(image_extension("image/webp"), None);
    }
}
