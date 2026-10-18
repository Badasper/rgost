//! Сквозные тесты вывода: Markdown → IR → Typst → PDF/PNG.

use std::path::{Path, PathBuf};

use rgost_core::Profile;
use rgost_core::numbering;
use rgost_render::{Renderer, TypstRenderer, codegen};

fn manifest(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)
}

/// Разбирает, нумерует и передаёт документ дальше (документ заимствует `src`).
fn with_doc<T>(path: &Path, f: impl FnOnce(&rgost_core::ir::Document<'_>) -> T) -> T {
    let src = std::fs::read_to_string(path).unwrap();
    let mut parsed = rgost_parse::parse(&src);
    numbering::number(&mut parsed.document, &Profile::default());
    f(&parsed.document)
}

#[test]
fn demo_renders_to_pdf_and_png() {
    let demo = manifest("../../tests/reference/document.md");
    let rendered = with_doc(&demo, |doc| {
        TypstRenderer
            .render(doc, &Profile::default(), demo.parent().unwrap())
            .unwrap()
    });
    assert!(
        rendered.diagnostics().is_empty(),
        "{:?}",
        rendered.diagnostics()
    );
    // титульный, содержание, 2 раздела, приложение, лист регистрации
    assert_eq!(rendered.page_count(), 6);

    let pdf = rendered.pdf(None).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));

    let png = rendered.page_png(2, 50.0).unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    assert!(rendered.page_png(7, 50.0).is_err());
}

#[test]
fn hard_formulas_and_frameless_mode_compile() {
    let path = manifest("tests/fixtures/frameless-formulas.md");
    let rendered = with_doc(&path, |doc| {
        TypstRenderer
            .render(doc, &Profile::default(), path.parent().unwrap())
            .unwrap_or_else(|e| panic!("{e}"))
    });
    assert!(
        rendered.diagnostics().is_empty(),
        "{:?}",
        rendered.diagnostics()
    );
    assert_eq!(rendered.page_count(), 1);
}

#[test]
fn missing_image_is_a_warning_not_a_failure() {
    let dir = manifest("tests/fixtures");
    let src = "# Раздел\n\n![Нет такой](нет.png)\n";
    let mut parsed = rgost_parse::parse(src);
    numbering::number(&mut parsed.document, &Profile::default());
    let rendered = TypstRenderer
        .render(&parsed.document, &Profile::default(), &dir)
        .unwrap();
    assert_eq!(rendered.diagnostics().len(), 1);
    assert_eq!(rendered.diagnostics()[0].code, "render::missing-image");
}

/// Снимок сгенерированной разметки демо-документа: любое изменение генератора
/// видно в diff и требует осознанного `cargo insta review`.
#[test]
fn demo_markup_snapshot() {
    let demo = manifest("../../tests/reference/document.md");
    let markup = with_doc(&demo, |doc| {
        codegen::generate(doc, &Profile::default(), demo.parent().unwrap(), 2026).markup
    });
    insta::assert_snapshot!(markup);
}

/// Сноски на разных страницах и таблица на три страницы: собирается,
/// разбиение — как в визуальной проверке (сноска «1)» на второй странице,
/// «Продолжение таблицы 1» на третьей).
#[test]
fn footnotes_and_long_table_paginate() {
    let path = manifest("tests/fixtures/footnotes-long-table.md");
    let rendered = with_doc(&path, |doc| {
        TypstRenderer
            .render(doc, &Profile::default(), path.parent().unwrap())
            .unwrap_or_else(|e| panic!("{e}"))
    });
    assert!(
        rendered.diagnostics().is_empty(),
        "{:?}",
        rendered.diagnostics()
    );
    assert_eq!(rendered.page_count(), 3);
}
