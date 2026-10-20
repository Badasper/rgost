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

/// PNG страницы совпадает с пикселями страницы: быстрое сжатие не портит
/// картинку (альфа демножается, непрозрачные пиксели — те же).
#[test]
fn fast_png_matches_page_pixels() {
    let demo = manifest("../../tests/reference/document.md");
    let rendered = with_doc(&demo, |doc| {
        TypstRenderer
            .render(doc, &Profile::default(), demo.parent().unwrap())
            .unwrap()
    });
    let pixels = rendered.page_rgba(2, 60.0).unwrap();
    let png = rendered.page_png(2, 60.0).unwrap();
    let decoder = png::Decoder::new(std::io::Cursor::new(&png));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().expect("буфер известен")];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!((info.width, info.height), (pixels.width, pixels.height));
    assert_eq!(info.color_type, png::ColorType::Rgba);
    // Непрозрачные пиксели (текст, линии рамки) должны совпасть.
    let mut checked = 0;
    for (i, px) in buf[..info.buffer_size()].chunks_exact(4).enumerate() {
        if px[3] == 255 {
            assert_eq!(px, &pixels.rgba[i * 4..i * 4 + 4], "пиксель {i} отличается");
            checked += 1;
        }
    }
    assert!(checked > 1000, "непрозрачных пикселей всего {checked}");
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
        codegen::generate(doc, &Profile::default(), demo.parent().unwrap(), 2026, true).markup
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

/// Метки блоков (FR-28): каждый блок эталона найден на своей странице, в
/// порядке документа, внутри поля набора; заголовок — на странице раздела,
/// а не в содержании.
#[test]
fn anchors_locate_blocks_on_pages() {
    let demo = manifest("../../tests/reference/document.md");
    let src = std::fs::read_to_string(&demo).unwrap();
    let rendered = with_doc(&demo, |doc| {
        TypstRenderer
            .render(doc, &Profile::default(), demo.parent().unwrap())
            .unwrap()
    });
    let anchors = rendered.anchors();
    assert!(anchors.len() > 20, "{}", anchors.len());
    for a in anchors {
        assert!(a.top < a.bottom && a.left < a.right, "{a:?}");
        assert!((1..=rendered.page_count()).contains(&a.page), "{a:?}");
    }
    let page_of = |needle: &str| {
        let offset = src.find(needle).unwrap();
        rgost_core::output::anchor_at(anchors, offset + 3)
            .unwrap()
            .page
    };
    // титульный, содержание, раздел 1, раздел 2, приложение, лист регистрации
    assert_eq!(page_of("# Общие положения"), 3);
    assert_eq!(page_of("## Состав данных"), 4);
    assert_eq!(page_of("Используемые порты"), 5);
    let a = rgost_core::output::anchor_at(anchors, src.find("## Состав данных").unwrap()).unwrap();
    assert!(a.top < 150.0, "заголовок раздела — вверху листа: {a:?}");
    // Подсветка — по строке заголовка, без отбивки под ним (≈ одна строка 14 пт).
    assert!(a.bottom - a.top < 30.0, "однострочный заголовок: {a:?}");
    let p =
        rgost_core::output::anchor_at(anchors, src.find("Используемые порты").unwrap()).unwrap();
    assert!(p.bottom - p.top < 30.0, "однострочный абзац: {p:?}");
}

/// Ширина рисунка из атрибута доходит до шаблона, а высоту ограничивает
/// `fit-image` (высокая схема не вылезает за лист).
#[test]
fn figure_width_reaches_template() {
    let src = "# Раздел\n\n![Узкая](a.png){width=30%}\n\n![В миллиметрах](b.png){width=6cm}\n\n![Обычная](c.png)\n";
    let mut parsed = rgost_parse::parse(src);
    numbering::number(&mut parsed.document, &Profile::default());
    let dir = manifest("tests/fixtures");
    let markup = codegen::generate(&parsed.document, &Profile::default(), &dir, 2026, true).markup;
    // Файлов нет — вместо картинки заглушка, но ширину видно по наличию файла.
    assert!(markup.contains("missing-image(\"a.png\")"), "{markup}");
    let dir = std::env::temp_dir().join(format!("rgost-fig-width-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["a.png", "b.png", "c.png"] {
        std::fs::write(dir.join(name), b"").unwrap();
    }
    let markup = codegen::generate(&parsed.document, &Profile::default(), &dir, 2026, true).markup;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(markup.contains("fit-image(\"a.png\", 30.0%)"), "{markup}");
    assert!(markup.contains("fit-image(\"b.png\", 60.0mm)"), "{markup}");
    assert!(markup.contains("fit-image(\"c.png\", 75%)"), "{markup}");
}

/// Альбомные листы (`::: landscape`) и разрыв страницы (`\newpage`): лист в
/// блоке повёрнут, до и после — книжные; метки блоков на альбомном листе — в его
/// поле набора.
#[test]
fn landscape_pages_and_page_break() {
    let src = "+++\n[layout]\ntitle_page = false\n+++\n\n# Раздел\n\nПервый лист.\n\n\\newpage\n\nВторой лист.\n\n::: landscape\nТекст вдоль длинной стороны.\n:::\n\nСнова книжный лист.\n";
    let mut parsed = rgost_parse::parse(src);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    numbering::number(&mut parsed.document, &Profile::default());
    let rendered = TypstRenderer
        .render_with(
            &parsed.document,
            &Profile::default(),
            &manifest("tests/fixtures"),
            rgost_render::RenderOptions::FULL,
        )
        .unwrap();
    assert!(
        rendered.diagnostics().is_empty(),
        "{:?}",
        rendered.diagnostics()
    );
    assert_eq!(
        rendered.page_count(),
        4,
        "лист, \\newpage, альбомный, книжный"
    );
    let sizes: Vec<(u32, u32)> = (1..=4)
        .map(|p| {
            let px = rendered.page_rgba(p, 10.0).unwrap();
            (px.width, px.height)
        })
        .collect();
    assert!(
        sizes[0].1 > sizes[0].0 && sizes[1].1 > sizes[1].0,
        "{sizes:?}"
    );
    assert!(sizes[2].0 > sizes[2].1, "третий лист альбомный: {sizes:?}");
    // Размер листа в пунктах — по нему редактор строит прямоугольник страницы.
    let (w, h) = rendered.page_size(3);
    assert!(
        (w - 841.89).abs() < 1.0 && (h - 595.28).abs() < 1.0,
        "{w}×{h}"
    );
    let (w, h) = rendered.page_size(1);
    assert!(h > w, "{w}×{h}");
    assert!(sizes[3].1 > sizes[3].0, "{sizes:?}");
    let at = src.find("Текст вдоль").unwrap();
    let a = rgost_core::output::anchor_at(rendered.anchors(), at).unwrap();
    assert_eq!(a.page, 3);
    // Альбомный лист 842 пт шириной: поле набора шире, чем у книжного (595 пт).
    assert!(a.right > 700.0 && a.left > 70.0, "{a:?}");
}
