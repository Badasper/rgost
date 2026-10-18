//! События pulldown-cmark → плоский список блоков IR.
//!
//! Заголовки здесь ещё не вложены в разделы, а подписи `Table: ...` ещё не
//! прикреплены к таблицам: это делают [`attach_captions`] и `tree::build`.

use std::borrow::Cow;
use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd};
use rgost_core::diag::{Allow, Diagnostic, Span};
use rgost_core::ir::{
    Block, CodeBlock, Figure, FigureWidth, Footnote, Formula, Inline, Label, List, ListItem,
    ListStyle, Paragraph, Table,
};

use crate::attrs::{self, Attrs};
use crate::refs;

/// Элемент плоского списка.
#[derive(Debug)]
pub enum Flat<'src> {
    /// Заголовок раздела.
    Heading(Heading<'src>),
    /// Готовый блок.
    Block(Block<'src>),
    /// Подпись `Table: ...`, ждущая свою таблицу.
    Caption(Caption<'src>),
}

#[derive(Debug)]
pub struct Heading<'src> {
    pub level: u8,
    pub title: Vec<Inline<'src>>,
    pub attrs: Attrs<'src>,
    pub span: Span,
}

#[derive(Debug)]
pub struct Caption<'src> {
    pub content: Vec<Inline<'src>>,
    pub label: Option<Label<'src>>,
    pub span: Span,
}

/// Предельная вложенность списков, цитат и выделений. Глубже содержимое
/// пропускается: такое бывает только в испорченном тексте, а рекурсивный
/// разбор, проверка и вёрстка на нём переполняют стек.
pub const MAX_DEPTH: usize = 32;

/// Префиксы строки-подписи таблицы.
const CAPTION_PREFIXES: [&str; 2] = ["Table:", "Таблица:"];

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
        | Options::ENABLE_MATH
        | Options::ENABLE_SUPERSCRIPT
        | Options::ENABLE_SUBSCRIPT
}

/// Результат разбора одного куска Markdown.
pub struct Converted<'src> {
    pub flats: Vec<Flat<'src>>,
    /// Текст front matter и его положение.
    pub metadata: Option<(Cow<'src, str>, Span)>,
    /// Директивы `<!-- rgost-allow: ... -->`.
    pub allows: Vec<Allow>,
}

/// Разбирает кусок Markdown, начинающийся в исходнике со смещения `offset`.
pub fn convert<'src>(
    text: &'src str,
    offset: usize,
    diags: &mut Vec<Diagnostic>,
) -> Converted<'src> {
    let mut conv = Converter {
        src: text,
        base: offset,
        events: Parser::new_ext(text, options())
            .into_offset_iter()
            .collect(),
        pos: 0,
        diags,
        metadata: None,
        allows: Vec::new(),
        list_depth: 0,
        depth: 0,
        too_deep: false,
        in_quote: false,
    };
    let flats = conv.blocks();
    Converted {
        flats,
        metadata: conv.metadata,
        allows: conv.allows,
    }
}

struct Converter<'src, 'd> {
    src: &'src str,
    base: usize,
    events: Vec<(Event<'src>, Range<usize>)>,
    pos: usize,
    diags: &'d mut Vec<Diagnostic>,
    metadata: Option<(Cow<'src, str>, Span)>,
    allows: Vec<Allow>,
    list_depth: usize,
    /// Текущая вложенность элементов — для [`MAX_DEPTH`].
    depth: usize,
    /// Предупреждение о вложенности уже выдано.
    too_deep: bool,
    /// Разбирается содержимое цитаты.
    in_quote: bool,
}

impl<'src> Converter<'src, '_> {
    fn peek(&self) -> Option<&Event<'src>> {
        self.events.get(self.pos).map(|(e, _)| e)
    }

    fn next(&mut self) -> Option<(Event<'src>, Span)> {
        let (event, range) = self.events.get(self.pos)?.clone();
        self.pos += 1;
        Some((event, self.span(range)))
    }

    fn span(&self, range: Range<usize>) -> Span {
        Span::from(range).shift(self.base)
    }

    fn warn(&mut self, code: &'static str, message: impl Into<String>, span: Span) {
        self.diags.push(Diagnostic::warning(code, message, span));
    }

    /// HTML: комментарии молча пропускаются (директивы rgost запоминаются),
    /// остальное — с предупреждением.
    fn html(&mut self, text: &str, span: Span) {
        let trimmed = text.trim();
        if trimmed.starts_with("<!--") && trimmed.ends_with("-->") {
            self.allows.extend(Allow::parse(trimmed, span));
        } else {
            self.warn("parse::html", "HTML пропущен", span);
        }
    }

    /// Разбирает вложенный элемент, уже открытый событием `Start`: `f` читает
    /// его содержимое вместе с `end`. Элемент глубже [`MAX_DEPTH`] пропускается
    /// целиком (`None`) с одним предупреждением на кусок документа.
    fn nested<T>(&mut self, end: TagEnd, span: Span, f: impl FnOnce(&mut Self) -> T) -> Option<T> {
        if self.depth >= MAX_DEPTH {
            if !std::mem::replace(&mut self.too_deep, true) {
                self.warn(
                    "parse::too-deep",
                    format!("вложенность глубже {MAX_DEPTH} уровней: содержимое пропущено"),
                    span,
                );
            }
            self.skip_to(end);
            return None;
        }
        self.depth += 1;
        let out = f(self);
        self.depth -= 1;
        Some(out)
    }

    /// Пропускает всё до закрывающего события `end` включительно.
    fn skip_to(&mut self, end: TagEnd) {
        let mut depth = 0usize;
        while let Some((event, _)) = self.next() {
            match event {
                Event::Start(tag) if tag.to_end() == end => depth += 1,
                Event::End(e) if e == end => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
    }

    /// Блоки до ближайшего закрывающего события (или до конца куска).
    fn blocks(&mut self) -> Vec<Flat<'src>> {
        let mut out = Vec::new();
        while let Some(event) = self.peek() {
            match event {
                Event::End(_) => {
                    self.pos += 1;
                    break;
                }
                e if is_inline(e) => {
                    // Содержимое элемента «тесного» списка идёт без абзаца.
                    let start = self.events[self.pos].1.start;
                    let content = self.inlines(None);
                    let stop = self.events[self.pos - 1].1.end;
                    out.push(Flat::Block(Block::Paragraph(Paragraph {
                        content,
                        span: self.span(start..stop),
                    })));
                }
                _ => {
                    let (event, span) = self.next().expect("peek вернул событие");
                    self.block(event, span, &mut out);
                }
            }
        }
        out
    }

    fn block(&mut self, event: Event<'src>, span: Span, out: &mut Vec<Flat<'src>>) {
        match event {
            Event::Start(Tag::Heading {
                level,
                id,
                classes,
                attrs,
            }) => {
                let title = self.inlines(Some(TagEnd::Heading(level)));
                let attrs = Attrs {
                    id: id.map(cow),
                    classes: classes.into_iter().map(cow).collect(),
                    pairs: attrs
                        .into_iter()
                        .map(|(k, v)| (cow(k), v.map(cow).unwrap_or_default()))
                        .collect(),
                };
                out.push(Flat::Heading(Heading {
                    level: level as u8,
                    title,
                    attrs,
                    span,
                }));
            }
            Event::Start(Tag::Paragraph) => out.push(self.paragraph(span)),
            Event::Start(Tag::List(start)) => {
                let ordered = start.is_some();
                if let Some(list) =
                    self.nested(TagEnd::List(ordered), span, |c| c.list(ordered, span))
                {
                    out.push(Flat::Block(Block::List(list)));
                }
            }
            Event::Start(Tag::Table(_)) => out.push(Flat::Block(Block::Table(self.table(span)))),
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .map(|l| Cow::Owned(l.to_owned())),
                    CodeBlockKind::Indented => None,
                };
                let text = self.text_until(TagEnd::CodeBlock);
                out.push(Flat::Block(Block::Code(CodeBlock { lang, text, span })));
            }
            Event::Start(Tag::FootnoteDefinition(name)) => {
                let Some(flats) = self.nested(TagEnd::FootnoteDefinition, span, Self::blocks)
                else {
                    return;
                };
                let blocks = plain(attach_captions(flats, self.diags), self.diags);
                out.push(Flat::Block(Block::Footnote(Footnote {
                    name: cow(name),
                    blocks,
                    span,
                })));
            }
            Event::Start(Tag::MetadataBlock(kind)) => {
                let text = self.text_until(TagEnd::MetadataBlock(kind));
                self.metadata = Some((text, span));
            }
            Event::Start(Tag::BlockQuote(kind)) => {
                // о вложенных цитатах достаточно сказать один раз
                let outer = !std::mem::replace(&mut self.in_quote, true);
                if outer {
                    self.warn(
                        "parse::blockquote",
                        "цитаты в ГОСТ Р 2.105-2019 не предусмотрены; для примечаний используйте `::: note`",
                        span,
                    );
                }
                let inner = self.nested(TagEnd::BlockQuote(kind), span, Self::blocks);
                self.in_quote = !outer;
                out.extend(inner.into_iter().flatten());
            }
            Event::Start(Tag::HtmlBlock) => {
                let text = self.text_until_html_end();
                self.html(&text, span);
            }
            Event::Start(tag) => {
                self.warn(
                    "parse::unsupported",
                    format!("элемент не поддерживается и пропущен: {tag:?}"),
                    span,
                );
                self.skip_to(tag.to_end());
            }
            Event::Rule => self.warn(
                "parse::unsupported",
                "горизонтальная линия не поддерживается и пропущена",
                span,
            ),
            Event::Html(text) => self.html(&text, span),
            other => self.warn(
                "parse::unsupported",
                format!("неожиданное событие пропущено: {other:?}"),
                span,
            ),
        }
    }

    /// Абзац: обычный, рисунок, формула или подпись таблицы.
    fn paragraph(&mut self, span: Span) -> Flat<'src> {
        let saved = self.pos;
        match self.peek() {
            Some(Event::Start(Tag::Image { .. })) => {
                if let Some(figure) = self.try_figure(span) {
                    return Flat::Block(Block::Figure(figure));
                }
            }
            Some(Event::DisplayMath(_)) => {
                if let Some(formula) = self.try_formula(span) {
                    return Flat::Block(Block::Formula(formula));
                }
            }
            _ => {}
        }
        self.pos = saved;
        let content = self.inlines(Some(TagEnd::Paragraph));
        match self.caption(content, span) {
            Ok(caption) => Flat::Caption(caption),
            Err(content) => Flat::Block(Block::Paragraph(Paragraph { content, span })),
        }
    }

    fn try_figure(&mut self, span: Span) -> Option<Figure<'src>> {
        let (Event::Start(Tag::Image { dest_url, .. }), _) = self.next()? else {
            return None;
        };
        let caption = self.inlines(Some(TagEnd::Image));
        let attrs = self.trailing_attrs()?;
        let width = attrs.as_ref().and_then(|a| a.get("width")).and_then(|w| {
            let parsed = FigureWidth::parse(w);
            if parsed.is_none() {
                self.diags.push(Diagnostic::error(
                    "parse::bad-attrs",
                    format!("ширина рисунка `{w}`: нужно `40%`, `60mm` или `6cm`"),
                    span,
                ));
            }
            parsed
        });
        Some(Figure {
            caption,
            src: cow(dest_url),
            label: attrs.and_then(|a| a.id.map(Label)),
            width,
            number: None,
            span,
        })
    }

    fn try_formula(&mut self, span: Span) -> Option<Formula<'src>> {
        let (Event::DisplayMath(tex), _) = self.next()? else {
            return None;
        };
        let label = self.trailing_attrs()?.and_then(|a| a.id.map(Label));
        Some(Formula {
            tex: Cow::Owned(tex.trim().to_owned()),
            label,
            number: None,
            span,
        })
    }

    /// Остаток абзаца после картинки или формулы: только пробелы и `{#метка}`.
    ///
    /// `None` — в абзаце есть что-то ещё, значит это не рисунок/формула.
    fn trailing_attrs(&mut self) -> Option<Option<attrs::Attrs<'src>>> {
        let mut text: Option<(Cow<'src, str>, Span)> = None;
        loop {
            let (event, span) = self.next()?;
            match event {
                Event::End(TagEnd::Paragraph) => break,
                Event::Text(t) => {
                    text = Some(match text {
                        None => (cow(t), span),
                        Some((prev, s)) => (Cow::Owned(format!("{prev}{t}")), s),
                    });
                }
                Event::SoftBreak => {}
                _ => return None,
            }
        }
        let Some((text, span)) = text else {
            return Some(None);
        };
        if text.trim().is_empty() {
            return Some(None);
        }
        match attrs::split_trailing(&text) {
            Some((0, Ok(attrs))) => Some(Some(attrs)),
            Some((0, Err(msg))) => {
                self.diags
                    .push(Diagnostic::error("parse::bad-attrs", msg, span));
                Some(None)
            }
            _ => None,
        }
    }

    /// Абзац `Table: Наименование {#tbl:x}` → подпись; иначе возвращает содержимое назад.
    fn caption(
        &mut self,
        mut content: Vec<Inline<'src>>,
        span: Span,
    ) -> Result<Caption<'src>, Vec<Inline<'src>>> {
        let Some(Inline::Text(first)) = content.first() else {
            return Err(content);
        };
        let Some(prefix) = CAPTION_PREFIXES.iter().find(|p| first.starts_with(*p)) else {
            return Err(content);
        };
        let rest = attrs::sub_cow(first, prefix.len()..first.len());
        let rest_trimmed = rest.trim_start().len();
        let rest = attrs::sub_cow(&rest, rest.len() - rest_trimmed..rest.len());
        if rest.is_empty() {
            content.remove(0);
        } else {
            content[0] = Inline::Text(rest);
        }

        let mut label = None;
        if let Some(Inline::Text(last)) = content.last() {
            match attrs::split_trailing(last) {
                Some((before, Ok(attrs))) => {
                    label = attrs.id.map(Label);
                    let kept = attrs::sub_cow(last, 0..before);
                    if kept.is_empty() {
                        content.pop();
                    } else {
                        *content.last_mut().expect("есть последний") = Inline::Text(kept);
                    }
                }
                Some((_, Err(msg))) => {
                    self.diags
                        .push(Diagnostic::error("parse::bad-attrs", msg, span));
                }
                None => {}
            }
        }
        Ok(Caption {
            content,
            label,
            span,
        })
    }

    fn list(&mut self, ordered: bool, span: Span) -> List<'src> {
        let style = match (ordered, self.list_depth) {
            (false, _) => ListStyle::Hyphen,
            (true, 0) => ListStyle::Letters,
            (true, _) => ListStyle::Numbers,
        };
        self.list_depth += 1;
        let mut items = Vec::new();
        while let Some((event, item_span)) = self.next() {
            match event {
                Event::Start(Tag::Item) => {
                    let Some(flats) = self.nested(TagEnd::Item, item_span, Self::blocks) else {
                        continue;
                    };
                    let flats = attach_captions(flats, self.diags);
                    items.push(ListItem {
                        marker: None,
                        blocks: plain(flats, self.diags),
                    });
                }
                Event::End(TagEnd::List(_)) => break,
                _ => {}
            }
        }
        self.list_depth -= 1;
        List { style, items, span }
    }

    fn table(&mut self, span: Span) -> Table<'src> {
        let mut header = Vec::new();
        let mut rows = Vec::new();
        while let Some((event, _)) = self.next() {
            match event {
                Event::Start(Tag::TableHead) => header = self.cells(TagEnd::TableHead),
                Event::Start(Tag::TableRow) => rows.push(self.cells(TagEnd::TableRow)),
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        Table {
            caption: None,
            label: None,
            number: None,
            header,
            rows,
            span,
        }
    }

    fn cells(&mut self, end: TagEnd) -> Vec<Vec<Inline<'src>>> {
        let mut cells = Vec::new();
        while let Some((event, _)) = self.next() {
            match event {
                Event::Start(Tag::TableCell) => cells.push(self.inlines(Some(TagEnd::TableCell))),
                Event::End(e) if e == end => break,
                _ => {}
            }
        }
        cells
    }

    /// Содержимое HTML-блока до его конца.
    fn text_until_html_end(&mut self) -> String {
        let mut text = String::new();
        while let Some((event, _)) = self.next() {
            match event {
                Event::Html(t) | Event::Text(t) => text.push_str(&t),
                Event::End(TagEnd::HtmlBlock) => break,
                _ => {}
            }
        }
        text
    }

    /// Текст до закрывающего события (код, метаданные).
    fn text_until(&mut self, end: TagEnd) -> Cow<'src, str> {
        let mut text: Option<Cow<'src, str>> = None;
        while let Some((event, _)) = self.next() {
            match event {
                Event::Text(t) => {
                    text = Some(match text {
                        None => cow(t),
                        Some(prev) => Cow::Owned(format!("{prev}{t}")),
                    });
                }
                Event::End(e) if e == end => break,
                _ => {}
            }
        }
        text.unwrap_or_default()
    }

    /// Строчные элементы до `end`; без `end` — пока идут строчные события.
    fn inlines(&mut self, end: Option<TagEnd>) -> Vec<Inline<'src>> {
        let mut out = Vec::new();
        let mut pending: Option<PendingText<'src>> = None;
        loop {
            match self.peek() {
                None => break,
                Some(Event::End(e)) if Some(*e) == end => {
                    self.pos += 1;
                    break;
                }
                Some(e) if end.is_none() && !is_inline(e) => break,
                _ => {}
            }
            let (event, range) = self.events[self.pos].clone();
            self.pos += 1;
            if let Event::Text(t) = event {
                pending = Some(self.push_text(pending, t, range));
                continue;
            }
            if let Some(p) = pending.take() {
                self.flush(p, &mut out);
            }
            let span = self.span(range);
            match event {
                Event::Code(t) => out.push(Inline::Code(cow(t))),
                Event::InlineMath(t) | Event::DisplayMath(t) => out.push(Inline::Math(cow(t))),
                Event::SoftBreak => out.push(Inline::SoftBreak),
                Event::HardBreak => out.push(Inline::HardBreak),
                Event::FootnoteReference(name) => out.push(Inline::FootnoteRef(cow(name))),
                Event::Start(Tag::Emphasis) => {
                    out.extend(
                        self.nested_inlines(TagEnd::Emphasis, span)
                            .map(Inline::Emph),
                    );
                }
                Event::Start(Tag::Strong) => {
                    out.extend(
                        self.nested_inlines(TagEnd::Strong, span)
                            .map(Inline::Strong),
                    );
                }
                Event::Start(Tag::Superscript) => {
                    out.extend(
                        self.nested_inlines(TagEnd::Superscript, span)
                            .map(Inline::Sup),
                    );
                }
                Event::Start(Tag::Subscript) => {
                    out.extend(
                        self.nested_inlines(TagEnd::Subscript, span)
                            .map(Inline::Sub),
                    );
                }
                Event::Start(Tag::Link { dest_url, .. }) => {
                    if let Some(content) = self.nested_inlines(TagEnd::Link, span) {
                        out.push(Inline::Link {
                            url: cow(dest_url),
                            content,
                        });
                    }
                }
                Event::Start(Tag::Image { .. }) => {
                    self.warn(
                        "parse::inline-image",
                        "картинка внутри текста не поддерживается: вынесите её в отдельный абзац",
                        span,
                    );
                    out.extend(
                        self.nested_inlines(TagEnd::Image, span)
                            .into_iter()
                            .flatten(),
                    );
                }
                Event::InlineHtml(text) => self.html(&text, span),
                Event::Start(tag) => {
                    self.warn(
                        "parse::unsupported",
                        format!("элемент не поддерживается и пропущен: {tag:?}"),
                        span,
                    );
                    self.skip_to(tag.to_end());
                }
                _ => {}
            }
        }
        if let Some(p) = pending {
            self.flush(p, &mut out);
        }
        out
    }

    /// Строчные элементы внутри выделения, ссылки и т. п. до `end`.
    fn nested_inlines(&mut self, end: TagEnd, span: Span) -> Option<Vec<Inline<'src>>> {
        self.nested(end, span, |c| c.inlines(Some(end)))
    }

    /// Добавляет текстовое событие к накопленному тексту.
    ///
    /// pulldown-cmark дробит текст на несколько событий. Соседние куски,
    /// байт в байт совпадающие с исходником, склеиваются в одну заимствованную
    /// строку; иначе — в собственную.
    fn push_text(
        &self,
        pending: Option<PendingText<'src>>,
        t: CowStr<'src>,
        range: Range<usize>,
    ) -> PendingText<'src> {
        let exact = matches!(t, CowStr::Borrowed(_)) && self.src.get(range.clone()) == Some(&t);
        match pending {
            None => PendingText {
                text: cow(t),
                range,
                exact,
            },
            Some(p) if p.exact && exact && p.range.end == range.start => PendingText {
                text: Cow::Borrowed(&self.src[p.range.start..range.end]),
                range: p.range.start..range.end,
                exact: true,
            },
            Some(p) => PendingText {
                text: Cow::Owned(format!("{}{}", p.text, t)),
                range: p.range.start..range.end,
                exact: false,
            },
        }
    }

    fn flush(&self, p: PendingText<'src>, out: &mut Vec<Inline<'src>>) {
        refs::split(p.text, self.span(p.range), p.exact, out);
    }
}

struct PendingText<'src> {
    text: Cow<'src, str>,
    range: Range<usize>,
    exact: bool,
}

fn cow(s: CowStr<'_>) -> Cow<'_, str> {
    match s {
        CowStr::Borrowed(b) => Cow::Borrowed(b),
        other => Cow::Owned(other.into_string()),
    }
}

fn is_inline(e: &Event<'_>) -> bool {
    match e {
        Event::Text(_)
        | Event::Code(_)
        | Event::InlineMath(_)
        | Event::InlineHtml(_)
        | Event::FootnoteReference(_)
        | Event::SoftBreak
        | Event::HardBreak
        | Event::TaskListMarker(_) => true,
        Event::Start(tag) => matches!(
            tag,
            Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Superscript
                | Tag::Subscript
                | Tag::Link { .. }
                | Tag::Image { .. }
        ),
        _ => false,
    }
}

/// Прикрепляет подписи `Table: ...` к соседним таблицам (сначала к следующей).
pub fn attach_captions<'src>(
    flats: Vec<Flat<'src>>,
    diags: &mut Vec<Diagnostic>,
) -> Vec<Flat<'src>> {
    let mut out: Vec<Flat<'src>> = Vec::with_capacity(flats.len());
    let mut iter = flats.into_iter().peekable();
    while let Some(flat) = iter.next() {
        let Flat::Caption(caption) = flat else {
            out.push(flat);
            continue;
        };
        let target = match iter.peek_mut() {
            Some(Flat::Block(Block::Table(t))) if t.caption.is_none() => Some(t),
            _ => match out.last_mut() {
                Some(Flat::Block(Block::Table(t))) if t.caption.is_none() => Some(t),
                _ => None,
            },
        };
        match target {
            Some(table) => {
                table.caption = Some(caption.content);
                table.label = caption.label;
                // Таблица в исходнике начинается с подписи (или кончается ею).
                table.span = Span::new(
                    table.span.start.min(caption.span.start),
                    table.span.end.max(caption.span.end),
                );
            }
            None => {
                diags.push(Diagnostic::warning(
                    "parse::orphan-caption",
                    "подпись `Table:` не стоит рядом с таблицей",
                    caption.span,
                ));
                out.push(Flat::Block(Block::Paragraph(Paragraph {
                    content: caption.content,
                    span: caption.span,
                })));
            }
        }
    }
    out
}

/// Блоки без заголовков: внутри списков, примечаний и сносок разделов не бывает.
pub fn plain<'src>(flats: Vec<Flat<'src>>, diags: &mut Vec<Diagnostic>) -> Vec<Block<'src>> {
    flats
        .into_iter()
        .map(|flat| match flat {
            Flat::Block(b) => b,
            Flat::Heading(h) => {
                diags.push(Diagnostic::warning(
                    "parse::nested-heading",
                    "заголовок внутри списка или блока `:::` превращён в абзац",
                    h.span,
                ));
                Block::Paragraph(Paragraph {
                    content: h.title,
                    span: h.span,
                })
            }
            Flat::Caption(c) => Block::Paragraph(Paragraph {
                content: c.content,
                span: c.span,
            }),
        })
        .collect()
}
