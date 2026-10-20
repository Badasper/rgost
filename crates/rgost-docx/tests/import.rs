//! Импорт `.docx`: круговой тест на эталоне (FR-37) и «чужой» документ в духе
//! русского Word — ручные номера, стили с id «1», «2», нумерация списков,
//! формула редактора Word, титульный лист и основная надпись в колонтитуле.

use std::io::{Cursor, Write};
use std::path::Path;

use rgost_core::Profile;
use rgost_core::ir::{Block, Document, Inline};
use rgost_core::numbering;

fn parse(src: &str) -> (Document<'_>, Vec<String>) {
    let mut parsed = rgost_parse::parse(src);
    let mut diags = parsed.diagnostics;
    diags.extend(numbering::number(&mut parsed.document, &Profile::default()));
    let messages = diags
        .into_iter()
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect();
    (parsed.document, messages)
}

/// Текст строк без меток и имён файлов: то, что видит читатель.
fn inline(items: &[Inline<'_>]) -> String {
    let mut out = String::new();
    for i in items {
        match i {
            Inline::Text(t) => out.push_str(t),
            Inline::Emph(c) => out.push_str(&format!("*{}*", inline(c))),
            Inline::Strong(c) => out.push_str(&format!("**{}**", inline(c))),
            Inline::Sub(c) => out.push_str(&format!("~{}~", inline(c))),
            Inline::Sup(c) => out.push_str(&format!("^{}^", inline(c))),
            Inline::Code(t) => out.push_str(&format!("`{t}`")),
            Inline::Math(t) => out.push_str(&format!("${}$", t.trim())),
            Inline::Link { content, .. } => out.push_str(&inline(content)),
            Inline::Ref(r) => out.push_str(
                &r.target
                    .as_ref()
                    .map(|t| t.text.clone())
                    .unwrap_or_default(),
            ),
            Inline::FootnoteRef(_) => out.push_str("[сноска]"),
            Inline::SoftBreak | Inline::HardBreak => out.push(' '),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn summary(blocks: &[Block<'_>], out: &mut Vec<String>, notes: &mut Vec<String>) {
    for b in blocks {
        match b {
            Block::Section(s) => {
                out.push(format!(
                    "раздел {} «{}» {:?}",
                    s.number.as_ref().map(|n| n.to_string()).unwrap_or_default(),
                    inline(&s.title),
                    s.kind
                ));
                summary(&s.children, out, notes);
            }
            Block::Paragraph(p) => out.push(format!("абзац: {}", inline(&p.content))),
            Block::List(l) => {
                for item in &l.items {
                    out.push(format!("пункт {}", item.marker.as_deref().unwrap_or("")));
                    summary(&item.blocks, out, notes);
                }
            }
            Block::Table(t) => {
                out.push(format!(
                    "таблица {} «{}»",
                    t.number.as_ref().map(|n| n.to_string()).unwrap_or_default(),
                    t.caption.as_deref().map(inline).unwrap_or_default()
                ));
                out.push(format!(
                    "  головка: {:?}",
                    t.header.iter().map(|c| inline(c)).collect::<Vec<_>>()
                ));
                for row in &t.rows {
                    out.push(format!(
                        "  строка: {:?}",
                        row.iter().map(|c| inline(c)).collect::<Vec<_>>()
                    ));
                }
            }
            Block::Figure(f) => out.push(format!(
                "рисунок {} «{}»",
                f.number.as_ref().map(|n| n.to_string()).unwrap_or_default(),
                inline(&f.caption)
            )),
            Block::Formula(f) => out.push(format!(
                "формула ({}) {}",
                f.number.as_ref().map(|n| n.to_string()).unwrap_or_default(),
                f.tex.split_whitespace().collect::<Vec<_>>().join(" ")
            )),
            Block::Note(c) => {
                out.push("примечание".into());
                summary(&c.children, out, notes);
            }
            Block::Where(c) => {
                out.push("пояснения".into());
                summary(&c.children, out, notes);
            }
            Block::Landscape(c) => {
                out.push("альбомные листы".into());
                summary(&c.children, out, notes);
            }
            Block::PageBreak(_) => out.push("разрыв страницы".into()),
            Block::Code(c) => out.push(format!("код: {}", c.text.trim())),
            Block::Footnote(f) => {
                let mut text = Vec::new();
                summary(&f.blocks, &mut text, &mut Vec::new());
                notes.push(text.join(" "));
            }
        }
    }
}

fn describe(doc: &Document<'_>) -> Vec<String> {
    let mut out = Vec::new();
    let mut notes = Vec::new();
    summary(&doc.body, &mut out, &mut notes);
    out.extend(notes.into_iter().map(|n| format!("сноска: {n}")));
    let d = &doc.meta.document;
    out.push(format!(
        "метаданные: {:?} {:?} {:?} {:?}",
        d.designation, d.title, d.subtitle, d.organization
    ));
    out.push(format!("подписи: {:?}", doc.meta.signatures));
    out
}

/// FR-37: эталон → .docx → импорт даёт тот же документ с точностью до меток
/// и имён файлов рисунков (их rgost при экспорте переименовывает).
#[test]
fn export_then_import_keeps_document() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/reference");
    let src = std::fs::read_to_string(root.join("document.md")).unwrap();
    let (original, _) = parse(&src);
    let exported = rgost_docx::export(&original, &Profile::default(), &root).unwrap();

    let imported = rgost_docx::import(&exported.bytes).unwrap();
    assert!(
        imported.diagnostics.is_empty(),
        "своя выгрузка должна читаться без замечаний: {:#?}\n{}",
        imported.diagnostics,
        imported.markdown
    );
    assert_eq!(imported.images.len(), 1);
    let (round, diags) = parse(&imported.markdown);
    assert!(diags.is_empty(), "{diags:#?}\n{}", imported.markdown);

    let (before, after) = (describe(&original), describe(&round));
    if before != after {
        let diff: Vec<String> = before
            .iter()
            .zip(after.iter().chain(std::iter::repeat(&String::new())))
            .filter(|(a, b)| a != b)
            .map(|(a, b)| format!("- {a}\n+ {b}"))
            .collect();
        panic!(
            "документ изменился:\n{}\n\n{}",
            diff.join("\n"),
            imported.markdown
        );
    }
}

/// Пакет в духе русского Word: стили «1», «2», ручные номера, подписи через
/// короткое тире, список Word, формула редактора, приложение тремя абзацами.
fn foreign_docx() -> Vec<u8> {
    let w = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;
    let p = |text: &str| format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#);
    let styled = |style: &str, text: &str| {
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#
        )
    };
    let bold = |text: &str| {
        format!(
            r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#
        )
    };
    let item = |num: u32, lvl: u32, text: &str| {
        format!(
            r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{lvl}"/><w:numId w:val="{num}"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let cell = |text: &str, extra: &str| {
        format!(r#"<w:tc><w:tcPr>{extra}</w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#)
    };
    let mut body = String::new();
    // Титульный лист — отдельный раздел.
    for line in [
        "УТВЕРЖДАЮ",
        "Директор ООО «Ромашка»",
        "____________ П. П. Петров",
        "ООО «Ромашка»",
        "СИСТЕМА МОНИТОРИНГА ТЕПЛИЦ",
        "Техническое задание",
        "АБВГ.123456.001 ТЗ",
        "Разработал ____________ И. И. Иванов",
    ] {
        body.push_str(&p(line));
    }
    body.push_str(r#"<w:p><w:pPr><w:sectPr/></w:pPr></w:p>"#);
    // Содержание — блок w:sdt, как вставляет Word.
    body.push_str(r#"<w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val="Table of Contents"/></w:docPartObj></w:sdtPr><w:sdtContent><w:p><w:r><w:t>Содержание</w:t></w:r></w:p><w:p><w:r><w:t>1 Общие положения 3</w:t></w:r></w:p></w:sdtContent></w:sdt>"#);
    body.push_str(&styled("1", "1 Общие положения"));
    body.push_str(&styled("2", "1.1 Назначение"));
    body.push_str(r#"<w:p><w:r><w:t xml:space="preserve">Состав данных приведён в таблице 1, схема — на рисунке 1, расчёт — по формуле (1), подключение — в приложении А</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r><w:r><w:t>.</w:t></w:r></w:p>"#);
    body.push_str(&p("Таблица 1 – Состав данных"));
    body.push_str(&format!(
        "<w:tbl><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr><w:tr>{}</w:tr></w:tbl>",
        cell("Поле", ""),
        cell("Тип", ""),
        cell("Температура", ""),
        cell("Число", ""),
        cell("Итого", r#"<w:gridSpan w:val="2"/>"#)
    ));
    body.push_str(&p("Окончание таблицы 1"));
    body.push_str(&format!(
        "<w:tbl><w:tr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>",
        cell("Поле", ""),
        cell("Тип", ""),
        cell("Влажность", ""),
        cell("Число", "")
    ));
    body.push_str(&p("Система обеспечивает:"));
    body.push_str(&item(1, 0, "сбор данных;"));
    body.push_str(&item(1, 0, "передачу данных:"));
    body.push_str(&item(2, 1, "по GSM;"));
    body.push_str(&item(2, 1, "по Wi-Fi."));
    body.push_str(r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:drawing><wp:inline><wp:docPr id="1" name="Рисунок 1" descr="схема"/><a:graphic><a:graphicData><a:blip r:embed="rIdImg1"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#);
    body.push_str(&p("Рисунок 1 – Структурная схема"));
    body.push_str(r#"<w:p><m:oMathPara><m:oMath><m:r><m:t>v=</m:t></m:r><m:f><m:num><m:r><m:t>s</m:t></m:r></m:num><m:den><m:r><m:t>t</m:t></m:r></m:den></m:f></m:oMath></m:oMathPara><w:r><w:tab/><w:t>(1)</w:t></w:r></w:p>"#);
    body.push_str(&p("где s – путь, м;"));
    body.push_str(&p("t – время, с."));
    body.push_str(&p(
        "П р и м е ч а н и е – Время измеряют по часам контроллера.",
    ));
    body.push_str(&p("Работа с изделием описана в разделе 2, см. также 1.1."));
    body.push_str(r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>2 Требования</w:t></w:r></w:p>"#);
    body.push_str(r#"<w:p><w:r><w:t xml:space="preserve">Требования к </w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>надёжности</w:t></w:r><w:r><w:t xml:space="preserve"> — по ГОСТ 27.003</w:t></w:r><w:r><w:endnoteReference w:id="1"/></w:r><w:r><w:t>.</w:t></w:r></w:p>"#);
    body.push_str(r#"<w:p><w:r><w:object><w:t>ole</w:t></w:object></w:r></w:p>"#);
    body.push_str(&bold("Приложение А"));
    body.push_str(&bold("(обязательное)"));
    body.push_str(&bold("Схема подключения"));
    body.push_str(&p("Датчики подключают к колодке ХТ1."));

    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {w}><w:body>{body}<w:sectPr/></w:body></w:document>"#
    );
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:styles {w}><w:style w:type="paragraph" w:default="1" w:styleId="a"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="1"><w:name w:val="heading 1"/><w:basedOn w:val="a"/></w:style><w:style w:type="paragraph" w:styleId="2"><w:name w:val="heading 2"/><w:basedOn w:val="1"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr></w:style></w:styles>"#
    );
    let numbering = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:numbering {w}><w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/></w:lvl></w:abstractNum><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="1"><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#
    );
    let footnotes = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:footnotes {w}><w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> Схемы — в редакции 2026 г.</w:t></w:r></w:p></w:footnote></w:footnotes>"#
    );
    let stamp_row =
        |role: &str, name: &str| format!("<w:tr>{}{}</w:tr>", cell(role, ""), cell(name, ""));
    let footer = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:ftr {w}><w:tbl>{}{}{}{}</w:tbl><w:p/></w:ftr>"#,
        stamp_row("Разраб.", "Иванов И.И."),
        stamp_row("Пров.", "Петров П.П."),
        stamp_row("Н. контр.", "Сидоров С.С."),
        stamp_row("Утв.", "Петров П.П.")
    );
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdImg1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/><Relationship Id="rIdF" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/></Relationships>"#;
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 4, 0, 0, 0, 2]);

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default();
    for (name, bytes) in [
        ("word/document.xml", document.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        ("word/numbering.xml", numbering.as_bytes()),
        ("word/footnotes.xml", footnotes.as_bytes()),
        ("word/footer1.xml", footer.as_bytes()),
        ("word/_rels/document.xml.rels", rels.as_bytes()),
        ("word/media/image1.png", png.as_slice()),
    ] {
        zip.start_file(name, opt).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn foreign_document_becomes_rgost_source() {
    let imported = rgost_docx::import(&foreign_docx()).unwrap();
    assert_eq!(imported.images.len(), 1);
    assert_eq!(imported.images[0].0, "img/image1.png");
    let report: Vec<String> = imported
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .collect();
    insta::assert_snapshot!("foreign_markdown", imported.markdown);
    insta::assert_snapshot!("foreign_report", report.join("\n"));
    let (_, diags) = parse(&imported.markdown);
    assert!(diags.is_empty(), "{diags:#?}\n{}", imported.markdown);
}

#[test]
fn not_a_docx_is_an_error() {
    let err = rgost_docx::import(b"plain text").err().unwrap();
    assert!(err.to_string().contains("не zip"), "{err}");
}

/// Альбомный блок переживает круг через Word: экспорт делает альбомный раздел,
/// импорт возвращает `::: landscape` вокруг того же содержимого.
#[test]
fn landscape_block_survives_docx_round_trip() {
    let src = "+++\n[document]\ndesignation = \"А.1\"\ntitle = \"Т\"\n[layout]\ntitle_page = false\n+++\n\n# Раздел\n\nСм. таблицу @tbl:w.\n\n::: landscape\nTable: Широкая {#tbl:w}\n\n| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n:::\n\nПосле.\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let exported = rgost_docx::export(&doc, &Profile::default(), root).unwrap();
    let imported = rgost_docx::import(&exported.bytes).unwrap();
    let (back, diags) = parse(&imported.markdown);
    assert!(diags.is_empty(), "{diags:?}\n{}", imported.markdown);
    let Block::Section(s) = &back.body[0] else {
        panic!("{}", imported.markdown)
    };
    let land = s
        .children
        .iter()
        .find_map(|b| match b {
            Block::Landscape(c) => Some(c),
            _ => None,
        })
        .unwrap_or_else(|| panic!("нет ::: landscape\n{}", imported.markdown));
    assert!(
        matches!(land.children.as_slice(), [Block::Table(_)]),
        "{:?}",
        land.children
    );
    assert!(
        matches!(s.children.last(), Some(Block::Paragraph(_))),
        "«После.» — снова на книжном листе"
    );
}
