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
use rgost_core::ir::{Block, Container, Document};
use rgost_core::metadata::Metadata;

use convert::{Flat, attach_captions, plain};
use divs::Segment;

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
    let segments = divs::split(src, &mut diags);
    let flats = flatten(segments, &mut metadata, &mut allows, &mut diags);
    let flats = attach_captions(flats, &mut diags);
    let body = tree::build(flats, &mut diags);

    let meta = match metadata {
        None => Metadata::default(),
        Some((text, span)) => toml::from_str::<Metadata>(&text).unwrap_or_else(|err| {
            let span = err
                .span()
                .map(|r| Span::from(r).shift(span.start + "+++\n".len()))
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

type RawMetadata<'src> = Option<(std::borrow::Cow<'src, str>, Span)>;

fn flatten<'src>(
    segments: Vec<Segment<'src>>,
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
                    if offset == 0 && metadata.is_none() {
                        *metadata = Some(meta);
                    } else {
                        diags.push(Diagnostic::warning(
                            "parse::metadata-position",
                            "метаданные `+++` допускаются только в начале документа",
                            meta.1,
                        ));
                    }
                }
                out.extend(converted.flats);
            }
            Segment::Div {
                class,
                children,
                span,
            } => {
                let inner = attach_captions(flatten(children, metadata, allows, diags), diags);
                let children = plain(inner, diags);
                let container = Container { children, span };
                match class {
                    Some("note") => out.push(Flat::Block(Block::Note(container))),
                    Some("where") => out.push(Flat::Block(Block::Where(container))),
                    other => {
                        diags.push(Diagnostic::warning(
                            "parse::unknown-div",
                            format!(
                                "неизвестный блок `::: {}`: поддерживаются note и where",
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
