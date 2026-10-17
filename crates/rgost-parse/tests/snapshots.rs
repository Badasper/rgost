//! Snapshot-тесты: каждый `fixtures/*.md` разбирается, нумеруется и
//! сравнивается с сохранённым дампом IR и диагностик.
//!
//! Обновить снимки после осознанного изменения: `cargo insta review`
//! (или `INSTA_UPDATE=always cargo test` и проверить diff).

use std::fmt::Write as _;

use rgost_core::Profile;
use rgost_core::diag::LineIndex;
use rgost_core::numbering;

#[test]
fn fixtures() {
    insta::glob!("fixtures/*.md", |path| {
        let src = std::fs::read_to_string(path).unwrap();
        let mut parsed = rgost_parse::parse(&src);
        let extra = numbering::number(&mut parsed.document, &Profile::default());
        parsed.diagnostics.extend(extra);

        let mut out = parsed.document.dump();
        if !parsed.diagnostics.is_empty() {
            let index = LineIndex::new(&src);
            out.push_str("\nдиагностики:\n");
            let mut diags = parsed.diagnostics;
            diags.sort_by_key(|d| (d.span.start, d.code));
            for d in diags {
                let (line, col) = index.line_col(d.span.start);
                let _ = writeln!(
                    out,
                    "{line}:{col}: {}[{}]: {}",
                    d.severity, d.code, d.message
                );
            }
        }
        insta::assert_snapshot!(out);
    });
}
