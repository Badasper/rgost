//! Модель `.docx` → исходник rgost (FR-31–33).
//!
//! Word хранит оформление, rgost — структуру. Поэтому здесь эвристики:
//! ручные номера убираются («1.2 Состав» → `## Состав`), подписи «Таблица 3 —
//! …» становятся `Table:` с меткой, «в таблице 3» — ссылкой `@tbl:3`.
//! Перевод в два прохода: сначала блоки, потом ссылки — номер таблицы, на
//! которую ссылаются, известен только когда прочитан весь документ.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use super::Notes;
use super::package::{Cell, Item, Package, Para, Run, Table};

/// Результат перевода.
pub struct Converted {
    /// Текст `document.md`.
    pub markdown: String,
    /// Рисунки: путь относительно документа (`img/image1.png`) → байты.
    pub images: Vec<(String, Vec<u8>)>,
}

/// Блок будущего исходника; тексты — уже Markdown.
#[derive(Debug, Clone)]
enum Block {
    Heading {
        level: u8,
        title: String,
        number: Option<String>,
    },
    Unnumbered(String),
    Toc,
    ChangeLog,
    Appendix {
        letter: String,
        status: Option<String>,
        title: String,
    },
    Para(String),
    Item {
        level: u8,
        ordered: bool,
        text: String,
    },
    Table {
        number: Option<String>,
        caption: Option<String>,
        rows: Vec<Vec<String>>,
    },
    Figure {
        number: Option<String>,
        caption: String,
        src: String,
        /// Ширина в Word, мм; `None` — как у rgost по умолчанию.
        width_mm: Option<u32>,
    },
    Formula {
        number: Option<String>,
        tex: String,
    },
    Note(Vec<String>),
    Where(Vec<String>),
    Code(Vec<String>),
    FootnoteDef(usize, String),
    /// Начало альбомного раздела Word — `::: landscape`.
    LandscapeStart,
    /// Конец альбомного раздела.
    LandscapeEnd,
}

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($pattern).expect("образец проверен тестами"));
    };
}

/// Номер объекта: `3`, `1.2`, `А.1`.
const NUM: &str = r"(?:[А-ЯЁA-Z]\.)?\d+(?:\.\d+)*";

re!(
    HEADING_NUMBER,
    r"^((?:[А-ЯЁA-Z]\.)?\d+(?:\.\d+)*)\.?\s+(\S.*)$"
);
re!(
    TABLE_CAPTION,
    &format!(r"(?i)^таблица\s+({NUM})\.?\s*(?:[—–-]\s*(.*))?$")
);
re!(
    TABLE_CONTINUED,
    &format!(r"(?i)^(?:продолжение|окончание)\s+таблицы\s+({NUM})")
);
re!(
    FIGURE_CAPTION,
    &format!(r"(?i)^рисунок\s+({NUM})\.?\s*(?:[—–-]\s*(.*))?$")
);
re!(FORMULA_NUMBER, &format!(r"^\(({NUM})\)$"));
re!(
    APPENDIX,
    r"^(?:Приложение|ПРИЛОЖЕНИЕ)\s+([А-ЯЁA-Z])(?:\s+(.*))?$"
);
re!(
    APPENDIX_STATUS,
    r"(?i)^\(?\s*(обязательное|рекомендуемое|справочное)\s*\)?\s*(.*)$"
);
re!(
    NOTE_ONE,
    r"^П\s?р\s?и\s?м\s?е\s?ч\s?а\s?н\s?и\s?е\s*[—–-]\s*(.*)$"
);
re!(NOTE_MANY, r"^П\s?р\s?и\s?м\s?е\s?ч\s?а\s?н\s?и\s?я\s*$");
re!(NOTE_ITEM, r"^\d+\s+(.*)$");
re!(WHERE_START, r"(?i)^где(?:\s|:|$)");
re!(WHERE_ITEM, r"^\S.{0,30}?\s+[—–-]\s+\S");
re!(BULLET, r"^[-–—•·▪]\s+(.*)$");
re!(ORDERED, r"^(?:[а-яё]|\d{1,2})\)\s+(.*)$");
re!(
    DESIGNATION,
    r"[А-ЯЁA-Z]{2,6}\.\d{6}\.\d{3}(?:-\d{1,3})?(?:\s+[А-ЯЁA-Z]{1,3}\d?)?"
);
re!(
    NAME_INITIALS_FIRST,
    r"([А-ЯЁ])\.\s?([А-ЯЁ])\.\s?([А-ЯЁ][а-яё]+(?:-[А-ЯЁ][а-яё]+)?)"
);
re!(
    NAME_SURNAME_FIRST,
    r"([А-ЯЁ][а-яё]+(?:-[А-ЯЁ][а-яё]+)?)\s+([А-ЯЁ])\.\s?([А-ЯЁ])\."
);
re!(
    REF_TABLE,
    &format!(r"(?i)\b(таблиц[аеуыи]|табл\.)(\s+)({NUM})")
);
re!(
    REF_FIGURE,
    &format!(r"(?i)\b(рисун(?:ок|ка|ке|ку|ком|ки|ках|ков)|рис\.)(\s+)({NUM})")
);
re!(
    REF_FORMULA,
    &format!(r"(?i)\b(формул[аеуыой]{{0,2}})(\s+)\(({NUM})\)")
);
re!(
    REF_APPENDIX,
    r"(?i)\b(приложени[еяию]|прил\.)(\s+)([А-ЯЁA-Z])\b"
);
re!(
    REF_SECTION,
    r"(?i)\b(раздел[еау]?|подраздел[еау]?|пункт[еау]?|п\.|см\.(?:\s+также)?)(\s+)(\d+(?:\.\d+)*)"
);

/// Заголовки без номера (п. 6.5 ГОСТ Р 2.105, раздел 6 ГОСТ 7.32).
const UNNUMBERED: [&str; 12] = [
    "реферат",
    "abstract",
    "введение",
    "заключение",
    "список использованных источников",
    "список литературы",
    "библиография",
    "перечень сокращений и обозначений",
    "перечень сокращений",
    "термины и определения",
    "определения, обозначения и сокращения",
    "список исполнителей",
];

/// Переводит пакет в Markdown.
pub fn convert(pkg: &Package, notes: &mut Notes) -> Converted {
    let start = content_start(&pkg.body);
    // Титульный лист часто свёрстан таблицей: подписи ищем и в ячейках.
    let front: Vec<&Para> = pkg.body[..start]
        .iter()
        .flat_map(|i| match i {
            Item::Para(p) => vec![p],
            Item::Table(t) => t.rows.iter().flatten().flat_map(|c| &c.paras).collect(),
        })
        .collect();
    let meta = metadata(&front, pkg, notes);
    let lost = front_lines(&front)
        .iter()
        .filter(|l| !covered(l, &meta))
        .count();
    if lost > 0 {
        notes.warn(
            format!("абзацы 1–{}", front.iter().map(|p| p.index).max().unwrap_or(0)),
            format!("титульный лист: строк вне метаданных +++ — {lost}, они не перенесены (титульный лист rgost строит сам)"),
        );
    }

    let mut c = Converter {
        pkg,
        notes,
        blocks: Vec::new(),
        images: Vec::new(),
        image_names: HashMap::new(),
        footnotes: 0,
        pending_footnotes: Vec::new(),
        skip_table: false,
        toc_done: false,
        orient: Vec::new(),
        in_landscape: false,
    };
    // Ориентация каждого элемента — по разделу Word, в который он входит:
    // свойства раздела стоят в его последнем абзаце (у последнего — в теле).
    let mut orient = vec![pkg.last_landscape; pkg.body.len()];
    let mut from = 0;
    for (i, item) in pkg.body.iter().enumerate() {
        if let Item::Para(p) = item
            && p.section_end
        {
            orient[from..=i].fill(p.landscape);
            from = i + 1;
        }
    }
    c.orient = orient[start..].to_vec();
    c.items(&pkg.body[start..]);
    if c.in_landscape {
        c.push(Block::LandscapeEnd);
    }
    c.flush_footnotes();
    let blocks = std::mem::take(&mut c.blocks);
    let images = std::mem::take(&mut c.images);
    let markdown = render(blocks, &meta, notes);
    Converted { markdown, images }
}

/// Начало содержательной части: первый заголовок. Всё до него — титульный лист,
/// если похоже на него; иначе — обычный текст.
fn content_start(body: &[Item]) -> usize {
    let Some(first) = body.iter().position(|i| match i {
        Item::Para(p) => p.toc || is_heading(p) || unnumbered_name(&p.text()).is_some(),
        Item::Table(_) => false,
    }) else {
        return 0;
    };
    let looks_like_title = body[..first].iter().any(|i| match i {
        Item::Para(p) => {
            let t = p.text().to_uppercase();
            p.section_end
                || t.contains("УТВЕРЖДАЮ")
                || t.contains("СОГЛАСОВАНО")
                || t.contains("К ЗАЩИТЕ")
                || DESIGNATION.is_match(&t)
        }
        Item::Table(_) => false,
    });
    if looks_like_title { first } else { 0 }
}

fn is_heading(p: &Para) -> bool {
    p.outline.is_some_and(|l| l < 9) && !p.text().trim().is_empty() && !p.has_image()
}

/// Имя заголовка без номера в нижнем регистре, если это он.
fn unnumbered_name(text: &str) -> Option<String> {
    let t = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let known = UNNUMBERED.contains(&t.as_str())
        || matches!(
            t.as_str(),
            "содержание" | "оглавление" | "лист регистрации изменений"
        );
    known.then_some(t)
}

struct Converter<'p, 'n> {
    pkg: &'p Package,
    notes: &'n mut Notes,
    blocks: Vec<Block>,
    images: Vec<(String, Vec<u8>)>,
    /// Путь в архиве → имя в `img/`.
    image_names: HashMap<String, String>,
    footnotes: usize,
    pending_footnotes: Vec<(usize, String)>,
    /// Следующая таблица — бланк листа регистрации, её строит rgost.
    skip_table: bool,
    toc_done: bool,
    /// Альбомный ли раздел Word у каждого элемента тела (с начала содержания).
    orient: Vec<bool>,
    /// Сейчас идёт `::: landscape`.
    in_landscape: bool,
}

impl Converter<'_, '_> {
    fn push(&mut self, block: Block) {
        self.blocks.push(block);
        if !matches!(self.blocks.last(), Some(Block::Item { .. })) {
            self.flush_footnotes();
        }
    }

    fn flush_footnotes(&mut self) {
        for (n, text) in std::mem::take(&mut self.pending_footnotes) {
            self.blocks.push(Block::FootnoteDef(n, text));
        }
    }

    fn items(&mut self, items: &[Item]) {
        let mut i = 0;
        while i < items.len() {
            // Граница альбомного раздела Word — граница `::: landscape`.
            let landscape = self.orient.get(i).copied().unwrap_or(false);
            if landscape != self.in_landscape {
                self.in_landscape = landscape;
                self.push(if landscape {
                    Block::LandscapeStart
                } else {
                    Block::LandscapeEnd
                });
            }
            match &items[i] {
                Item::Table(t) => {
                    self.table(t, None);
                    i += 1;
                }
                Item::Para(p) => i += self.para(p, &items[i + 1..]),
            }
        }
    }

    /// Обрабатывает абзац; возвращает, сколько элементов съедено (≥ 1).
    fn para(&mut self, p: &Para, rest: &[Item]) -> usize {
        let text = p.text();
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if p.toc {
            if !self.toc_done {
                self.toc_done = true;
                if !matches!(self.blocks.last(), Some(Block::Toc)) {
                    self.push(Block::Toc);
                }
            }
            return 1;
        }
        // Таблица-продолжение («Окончание таблицы 2.1») — строки к прежней таблице.
        if let Some(m) = TABLE_CONTINUED.captures(&flat) {
            if let Some(Item::Table(t)) = next_table(rest) {
                let skip = 1 + rest
                    .iter()
                    .position(|i| matches!(i, Item::Table(_)))
                    .unwrap_or(0);
                self.continue_table(&m[1], t);
                return 1 + skip;
            }
        }
        if p.has_image() {
            return self.figure(p);
        }
        if flat.is_empty() {
            return 1;
        }
        if let Some(m) = APPENDIX.captures(&flat) {
            let tail = m.get(2).map_or("", |t| t.as_str());
            let standalone =
                centered_or_bold(p) && (tail.is_empty() || APPENDIX_STATUS.is_match(tail));
            if is_heading(p) || p.style == "AppendixHeading" || standalone {
                return self.appendix(p, &m[1], tail, rest);
            }
        }
        if is_heading(p) || self.manual_heading(p, &flat) {
            self.heading(p, &flat);
            return 1;
        }
        if let Some(name) = unnumbered_name(&flat).filter(|_| centered_or_bold(p)) {
            self.unnumbered(&name, &flat);
            return 1;
        }
        if let Some(m) = TABLE_CAPTION.captures(&flat) {
            if let Some(Item::Table(t)) = next_table(rest) {
                let skip = 1 + rest
                    .iter()
                    .position(|i| matches!(i, Item::Table(_)))
                    .unwrap_or(0);
                let caption = m.get(2).map(|c| c.as_str().trim().to_owned());
                self.table(t, Some((m[1].to_owned(), caption)));
                return 1 + skip;
            }
        }
        if let Some(m) = FIGURE_CAPTION.captures(&flat) {
            // Подрисуночный текст стоит между рисунком и подписью (п. 6.9.4).
            let back = usize::from(matches!(self.blocks.last(), Some(Block::Where(_))));
            let at = self.blocks.len().checked_sub(1 + back);
            if let Some(Block::Figure {
                number, caption, ..
            }) = at.and_then(|i| self.blocks.get_mut(i))
                && number.is_none()
            {
                *number = Some(m[1].to_owned());
                if let Some(c) = m.get(2).filter(|c| !c.as_str().trim().is_empty()) {
                    *caption = escape(c.as_str().trim());
                }
                return 1;
            }
            self.notes.warn(
                format!("абзац {}", p.index),
                format!(
                    "подпись «Рисунок {}» без рисунка над ней оставлена текстом",
                    &m[1]
                ),
            );
        }
        if let Some(block) = self.formula(p) {
            self.push(block);
            return 1;
        }
        if let Some(m) = NOTE_ONE.captures(&flat) {
            let first = strip_prefix_md(&self.inline(p), &m[1]);
            self.push(Block::Note(vec![first]));
            return 1;
        }
        if NOTE_MANY.is_match(&flat) {
            let mut texts = Vec::new();
            let mut used = 1;
            for item in rest {
                let Item::Para(n) = item else { break };
                let t = n.text().trim().to_owned();
                let Some(m) = NOTE_ITEM.captures(&t) else {
                    break;
                };
                texts.push(strip_prefix_md(&self.inline(n), &m[1]));
                used += 1;
            }
            if !texts.is_empty() {
                self.push(Block::Note(texts));
                return used;
            }
        }
        let after_object = matches!(
            self.blocks.last(),
            Some(Block::Formula { .. } | Block::Figure { .. })
        );
        if after_object && (WHERE_START.is_match(&flat) || p.style == "NoIndent") {
            let mut texts = vec![self.inline(p)];
            let mut used = 1;
            for item in rest {
                let Item::Para(n) = item else { break };
                let t = n.text().trim().to_owned();
                let ours = n.style == "NoIndent" && p.style == "NoIndent";
                if t.is_empty()
                    || n.style == "Note"
                    || NOTE_ONE.is_match(&t)
                    || NOTE_MANY.is_match(&t)
                    || !(ours || WHERE_ITEM.is_match(&t))
                    || FIGURE_CAPTION.is_match(&t)
                    || TABLE_CAPTION.is_match(&t)
                {
                    break;
                }
                texts.push(self.inline(n));
                used += 1;
            }
            self.push(Block::Where(texts));
            return used;
        }
        // Код: по стилю или абзацы «как код» — после абзаца с двоеточием,
        // вслед за другим кодом или с явного начала (`class`, `def`, `import`).
        let styled = is_code(p);
        let kind = code_line(&text);
        let after_colon = matches!(self.blocks.last(), Some(Block::Para(t)) if t.ends_with(':'));
        let after_code = matches!(self.blocks.last(), Some(Block::Code(_)));
        let starts = styled
            || p.list.is_none()
                && (kind == CodeLine::Strong
                    || kind == CodeLine::Weak && (after_colon || after_code));
        if starts {
            let mut lines = vec![text.clone()];
            let mut used = 1;
            for item in rest {
                match item {
                    Item::Para(n)
                        if if styled {
                            is_code(n)
                        } else {
                            code_line(&n.text()) != CodeLine::No
                        } =>
                    {
                        lines.push(n.text());
                        used += 1;
                    }
                    _ => break,
                }
            }
            if !styled && let Some(Block::Code(prev)) = self.blocks.last_mut() {
                prev.extend(lines);
            } else {
                self.push(Block::Code(lines));
            }
            return used;
        }
        if let Some((level, ordered)) = p.list {
            let text = self.inline(p);
            self.push(Block::Item {
                level,
                ordered,
                text,
            });
            return 1;
        }
        if let Some((ordered, body)) = manual_item(&flat) {
            let level = u8::try_from((p.indent / 709 - 1).clamp(0, 5)).unwrap_or(0);
            let text = strip_prefix_md(&self.inline(p), body);
            self.push(Block::Item {
                level,
                ordered,
                text,
            });
            return 1;
        }
        let text = self.inline(p);
        self.push(Block::Para(text));
        1
    }

    /// Абзац «1.2 Состав» полужирным без стиля заголовка — тоже заголовок.
    fn manual_heading(&self, p: &Para, flat: &str) -> bool {
        p.list.is_none()
            && flat.chars().count() < 150
            && !flat.ends_with('.')
            && HEADING_NUMBER.is_match(flat)
            && p.runs.iter().all(|r| match r {
                Run::Text(f, t) => f.bold || t.trim().is_empty(),
                _ => true,
            })
    }

    fn heading(&mut self, p: &Para, flat: &str) {
        if let Some(name) = unnumbered_name(flat) {
            self.unnumbered(&name, flat);
            return;
        }
        let (number, title) = match HEADING_NUMBER.captures(flat) {
            Some(m) => (Some(m[1].to_owned()), m[2].to_owned()),
            None => (None, flat.to_owned()),
        };
        let level = match &number {
            Some(n) => n.split('.').count(),
            None => usize::from(p.outline.unwrap_or(0)) + 1,
        };
        self.push(Block::Heading {
            level: u8::try_from(level.clamp(1, 4)).unwrap_or(1),
            title: escape(title.trim_end_matches('.')),
            number,
        });
    }

    fn unnumbered(&mut self, name: &str, flat: &str) {
        match name {
            "содержание" | "оглавление" => {
                self.toc_done = false;
                self.push(Block::Toc);
            }
            "лист регистрации изменений" => {
                self.skip_table = true;
                self.push(Block::ChangeLog);
            }
            _ => self.push(Block::Unnumbered(escape(flat))),
        }
    }

    /// «Приложение А», статус и наименование — в одном абзаце (как пишет
    /// `rgost export`) или в двух-трёх соседних.
    fn appendix(&mut self, p: &Para, letter: &str, tail: &str, rest: &[Item]) -> usize {
        let mut used = 1;
        let mut tail = tail.trim().to_owned();
        let mut status = None;
        let next_text = |k: usize| match rest.get(k) {
            Some(Item::Para(n)) if !n.has_image() => {
                Some(n.text().split_whitespace().collect::<Vec<_>>().join(" "))
            }
            _ => None,
        };
        if tail.is_empty()
            && let Some(t) = next_text(0)
            && APPENDIX_STATUS.is_match(&t)
        {
            tail = t;
            used += 1;
        }
        if let Some(m) = APPENDIX_STATUS.captures(&tail) {
            status = Some(m[1].to_lowercase());
            tail = m[2].trim().to_owned();
        }
        if tail.is_empty()
            && let Some(t) = next_text(used - 1)
            && !t.is_empty()
            && !TABLE_CAPTION.is_match(&t)
        {
            tail = t;
            used += 1;
        }
        if tail.is_empty() {
            self.notes.warn(
                format!("абзац {}", p.index),
                format!("у приложения {letter} не найдено наименование"),
            );
            tail = "Наименование приложения".into();
        }
        self.push(Block::Appendix {
            letter: letter.to_uppercase(),
            status,
            title: escape(&tail),
        });
        used
    }

    fn figure(&mut self, p: &Para) -> usize {
        let text = p.text().split_whitespace().collect::<Vec<_>>().join(" ");
        // Подпись бывает в том же абзаце после разрыва строки.
        let caption_here = FIGURE_CAPTION.captures(&text);
        if caption_here.is_none() && !text.is_empty() {
            let without_images = Para {
                runs: p
                    .runs
                    .iter()
                    .filter(|r| !matches!(r, Run::Image { .. }))
                    .cloned()
                    .collect(),
                ..p.clone()
            };
            let inline = self.inline(&without_images);
            self.push(Block::Para(inline));
        }
        for run in &p.runs {
            let Run::Image {
                part,
                descr,
                width_mm,
            } = run
            else {
                continue;
            };
            let src = self.image(part, p.index);
            self.push(Block::Figure {
                number: None,
                caption: escape(descr.trim()),
                src,
                width_mm: width_mm.and_then(figure_width),
            });
        }
        if let Some(m) = caption_here
            && let Some(Block::Figure {
                number, caption, ..
            }) = self.blocks.last_mut()
        {
            *number = Some(m[1].to_owned());
            if let Some(c) = m.get(2) {
                *caption = escape(c.as_str().trim());
            }
        }
        // Иначе подпись — следующий абзац (см. FIGURE_CAPTION в `para`).
        1
    }

    /// Копирует картинку в `img/`; возвращает путь для Markdown.
    fn image(&mut self, part: &str, index: usize) -> String {
        if let Some(name) = self.image_names.get(part) {
            return format!("img/{name}");
        }
        let base = part.rsplit('/').next().unwrap_or(part).to_owned();
        let ext = base.rsplit('.').next().unwrap_or("").to_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "svg") {
            self.notes.warn(
                format!("абзац {index}"),
                format!(
                    "рисунок {base}: формат {} rgost не выводит — сохраните его как PNG или SVG",
                    ext.to_uppercase()
                ),
            );
        }
        match self.pkg.media.get(part) {
            Some(bytes) => self.images.push((format!("img/{base}"), bytes.clone())),
            None => self.notes.warn(
                format!("абзац {index}"),
                format!("файла рисунка {part} нет в архиве"),
            ),
        }
        self.image_names.insert(part.to_owned(), base.clone());
        format!("img/{base}")
    }

    /// Формула: редактор Word (с номером «(N)» справа) или абзац стиля
    /// `Formula` из `rgost export` (LaTeX текстом между табуляциями).
    fn formula(&mut self, p: &Para) -> Option<Block> {
        let maths: Vec<&str> = p
            .runs
            .iter()
            .filter_map(|r| match r {
                Run::Math { latex, .. } => Some(latex.as_str()),
                _ => None,
            })
            .collect();
        let other: String = p
            .runs
            .iter()
            .filter_map(|r| match r {
                Run::Text(_, t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        let other = other.trim();
        if !maths.is_empty() {
            let number = FORMULA_NUMBER.captures(other).map(|m| m[1].to_owned());
            if other.is_empty() || number.is_some() {
                return Some(Block::Formula {
                    number,
                    tex: maths.join(" "),
                });
            }
            return None;
        }
        if p.style != "Formula" {
            return None;
        }
        let text = p.text();
        let mut parts: Vec<&str> = text
            .split('\t')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let number = parts
            .last()
            .and_then(|s| FORMULA_NUMBER.captures(s))
            .map(|m| m[1].to_owned());
        if number.is_some() {
            parts.pop();
        }
        Some(Block::Formula {
            number,
            tex: parts.join(" "),
        })
    }

    fn table(&mut self, t: &Table, caption: Option<(String, Option<String>)>) {
        if std::mem::take(&mut self.skip_table) {
            return;
        }
        let rows = self.rows(t);
        if rows.iter().all(|r| r.iter().all(|c| c.trim().is_empty())) {
            return;
        }
        let (number, caption) = match caption {
            Some((n, c)) => (Some(n), c.filter(|c| !c.is_empty()).map(|c| escape(&c))),
            None => {
                self.notes.warn(
                    format!("таблица Word {}", t.index),
                    "у таблицы нет подписи «Таблица N — Наименование» над ней",
                );
                (None, None)
            }
        };
        self.push(Block::Table {
            number,
            caption,
            rows,
        });
    }

    fn continue_table(&mut self, number: &str, t: &Table) {
        let more = self.rows(t);
        let target = self.blocks.iter_mut().rev().find_map(|b| match b {
            Block::Table {
                number: Some(n),
                rows,
                ..
            } if n == number => Some(rows),
            _ => None,
        });
        match target {
            Some(rows) => {
                // Повтор головки на новом листе в исходнике не нужен.
                let skip = usize::from(rows.first() == more.first());
                rows.extend(more.into_iter().skip(skip));
            }
            None => self.table(t, Some((number.to_owned(), None))),
        }
    }

    /// Строки таблицы текстом Markdown; объединённые ячейки разъединяются.
    fn rows(&mut self, t: &Table) -> Vec<Vec<String>> {
        let mut merged = false;
        let mut rows: Vec<Vec<String>> = Vec::new();
        for row in &t.rows {
            let mut out = Vec::new();
            for cell in row {
                out.push(if cell.merged {
                    merged = true;
                    String::new()
                } else {
                    self.cell(cell)
                });
                for _ in 1..cell.span {
                    merged = true;
                    out.push(String::new());
                }
            }
            rows.push(out);
        }
        if merged {
            self.notes.warn(
                format!("таблица Word {}", t.index),
                "объединённые ячейки разделены: в Markdown-таблице их нет",
            );
        }
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        for row in &mut rows {
            row.resize(width, String::new());
        }
        rows
    }

    fn cell(&mut self, cell: &Cell) -> String {
        let parts: Vec<String> = cell
            .paras
            .iter()
            .filter(|p| !p.text().trim().is_empty() || p.has_image())
            .map(|p| {
                if p.has_image() {
                    self.notes.warn(
                        format!("абзац {}", p.index),
                        "рисунок в ячейке таблицы перенесён ссылкой на файл",
                    );
                }
                self.inline(p)
            })
            .collect();
        parts.join(" ").replace('|', "\\|")
    }

    /// Содержимое абзаца в Markdown.
    fn inline(&mut self, p: &Para) -> String {
        let mut out = String::new();
        for run in &p.runs {
            match run {
                Run::Text(f, t) => {
                    let core = t.trim();
                    if core.is_empty() {
                        out.push_str(&t.replace('\u{a0}', " "));
                        continue;
                    }
                    let lead = &t[..t.len() - t.trim_start().len()];
                    let trail = &t[t.trim_end().len()..];
                    out.push_str(lead);
                    // Курсив с `\`, `_`, `^` без кириллицы — формула из `rgost export`.
                    let math_like = f.italic
                        && core.contains(['\\', '_', '^'])
                        && !core
                            .chars()
                            .any(|c| ('а'..='я').contains(&c.to_lowercase().next().unwrap_or(c)));
                    let mut s = if math_like {
                        format!("${core}$")
                    } else {
                        escape(core)
                    };
                    if !math_like {
                        if f.sup {
                            s = format!("^{}^", s.replace(' ', "\\ "));
                        } else if f.sub {
                            s = format!("~{}~", s.replace(' ', "\\ "));
                        }
                        s = match (f.bold, f.italic) {
                            (true, true) => format!("***{s}***"),
                            (true, false) => format!("**{s}**"),
                            (false, true) => format!("*{s}*"),
                            (false, false) => s,
                        };
                    }
                    out.push_str(&s);
                    out.push_str(trail);
                }
                Run::Tab | Run::Break => out.push(' '),
                Run::Math { latex, .. } => out.push_str(&format!("${latex}$")),
                Run::Footnote(id) => {
                    let text = match self.pkg.footnotes.get(id) {
                        Some(paras) => {
                            let paras = paras.clone();
                            paras
                                .iter()
                                .map(|n| self.inline(n))
                                .filter(|t| !t.trim().is_empty())
                                .collect::<Vec<_>>()
                                .join(" ")
                        }
                        None => String::new(),
                    };
                    self.footnotes += 1;
                    let n = self.footnotes;
                    out.push_str(&format!("[^{n}]"));
                    self.pending_footnotes.push((n, text.trim().to_owned()));
                }
                Run::Image { .. } => {}
            }
        }
        let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
        guard_line_start(&out)
    }
}

/// Ширина рисунка из Word для атрибута `width`: целые миллиметры, не шире
/// поля набора (175 мм с рамкой). Ширину по умолчанию (75 % поля, как пишет
/// `rgost export`) не пишем.
fn figure_width(mm: f64) -> Option<u32> {
    const TEXT_WIDTH: f64 = 175.0;
    const DEFAULT: f64 = TEXT_WIDTH * 0.75;
    if (mm - DEFAULT).abs() < 2.0 {
        return None;
    }
    Some(mm.min(TEXT_WIDTH).round().max(10.0) as u32)
}

fn next_table(rest: &[Item]) -> Option<&Item> {
    rest.iter()
        .find(|i| match i {
            Item::Para(p) => !p.text().trim().is_empty() || p.has_image(),
            Item::Table(_) => true,
        })
        .filter(|i| matches!(i, Item::Table(_)))
}

fn centered_or_bold(p: &Para) -> bool {
    p.runs.iter().all(|r| match r {
        Run::Text(f, t) => f.bold || t.trim().is_empty(),
        _ => true,
    }) || p.style_name.contains("центр")
        || p.style_name.contains("center")
        || p.style_name.contains("title")
}

/// Насколько абзац похож на строку кода.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodeLine {
    No,
    /// Похоже, если рядом тоже код: `x = 1`, `)`, `"name",`.
    Weak,
    /// Явное начало кода: `class`, `def`, `import`, декоратор, shebang.
    Strong,
}

fn code_line(text: &str) -> CodeLine {
    static STRONG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*(?:class \w+.*:|def \w+\(|async def |from [\w.]+ import |import [\w.]+|@\w+|#!|(?:const|let|var|function) \w+)")
            .expect("образец")
    });
    static WEAK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"[=(\[{,]\s*$|^\s*(?:[\]\}\)]|[\w.\[\]"']+\s*[:+-]?=\s*\S|"[^"]*"\s*[,:)\]]|'[^']*'\s*[,:)\]]|\.?[\w.]+\(.*[(,)]?[;,:]?$|(?:pip3?|python3?|npm|npx|docker|sudo|cd|git|apt|curl|ssh|mkdir|cp|mv|ls|cat|export|source|systemctl|nginx|gunicorn) |(?:return|if|for|while|with|try|except|elif|else|await)\b|</?\w+[ >/]|\$ |\{$|[\w-]+:\s*\S*$|\w+\[)"#,
        )
        .expect("образец")
    });
    static QUOTED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""[^"]*"|'[^']*'|#.*$"#).expect("образец"));
    let text = text.trim_end();
    if text.trim().is_empty() {
        return CodeLine::No;
    }
    // Кириллица вне строк и комментариев — это текст, а не код.
    let bare = QUOTED.replace_all(text, "");
    if bare
        .chars()
        .any(|c| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё'))
    {
        return CodeLine::No;
    }
    if STRONG.is_match(text) {
        CodeLine::Strong
    } else if WEAK.is_match(text) {
        CodeLine::Weak
    } else {
        CodeLine::No
    }
}

fn is_code(p: &Para) -> bool {
    p.style == "Code"
        || ["code", "код", "листинг", "html preformatted", "plain text"]
            .iter()
            .any(|k| p.style_name.contains(k))
}

/// Пункт списка, набранный руками: «– текст», «а) текст», «1) текст».
fn manual_item(flat: &str) -> Option<(bool, &str)> {
    if let Some(m) = BULLET.captures(flat) {
        return Some((false, m.get(1)?.as_str()));
    }
    ORDERED
        .captures(flat)
        .and_then(|m| Some((true, m.get(1)?.as_str())))
}

/// Убирает из Markdown абзаца всё до текста `body` (маркер, «Примечание —»).
fn strip_prefix_md(md: &str, body: &str) -> String {
    let probe: String = escape(body).chars().take(12).collect();
    match md.find(&probe) {
        Some(at) if !probe.is_empty() => md[at..].to_owned(),
        _ => escape(body),
    }
}

/// Экранирует знаки, которые Markdown и расширения rgost поняли бы как разметку.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' | '*' | '_' | '`' | '[' | ']' | '$' | '<' | '>' | '^' | '~' | '&' => {
                out.push('\\');
                out.push(c);
            }
            '\u{a0}' => out.push(' '),
            c => out.push(c),
        }
    }
    guard_line_start(&out)
}

/// Начало строки, которое Markdown принял бы за заголовок, список или блок.
fn guard_line_start(s: &str) -> String {
    static LIST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d{1,9})([.)])(\s)").expect("образец"));
    if let Some(m) = LIST.captures(s) {
        return format!("{}\\{}{}{}", &m[1], &m[2], &m[3], &s[m[0].len()..]);
    }
    if s.starts_with(['#', '+', '-', '=', '|', ':', '{']) || s.starts_with("Table:") {
        return format!("\\{s}");
    }
    s.to_owned()
}

/// Метаданные основной надписи и титульного листа (FR-33).
#[derive(Debug, Default)]
struct Meta {
    designation: Option<String>,
    title: Option<String>,
    subtitle: Option<String>,
    organization: Option<String>,
    signatures: BTreeMap<&'static str, String>,
}

/// Строки титульного листа без пустых и линеек для подписи.
fn front_lines(front: &[&Para]) -> Vec<String> {
    front
        .iter()
        .flat_map(|p| {
            p.text()
                .split(['\n', '\t'])
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                .collect::<Vec<_>>()
        })
        .filter(|l| !l.is_empty() && !l.chars().all(|c| matches!(c, '_' | ' ' | '.')))
        .collect()
}

/// Строка титульного листа ушла в метаданные или её rgost напишет сам.
fn covered(line: &str, meta: &Meta) -> bool {
    static STUB: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:утверждаю|согласовано|разработал|«_*»\s*_*\s*\d{4}\s*г\.?|\d{4})$")
            .expect("образец")
    });
    let low = line.to_lowercase();
    let has = |v: &Option<String>| {
        v.as_deref().is_some_and(|v| {
            !v.is_empty() && (low.contains(&v.to_lowercase()) || v.to_lowercase().contains(&low))
        })
    };
    STUB.is_match(line.trim_start_matches('_').trim())
        || has(&meta.designation)
        || has(&meta.title)
        || has(&meta.subtitle)
        || has(&meta.organization)
        || person(line).is_some_and(|p| meta.signatures.values().any(|s| *s == p))
}

fn metadata(front: &[&Para], pkg: &Package, notes: &mut Notes) -> Meta {
    let lines = front_lines(front);
    let mut meta = Meta::default();
    let stamp_cells: Vec<&String> = pkg.stamp_tables.iter().flatten().flatten().collect();

    meta.designation = stamp_cells
        .iter()
        .map(|s| s.as_str())
        .chain(lines.iter().map(String::as_str))
        .find_map(|s| DESIGNATION.find(s).map(|m| m.as_str().to_owned()));

    // Подписи: в основной надписи — «Разраб.» и фамилия в той же строке.
    let roles = [
        ("разраб", "developer"),
        ("пров", "checker"),
        ("т. контр", "tech_control"),
        ("н. контр", "norm_control"),
        ("утв", "approver"),
    ];
    for row in pkg.stamp_tables.iter().flatten() {
        for (i, cell) in row.iter().enumerate() {
            let low = cell.to_lowercase();
            let Some((_, key)) = roles.iter().find(|(r, _)| low.starts_with(r)) else {
                continue;
            };
            if let Some(name) = row[i + 1..].iter().find_map(|c| person(c)) {
                meta.signatures.entry(key).or_insert(name);
            }
        }
    }
    // На титульном листе — роль и фамилия ниже, через несколько строк.
    let title_roles = [
        ("утверждаю", "approver"),
        ("к защите допустить", "approver"),
        ("разработал", "developer"),
        ("выполнил", "developer"),
        ("исполнитель", "developer"),
        ("руководитель", "checker"),
        ("проверил", "checker"),
        ("нормоконтрол", "norm_control"),
        ("н. контр", "norm_control"),
    ];
    // С основной надписью гриф «Утверждаю» на титульном листе — отдельный
    // человек (п. 8.9: подписи из основной надписи не повторяют).
    let has_stamp = !pkg.stamp_tables.is_empty();
    for (i, line) in lines.iter().enumerate() {
        let low = line.to_lowercase();
        let Some((role, key)) = title_roles.iter().find(|(r, _)| low.contains(r)) else {
            continue;
        };
        let window = &lines[i..lines.len().min(i + 7)];
        let Some(at) = window.iter().position(|l| person(l).is_some()) else {
            continue;
        };
        let name = person(&window[at]).unwrap_or_default();
        if *key == "approver" && has_stamp && *role == "утверждаю" {
            meta.signatures.entry("title_approver").or_insert(name);
            // Должность — строки между грифом и фамилией.
            let position: Vec<&str> = window[1..at]
                .iter()
                .map(String::as_str)
                .filter(|l| !l.chars().all(|c| matches!(c, '_' | ' ' | '.')))
                .collect();
            if !position.is_empty() {
                meta.signatures
                    .entry("title_approver_position")
                    .or_insert(position.join(" "));
            }
        } else {
            meta.signatures.entry(key).or_insert(name);
        }
    }

    let org_words = [
        "университет",
        "институт",
        "академия",
        "колледж",
        "ооо ",
        "оао ",
        "зао ",
        "пао ",
        "ао ",
        "фгуп",
        "предприятие",
        "компания",
        "корпорация",
        "завод",
        "ооо«",
        "ооо «",
    ];
    // Полное название — чтобы не принять его строки за наименование документа,
    // даже если в +++ пойдёт сокращение.
    let mut org_full: Option<String> = None;
    // Строка с должностью («Директор ООО …») — это гриф, а не организация.
    let positions = [
        "директор",
        "начальник",
        "руководител",
        "зав.",
        "заведующ",
        "главный",
        "декан",
        "ректор",
    ];
    if let Some(i) = lines.iter().position(|l| {
        let low = format!("{} ", l.to_lowercase());
        org_words.iter().any(|w| low.contains(w)) && !positions.iter().any(|w| low.contains(w))
    }) {
        let mut org = lines[i].clone();
        // Название вуза часто в две строки прописными.
        if let Some(next) = lines.get(i + 1)
            && is_caps(&org)
            && is_caps(next)
            && person(next).is_none()
        {
            org = format!("{org} {next}");
        }
        org_full = Some(org.clone());
        // В графу 9 основной надписи длинное название не влезает; сокращение
        // в скобках — «… РАДИОЭЛЕКТРОНИКИ (ТУСУР)» — и есть код организации.
        static ABBR: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\(([А-ЯЁA-Z]{2,12})\)").expect("образец"));
        if org.chars().count() > 60
            && let Some(m) = ABBR.captures(&org)
        {
            org = m[1].to_owned();
        }
        meta.organization = Some(org);
    }

    // Наименование — первая строка прописными, не организация и не гриф.
    let skip = |l: &str| {
        let low = l.to_lowercase();
        [
            "утверждаю",
            "согласовано",
            "к защите",
            "разработал",
            "министерство",
        ]
        .iter()
        .any(|w| low.contains(w))
            || org_full.as_deref().is_some_and(|o| o.contains(l))
            || DESIGNATION.is_match(l)
            || person(l).is_some()
            || l.chars().filter(|c| c.is_alphabetic()).count() < 6
    };
    if let Some(i) = lines
        .iter()
        .position(|l| is_caps(l) && l.contains(' ') && !skip(l))
    {
        let caps = &lines[i];
        // Свойства документа дают то же наименование с правильным регистром.
        meta.title = Some(match &pkg.title {
            Some(t) if t.to_uppercase() == caps.to_uppercase() => t.clone(),
            _ => sentence_case(caps),
        });
        meta.subtitle = lines
            .get(i + 1)
            .filter(|l| !DESIGNATION.is_match(l) && person(l).is_none())
            .cloned();
    } else if let Some(t) = &pkg.title {
        meta.title = Some(t.clone());
    }

    for (field, what) in [
        (
            meta.designation.is_none(),
            "обозначение документа (designation)",
        ),
        (meta.title.is_none(), "наименование (title)"),
        (meta.organization.is_none(), "организация (organization)"),
    ] {
        if field {
            notes.warn(
                "метаданные".into(),
                format!("не найдено {what} — заполните в +++"),
            );
        }
    }
    for (key, what) in [
        ("developer", "разработчик"),
        ("checker", "проверяющий"),
        ("norm_control", "нормоконтролёр"),
        ("approver", "утверждающий"),
    ] {
        if !meta.signatures.contains_key(key) {
            notes.warn(
                "метаданные".into(),
                format!("не найден {what} ({key}) — заполните в [signatures]"),
            );
        }
    }
    meta
}

/// «О. С. Яковлева» или «Яковлева О. С.» → «Яковлева О. С.».
fn person(text: &str) -> Option<String> {
    if let Some(m) = NAME_INITIALS_FIRST.captures(text) {
        return Some(format!("{} {}. {}.", &m[3], &m[1], &m[2]));
    }
    NAME_SURNAME_FIRST
        .captures(text)
        .map(|m| format!("{} {}. {}.", &m[1], &m[2], &m[3]))
}

fn is_caps(s: &str) -> bool {
    let letters: Vec<char> = s.chars().filter(|c| c.is_alphabetic()).collect();
    letters.len() > 3 && letters.iter().all(|c| c.is_uppercase())
}

/// «ВЕБ-САЙТ ЦЕНТРА» → «Веб-сайт центра».
fn sentence_case(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut chars = lower.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Собирает исходник: метаданные, блоки, ссылки и метки.
fn render(mut blocks: Vec<Block>, meta: &Meta, notes: &mut Notes) -> String {
    // Номера разделов: из текста заголовка или по счёту, как у rgost.
    let mut counters = [0u32; 6];
    let mut appendix: Option<String> = None;
    let mut sections: HashMap<String, usize> = HashMap::new();
    for (i, b) in blocks.iter_mut().enumerate() {
        match b {
            Block::Heading { level, number, .. } => {
                let l = usize::from(*level) - 1;
                counters[l] += 1;
                counters[l + 1..].iter_mut().for_each(|c| *c = 0);
                let computed: Vec<String> = counters[..=l].iter().map(u32::to_string).collect();
                let computed = match &appendix {
                    Some(letter) => format!("{letter}.{}", computed[1..].join(".")),
                    None => computed.join("."),
                };
                let n = number.clone().unwrap_or(computed);
                sections.insert(n.clone(), i);
                *number = Some(n);
            }
            Block::Appendix { letter, .. } => {
                appendix = Some(letter.clone());
                counters = [0; 6];
                counters[0] = 1;
            }
            Block::Unnumbered(_) => counters[1..].iter_mut().for_each(|c| *c = 0),
            _ => {}
        }
    }
    let collect = |pick: fn(&Block) -> Option<&String>| -> HashSet<String> {
        blocks.iter().filter_map(pick).cloned().collect()
    };
    let tables = collect(|b| match b {
        Block::Table { number, .. } => number.as_ref(),
        _ => None,
    });
    let figures = collect(|b| match b {
        Block::Figure { number, .. } => number.as_ref(),
        _ => None,
    });
    let formulas = collect(|b| match b {
        Block::Formula { number, .. } => number.as_ref(),
        _ => None,
    });
    let appendices = collect(|b| match b {
        Block::Appendix { letter, .. } => Some(letter),
        _ => None,
    });
    let section_numbers: HashSet<String> = sections.keys().cloned().collect();

    // Ссылки в тексте; метки ставим только тем, на кого ссылаются.
    let mut used: HashSet<String> = HashSet::new();
    let mut link = |text: &mut String| {
        let mut replace = |re: &Regex, prefix: &str, known: &HashSet<String>| {
            let new = re.replace_all(text, |c: &regex::Captures<'_>| {
                let n = c[3].trim_end_matches('.').to_owned();
                if known.contains(&n) {
                    used.insert(format!("{prefix}:{n}"));
                    format!("{}{}@{prefix}:{n}", &c[1], &c[2])
                } else {
                    c[0].to_owned()
                }
            });
            *text = new.into_owned();
        };
        replace(&REF_TABLE, "tbl", &tables);
        replace(&REF_FIGURE, "fig", &figures);
        replace(&REF_FORMULA, "eq", &formulas);
        replace(&REF_APPENDIX, "app", &appendices);
        replace(&REF_SECTION, "sec", &section_numbers);
    };
    for b in &mut blocks {
        match b {
            Block::Para(t) | Block::Item { text: t, .. } | Block::FootnoteDef(_, t) => link(t),
            Block::Note(ts) | Block::Where(ts) => ts.iter_mut().for_each(&mut link),
            Block::Table { rows, .. } => rows.iter_mut().flatten().for_each(&mut link),
            _ => {}
        }
    }

    let per_section = blocks.iter().any(|b| match b {
        Block::Table {
            number: Some(n), ..
        }
        | Block::Figure {
            number: Some(n), ..
        }
        | Block::Formula {
            number: Some(n), ..
        } => n.contains('.') && n.starts_with(|c: char| c.is_ascii_digit()),
        _ => false,
    });

    let mut out = front_matter(meta, per_section);
    let label = |used: &HashSet<String>, prefix: &str, n: &Option<String>| match n {
        Some(n) if used.contains(&format!("{prefix}:{n}")) => format!(" {{#{prefix}:{n}}}"),
        _ => String::new(),
    };
    let mut prev_item: Option<u8> = None;
    let mut widths: Vec<usize> = Vec::new();
    let mut untitled_figures = 0;
    for b in &blocks {
        let is_item = matches!(b, Block::Item { .. });
        if !(is_item && prev_item.is_some()) {
            out.push('\n');
        }
        if !is_item {
            prev_item = None;
            widths.clear();
        }
        match b {
            Block::Heading {
                level,
                title,
                number,
            } => {
                let hashes = "#".repeat(usize::from(*level));
                out.push_str(&format!(
                    "{hashes} {title}{}\n",
                    label(&used, "sec", number)
                ));
            }
            // Структурный элемент — своим классом, как приложение.
            Block::Unnumbered(t) => {
                let class = rgost_core::ir::Element::from_title(t)
                    .map_or("unnumbered", rgost_core::ir::Element::class);
                out.push_str(&format!("# {t} {{.{class}}}\n"));
            }
            Block::Toc => out.push_str("# Содержание {.content}\n"),
            Block::ChangeLog => out.push_str("# Лист регистрации изменений {.changelog}\n"),
            Block::Appendix {
                letter,
                status,
                title,
            } => {
                let status = status
                    .as_ref()
                    .map(|s| format!(" status={s}"))
                    .unwrap_or_default();
                let id = if used.contains(&format!("app:{letter}")) {
                    format!(" #app:{letter}")
                } else {
                    String::new()
                };
                out.push_str(&format!("# {title} {{.appendix{status}{id}}}\n"));
            }
            Block::Para(t) => out.push_str(&format!("{t}\n")),
            Block::Item {
                level,
                ordered,
                text,
            } => {
                let level = usize::from(*level).min(widths.len());
                widths.truncate(level);
                let indent: usize = widths.iter().sum();
                let marker = if *ordered { "1." } else { "-" };
                widths.push(marker.len() + 1);
                out.push_str(&format!("{}{marker} {text}\n", " ".repeat(indent)));
                prev_item = Some(u8::try_from(level).unwrap_or(0));
            }
            Block::Table {
                number,
                caption,
                rows,
            } => {
                if let Some(c) = caption {
                    out.push_str(&format!("Table: {c}{}\n\n", label(&used, "tbl", number)));
                } else if number.is_some() {
                    out.push_str(&format!(
                        "Table: Таблица{}\n\n",
                        label(&used, "tbl", number)
                    ));
                }
                let width = rows.first().map_or(1, Vec::len).max(1);
                let line = |cells: &[String]| {
                    let cells: Vec<&str> = (0..width)
                        .map(|i| cells.get(i).map_or("", |s| s.as_str()))
                        .collect();
                    format!("| {} |\n", cells.join(" | "))
                };
                let empty = vec![String::new(); width];
                out.push_str(&line(rows.first().unwrap_or(&empty)));
                out.push_str(&format!("|{}\n", "---|".repeat(width)));
                for row in rows.iter().skip(1) {
                    out.push_str(&line(row));
                }
            }
            Block::Figure {
                number,
                caption,
                src,
                width_mm,
            } => {
                let caption = if caption.is_empty() {
                    untitled_figures += 1;
                    "Рисунок".to_owned()
                } else {
                    caption.clone()
                };
                let mut attrs: Vec<String> = Vec::new();
                let id = label(&used, "fig", number);
                if !id.is_empty() {
                    attrs.push(id.trim().trim_matches(['{', '}']).to_owned());
                }
                if let Some(mm) = width_mm {
                    attrs.push(format!("width={mm}mm"));
                }
                let attrs = if attrs.is_empty() {
                    String::new()
                } else {
                    format!("{{{}}}", attrs.join(" "))
                };
                out.push_str(&format!("![{caption}]({src}){attrs}\n"));
            }
            Block::Formula { number, tex } => {
                out.push_str(&format!("$$ {tex} $${}\n", label(&used, "eq", number)));
            }
            Block::Note(ts) => out.push_str(&format!("::: note\n{}\n:::\n", ts.join("\n\n"))),
            Block::Where(ts) => out.push_str(&format!("::: where\n{}\n:::\n", ts.join("\n\n"))),
            Block::Code(lines) => out.push_str(&format!("```\n{}\n```\n", lines.join("\n"))),
            Block::FootnoteDef(n, t) => out.push_str(&format!("[^{n}]: {t}\n")),
            Block::LandscapeStart => out.push_str("::: landscape\n"),
            Block::LandscapeEnd => out.push_str(":::\n"),
        }
    }
    if untitled_figures > 0 {
        notes.warn(
            "рисунки".into(),
            format!("у {untitled_figures} рис. не найдена подпись «Рисунок N — …» — подставлено «Рисунок»"),
        );
    }
    out
}

/// TOML-строка в кавычках.
fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn front_matter(meta: &Meta, per_section: bool) -> String {
    let field =
        |v: &Option<String>, placeholder: &str| toml_str(v.as_deref().unwrap_or(placeholder));
    let mut out = format!(
        "+++\n[document]\ndesignation = {}\ntitle = {}\nsubtitle = {}\norganization = {}\nlitera = \"\"\n\n[signatures]\n",
        field(&meta.designation, "АБВГ.000000.000"),
        field(&meta.title, "Наименование изделия"),
        field(&meta.subtitle, "Наименование документа"),
        field(&meta.organization, "Наименование организации"),
    );
    for key in [
        "developer",
        "checker",
        "tech_control",
        "norm_control",
        "approver",
        "title_approver",
        "title_approver_position",
    ] {
        match meta.signatures.get(key) {
            Some(name) => out.push_str(&format!("{key} = {}\n", toml_str(name))),
            None if !matches!(
                key,
                "tech_control" | "title_approver" | "title_approver_position"
            ) =>
            {
                out.push_str(&format!("{key} = \"Фамилия И. О.\"\n"));
            }
            None => {}
        }
    }
    if per_section {
        out.push_str("\n[layout]\nnumbering = \"per-section\"\n");
    }
    out.push_str("+++\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_compile_and_match() {
        assert_eq!(
            &TABLE_CAPTION.captures("Таблица 1.1 – Сравнение").unwrap()[1],
            "1.1"
        );
        assert_eq!(
            &FIGURE_CAPTION.captures("Рисунок А.2 — Схема").unwrap()[1],
            "А.2"
        );
        assert!(TABLE_CONTINUED.is_match("Окончание Таблицы 3.2"));
        assert!(NOTE_ONE.is_match("П р и м е ч а н и е — Текст"));
        assert_eq!(person("О. С. Яковлева").as_deref(), Some("Яковлева О. С."));
        assert_eq!(person("____ Иванов И.И.").as_deref(), Some("Иванов И. И."));
        assert!(DESIGNATION.is_match("АБВГ.416311.001 РЭ"));
    }

    #[test]
    fn escaping_keeps_text_literal() {
        assert_eq!(escape("a*b_c [1]"), "a\\*b\\_c \\[1\\]");
        assert_eq!(escape("1. Тема работы"), "1\\. Тема работы");
        assert_eq!(escape("- не список"), "\\- не список");
    }
}
