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

/// Подчёркнутое место исходника: байты и номер замечания в отчёте.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    /// Байты текста.
    pub range: std::ops::Range<usize>,
    /// Ошибка (иначе предупреждение).
    pub error: bool,
    /// Номер замечания в `CheckReport::diagnostics`.
    pub diagnostic: usize,
}

/// Места замечаний для подчёркивания. Замечания ко всему документу (без
/// места) пропускаются; длинные — обрезаются до конца первой строки, пустые —
/// расширяются до символа. Отчёт мог прийти для чуть другой ревизии, поэтому
/// всё подгоняется к границам символов текущего текста.
pub fn marks(text: &str, diagnostics: &[rgost::Diagnostic]) -> Vec<Mark> {
    let floor = |mut b: usize| {
        b = b.min(text.len());
        while !text.is_char_boundary(b) {
            b -= 1;
        }
        b
    };
    diagnostics
        .iter()
        .enumerate()
        .filter(|(_, d)| d.span.end > 0)
        .filter_map(|(i, d)| {
            let start = floor(d.span.start);
            let line_end = text[start..].find('\n').map_or(text.len(), |n| start + n);
            let mut end = floor(d.span.end).min(line_end);
            if end <= start {
                end = text[start..]
                    .chars()
                    .next()
                    .map_or(start, |c| start + c.len_utf8());
                end = end.min(line_end);
            }
            (end > start).then(|| Mark {
                range: start..end,
                error: d.severity == rgost::Severity::Error,
                diagnostic: i,
            })
        })
        .collect()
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

/// Блоки, которые задевает выделение исходника `[start, end)` (байты): блок,
/// где выделение начинается, и все, что начинаются внутри него. Пустое
/// выделение (курсор) — один блок курсора. Порядок — как в документе.
pub fn anchors_in(anchors: &[rgost::Anchor], start: usize, end: usize) -> Vec<rgost::Anchor> {
    let Some(first) = rgost::anchor_at(anchors, start).map(|a| a.offset) else {
        return Vec::new();
    };
    let mut picked: Vec<rgost::Anchor> = anchors
        .iter()
        .filter(|a| a.offset == first || (a.offset > first && a.offset < end))
        .copied()
        .collect();
    picked.sort_by_key(|a| (a.offset, a.page));
    picked
}

/// Блоки от `a` до `b` включительно (в любом порядке) — щелчок с Shift или
/// протяжка по страницам.
pub fn anchors_between(
    anchors: &[rgost::Anchor],
    a: &rgost::Anchor,
    b: &rgost::Anchor,
) -> Vec<rgost::Anchor> {
    let (lo, hi) = (a.offset.min(b.offset), a.offset.max(b.offset));
    anchors_in(anchors, lo, hi + 1)
}

/// Исходник нескольких блоков в символах: от начала первого до конца последнего.
pub fn blocks_chars(
    text: &str,
    anchors: &[rgost::Anchor],
    picked: &[rgost::Anchor],
) -> Option<(usize, usize)> {
    let first = picked.iter().min_by_key(|a| a.offset)?;
    let last = picked.iter().max_by_key(|a| a.offset)?;
    Some((
        block_chars(text, anchors, first).0,
        block_chars(text, anchors, last).1,
    ))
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
    fn marks_stay_on_one_line_and_inside_text() {
        use rgost::{Diagnostic, Span};
        let text = "Строка один\nстрока два";
        let diags = [
            Diagnostic::warning("a", "к документу", Span::default()),
            Diagnostic::error("b", "абзац", Span::new(0, text.len())),
            Diagnostic::warning("c", "точка", Span::new(3, 3)),
            Diagnostic::warning("d", "за концом", Span::new(500, 600)),
        ];
        let m = marks(text, &diags);
        assert_eq!(m.len(), 2, "{m:?}");
        assert_eq!(&text[m[0].range.clone()], "Строка один");
        assert!(m[0].error);
        assert_eq!(
            &text[m[1].range.clone()],
            "т",
            "середина «т» — к её началу, один символ"
        );
    }

    fn at(offset: usize, page: usize, top: f32) -> rgost::Anchor {
        rgost::Anchor {
            offset,
            page,
            top,
            bottom: top + 20.0,
            left: 70.0,
            right: 560.0,
        }
    }

    /// Выделение через несколько блоков подсвечивает каждый из них, курсор —
    /// один; обратно — от начала первого блока до конца последнего.
    #[test]
    fn selection_spans_several_blocks() {
        let text = "# Р\n\nПервый.\n\nВторой.\n\nТретий.\n";
        let anchors = [
            at(0, 1, 50.0),
            at(6, 1, 80.0),
            at(21, 1, 110.0),
            at(36, 2, 60.0),
        ];
        let offsets = |v: Vec<rgost::Anchor>| v.iter().map(|a| a.offset).collect::<Vec<_>>();
        assert_eq!(offsets(anchors_in(&anchors, 10, 10)), [6]);
        assert_eq!(offsets(anchors_in(&anchors, 10, 25)), [6, 21]);
        // Выделение кончается ровно на начале блока — его не задевает.
        assert_eq!(offsets(anchors_in(&anchors, 0, 21)), [0, 6]);
        assert_eq!(
            offsets(anchors_between(&anchors, &anchors[3], &anchors[1])),
            [6, 21, 36]
        );
        let picked = anchors_between(&anchors, &anchors[1], &anchors[2]);
        let (s, e) = blocks_chars(text, &anchors, &picked).unwrap();
        assert_eq!(
            text.chars().skip(s).take(e - s).collect::<String>(),
            "Первый.\n\nВторой."
        );
        assert!(blocks_chars(text, &anchors, &[]).is_none());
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
