//! Пакет `.docx` → модель: абзацы и таблицы тела, сноски, рисунки, тексты
//! таблиц колонтитулов. Здесь только чтение WordprocessingML; что это значит
//! для документа rgost, решает [`super::markdown`].

use std::collections::HashMap;
use std::io::{Cursor, Read};

use super::Notes;
use super::dom::{self, Element, Node};
use super::omml;

/// Ошибка чтения пакета.
#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    /// Не zip.
    #[error("файл не похож на .docx (не zip-архив)")]
    Zip(#[from] zip::result::ZipError),
    /// Нет основной части.
    #[error("в архиве нет word/document.xml — это не документ Word")]
    NoDocument,
    /// Часть не читается.
    #[error("не удалось прочитать {0}")]
    Io(String, #[source] std::io::Error),
    /// Битый XML.
    #[error(transparent)]
    Xml(#[from] dom::XmlError),
}

/// Начертание куска текста.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Fmt {
    pub bold: bool,
    pub italic: bool,
    pub sup: bool,
    pub sub: bool,
}

/// Кусок абзаца.
#[derive(Debug, Clone, PartialEq)]
pub enum Run {
    /// Текст.
    Text(Fmt, String),
    /// Табуляция.
    Tab,
    /// Разрыв строки.
    Break,
    /// Рисунок: путь в архиве и описание (`descr`).
    Image {
        part: String,
        descr: String,
        /// Ширина в Word, мм (`wp:extent`).
        width_mm: Option<f64>,
    },
    /// Ссылка на сноску по id.
    Footnote(String),
    /// Формула редактора Word в LaTeX; `display` — отдельной строкой.
    Math { latex: String, display: bool },
}

/// Абзац.
#[derive(Debug, Clone, Default)]
pub struct Para {
    /// Id стиля абзаца.
    pub style: String,
    /// Имя стиля абзаца в нижнем регистре: «heading 1», «обычный (рисунок)».
    pub style_name: String,
    /// Уровень структуры (0 — заголовок 1) из стиля или абзаца.
    pub outline: Option<u8>,
    /// Пункт списка Word: уровень и нумерованный ли.
    pub list: Option<(u8, bool)>,
    /// Содержимое.
    pub runs: Vec<Run>,
    /// Абзац — часть поля или блока содержания.
    pub toc: bool,
    /// Абзац завершает раздел Word (`w:sectPr` в свойствах).
    pub section_end: bool,
    /// Раздел, который кончается этим абзацем, — альбомный.
    pub landscape: bool,
    /// Отступ первой строки плюс левый, в твипах.
    pub indent: i64,
    /// Номер абзаца тела для сообщений (с 1; 0 — не в теле).
    pub index: usize,
}

impl Para {
    /// Текст абзаца без разметки; разрывы строк — `\n`, табуляции — `\t`.
    pub fn text(&self) -> String {
        self.runs
            .iter()
            .map(|r| match r {
                Run::Text(_, t) => t.as_str(),
                Run::Tab => "\t",
                Run::Break => "\n",
                _ => "",
            })
            .collect()
    }

    /// В абзаце есть рисунок.
    pub fn has_image(&self) -> bool {
        self.runs.iter().any(|r| matches!(r, Run::Image { .. }))
    }
}

/// Ячейка таблицы.
#[derive(Debug, Clone, Default)]
pub struct Cell {
    pub paras: Vec<Para>,
    /// Сколько колонок сетки занимает.
    pub span: u32,
    /// Продолжение вертикального объединения.
    pub merged: bool,
}

/// Таблица.
#[derive(Debug, Clone, Default)]
pub struct Table {
    pub rows: Vec<Vec<Cell>>,
    /// Номер таблицы Word в теле для сообщений.
    pub index: usize,
}

/// Элемент тела.
#[derive(Debug, Clone)]
pub enum Item {
    Para(Para),
    Table(Table),
}

/// Прочитанный пакет.
pub struct Package {
    pub body: Vec<Item>,
    pub footnotes: HashMap<String, Vec<Para>>,
    /// Файлы рисунков: путь в архиве → байты.
    pub media: HashMap<String, Vec<u8>>,
    /// `dc:title` из свойств документа.
    pub title: Option<String>,
    /// Таблицы колонтитулов: строки → тексты ячеек.
    pub stamp_tables: Vec<Vec<Vec<String>>>,
    /// Последний раздел (свойства — в `w:body/w:sectPr`) альбомный.
    pub last_landscape: bool,
}

/// Раздел Word с альбомной ориентацией: `w:orient` или ширина больше высоты.
fn is_landscape(sect: &Element) -> bool {
    let Some(size) = sect.child("w:pgSz") else {
        return false;
    };
    let dim = |k: &str| size.attr(k).and_then(|v| v.parse::<i64>().ok());
    size.attr("w:orient") == Some("landscape")
        || matches!((dim("w:w"), dim("w:h")), (Some(w), Some(h)) if w > h)
}

/// Стиль из `styles.xml`.
#[derive(Debug, Default)]
struct Style {
    name: String,
    based_on: Option<String>,
    outline: Option<u8>,
    num: Option<(String, u8)>,
    bold: bool,
    italic: bool,
}

/// Общее для разбора всех частей: стили, нумерация, связи, состояние полей.
struct Reader<'n> {
    styles: HashMap<String, Style>,
    default_style: String,
    /// numId → (уровень → нумерованный ли).
    numbering: HashMap<String, HashMap<u8, bool>>,
    /// rId → путь в архиве для текущей части.
    rels: HashMap<String, String>,
    /// Открытые сложные поля: инструкция и начался ли результат.
    fields: Vec<(String, bool)>,
    para_index: usize,
    table_index: usize,
    /// Читаются сноски: место в сообщениях — «сноска», а не номер абзаца.
    in_footnotes: bool,
    notes: &'n mut Notes,
}

/// Читает пакет.
pub fn read(bytes: &[u8], notes: &mut Notes) -> Result<Package, PackageError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut part = |name: &str| -> Result<Option<Vec<u8>>, PackageError> {
        let Ok(mut file) = zip.by_name(name) else {
            return Ok(None);
        };
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)
            .map_err(|e| PackageError::Io(name.to_owned(), e))?;
        Ok(Some(buf))
    };
    let document = part("word/document.xml")?.ok_or(PackageError::NoDocument)?;
    let parse = |name: &str, bytes: Option<Vec<u8>>| -> Result<Option<Element>, PackageError> {
        bytes
            .map(|b| dom::parse(name, &b))
            .transpose()
            .map_err(Into::into)
    };
    let styles = parse("styles.xml", part("word/styles.xml")?)?;
    let numbering = parse("numbering.xml", part("word/numbering.xml")?)?;
    let doc_rels = parse("document.xml.rels", part("word/_rels/document.xml.rels")?)?;
    let footnotes_xml = parse("footnotes.xml", part("word/footnotes.xml")?)?;
    let footnote_rels = parse("footnotes.xml.rels", part("word/_rels/footnotes.xml.rels")?)?;
    let core = parse("core.xml", part("docProps/core.xml")?)?;
    let document = dom::parse("document.xml", &document)?;

    let (styles, default_style) = styles.as_ref().map(read_styles).unwrap_or_default();
    let mut reader = Reader {
        styles,
        default_style,
        numbering: numbering.as_ref().map(read_numbering).unwrap_or_default(),
        rels: doc_rels.as_ref().map(read_rels).unwrap_or_default(),
        fields: Vec::new(),
        para_index: 0,
        table_index: 0,
        in_footnotes: false,
        notes,
    };

    // Колонтитулы — ради основной надписи (метаданные, FR-33).
    let mut stamp_tables = Vec::new();
    let mut header_parts: Vec<String> = doc_rels
        .as_ref()
        .map(|rels| {
            rels.elems()
                .filter(|r| {
                    r.attr("Type")
                        .is_some_and(|t| t.ends_with("/footer") || t.ends_with("/header"))
                })
                .filter_map(|r| r.attr("Target").map(|t| resolve("word", t)))
                .collect()
        })
        .unwrap_or_default();
    header_parts.sort();
    for name in header_parts {
        if let Some(x) = parse(&name, part(&name)?)? {
            let mut tables = Vec::new();
            x.find_all("w:tbl", &mut tables);
            for t in tables {
                stamp_tables.push(cell_texts(t));
            }
        }
    }

    let body_elem = document.child("w:body").ok_or(PackageError::NoDocument)?;
    let mut body = Vec::new();
    reader.block_children(body_elem, false, &mut body);

    let mut footnotes: HashMap<String, Vec<Para>> = HashMap::new();
    if let Some(f) = &footnotes_xml {
        reader.in_footnotes = true;
        reader.rels = footnote_rels.as_ref().map(read_rels).unwrap_or_default();
        for note in f.elems().filter(|e| e.name == "w:footnote") {
            if note.attr("w:type").is_some_and(|t| t != "normal") {
                continue;
            }
            let Some(id) = note.attr("w:id") else {
                continue;
            };
            let mut items = Vec::new();
            reader.block_children(note, false, &mut items);
            let paras = items
                .into_iter()
                .filter_map(|i| match i {
                    Item::Para(p) => Some(Para { index: 0, ..p }),
                    Item::Table(_) => None,
                })
                .collect();
            footnotes.insert(id.to_owned(), paras);
        }
    }

    // Байты рисунков, на которые есть ссылки.
    let mut wanted = Vec::new();
    collect_images(&body, &mut wanted);
    for paras in footnotes.values() {
        for p in paras {
            for r in &p.runs {
                if let Run::Image { part, .. } = r {
                    wanted.push(part.clone());
                }
            }
        }
    }
    let mut media = HashMap::new();
    for name in wanted {
        if let Some(bytes) = part(&name)? {
            media.insert(name, bytes);
        }
    }

    let title = core
        .as_ref()
        .and_then(|c| c.child("dc:title"))
        .map(|t| t.text().trim().to_owned())
        .filter(|t| !t.is_empty());

    Ok(Package {
        body,
        footnotes,
        media,
        title,
        stamp_tables,
        last_landscape: body_elem.child("w:sectPr").is_some_and(is_landscape),
    })
}

fn collect_images(items: &[Item], out: &mut Vec<String>) {
    for item in items {
        match item {
            Item::Para(p) => {
                for r in &p.runs {
                    if let Run::Image { part, .. } = r {
                        out.push(part.clone());
                    }
                }
            }
            Item::Table(t) => {
                for row in &t.rows {
                    for cell in row {
                        for p in &cell.paras {
                            collect_images(&[Item::Para(p.clone())], out);
                        }
                    }
                }
            }
        }
    }
}

/// Путь цели связи относительно каталога части: `media/a.png` → `word/media/a.png`.
fn resolve(dir: &str, target: &str) -> String {
    if let Some(abs) = target.strip_prefix('/') {
        return abs.to_owned();
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in target.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn read_rels(rels: &Element) -> HashMap<String, String> {
    rels.elems()
        .filter(|r| r.attr("TargetMode") != Some("External"))
        .filter_map(|r| Some((r.attr("Id")?.to_owned(), resolve("word", r.attr("Target")?))))
        .collect()
}

fn read_styles(styles: &Element) -> (HashMap<String, Style>, String) {
    let mut map = HashMap::new();
    let mut default = String::from("Normal");
    for s in styles.elems().filter(|e| e.name == "w:style") {
        let Some(id) = s.attr("w:styleId") else {
            continue;
        };
        if s.attr("w:type") == Some("paragraph") && s.attr("w:default") == Some("1") {
            default = id.to_owned();
        }
        let ppr = s.child("w:pPr");
        let rpr = s.child("w:rPr");
        let name = s.child_val("w:name").unwrap_or("").to_lowercase();
        // Встроенные заголовки узнаём и по имени: у русского Word их id — «1», «2».
        let by_name = ["heading ", "заголовок "].iter().find_map(|p| {
            name.strip_prefix(p)
                .and_then(|n| n.trim().parse::<u8>().ok())
                .map(|n| n.saturating_sub(1))
        });
        let outline = ppr
            .and_then(|p| p.child_val("w:outlineLvl"))
            .and_then(|v| v.parse::<u8>().ok())
            .filter(|l| *l < 9)
            .or(by_name);
        let num = ppr.and_then(|p| p.child("w:numPr")).and_then(|n| {
            let id = n.child_val("w:numId")?.to_owned();
            let lvl = n
                .child_val("w:ilvl")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            Some((id, lvl))
        });
        map.insert(
            id.to_owned(),
            Style {
                name,
                based_on: s.child_val("w:basedOn").map(str::to_owned),
                outline,
                num,
                bold: rpr.is_some_and(|r| r.flag("w:b")),
                italic: rpr.is_some_and(|r| r.flag("w:i")),
            },
        );
    }
    (map, default)
}

fn read_numbering(numbering: &Element) -> HashMap<String, HashMap<u8, bool>> {
    let mut abstracts: HashMap<&str, HashMap<u8, bool>> = HashMap::new();
    for a in numbering.elems().filter(|e| e.name == "w:abstractNum") {
        let Some(id) = a.attr("w:abstractNumId") else {
            continue;
        };
        let levels = a
            .elems()
            .filter(|l| l.name == "w:lvl")
            .filter_map(|l| {
                let ilvl = l.attr("w:ilvl")?.parse().ok()?;
                let fmt = l.child_val("w:numFmt").unwrap_or("decimal");
                Some((ilvl, !matches!(fmt, "bullet" | "none")))
            })
            .collect();
        abstracts.insert(id, levels);
    }
    numbering
        .elems()
        .filter(|e| e.name == "w:num")
        .filter_map(|n| {
            let id = n.attr("w:numId")?;
            let abs = n.child_val("w:abstractNumId")?;
            Some((
                id.to_owned(),
                abstracts.get(abs).cloned().unwrap_or_default(),
            ))
        })
        .collect()
}

/// Тексты ячеек таблицы колонтитула: абзацы и разрывы строк — `\n`.
fn cell_texts(table: &Element) -> Vec<Vec<String>> {
    table
        .elems()
        .filter(|r| r.name == "w:tr")
        .map(|row| {
            row.elems()
                .filter(|c| c.name == "w:tc")
                .map(|cell| {
                    cell.elems()
                        .filter(|p| p.name == "w:p")
                        .map(plain_lines)
                        .collect::<Vec<_>>()
                        .join("\n")
                        .trim()
                        .to_owned()
                })
                .collect()
        })
        .collect()
}

fn plain_lines(e: &Element) -> String {
    let mut out = String::new();
    for child in &e.children {
        if let Node::Elem(c) = child {
            match c.name.as_str() {
                "w:t" => out.push_str(&c.text()),
                "w:br" | "w:cr" => out.push('\n'),
                "w:tab" => out.push('\t'),
                "w:instrText" | "w:delText" => {}
                _ => out.push_str(&plain_lines(c)),
            }
        }
    }
    out
}

impl Reader<'_> {
    /// Стиль и его родители по цепочке `basedOn`.
    fn chain(&self, id: &str) -> impl Iterator<Item = &Style> {
        let mut next = Some(id.to_owned());
        let mut depth = 0;
        std::iter::from_fn(move || {
            let id = next.take()?;
            depth += 1;
            let style = self.styles.get(&id).filter(|_| depth < 16)?;
            next = style.based_on.clone();
            Some(style)
        })
    }

    fn warn(&mut self, place: String, message: impl Into<String>) {
        self.notes.warn(place, message);
    }

    /// Абзацы и таблицы внутри контейнера (тело, ячейка, сноска, `w:sdt`).
    fn block_children(&mut self, parent: &Element, toc: bool, out: &mut Vec<Item>) {
        for e in parent.elems() {
            match e.name.as_str() {
                "w:p" => {
                    let p = self.para(e, toc);
                    out.push(Item::Para(p));
                }
                "w:tbl" => {
                    let t = self.table(e, toc);
                    out.push(Item::Table(t));
                }
                "w:sdt" => {
                    let gallery = e
                        .find("w:docPartGallery")
                        .and_then(|g| g.attr("w:val"))
                        .unwrap_or("");
                    let is_toc = toc || gallery.contains("Table of Contents");
                    if let Some(content) = e.child("w:sdtContent") {
                        self.block_children(content, is_toc, out);
                    }
                }
                "w:customXml" | "w:ins" => self.block_children(e, toc, out),
                _ => {}
            }
        }
    }

    fn table(&mut self, t: &Element, toc: bool) -> Table {
        let top_level = self.fields.is_empty();
        if top_level {
            self.table_index += 1;
        }
        let index = self.table_index;
        let mut rows = Vec::new();
        for tr in t.elems().filter(|r| r.name == "w:tr") {
            let mut row = Vec::new();
            for tc in tr.elems().filter(|c| c.name == "w:tc") {
                let pr = tc.child("w:tcPr");
                let span = pr
                    .and_then(|p| p.child_val("w:gridSpan"))
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1);
                let merged = pr
                    .and_then(|p| p.child("w:vMerge"))
                    .is_some_and(|m| m.attr("w:val").is_none_or(|v| v == "continue"));
                let mut items = Vec::new();
                let saved = self.para_index;
                self.block_children(tc, toc, &mut items);
                self.para_index = saved;
                let mut paras = Vec::new();
                for item in items {
                    match item {
                        Item::Para(p) => paras.push(p),
                        Item::Table(inner) => {
                            self.warn(
                                format!("таблица Word {index}"),
                                "вложенная таблица перенесена текстом",
                            );
                            for cell in inner.rows.into_iter().flatten() {
                                paras.extend(cell.paras);
                            }
                        }
                    }
                }
                row.push(Cell {
                    paras,
                    span,
                    merged,
                });
            }
            rows.push(row);
        }
        Table { rows, index }
    }

    fn para(&mut self, p: &Element, toc: bool) -> Para {
        self.para_index += 1;
        let ppr = p.child("w:pPr");
        let style = ppr
            .and_then(|x| x.child_val("w:pStyle"))
            .unwrap_or(&self.default_style)
            .to_owned();
        let outline = ppr
            .and_then(|x| x.child_val("w:outlineLvl"))
            .and_then(|v| v.parse::<u8>().ok())
            .filter(|l| *l < 9)
            .or_else(|| self.chain(&style).find_map(|s| s.outline));
        let num = ppr
            .and_then(|x| x.child("w:numPr"))
            .and_then(|n| {
                let id = n.child_val("w:numId")?.to_owned();
                let lvl = n
                    .child_val("w:ilvl")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                Some((id, lvl))
            })
            .or_else(|| self.chain(&style).find_map(|s| s.num.clone()));
        let list = num.filter(|(id, _)| id != "0").and_then(|(id, lvl)| {
            let ordered = self.numbering.get(&id)?.get(&lvl).copied().unwrap_or(true);
            Some((lvl, ordered))
        });
        let indent = ppr
            .and_then(|x| x.child("w:ind"))
            .map(|ind| {
                let n = |k: &str| ind.attr(k).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
                n("w:left").max(n("w:start")) + n("w:firstLine") - n("w:hanging")
            })
            .unwrap_or(0);
        let style_name = self
            .styles
            .get(&style)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let mut para = Para {
            style,
            style_name,
            outline,
            list,
            runs: Vec::new(),
            toc,
            section_end: ppr.is_some_and(|x| x.child("w:sectPr").is_some()),
            landscape: ppr
                .and_then(|x| x.child("w:sectPr"))
                .is_some_and(is_landscape),
            indent,
            index: self.para_index,
        };
        self.inline_children(p, &mut para);
        // Абзац внутри поля TOC (содержание без w:sdt) — тоже часть содержания.
        if self.fields.iter().any(|(instr, _)| is_toc(instr)) {
            para.toc = true;
        }
        para
    }

    fn place(&self, para: &Para) -> String {
        if !self.in_footnotes {
            format!("абзац {}", para.index)
        } else {
            "сноска".to_owned()
        }
    }

    /// Текст выводится, только если мы не внутри инструкции поля и не в поле TOC.
    fn visible(&self) -> bool {
        self.fields
            .iter()
            .all(|(instr, result)| *result && !is_toc(instr))
    }

    fn inline_children(&mut self, parent: &Element, para: &mut Para) {
        for e in parent.elems() {
            match e.name.as_str() {
                "w:r" => self.run(e, para),
                "w:hyperlink" | "w:smartTag" | "w:customXml" | "w:ins" | "w:dir" | "w:bdo" => {
                    self.inline_children(e, para)
                }
                "w:sdt" => {
                    if let Some(c) = e.child("w:sdtContent") {
                        self.inline_children(c, para);
                    }
                }
                "w:fldSimple" => {
                    let instr = e.attr("w:instr").unwrap_or("").trim().to_owned();
                    if is_toc(&instr) {
                        para.toc = true;
                    } else {
                        self.field_note(&instr, para);
                        self.inline_children(e, para);
                    }
                }
                "m:oMathPara" | "m:oMath" if self.visible() => {
                    para.runs.push(Run::Math {
                        latex: omml::to_latex(e),
                        display: e.name == "m:oMathPara",
                    });
                }
                _ => {}
            }
        }
    }

    /// Поля, результат которых — не просто текст, отмечаем в отчёте.
    fn field_note(&mut self, instr: &str, para: &Para) {
        let name = instr.split_whitespace().next().unwrap_or("").to_uppercase();
        if matches!(
            name.as_str(),
            "DATE" | "TIME" | "AUTHOR" | "FILENAME" | "DOCPROPERTY" | "MACROBUTTON"
        ) {
            self.warn(
                self.place(para),
                format!("поле Word {name} перенесено последним значением текста"),
            );
        }
    }

    fn run(&mut self, r: &Element, para: &mut Para) {
        let rpr = r.child("w:rPr");
        let char_style = rpr.and_then(|x| x.child_val("w:rStyle")).unwrap_or("");
        let (style_b, style_i) = self
            .chain(char_style)
            .fold((false, false), |(b, i), s| (b || s.bold, i || s.italic));
        let valign = rpr.and_then(|x| x.child_val("w:vertAlign")).unwrap_or("");
        let fmt = Fmt {
            bold: rpr.map_or(style_b, |x| {
                if x.child("w:b").is_some() {
                    x.flag("w:b")
                } else {
                    style_b
                }
            }),
            italic: rpr.map_or(style_i, |x| {
                if x.child("w:i").is_some() {
                    x.flag("w:i")
                } else {
                    style_i
                }
            }),
            sup: valign == "superscript",
            sub: valign == "subscript",
        };
        for e in r.elems() {
            match e.name.as_str() {
                "w:fldChar" => match e.attr("w:fldCharType") {
                    Some("begin") => self.fields.push((String::new(), false)),
                    Some("separate") => {
                        if let Some(top) = self.fields.last_mut() {
                            top.1 = true;
                        }
                        let instr = self.fields.last().map(|f| f.0.clone()).unwrap_or_default();
                        if is_toc(&instr) {
                            para.toc = true;
                        } else {
                            self.field_note(instr.trim(), para);
                        }
                    }
                    Some("end") => {
                        self.fields.pop();
                    }
                    _ => {}
                },
                "w:instrText" => {
                    if let Some(top) = self.fields.last_mut() {
                        top.0.push_str(&e.text());
                    }
                }
                _ if !self.visible() => {}
                "w:t" => push_text(para, fmt, &e.text()),
                "w:tab" | "w:ptab" => para.runs.push(Run::Tab),
                "w:br" | "w:cr" => {
                    // Разрыв страницы в тексте не нужен: страницы верстает rgost.
                    if e.attr("w:type") != Some("page") && e.attr("w:type") != Some("column") {
                        para.runs.push(Run::Break);
                    }
                }
                "w:noBreakHyphen" => push_text(para, fmt, "-"),
                "w:sym" => {
                    let ch = e
                        .attr("w:char")
                        .and_then(|c| u32::from_str_radix(c, 16).ok())
                        .and_then(char::from_u32)
                        .filter(|c| !('\u{F000}'..='\u{F0FF}').contains(c));
                    match ch {
                        Some(c) => push_text(para, fmt, &c.to_string()),
                        None => self.warn(
                            self.place(para),
                            format!(
                                "символ шрифта {} не перенесён",
                                e.attr("w:font").unwrap_or("Symbol")
                            ),
                        ),
                    }
                }
                "w:footnoteReference" => {
                    if let Some(id) = e.attr("w:id") {
                        para.runs.push(Run::Footnote(id.to_owned()));
                    }
                }
                "w:endnoteReference" => self.warn(
                    self.place(para),
                    "концевая сноска не перенесена: в ГОСТ Р 2.105 сноски постраничные",
                ),
                "w:drawing" => self.drawing(e, para),
                "w:pict" => self.pict(e, para),
                "w:object" => self.warn(
                    self.place(para),
                    "внедрённый объект (OLE: формула Equation 3.0, Visio, Excel) не перенесён — вставьте рисунком или формулой",
                ),
                "mc:AlternateContent" => {
                    // Современный вариант — в mc:Choice, запасной VML — в mc:Fallback.
                    if let Some(choice) = e.child("mc:Choice") {
                        let wrapper = Element {
                            name: "w:r".into(),
                            attrs: Vec::new(),
                            children: choice.children.clone(),
                        };
                        self.run(&wrapper, para);
                    }
                }
                _ => {}
            }
        }
    }

    fn drawing(&mut self, d: &Element, para: &mut Para) {
        let descr = d
            .find("wp:docPr")
            .and_then(|p| p.attr("descr").or(p.attr("title")))
            .unwrap_or("")
            .to_owned();
        // 36 000 EMU в миллиметре.
        let width_mm = d
            .find("wp:extent")
            .and_then(|e| e.attr("cx"))
            .and_then(|cx| cx.parse::<f64>().ok())
            .map(|cx| cx / 36_000.0)
            .filter(|mm| *mm > 0.0);
        if let Some(blip) = d.find("a:blip") {
            let rid = blip.attr("r:embed").unwrap_or("");
            match self.rels.get(rid) {
                Some(part) => para.runs.push(Run::Image {
                    part: part.clone(),
                    descr,
                    width_mm,
                }),
                None => self.warn(
                    self.place(para),
                    "рисунок по внешней ссылке не перенесён — вставьте файл в документ",
                ),
            }
        } else if d.find("c:chart").is_some() {
            self.warn(
                self.place(para),
                "диаграмма Word не перенесена — вставьте её рисунком",
            );
        } else if d.find("wps:txbx").is_some() || d.find("wpg:wgp").is_some() {
            self.warn(
                self.place(para),
                "надпись или группа фигур Word не перенесена — вставьте рисунком",
            );
        } else {
            self.warn(self.place(para), "графический объект Word не перенесён");
        }
    }

    fn pict(&mut self, p: &Element, para: &mut Para) {
        match p.find("v:imagedata").and_then(|i| i.attr("r:id")) {
            Some(rid) => {
                if let Some(part) = self.rels.get(rid) {
                    para.runs.push(Run::Image {
                        part: part.clone(),
                        descr: String::new(),
                        width_mm: None,
                    });
                }
            }
            None => self.warn(
                self.place(para),
                "фигура VML (рамка, надпись) не перенесена",
            ),
        }
    }
}

fn is_toc(instr: &str) -> bool {
    instr.trim_start().to_uppercase().starts_with("TOC")
}

/// Добавляет текст, склеивая с предыдущим куском того же начертания.
fn push_text(para: &mut Para, fmt: Fmt, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(Run::Text(f, prev)) = para.runs.last_mut()
        && *f == fmt
    {
        prev.push_str(text);
        return;
    }
    para.runs.push(Run::Text(fmt, text.to_owned()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relationship_targets() {
        assert_eq!(resolve("word", "media/a.png"), "word/media/a.png");
        assert_eq!(resolve("word", "../media/a.png"), "media/a.png");
        assert_eq!(resolve("word", "/word/media/a.png"), "word/media/a.png");
    }
}
