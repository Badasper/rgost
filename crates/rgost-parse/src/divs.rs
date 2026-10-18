//! Предварительный проход: Pandoc fenced divs (`::: note` … `:::`).
//!
//! pulldown-cmark их не знает, поэтому исходник сначала режется на куски
//! Markdown и div-блоки, а каждый кусок Markdown потом разбирается отдельно.

use rgost_core::diag::{Diagnostic, Span};

use crate::convert::MAX_DEPTH;

/// Кусок исходника.
#[derive(Debug, Clone, PartialEq)]
pub enum Segment<'src> {
    /// Обычный Markdown; `offset` — смещение `text` в исходнике.
    Markdown { text: &'src str, offset: usize },
    /// Блок `::: class` с вложенными кусками.
    Div {
        class: Option<&'src str>,
        children: Vec<Segment<'src>>,
        span: Span,
    },
}

struct OpenDiv<'src> {
    class: Option<&'src str>,
    colons: usize,
    start: usize,
    children: Vec<Segment<'src>>,
}

/// Режет исходник на куски, начиная со смещения `start`.
pub fn split<'src>(
    src: &'src str,
    start: usize,
    diags: &mut Vec<Diagnostic>,
) -> Vec<Segment<'src>> {
    let mut root = Vec::new();
    let mut stack: Vec<OpenDiv<'src>> = Vec::new();
    let mut md_start = start;
    let mut fence: Option<(char, usize)> = None;
    let mut offset = start;
    // Открытые сверх MAX_DEPTH блоки не вкладываются: их строки `:::`
    // пропускаются вместе с парными закрывающими.
    let mut ignored = 0usize;

    for line in src[start..].split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        let body = line.trim_end_matches(['\n', '\r']).trim_start();

        if let Some((ch, len)) = fence {
            if run_len(body, ch) >= len && body.trim_start_matches(ch).trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if let Some(ch) = ['`', '~'].into_iter().find(|&c| run_len(body, c) >= 3) {
            fence = Some((ch, run_len(body, ch)));
            continue;
        }

        let colons = run_len(body, ':');
        if colons < 3 {
            continue;
        }
        let info = body[colons..].trim();
        let children = match stack.last_mut() {
            Some(open) => &mut open.children,
            None => &mut root,
        };
        push_markdown(children, src, md_start, line_start);
        md_start = offset;

        if info.is_empty() && ignored > 0 {
            ignored -= 1;
        } else if info.is_empty() {
            match stack.pop() {
                Some(open) => {
                    let div = Segment::Div {
                        class: open.class,
                        children: open.children,
                        span: Span::new(open.start, offset),
                    };
                    match stack.last_mut() {
                        Some(parent) => parent.children.push(div),
                        None => root.push(div),
                    }
                }
                None => diags.push(Diagnostic::warning(
                    "parse::stray-div-close",
                    "закрывающее `:::` без открывающего",
                    Span::new(line_start, offset),
                )),
            }
        } else if stack.len() >= MAX_DEPTH {
            if ignored == 0 {
                diags.push(Diagnostic::warning(
                    "parse::too-deep",
                    format!(
                        "блоки `:::` вложены глубже {MAX_DEPTH} уровней: внутренние не выделяются"
                    ),
                    Span::new(line_start, offset),
                ));
            }
            ignored += 1;
        } else {
            stack.push(OpenDiv {
                class: div_class(info),
                colons,
                start: line_start,
                children: Vec::new(),
            });
        }
    }

    let tail = match stack.last_mut() {
        Some(open) => &mut open.children,
        None => &mut root,
    };
    push_markdown(tail, src, md_start, src.len());

    // Незакрытые блоки закрываем в конце документа.
    while let Some(open) = stack.pop() {
        diags.push(Diagnostic::error(
            "parse::unclosed-div",
            format!("блок `{}` не закрыт строкой `:::`", ":".repeat(open.colons)),
            Span::new(open.start, open.start),
        ));
        let div = Segment::Div {
            class: open.class,
            children: open.children,
            span: Span::new(open.start, src.len()),
        };
        match stack.last_mut() {
            Some(parent) => parent.children.push(div),
            None => root.push(div),
        }
    }
    root
}

fn push_markdown<'src>(out: &mut Vec<Segment<'src>>, src: &'src str, start: usize, end: usize) {
    let text = &src[start..end];
    if !text.trim().is_empty() {
        out.push(Segment::Markdown {
            text,
            offset: start,
        });
    }
}

/// `note`, `{.note}`, `{.note #id}` → `note`.
fn div_class(info: &str) -> Option<&str> {
    let info = info.trim_end_matches(':').trim();
    let inner = info
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .unwrap_or(info);
    inner
        .split_whitespace()
        .map(|w| w.strip_prefix('.').unwrap_or(w))
        .find(|w| !w.starts_with('#') && !w.contains('='))
}

fn run_len(s: &str, ch: char) -> usize {
    s.chars().take_while(|&c| c == ch).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn classes(segs: &[Segment<'_>]) -> Vec<String> {
        segs.iter()
            .map(|s| match s {
                Segment::Markdown { text, .. } => format!("md:{}", text.trim()),
                Segment::Div {
                    class, children, ..
                } => format!(
                    "div:{}[{}]",
                    class.unwrap_or("?"),
                    classes(children).join(",")
                ),
            })
            .collect()
    }

    #[test]
    fn nested_divs_and_offsets() {
        let src = "до\n::: note\nа\n:::: {.where}\nб\n::::\n:::\nпосле\n";
        let mut diags = Vec::new();
        let segs = split(src, 0, &mut diags);
        assert!(diags.is_empty());
        assert_eq!(
            classes(&segs),
            ["md:до", "div:note[md:а,div:where[md:б]]", "md:после"]
        );
        let Segment::Markdown { text, offset } = segs[2] else {
            panic!()
        };
        assert_eq!(&src[offset..offset + text.len()], text);
    }

    #[test]
    fn colons_inside_code_fence_are_text() {
        let src = "```\n::: note\n```\n";
        let segs = split(src, 0, &mut Vec::new());
        assert_eq!(segs.len(), 1);
    }

    #[test]
    fn unclosed_div_is_reported() {
        let mut diags = Vec::new();
        let segs = split("::: note\nтекст\n", 0, &mut diags);
        assert_eq!(diags[0].code, "parse::unclosed-div");
        assert_eq!(classes(&segs), ["div:note[md:текст]"]);
    }
}
