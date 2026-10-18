//! Сквозные тесты собственного движка на демо-документе.

use std::path::Path;

use rgost_core::Profile;
use rgost_core::metadata::PdfA;
use rgost_core::output::{Paged, RenderError, Renderer};
use rgost_layout::NativeRenderer;

fn demo() -> Box<dyn Paged> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/reference/document.md");
    let src = std::fs::read_to_string(&path).unwrap();
    let mut parsed = rgost_parse::parse(&src);
    rgost_core::numbering::number(&mut parsed.document, &Profile::default());
    NativeRenderer
        .render(
            &parsed.document,
            &Profile::default(),
            path.parent().unwrap(),
        )
        .unwrap()
}

#[test]
fn demo_has_same_page_count_as_typst() {
    // титульный, содержание, 2 раздела, приложение, лист регистрации — как у Typst
    assert_eq!(demo().page_count(), 6);
}

#[test]
fn unsupported_blocks_are_reported() {
    let doc = demo();
    let codes: Vec<_> = doc.diagnostics().iter().map(|d| d.code).collect();
    assert!(
        codes.iter().all(|c| *c == "native::unsupported"),
        "{codes:?}"
    );
    // таблицы ×2, рисунок, формулы ×2, сноска, содержание, лист регистрации
    assert_eq!(codes.len(), 8, "{:?}", doc.diagnostics());
}

#[test]
fn pdf_embeds_subset_fonts_with_tounicode_and_is_deterministic() {
    let a = demo().pdf(None).unwrap();
    let b = demo().pdf(None).unwrap();
    assert_eq!(a, b, "одинаковый вход — одинаковые байты");
    let text = String::from_utf8_lossy(&a);
    assert!(text.starts_with("%PDF-"));
    for needle in [
        "/Identity-H",
        "/ToUnicode",
        "/CIDFontType2",
        "+PTAstraSerif-Regular",
        "/FontFile2",
    ] {
        assert!(text.contains(needle), "в PDF нет {needle}");
    }
}

#[test]
fn page_png_and_errors() {
    let doc = demo();
    assert!(doc.page_png(3, 40.0).unwrap().starts_with(b"\x89PNG"));
    assert!(matches!(
        doc.page_png(7, 40.0),
        Err(RenderError::PageOutOfRange { .. })
    ));
    assert!(matches!(
        doc.pdf(Some(PdfA::A2b)),
        Err(RenderError::Unsupported {
            engine: "native",
            ..
        })
    ));
}
