//! Разбор Markdown с Pandoc-расширениями в IR документа.
//!
//! Конвейер:
//! 1. [`divs`] режет исходник на куски Markdown и блоки `:::`;
//! 2. [`convert`] переводит события pulldown-cmark каждого куска в плоский
//!    список блоков, подписи `Table:` прикрепляются к таблицам;
//! 3. [`tree`] вкладывает блоки в разделы по уровням заголовков.
//!
//! Номера и ссылки парсер не заполняет — это делает `rgost_core::numbering`.

mod attrs;
mod convert;
mod divs;
mod refs;
mod tree;

use rgost_core::diag::{Allow, Diagnostic, Span};
use rgost_core::ir::{Block, Container, Document, Inline};
use rgost_core::metadata::Metadata;

use convert::{Flat, attach_captions, plain};
use divs::Segment;

/// Метка порядка байтов.
const BOM: char = '\u{feff}';

/// Результат разбора.
#[derive(Debug)]
pub struct Parsed<'src> {
    /// Документ без номеров.
    pub document: Document<'src>,
    /// Ошибки и предупреждения разбора.
    pub diagnostics: Vec<Diagnostic>,
    /// Директивы `<!-- rgost-allow: ... -->`.
    pub allows: Vec<Allow>,
}

/// Разбирает исходник документа.
pub fn parse(src: &str) -> Parsed<'_> {
    let mut diags = Vec::new();
    let mut metadata = None;
    let mut allows = Vec::new();
    // BOM в начале файла (так сохраняет Блокнот Windows) — не часть текста,
    // иначе за ним не узнаются метаданные `+++`.
    let start = if src.starts_with(BOM) {
        BOM.len_utf8()
    } else {
        0
    };
    let segments = divs::split(src, start, &mut diags);
    let flats = flatten(segments, start, &mut metadata, &mut allows, &mut diags);
    let flats = attach_captions(flats, &mut diags);
    let body = tree::build(flats, &mut diags);

    let meta = match metadata {
        None => Metadata::default(),
        Some((text, span)) => toml::from_str::<Metadata>(&text).unwrap_or_else(|err| {
            let span = err
                .span()
                .and_then(|r| metadata_error_span(src, span, &text, r))
                .unwrap_or(span);
            diags.push(Diagnostic::error(
                "parse::metadata",
                format!("ошибка в метаданных: {}", err.message()),
                span,
            ));
            Metadata::default()
        }),
    };

    Parsed {
        document: Document { meta, body },
        diagnostics: diags,
        allows,
    }
}

/// Место ошибки TOML в исходнике. Текст метаданных начинается со строки после
/// `+++`; pulldown-cmark отдаёт его с `\r\n`, заменёнными на `\n`, поэтому
/// смещения переводятся обратно. `None` — текст не сопоставился с исходником,
/// тогда ошибка указывает на весь блок.
fn metadata_error_span(
    src: &str,
    block: Span,
    text: &str,
    err: std::ops::Range<usize>,
) -> Option<Span> {
    let rest = src.get(block.start..block.end)?;
    let first_line = rest.find(['\n', '\r'])?;
    let eol = if rest[first_line..].starts_with("\r\n") {
        2
    } else {
        1
    };
    let body = &rest[first_line + eol..];
    let base = block.start + first_line + eol;
    let span = Span::new(
        base + source_offset(body, text, err.start)?,
        base + source_offset(body, text, err.end)?,
    );
    (src.is_char_boundary(span.start) && src.is_char_boundary(span.end)).then_some(span)
}

/// Смещение в `source`, соответствующее смещению `at` в `text` — копии
/// `source`, где `\r\n` заменены на `\n`.
fn source_offset(source: &str, text: &str, at: usize) -> Option<usize> {
    let (s, t) = (source.as_bytes(), text.as_bytes());
    let (mut i, mut j) = (0, 0);
    while j < at {
        match (s.get(i)?, t.get(j)?) {
            (a, b) if a == b => j += 1,
            (b'\r', b'\n') => {}
            _ => return None,
        }
        i += 1;
    }
    Some(i)
}

type RawMetadata<'src> = Option<(std::borrow::Cow<'src, str>, Span)>;

/// `start` — где начинается текст документа (после BOM): только там
/// допускаются метаданные.
fn flatten<'src>(
    segments: Vec<Segment<'src>>,
    start: usize,
    metadata: &mut RawMetadata<'src>,
    allows: &mut Vec<Allow>,
    diags: &mut Vec<Diagnostic>,
) -> Vec<Flat<'src>> {
    let mut out = Vec::new();
    for segment in segments {
        match segment {
            Segment::Markdown { text, offset } => {
                let converted = convert::convert(text, offset, diags);
                allows.extend(converted.allows);
                if let Some(meta) = converted.metadata {
                    if offset == start && metadata.is_none() {
                        *metadata = Some(meta);
                    } else {
                        diags.push(Diagnostic::warning(
                            "parse::metadata-position",
                            "метаданные `+++` допускаются только в начале документа",
                            meta.1,
                        ));
                    }
                }
                out.extend(converted.flats.into_iter().map(page_break));
            }
            Segment::Div {
                class,
                children,
                span,
            } => {
                let inner =
                    attach_captions(flatten(children, start, metadata, allows, diags), diags);
                let children = plain(inner, diags);
                let container = Container { children, span };
                match class {
                    Some("note") => out.push(Flat::Block(Block::Note(container))),
                    Some("where") => out.push(Flat::Block(Block::Where(container))),
                    Some("landscape") => out.push(Flat::Block(Block::Landscape(container))),
                    other => {
                        diags.push(Diagnostic::warning(
                            "parse::unknown-div",
                            format!(
                                "неизвестный блок `::: {}`: поддерживаются note, where и landscape",
                                other.unwrap_or("")
                            ),
                            span,
                        ));
                        out.extend(container.children.into_iter().map(Flat::Block));
                    }
                }
            }
        }
    }
    out
}

/// Абзац из одной команды `\newpage` (или `\pagebreak`) — разрыв страницы.
fn page_break(flat: Flat<'_>) -> Flat<'_> {
    match flat {
        Flat::Block(Block::Paragraph(p))
            if matches!(
                p.content.as_slice(),
                [Inline::Text(t)] if matches!(t.trim(), "\\newpage" | "\\pagebreak")
            ) =>
        {
            Flat::Block(Block::PageBreak(p.span))
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landscape_div_and_page_break() {
        let src = "# Раздел\n\nТекст.\n\n\\newpage\n\n::: landscape\nШирокая таблица.\n:::\n";
        let parsed = parse(src);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let Block::Section(s) = &parsed.document.body[0] else {
            panic!("раздел")
        };
        assert!(
            matches!(s.children[1], Block::PageBreak(_)),
            "{:?}",
            s.children[1]
        );
        assert!(
            matches!(&s.children[2], Block::Landscape(c) if c.children.len() == 1),
            "{:?}",
            s.children[2]
        );
    }

    const META: &str = "+++\n[document]\ntitle = \"Т\"\n+++\n\n# Раздел\n";

    #[test]
    fn metadata_after_bom() {
        let src = format!("{BOM}{META}");
        let parsed = parse(&src);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        assert_eq!(parsed.document.meta.document.title.as_deref(), Some("Т"));
    }

    #[test]
    fn metadata_error_points_inside_crlf_block() {
        let src = "+++\r\n[document]\r\ntitle = \"незакрытая\r\n+++\r\n";
        let d = &parse(src).diagnostics[0];
        assert_eq!(d.code, "parse::metadata");
        assert!(src.is_char_boundary(d.span.start) && src.is_char_boundary(d.span.end));
        assert!(
            d.span.start >= "+++\r\n[document]\r\n".len(),
            "{:?}",
            d.span
        );
    }
}
