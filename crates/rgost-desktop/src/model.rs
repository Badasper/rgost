//! Состояние документа без интерфейса: текст, сохранённость, внешние правки.
//! Отделено от egui, чтобы проверяться обычными тестами.

use std::path::{Path, PathBuf};

/// Открытый документ.
#[derive(Debug, Default)]
pub struct Doc {
    /// Файл; `None` — ещё ничего не открыто.
    pub path: Option<PathBuf>,
    /// Текст в редакторе.
    pub text: String,
    /// Текст, совпадающий с файлом на диске.
    pub saved: String,
}

/// Что сделать с изменением файла на диске.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiskChange {
    /// Совпадает с редактором (например, наша же запись).
    Same,
    /// Правок в редакторе не было — текст заменён версией с диска.
    Replaced,
    /// В редакторе есть несохранённые правки — нужен выбор пользователя.
    Conflict(String),
}

impl Doc {
    /// Открывает файл.
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Ok(Self {
            path: Some(path.to_owned()),
            saved: text.clone(),
            text,
        })
    }

    /// Есть ли несохранённые правки.
    pub fn is_dirty(&self) -> bool {
        self.text != self.saved
    }

    /// Заголовок окна: имя файла и признак правок.
    pub fn title(&self) -> String {
        let name = self
            .path
            .as_deref()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "без файла".to_owned());
        let mark = if self.is_dirty() { " •" } else { "" };
        format!("{name}{mark} — rgost")
    }

    /// Записывает текст в файл.
    pub fn save(&mut self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Err(std::io::Error::other("файл не выбран"));
        };
        std::fs::write(path, &self.text)?;
        self.saved = self.text.clone();
        Ok(())
    }

    /// Реакция на изменение файла на диске (как у `rgost edit`, FR-29).
    pub fn disk_changed(&mut self, disk: String) -> DiskChange {
        if disk == self.text {
            self.saved = disk;
            DiskChange::Same
        } else if self.is_dirty() {
            DiskChange::Conflict(disk)
        } else {
            self.saved = disk.clone();
            self.text = disk;
            DiskChange::Replaced
        }
    }

    /// Принимает версию с диска после конфликта.
    pub fn take_disk(&mut self, disk: String) {
        self.saved = disk.clone();
        self.text = disk;
    }
}

/// Диапазон символов (не байтов) строки `line` (с 1) — для курсора редактора.
pub fn line_char_range(text: &str, line: usize) -> (usize, usize) {
    let mut start = 0;
    for (i, l) in text.split('\n').enumerate() {
        let len = l.chars().count();
        if i + 1 == line {
            return (start, start + len);
        }
        start += len + 1;
    }
    let end = text.chars().count();
    (end, end)
}

/// Байт текста, на который указывает позиция курсора в символах.
pub fn char_to_byte(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(byte, _)| byte)
}

/// Символ текста для байта `byte`; байт внутри символа или за концом текста
/// (текст правили после вёрстки) сдвигается назад до границы.
pub fn byte_to_char(text: &str, byte: usize) -> usize {
    let mut byte = byte.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    text[..byte].chars().count()
}

/// Исходник блока в символах: от его начала до начала следующего блока, без
/// хвостовых пробелов и пустых строк.
pub fn block_chars(
    text: &str,
    anchors: &[rgost::Anchor],
    anchor: &rgost::Anchor,
) -> (usize, usize) {
    let end = anchors
        .iter()
        .map(|a| a.offset)
        .filter(|&o| o > anchor.offset)
        .min()
        .unwrap_or(text.len())
        .min(text.len());
    let start = byte_to_char(text, anchor.offset);
    let end_char = byte_to_char(text, end);
    let block: String = text
        .chars()
        .skip(start)
        .take(end_char.saturating_sub(start))
        .collect();
    let trimmed = block.trim_end().chars().count();
    (start, start + trimmed)
}

/// Прямоугольник блока на картинке страницы: `scale` — пикселей окна на
/// пункт, `origin` — левый верхний угол картинки. Возвращает
/// `(x0, y0, x1, y1)` в координатах окна.
pub fn anchor_rect(anchor: &rgost::Anchor, origin: (f32, f32), scale: f32) -> (f32, f32, f32, f32) {
    // Поля чуть шире набора, чтобы подсветка не резала первую букву.
    let pad = 4.0;
    (
        origin.0 + (anchor.left - pad) * scale,
        origin.1 + anchor.top * scale,
        origin.0 + (anchor.right + pad) * scale,
        origin.1 + anchor.bottom * scale,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> Doc {
        Doc {
            path: Some("doc.md".into()),
            text: text.into(),
            saved: text.into(),
        }
    }

    #[test]
    fn dirty_and_title() {
        let mut d = doc("а");
        assert_eq!(d.title(), "doc.md — rgost");
        d.text.push('б');
        assert!(d.is_dirty());
        assert_eq!(d.title(), "doc.md • — rgost");
    }

    #[test]
    fn disk_changes() {
        let mut d = doc("а");
        assert_eq!(d.disk_changed("а".into()), DiskChange::Same);
        assert_eq!(d.disk_changed("с диска".into()), DiskChange::Replaced);
        assert_eq!(d.text, "с диска");
        d.text = "мои правки".into();
        assert_eq!(
            d.disk_changed("ещё с диска".into()),
            DiskChange::Conflict("ещё с диска".into())
        );
        assert_eq!(d.text, "мои правки", "правки не теряются");
        d.take_disk("ещё с диска".into());
        assert!(!d.is_dirty());
    }

    #[test]
    fn line_ranges_count_chars() {
        let text = "первая\nвторая строка\nтретья";
        assert_eq!(line_char_range(text, 1), (0, 6));
        assert_eq!(line_char_range(text, 2), (7, 20));
        assert_eq!(line_char_range(text, 9), (27, 27));
    }

    #[test]
    fn cursor_chars_become_bytes() {
        let text = "аб\ncd";
        assert_eq!(char_to_byte(text, 0), 0);
        assert_eq!(char_to_byte(text, 1), 2, "кириллица — два байта");
        assert_eq!(char_to_byte(text, 3), 5);
        assert_eq!(char_to_byte(text, 99), text.len());
    }

    #[test]
    fn bytes_become_chars_and_blocks_trim() {
        let text = "# Раздел\n\nТекст абзаца.\n\n";
        assert_eq!(byte_to_char(text, 2), 2);
        assert_eq!(byte_to_char(text, 3), 2, "середина «Р» — к её началу");
        assert_eq!(byte_to_char(text, 4), 3);
        assert_eq!(byte_to_char(text, 999), text.chars().count());
        let a = |offset| rgost::Anchor {
            offset,
            page: 1,
            top: 0.0,
            bottom: 1.0,
            left: 0.0,
            right: 1.0,
        };
        let para = text.find("Текст").unwrap();
        let anchors = [a(0), a(para)];
        assert_eq!(
            block_chars(text, &anchors, &anchors[0]),
            (0, 8),
            "заголовок без пустой строки"
        );
        let (s, e) = block_chars(text, &anchors, &anchors[1]);
        assert_eq!(
            text.chars().skip(s).take(e - s).collect::<String>(),
            "Текст абзаца."
        );
    }

    #[test]
    fn anchor_scales_to_window() {
        let a = rgost::Anchor {
            offset: 0,
            page: 1,
            top: 100.0,
            bottom: 150.0,
            left: 70.0,
            right: 560.0,
        };
        let (x0, y0, x1, y1) = anchor_rect(&a, (10.0, 20.0), 0.5);
        assert_eq!((x0, y0, x1, y1), (43.0, 70.0, 292.0, 95.0));
    }

    #[test]
    fn save_writes_file() {
        let path = std::env::temp_dir().join(format!("rgost-desktop-{}.md", std::process::id()));
        std::fs::write(&path, "было").unwrap();
        let mut d = Doc::open(&path).unwrap();
        d.text = "стало".into();
        d.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "стало");
        assert!(!d.is_dirty());
        let _ = std::fs::remove_file(&path);
    }
}
