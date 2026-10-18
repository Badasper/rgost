//! Экспорт демо-документа: пакет собирается, все XML корректны, на месте
//! ключевые части оформления, вывод воспроизводим.

use std::io::{Cursor, Read};
use std::path::Path;

use rgost_core::Profile;

fn export_demo() -> rgost_docx::Exported {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo.md");
    let src = std::fs::read_to_string(&path).unwrap();
    let mut parsed = rgost_parse::parse(&src);
    rgost_core::numbering::number(&mut parsed.document, &Profile::default());
    rgost_docx::export(
        &parsed.document,
        &Profile::default(),
        path.parent().unwrap(),
    )
    .unwrap()
}

fn parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|i| {
            let mut f = zip.by_index(i).unwrap();
            let mut data = Vec::new();
            f.read_to_end(&mut data).unwrap();
            (f.name().unwrap().into_owned(), data)
        })
        .collect()
}

fn part(all: &[(String, Vec<u8>)], name: &str) -> String {
    let (_, data) = all
        .iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("нет {name}"));
    String::from_utf8(data.clone()).unwrap()
}

#[test]
fn package_is_well_formed() {
    let all = parts(&export_demo().bytes);
    for (name, data) in &all {
        if name.ends_with(".xml") || name.ends_with(".rels") {
            let mut reader = quick_xml::Reader::from_reader(data.as_slice());
            let mut buf = Vec::new();
            loop {
                match reader.read_event_into(&mut buf) {
                    Ok(quick_xml::events::Event::Eof) => break,
                    Ok(_) => buf.clear(),
                    Err(e) => panic!("{name}: {e}"),
                }
            }
        }
    }
    for needed in [
        "word/document.xml",
        "word/styles.xml",
        "word/footer1.xml",
        "word/footer2.xml",
        "word/header1.xml",
        "word/media/image1.png",
    ] {
        assert!(all.iter().any(|(n, _)| n == needed), "нет {needed}");
    }
}

#[test]
fn content_and_frame() {
    let all = parts(&export_demo().bytes);
    let doc = part(&all, "word/document.xml");
    for needed in [
        "1 </w:t>",
        "Общие положения",
        // «Таблица» — отдельным фрагментом с разрядкой (п. 6.8.2).
        r#"<w:spacing w:val="40"/></w:rPr><w:t>Таблица</w:t>"#,
        " 1 — Перечень полей заказа",
        "Рисунок 1 — Структурная схема системы",
        "TOC \\o",
        "w:titlePg",
        "Приложение А",
        "(обязательное)",
        "w:footnoteReference",
    ] {
        assert!(doc.contains(needed), "в document.xml нет «{needed}»");
    }
    let form2 = part(&all, "word/footer1.xml");
    for needed in [
        "АБВГ.123456.001 ТЗ",
        "Разраб.",
        "Иванов И. И.",
        " PAGE ",
        " NUMPAGES ",
        "ООО «Пример»",
    ] {
        assert!(form2.contains(needed), "в форме 2 нет «{needed}»");
    }
    let form2a = part(&all, "word/footer2.xml");
    assert!(form2a.contains(" PAGE ") && !form2a.contains("NUMPAGES"));
    assert!(part(&all, "word/header1.xml").contains("v:rect"));
    let footnotes = part(&all, "word/footnotes.xml");
    assert!(footnotes.contains("Договор №\u{a0}42"));
}

#[test]
fn export_is_deterministic() {
    assert_eq!(export_demo().bytes, export_demo().bytes);
}
