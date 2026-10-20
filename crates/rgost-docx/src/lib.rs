//! Обмен с Word и LibreOffice через `.docx` — PRD, 6.7, M7.
//!
//! Экспорт: пакет пишется вручную, WordprocessingML в zip. Оформление — стилями
//! по профилю ГОСТ ([`styles`]), тело — [`body`], рамка и основные надписи —
//! колонтитулами ([`frame`]). Импорт — [`import()`]: структура и текст из
//! чужого `.docx` в исходник rgost.

mod body;
mod frame;
mod import;
mod styles;
mod xml;

use std::borrow::Cow;
use std::io::{Cursor, Write};
use std::path::Path;

use rgost_core::Profile;
use rgost_core::diag::Diagnostic;
use rgost_core::ir::Document;
use zip::write::SimpleFileOptions;

pub use body::image_size;
pub use import::{ImportError, Imported, import};

/// Ошибка экспорта.
#[derive(Debug, thiserror::Error)]
#[error("не удалось собрать .docx: {0}")]
pub struct ExportError(#[from] zip::result::ZipError);

/// Результат экспорта.
pub struct Exported {
    /// Содержимое `.docx`.
    pub bytes: Vec<u8>,
    /// Что не перенеслось или перенеслось упрощённо.
    pub diagnostics: Vec<Diagnostic>,
}

const W_NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing""#;

/// Собирает `.docx`; `root` — каталог исходника (для изображений).
pub fn export(doc: &Document<'_>, profile: &Profile, root: &Path) -> Result<Exported, ExportError> {
    let body = body::body(doc, profile, root);
    let layout = &doc.meta.layout;
    let frame = layout.frame.unwrap_or(true);
    let title_page = layout.title_page.unwrap_or(true);
    let (year, ..) = rgost_core::date::today();

    let (left, right, top, bottom) = portrait_margins(profile, frame);
    let pg = format!(
        r#"<w:pgSz w:w="{}" w:h="{}"/><w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="{}" w:footer="{}" w:gutter="0"/>"#,
        xml::tw(profile.page.width.0),
        xml::tw(profile.page.height.0),
        xml::tw(top),
        xml::tw(right),
        xml::tw(bottom),
        xml::tw(left),
        xml::tw(5.0),
        xml::tw(if frame { 5.0 } else { 10.0 }),
    );
    let footnote_pr = r#"<w:footnotePr><w:numRestart w:val="eachPage"/></w:footnotePr>"#;
    let refs = if frame {
        r#"<w:headerReference w:type="default" r:id="rIdHeader"/><w:headerReference w:type="first" r:id="rIdHeader"/><w:footerReference w:type="default" r:id="rIdFooter2a"/><w:footerReference w:type="first" r:id="rIdFooter2"/>"#
    } else {
        r#"<w:footerReference w:type="default" r:id="rIdFooterNum"/>"#
    };
    let title_pg = if frame { "<w:titlePg/>" } else { "" };
    // Альбомный раздел: лист повёрнут по часовой стрелке — подшивка сверху,
    // место основной надписи слева (рамка — в своём колонтитуле, без надписи).
    let pg_land = format!(
        r#"<w:pgSz w:w="{}" w:h="{}" w:orient="landscape"/><w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="{}" w:footer="{}" w:gutter="0"/>"#,
        xml::tw(profile.page.height.0),
        xml::tw(profile.page.width.0),
        xml::tw(left),
        xml::tw(top),
        xml::tw(right),
        xml::tw(bottom),
        xml::tw(5.0),
        xml::tw(if frame { 5.0 } else { 10.0 }),
    );
    let refs_land = if frame {
        r#"<w:headerReference w:type="default" r:id="rIdHeaderLand"/><w:footerReference w:type="default" r:id="rIdFooterLand"/>"#
    } else {
        refs
    };

    let mut document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document {W_NS}><w:body>"#
    );
    if title_page {
        document.push_str(&frame::title_page(&doc.meta, year, frame));
        // Титульный лист — отдельный раздел без рамки и колонтитулов.
        document.push_str(&format!(
            r#"<w:p><w:pPr><w:sectPr><w:footnotePr><w:numRestart w:val="eachPage"/></w:footnotePr>{pg}</w:sectPr></w:pPr></w:p>"#
        ));
    }
    // Разделы тела: книжные и альбомные по маркерам. «Особый первый лист»
    // (форма 2) — только у первого раздела, дальше — форма 2а.
    let portrait = |first: bool| {
        let title_pg = if first { title_pg } else { "" };
        format!("<w:sectPr>{refs}{footnote_pr}{pg}{title_pg}</w:sectPr>")
    };
    let landscape = format!("<w:sectPr>{refs_land}{footnote_pr}{pg_land}</w:sectPr>");
    let mut first = true;
    let mut rest = body.xml.as_str();
    while let Some(at) = rest.find(body::LANDSCAPE_START) {
        document.push_str(&rest[..at]);
        document.push_str(&format!("<w:p><w:pPr>{}</w:pPr></w:p>", portrait(first)));
        first = false;
        rest = &rest[at + body::LANDSCAPE_START.len()..];
        let end = rest.find(body::LANDSCAPE_END).unwrap_or(rest.len());
        document.push_str(&rest[..end]);
        document.push_str(&format!("<w:p><w:pPr>{landscape}</w:pPr></w:p>"));
        rest = rest.get(end + body::LANDSCAPE_END.len()..).unwrap_or("");
    }
    document.push_str(rest);
    document.push_str(&format!("{}</w:body></w:document>", portrait(first)));

    let mut parts: Vec<(String, Cow<'_, [u8]>)> = vec![
        (
            "[Content_Types].xml".into(),
            Cow::Owned(content_types(frame, body.landscape, &body.media).into_bytes()),
        ),
        (
            "_rels/.rels".into(),
            Cow::Owned(ROOT_RELS.as_bytes().to_vec()),
        ),
        (
            "docProps/core.xml".into(),
            Cow::Owned(core(doc).into_bytes()),
        ),
        (
            "word/document.xml".into(),
            Cow::Owned(document.into_bytes()),
        ),
        (
            "word/_rels/document.xml.rels".into(),
            Cow::Owned(document_rels(frame, body.landscape, &body.media).into_bytes()),
        ),
        (
            "word/styles.xml".into(),
            Cow::Owned(styles::styles(profile).into_bytes()),
        ),
        (
            "word/fontTable.xml".into(),
            Cow::Owned(styles::font_table().into_bytes()),
        ),
        (
            "word/settings.xml".into(),
            Cow::Owned(SETTINGS.as_bytes().to_vec()),
        ),
        (
            "word/footnotes.xml".into(),
            Cow::Owned(footnotes(&body.footnotes).into_bytes()),
        ),
    ];
    if frame {
        parts.push((
            "word/header1.xml".into(),
            Cow::Owned(frame::header_with_frame().into_bytes()),
        ));
        parts.push((
            "word/footer1.xml".into(),
            Cow::Owned(frame::footer_form(&doc.meta, true).into_bytes()),
        ));
        parts.push((
            "word/footer2.xml".into(),
            Cow::Owned(frame::footer_form(&doc.meta, false).into_bytes()),
        ));
        if body.landscape {
            parts.push((
                "word/header2.xml".into(),
                Cow::Owned(frame::header_with_landscape_frame().into_bytes()),
            ));
            parts.push((
                "word/footer4.xml".into(),
                Cow::Owned(frame::footer_empty().into_bytes()),
            ));
        }
    } else {
        parts.push((
            "word/footer3.xml".into(),
            Cow::Owned(frame::footer_page_number().into_bytes()),
        ));
    }
    for m in &body.media {
        parts.push((format!("word/media/{}", m.name), Cow::Borrowed(&m.bytes)));
    }

    // Фиксированная дата у файлов архива — одинаковый вход даёт одинаковый .docx.
    let xml_options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());
    // Картинки уже сжаты (PNG, JPEG, GIF — свои или растр из SVG): deflate по ним
    // тратит время почти без выигрыша, а документ с десятком рисунков — сотни
    // миллисекунд. Word и LibreOffice принимают такие части без сжатия.
    let media_options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        let options = if name.starts_with("word/media/") {
            media_options
        } else {
            xml_options
        };
        zip.start_file(name, options)?;
        zip.write_all(&bytes).map_err(zip::result::ZipError::Io)?;
    }
    let bytes = zip.finish()?.into_inner();
    Ok(Exported {
        bytes,
        diagnostics: body.diagnostics,
    })
}

const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#;

const SETTINGS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:updateFields w:val="true"/><w:autoHyphenation/><w:defaultTabStop w:val="709"/><w:characterSpacingControl w:val="doNotCompress"/><w:footnotePr><w:footnote w:id="-1"/><w:footnote w:id="0"/></w:footnotePr><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#;

/// Поля книжного листа, мм: (левое, правое, верхнее, нижнее). С рамкой — от
/// рамки плюс отступ текста (п. 5.1.3); снизу — место под форму 2а, форма 2
/// выше — Word сам отодвинет текст на первом листе.
pub(crate) fn portrait_margins(profile: &Profile, frame: bool) -> (f64, f64, f64, f64) {
    if frame {
        let (f, t) = (&profile.frame, &profile.text);
        (
            f.left.0 + t.inset_horizontal.0,
            f.right.0 + t.inset_horizontal.0,
            f.top.0 + t.inset_vertical.0,
            f.bottom.0 + 15.0 + t.inset_vertical.0,
        )
    } else {
        let m = &profile.frameless;
        (m.left.0, m.right.0, m.top.0, m.bottom.0)
    }
}

fn content_types(frame: bool, landscape: bool, media: &[body::Media]) -> String {
    let mut overrides = String::from(
        r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/><Override PartName="/word/fontTable.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml"/><Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#,
    );
    let hdr = "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml";
    let ftr = "application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml";
    if frame {
        overrides.push_str(&format!(
            r#"<Override PartName="/word/header1.xml" ContentType="{hdr}"/><Override PartName="/word/footer1.xml" ContentType="{ftr}"/><Override PartName="/word/footer2.xml" ContentType="{ftr}"/>"#
        ));
        if landscape {
            overrides.push_str(&format!(
                r#"<Override PartName="/word/header2.xml" ContentType="{hdr}"/><Override PartName="/word/footer4.xml" ContentType="{ftr}"/>"#
            ));
        }
    } else {
        overrides.push_str(&format!(
            r#"<Override PartName="/word/footer3.xml" ContentType="{ftr}"/>"#
        ));
    }
    let mut defaults = String::from(
        r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#,
    );
    for (ext, mime) in [
        ("png", "image/png"),
        ("jpg", "image/jpeg"),
        ("gif", "image/gif"),
    ] {
        if media.iter().any(|m| m.name.ends_with(ext)) {
            defaults.push_str(&format!(
                r#"<Default Extension="{ext}" ContentType="{mime}"/>"#
            ));
        }
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">{defaults}{overrides}</Types>"#
    )
}

fn document_rels(frame: bool, landscape: bool, media: &[body::Media]) -> String {
    let base = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut rels = format!(
        r#"<Relationship Id="rIdStyles" Type="{base}/styles" Target="styles.xml"/><Relationship Id="rIdSettings" Type="{base}/settings" Target="settings.xml"/><Relationship Id="rIdFonts" Type="{base}/fontTable" Target="fontTable.xml"/><Relationship Id="rIdFootnotes" Type="{base}/footnotes" Target="footnotes.xml"/>"#
    );
    if frame {
        rels.push_str(&format!(
            r#"<Relationship Id="rIdHeader" Type="{base}/header" Target="header1.xml"/><Relationship Id="rIdFooter2" Type="{base}/footer" Target="footer1.xml"/><Relationship Id="rIdFooter2a" Type="{base}/footer" Target="footer2.xml"/>"#
        ));
        if landscape {
            rels.push_str(&format!(
                r#"<Relationship Id="rIdHeaderLand" Type="{base}/header" Target="header2.xml"/><Relationship Id="rIdFooterLand" Type="{base}/footer" Target="footer4.xml"/>"#
            ));
        }
    } else {
        rels.push_str(&format!(
            r#"<Relationship Id="rIdFooterNum" Type="{base}/footer" Target="footer3.xml"/>"#
        ));
    }
    for m in media {
        rels.push_str(&format!(
            r#"<Relationship Id="{}" Type="{base}/image" Target="media/{}"/>"#,
            m.rel_id, m.name
        ));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#
    )
}

fn footnotes(texts: &[String]) -> String {
    let mut x = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:footnotes {W_NS}><w:footnote w:type="separator" w:id="-1"><w:p><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/><w:ind w:firstLine="0"/></w:pPr><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/><w:ind w:firstLine="0"/></w:pPr><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>"#
    );
    let mark = r#"<w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteRef/></w:r>"#;
    for (i, text) in texts.iter().enumerate() {
        // Знак сноски — в начале первого абзаца её текста.
        let body = match text.find("</w:pPr>") {
            Some(at) => format!("{}{mark}{}", &text[..at + 8], &text[at + 8..]),
            None => format!(r#"<w:p><w:pPr><w:pStyle w:val="FootnoteText"/></w:pPr>{mark}</w:p>"#),
        };
        x.push_str(&format!(
            r#"<w:footnote w:id="{}">{body}</w:footnote>"#,
            i + 1
        ));
    }
    x.push_str("</w:footnotes>");
    x
}

fn core(doc: &Document<'_>) -> String {
    let title = doc
        .meta
        .document
        .title
        .as_deref()
        .map(xml::esc)
        .unwrap_or_default();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{title}</dc:title><dc:creator>rgost</dc:creator></cp:coreProperties>"#
    )
}
