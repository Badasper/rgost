//! Обход IR для правил.

use rgost_core::diag::Span;
use rgost_core::ir::{Block, Inline, Ref, Section};

/// Где встретилась последовательность строчных элементов.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Основной текст: абзац, элемент перечисления, примечание, сноска.
    Text,
    /// Заголовок раздела.
    Title,
    /// Наименование или ячейка таблицы, подпись рисунка.
    Table,
}

/// Вызывает `f` для каждого раздела вместе с родителем.
pub fn sections<'a, 'src>(
    blocks: &'a [Block<'src>],
    parent: Option<&'a Section<'src>>,
    f: &mut impl FnMut(&'a Section<'src>, Option<&'a Section<'src>>),
) {
    for block in blocks {
        if let Block::Section(s) = block {
            f(s, parent);
            sections(&s.children, Some(s), f);
        }
    }
}

/// Вызывает `f` для каждого блока (в глубину, в порядке документа).
pub fn blocks<'a, 'src>(blocks_: &'a [Block<'src>], f: &mut impl FnMut(&'a Block<'src>)) {
    for block in blocks_ {
        f(block);
        match block {
            Block::Section(s) => blocks(&s.children, f),
            Block::List(l) => {
                for item in &l.items {
                    blocks(&item.blocks, f);
                }
            }
            Block::Note(c) | Block::Where(c) | Block::Landscape(c) => blocks(&c.children, f),
            Block::Footnote(n) => blocks(&n.blocks, f),
            _ => {}
        }
    }
}

/// Вызывает `f` для каждой последовательности строчных элементов с местом и
/// положением блока, которому она принадлежит.
pub fn inline_seqs<'a, 'src>(
    root: &'a [Block<'src>],
    f: &mut impl FnMut(&'a [Inline<'src>], Place, Span),
) {
    blocks(root, &mut |block| match block {
        Block::Section(s) => f(&s.title, Place::Title, s.span),
        Block::Paragraph(p) => f(&p.content, Place::Text, p.span),
        Block::Table(t) => {
            if let Some(c) = &t.caption {
                f(c, Place::Table, t.span);
            }
            for cell in t.header.iter().chain(t.rows.iter().flatten()) {
                f(cell, Place::Table, t.span);
            }
        }
        Block::Figure(fig) => f(&fig.caption, Place::Table, fig.span),
        _ => {}
    });
}

/// Все перекрёстные ссылки документа в порядке появления.
pub fn refs<'a, 'src>(root: &'a [Block<'src>]) -> Vec<&'a Ref<'src>> {
    let mut out = Vec::new();
    inline_seqs(root, &mut |seq, _, _| collect_refs(seq, &mut out));
    out
}

fn collect_refs<'a, 'src>(seq: &'a [Inline<'src>], out: &mut Vec<&'a Ref<'src>>) {
    for inline in seq {
        match inline {
            Inline::Ref(r) => out.push(r),
            Inline::Emph(c)
            | Inline::Strong(c)
            | Inline::Sub(c)
            | Inline::Sup(c)
            | Inline::Link { content: c, .. } => collect_refs(c, out),
            _ => {}
        }
    }
}
