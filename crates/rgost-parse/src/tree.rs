//! Плоский список → дерево разделов по уровням заголовков.

use rgost_core::diag::Diagnostic;
use rgost_core::ir::{AppendixStatus, Block, Element, Label, Section, SectionKind, plain_text};

use crate::convert::{Flat, Heading, plain};

/// Строит дерево: каждый заголовок открывает раздел, который длится до
/// следующего заголовка того же или более высокого уровня.
pub fn build<'src>(flats: Vec<Flat<'src>>, diags: &mut Vec<Diagnostic>) -> Vec<Block<'src>> {
    let mut root: Vec<Block<'src>> = Vec::new();
    // Открытые разделы, от внешнего к внутреннему.
    let mut stack: Vec<Section<'src>> = Vec::new();

    for flat in flats {
        match flat {
            Flat::Heading(h) => {
                while stack.last().is_some_and(|s| s.level >= h.level) {
                    close(&mut stack, &mut root);
                }
                stack.push(section(h, diags));
            }
            other => {
                let blocks = plain(vec![other], diags);
                match stack.last_mut() {
                    Some(open) => open.children.extend(blocks),
                    None => root.extend(blocks),
                }
            }
        }
    }
    while !stack.is_empty() {
        close(&mut stack, &mut root);
    }
    root
}

/// Закрывает самый внутренний раздел и кладёт его в родителя.
fn close<'src>(stack: &mut Vec<Section<'src>>, root: &mut Vec<Block<'src>>) {
    let done = stack.pop().expect("вызывается только при непустом стеке");
    match stack.last_mut() {
        Some(parent) => parent.children.push(Block::Section(done)),
        None => root.push(Block::Section(done)),
    }
}

fn section<'src>(h: Heading<'src>, diags: &mut Vec<Diagnostic>) -> Section<'src> {
    let kind = if h.attrs.has_class("appendix") && h.level != 1 {
        diags.push(Diagnostic::error(
            "parse::appendix-level",
            "приложение должно быть заголовком первого уровня (`#`); заголовок оформлен как обычный подраздел",
            h.span,
        ));
        SectionKind::Regular
    } else if h.attrs.has_class("appendix") {
        let status = match h.attrs.get("status") {
            None => {
                diags.push(Diagnostic::error(
                    "parse::appendix-status",
                    "у приложения не указан статус: status=обязательное|рекомендуемое|справочное",
                    h.span,
                ));
                None
            }
            Some(s) => {
                let parsed = AppendixStatus::parse(s);
                if parsed.is_none() {
                    diags.push(Diagnostic::error(
                        "parse::appendix-status",
                        format!(
                            "неизвестный статус приложения «{s}»: допустимы обязательное, рекомендуемое, справочное"
                        ),
                        h.span,
                    ));
                }
                parsed
            }
        };
        SectionKind::Appendix(status)
    } else if let Some(element) = Element::ALL
        .into_iter()
        .find(|e| h.attrs.has_class(e.class()))
    {
        if h.level != 1 {
            diags.push(Diagnostic::error(
                "parse::element-level",
                format!(
                    "структурный элемент `.{}` должен быть заголовком первого уровня (`#`)",
                    element.class()
                ),
                h.span,
            ));
        }
        SectionKind::Unnumbered(Some(element))
    } else if h.attrs.has_class("unnumbered") {
        // Без класса элемента — по наименованию: «# Содержание {.unnumbered}»
        // остаётся содержанием, как до появления классов.
        SectionKind::Unnumbered(Element::from_title(&plain_text(&h.title)).filter(|_| h.level == 1))
    } else {
        SectionKind::Regular
    };

    Section {
        kind,
        level: h.level,
        number: None,
        title: h.title,
        label: h.attrs.id.map(Label),
        children: Vec::new(),
        span: h.span,
    }
}
