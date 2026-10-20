//! Промежуточное представление (IR) документа.
//!
//! Дерево строит парсер (`rgost-parse`), номера и ссылки заполняет
//! [`crate::numbering`]. Текст не копируется: строки — это `Cow<'src, str>`,
//! в большинстве случаев заимствованные прямо из исходника.

use std::borrow::Cow;
use std::fmt;

use crate::diag::Span;
use crate::metadata::Metadata;

/// Документ целиком.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Document<'src> {
    /// Метаданные из front matter.
    pub meta: Metadata,
    /// Содержимое: разделы и блоки до первого раздела.
    pub body: Vec<Block<'src>>,
}

/// Блочный элемент.
#[derive(Debug, Clone, PartialEq)]
pub enum Block<'src> {
    /// Раздел, подраздел или приложение с вложенным содержимым.
    Section(Section<'src>),
    /// Абзац.
    Paragraph(Paragraph<'src>),
    /// Перечисление.
    List(List<'src>),
    /// Таблица.
    Table(Table<'src>),
    /// Рисунок.
    Figure(Figure<'src>),
    /// Формула, выключенная в отдельную строку.
    Formula(Formula<'src>),
    /// Примечание (`::: note`).
    Note(Container<'src>),
    /// Пояснения к формуле, начинающиеся со слова «где» (`::: where`).
    Where(Container<'src>),
    /// Блок кода.
    Code(CodeBlock<'src>),
    /// Текст сноски.
    Footnote(Footnote<'src>),
    /// Альбомные листы (`::: landscape`): содержимое — с нового листа,
    /// повёрнутого для чтения по часовой стрелке (п. 6.8.6 — таблица вдоль
    /// длинной стороны); после блока — снова книжные листы.
    Landscape(Container<'src>),
    /// Принудительный разрыв страницы (`\newpage`, `\pagebreak`).
    PageBreak(Span),
}

/// Раздел документа.
#[derive(Debug, Clone, PartialEq)]
pub struct Section<'src> {
    /// Обычный раздел или приложение.
    pub kind: SectionKind,
    /// Уровень заголовка в исходнике (1 — `#`).
    pub level: u8,
    /// Номер; `None` до нумерации и у ненумеруемых разделов.
    pub number: Option<SectionNumber>,
    /// Заголовок.
    pub title: Vec<Inline<'src>>,
    /// Метка для ссылок (`{#sec:intro}`).
    pub label: Option<Label<'src>>,
    /// Содержимое раздела.
    pub children: Vec<Block<'src>>,
    /// Положение заголовка в исходнике.
    pub span: Span,
}

/// Вид раздела.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectionKind {
    /// Нумеруемый раздел.
    Regular,
    /// Раздел без номера (`{.unnumbered}` или класс структурного элемента:
    /// `{.content}`, `{.intro}`…); вид элемента — если он задан.
    Unnumbered(Option<Element>),
    /// Приложение (`{.appendix status=...}`).
    Appendix(Option<AppendixStatus>),
}

/// Структурный элемент документа без номера — как приложение, задаётся
/// классом заголовка: `# Содержание {.content}`. Вид определяет, что rgost
/// делает с разделом: содержание собирает сам, лист регистрации изменений —
/// таблицей, остальные выводит заголовком без номера с нового листа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Element {
    /// Содержание (собирается автоматически).
    Contents,
    /// Реферат.
    Abstract,
    /// Список исполнителей.
    Performers,
    /// Термины и определения.
    Terms,
    /// Перечень сокращений и обозначений.
    Abbreviations,
    /// Введение.
    Intro,
    /// Заключение.
    Conclusion,
    /// Список использованных источников.
    References,
    /// Лист регистрации изменений (таблица по ГОСТ Р 2.503).
    ChangeLog,
}

impl Element {
    /// Все виды — в порядке, в каком они обычно идут в документе.
    pub const ALL: [Element; 9] = [
        Self::Abstract,
        Self::Performers,
        Self::Contents,
        Self::Terms,
        Self::Abbreviations,
        Self::Intro,
        Self::Conclusion,
        Self::References,
        Self::ChangeLog,
    ];

    /// Класс в заголовке: `content` для `{.content}`.
    pub fn class(self) -> &'static str {
        match self {
            Self::Contents => "content",
            Self::Abstract => "abstract",
            Self::Performers => "performers",
            Self::Terms => "terms",
            Self::Abbreviations => "abbreviations",
            Self::Intro => "intro",
            Self::Conclusion => "conclusion",
            Self::References => "references",
            Self::ChangeLog => "changelog",
        }
    }

    /// Вид по классу заголовка.
    pub fn from_class(class: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.class() == class)
    }

    /// Обычное наименование элемента.
    pub fn title(self) -> &'static str {
        match self {
            Self::Contents => "Содержание",
            Self::Abstract => "Реферат",
            Self::Performers => "Список исполнителей",
            Self::Terms => "Термины и определения",
            Self::Abbreviations => "Перечень сокращений и обозначений",
            Self::Intro => "Введение",
            Self::Conclusion => "Заключение",
            Self::References => "Список использованных источников",
            Self::ChangeLog => "Лист регистрации изменений",
        }
    }

    /// Вид по наименованию (без учёта регистра и лишних пробелов) — для
    /// документов, где элемент помечен только `{.unnumbered}`, и для импорта.
    pub fn from_title(title: &str) -> Option<Self> {
        let t = title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        match t.as_str() {
            "содержание" | "оглавление" => Some(Self::Contents),
            "реферат" | "abstract" => Some(Self::Abstract),
            "список исполнителей" => Some(Self::Performers),
            "термины и определения" => Some(Self::Terms),
            "перечень сокращений и обозначений"
            | "перечень сокращений"
            | "определения, обозначения и сокращения" => {
                Some(Self::Abbreviations)
            }
            "введение" => Some(Self::Intro),
            "заключение" => Some(Self::Conclusion),
            "список использованных источников" | "список литературы" | "библиография" => {
                Some(Self::References)
            }
            "лист регистрации изменений" => Some(Self::ChangeLog),
            _ => None,
        }
    }
}

/// Статус приложения (п. 6.3.2, 6.3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppendixStatus {
    /// Обязательное.
    Mandatory,
    /// Рекомендуемое.
    Recommended,
    /// Справочное.
    Reference,
}

impl AppendixStatus {
    /// Разбирает статус в том виде, как его пишут в атрибуте.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "обязательное" => Some(Self::Mandatory),
            "рекомендуемое" => Some(Self::Recommended),
            "справочное" => Some(Self::Reference),
            _ => None,
        }
    }

    /// Слово для вывода под обозначением приложения.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mandatory => "обязательное",
            Self::Recommended => "рекомендуемое",
            Self::Reference => "справочное",
        }
    }
}

/// Обозначение приложения (п. 6.3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppendixDesignation {
    /// Буква русского алфавита.
    Cyrillic(char),
    /// Буква латинского алфавита — когда русские закончились.
    Latin(char),
    /// Арабская цифра — когда закончились и латинские.
    Arabic(u32),
}

impl fmt::Display for AppendixDesignation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cyrillic(c) | Self::Latin(c) => write!(f, "{c}"),
            Self::Arabic(n) => write!(f, "{n}"),
        }
    }
}

/// Номер раздела: `3`, `3.2.1`, `А` (приложение), `А.1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionNumber {
    /// Обозначение приложения, внутри которого раздел.
    pub appendix: Option<AppendixDesignation>,
    /// Номера уровней; пусто у самого приложения.
    pub parts: Vec<u32>,
}

impl fmt::Display for SectionNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        if let Some(app) = self.appendix {
            write!(f, "{app}")?;
            first = false;
        }
        for part in &self.parts {
            if !first {
                f.write_str(".")?;
            }
            write!(f, "{part}")?;
            first = false;
        }
        Ok(())
    }
}

/// Номер таблицы, рисунка или формулы: `3`, `2.1`, `А.1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectNumber {
    /// Префикс: номер раздела или обозначение приложения.
    pub prefix: Option<String>,
    /// Порядковый номер.
    pub seq: u32,
}

impl fmt::Display for ObjectNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.prefix {
            Some(prefix) => write!(f, "{prefix}.{}", self.seq),
            None => write!(f, "{}", self.seq),
        }
    }
}

/// Метка для перекрёстных ссылок: `tbl:orders`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Label<'src>(pub Cow<'src, str>);

impl Label<'_> {
    /// Текст метки.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Label<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// Абзац.
#[derive(Debug, Clone, PartialEq)]
pub struct Paragraph<'src> {
    /// Содержимое.
    pub content: Vec<Inline<'src>>,
    /// Положение в исходнике.
    pub span: Span,
}

/// Стиль перечисления (п. 6.7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListStyle {
    /// `-` — маркированный список в исходнике.
    Hyphen,
    /// `а)`, `б)` — нумерованный список первого уровня.
    Letters,
    /// `1)`, `2)` — нумерованный список, вложенный в другой список.
    Numbers,
}

/// Перечисление.
#[derive(Debug, Clone, PartialEq)]
pub struct List<'src> {
    /// Стиль маркеров.
    pub style: ListStyle,
    /// Элементы.
    pub items: Vec<ListItem<'src>>,
    /// Положение в исходнике.
    pub span: Span,
}

/// Элемент перечисления.
#[derive(Debug, Clone, PartialEq)]
pub struct ListItem<'src> {
    /// Маркер (`-`, `а)`, `1)`); заполняется при нумерации.
    pub marker: Option<String>,
    /// Содержимое элемента.
    pub blocks: Vec<Block<'src>>,
}

/// Таблица.
#[derive(Debug, Clone, PartialEq)]
pub struct Table<'src> {
    /// Наименование (из строки `Table: ...`).
    pub caption: Option<Vec<Inline<'src>>>,
    /// Метка.
    pub label: Option<Label<'src>>,
    /// Номер; заполняется при нумерации.
    pub number: Option<ObjectNumber>,
    /// Головка таблицы.
    pub header: Vec<Vec<Inline<'src>>>,
    /// Строки таблицы.
    pub rows: Vec<Vec<Vec<Inline<'src>>>>,
    /// Положение в исходнике.
    pub span: Span,
}

/// Рисунок.
#[derive(Debug, Clone, PartialEq)]
pub struct Figure<'src> {
    /// Наименование (alt-текст картинки).
    pub caption: Vec<Inline<'src>>,
    /// Путь к изображению.
    pub src: Cow<'src, str>,
    /// Метка.
    pub label: Option<Label<'src>>,
    /// Ширина из атрибута `width=`; `None` — по умолчанию (75 % поля набора).
    pub width: Option<FigureWidth>,
    /// Номер; заполняется при нумерации.
    pub number: Option<ObjectNumber>,
    /// Положение в исходнике.
    pub span: Span,
}

/// Ширина рисунка: `width=40%` (доля поля набора) или `width=60mm`, `width=6cm`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FigureWidth {
    /// Доля ширины поля набора, от 0 до 1.
    Fraction(f64),
    /// Абсолютная ширина.
    Absolute(crate::Mm),
}

impl FigureWidth {
    /// Разбирает значение атрибута `width`.
    pub fn parse(value: &str) -> Option<Self> {
        let v = value.trim();
        let number = |s: &str| {
            s.trim()
                .replace(',', ".")
                .parse::<f64>()
                .ok()
                .filter(|n| *n > 0.0)
        };
        if let Some(p) = v.strip_suffix('%') {
            return number(p)
                .filter(|p| *p <= 100.0)
                .map(|p| Self::Fraction(p / 100.0));
        }
        if let Some(mm) = v.strip_suffix("mm") {
            return number(mm).map(|mm| Self::Absolute(crate::Mm(mm)));
        }
        if let Some(cm) = v.strip_suffix("cm") {
            return number(cm).map(|cm| Self::Absolute(crate::Mm(cm * 10.0)));
        }
        None
    }

    /// Ширина в миллиметрах при ширине поля набора `text_width`.
    pub fn mm(self, text_width: f64) -> f64 {
        match self {
            Self::Fraction(f) => f * text_width,
            Self::Absolute(mm) => mm.0,
        }
    }
}

/// Формула.
#[derive(Debug, Clone, PartialEq)]
pub struct Formula<'src> {
    /// Исходник формулы (TeX-подобный, как в Markdown).
    pub tex: Cow<'src, str>,
    /// Метка.
    pub label: Option<Label<'src>>,
    /// Номер; заполняется при нумерации.
    pub number: Option<ObjectNumber>,
    /// Положение в исходнике.
    pub span: Span,
}

/// Блок-контейнер (`::: note`, `::: where`).
#[derive(Debug, Clone, PartialEq)]
pub struct Container<'src> {
    /// Содержимое.
    pub children: Vec<Block<'src>>,
    /// Положение в исходнике.
    pub span: Span,
}

/// Блок кода.
#[derive(Debug, Clone, PartialEq)]
pub struct CodeBlock<'src> {
    /// Язык из открывающей строки.
    pub lang: Option<Cow<'src, str>>,
    /// Текст.
    pub text: Cow<'src, str>,
    /// Положение в исходнике.
    pub span: Span,
}

/// Текст сноски (`[^1]: ...`).
#[derive(Debug, Clone, PartialEq)]
pub struct Footnote<'src> {
    /// Имя сноски из исходника.
    pub name: Cow<'src, str>,
    /// Содержимое.
    pub blocks: Vec<Block<'src>>,
    /// Положение в исходнике.
    pub span: Span,
}

/// Строчный элемент.
#[derive(Debug, Clone, PartialEq)]
pub enum Inline<'src> {
    /// Обычный текст.
    Text(Cow<'src, str>),
    /// Курсив.
    Emph(Vec<Inline<'src>>),
    /// Полужирный.
    Strong(Vec<Inline<'src>>),
    /// Нижний индекс.
    Sub(Vec<Inline<'src>>),
    /// Верхний индекс.
    Sup(Vec<Inline<'src>>),
    /// Моноширинный фрагмент.
    Code(Cow<'src, str>),
    /// Формула в строке.
    Math(Cow<'src, str>),
    /// Гиперссылка.
    Link {
        /// Адрес.
        url: Cow<'src, str>,
        /// Текст ссылки.
        content: Vec<Inline<'src>>,
    },
    /// Перекрёстная ссылка `@label`.
    Ref(Ref<'src>),
    /// Знак сноски `[^name]`.
    FootnoteRef(Cow<'src, str>),
    /// Мягкий перенос строки (пробел).
    SoftBreak,
    /// Принудительный перенос строки.
    HardBreak,
}

/// Перекрёстная ссылка.
#[derive(Debug, Clone, PartialEq)]
pub struct Ref<'src> {
    /// На что ссылаемся.
    pub label: Label<'src>,
    /// Куда ссылка разрешилась; `None` до нумерации или если метки нет.
    pub target: Option<RefTarget>,
    /// Положение в исходнике.
    pub span: Span,
}

/// Вид объекта, на который можно сослаться.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectKind {
    /// Раздел, подраздел, пункт.
    Section,
    /// Приложение.
    Appendix,
    /// Таблица.
    Table,
    /// Рисунок.
    Figure,
    /// Формула.
    Formula,
}

impl ObjectKind {
    /// Название вида для сообщений и дампа.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Section => "раздел",
            Self::Appendix => "приложение",
            Self::Table => "таблица",
            Self::Figure => "рисунок",
            Self::Formula => "формула",
        }
    }
}

/// Цель разрешённой ссылки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefTarget {
    /// Вид объекта.
    pub kind: ObjectKind,
    /// Текст, который подставляется вместо ссылки: `1.2`, `А`, `3`, `(1)`.
    pub text: String,
}

/// Склеивает текст строчных элементов — для сообщений и дампа.
pub fn plain_text(inlines: &[Inline<'_>]) -> String {
    let mut out = String::new();
    push_plain(inlines, &mut out);
    out
}

fn push_plain(inlines: &[Inline<'_>], out: &mut String) {
    for inline in inlines {
        match inline {
            Inline::Text(t) | Inline::Code(t) => out.push_str(t),
            Inline::Math(t) => {
                out.push('$');
                out.push_str(t);
                out.push('$');
            }
            Inline::Emph(c) | Inline::Strong(c) | Inline::Sub(c) | Inline::Sup(c) => {
                push_plain(c, out);
            }
            Inline::Link { content, .. } => push_plain(content, out),
            Inline::Ref(r) => match &r.target {
                Some(t) => out.push_str(&t.text),
                None => {
                    out.push('@');
                    out.push_str(r.label.as_str());
                }
            },
            Inline::FootnoteRef(name) => {
                out.push_str("[^");
                out.push_str(name);
                out.push(']');
            }
            Inline::SoftBreak | Inline::HardBreak => out.push(' '),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_number_display() {
        let n = |appendix, parts: &[u32]| SectionNumber {
            appendix,
            parts: parts.to_vec(),
        };
        assert_eq!(n(None, &[3, 2, 1]).to_string(), "3.2.1");
        let a = Some(AppendixDesignation::Cyrillic('Б'));
        assert_eq!(n(a, &[]).to_string(), "Б");
        assert_eq!(n(a, &[4, 1]).to_string(), "Б.4.1");
    }

    #[test]
    fn object_number_display() {
        let n = |prefix: Option<&str>, seq| ObjectNumber {
            prefix: prefix.map(str::to_owned),
            seq,
        };
        assert_eq!(n(None, 3).to_string(), "3");
        assert_eq!(n(Some("2"), 1).to_string(), "2.1");
        assert_eq!(n(Some("В"), 1).to_string(), "В.1");
    }
}
