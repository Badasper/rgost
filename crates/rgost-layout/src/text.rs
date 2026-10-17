//! Строчные элементы IR → прогоны текста с начертаниями.

use rgost_core::diag::{Diagnostic, Span as SrcSpan};
use rgost_core::ir::Inline;
use rgost_fonts::Style;

/// Кусок текста одного начертания или принудительный перенос.
#[derive(Debug, Clone, PartialEq)]
pub enum Run {
    /// Текст.
    Text(String, Style),
    /// Принудительный перенос строки.
    Break,
}

/// Собирает прогоны; неподдерживаемое пока отмечает диагностиками.
pub fn runs(
    inlines: &[Inline<'_>],
    style: Style,
    at: SrcSpan,
    out: &mut Vec<Run>,
    diags: &mut Vec<Diagnostic>,
) {
    let (bold, italic) = flags(style);
    for inline in inlines {
        match inline {
            Inline::Text(t) => push(out, t, style),
            Inline::Emph(c) => runs(c, Style::from_flags(bold, true), at, out, diags),
            Inline::Strong(c) => runs(c, Style::from_flags(true, italic), at, out, diags),
            Inline::Sub(c) | Inline::Sup(c) | Inline::Link { content: c, .. } => {
                runs(c, style, at, out, diags)
            }
            Inline::Code(t) => push(out, t, style),
            Inline::Math(t) => push(out, t, Style::from_flags(bold, true)),
            Inline::Ref(r) => match &r.target {
                Some(target) => push(out, &target.text, style),
                None => push(out, &format!("??{}", r.label.as_str()), style),
            },
            Inline::FootnoteRef(name) => {
                diags.push(unsupported(&format!("сноска [^{name}] (шаг N4)"), at))
            }
            Inline::SoftBreak => push(out, " ", style),
            Inline::HardBreak => out.push(Run::Break),
        }
    }
}

/// Предупреждение о том, что движок этого пока не умеет.
pub fn unsupported(what: &str, at: SrcSpan) -> Diagnostic {
    Diagnostic::warning(
        "native::unsupported",
        format!("движок native пока не выводит: {what}"),
        at,
    )
    .with_note(
        "соберите с движком Typst (по умолчанию) или дождитесь шага из docs/native-engine.md",
    )
}

fn flags(style: Style) -> (bool, bool) {
    match style {
        Style::Regular => (false, false),
        Style::Bold => (true, false),
        Style::Italic => (false, true),
        Style::BoldItalic => (true, true),
    }
}

/// Добавляет текст, склеивая с предыдущим прогоном того же начертания.
fn push(out: &mut Vec<Run>, text: &str, style: Style) {
    if let Some(Run::Text(prev, s)) = out.last_mut() {
        if *s == style {
            prev.push_str(text);
            return;
        }
    }
    out.push(Run::Text(text.to_owned(), style));
}
