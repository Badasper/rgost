//! Текстовый дамп IR: для `rgost dump-ir`, MCP-инструмента `dump_ir` и
//! snapshot-тестов. Формат рассчитан на чтение человеком и агентом, а не на
//! обратный разбор.

use std::fmt::Write as _;

use crate::ir::{Block, Document, Inline, ListStyle, Section, SectionKind};

impl Document<'_> {
    /// Дерево документа в текстовом виде.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        dump_meta(self, &mut out);
        dump_blocks(&self.body, 0, &mut out);
        out
    }
}

fn dump_meta(doc: &Document<'_>, out: &mut String) {
    let d = &doc.meta.document;
    let fields = [
        ("обозначение", &d.designation),
        ("наименование", &d.title),
        ("документ", &d.subtitle),
        ("организация", &d.organization),
        ("литера", &d.litera),
    ];
    for (name, value) in fields {
        if let Some(v) = value {
            let _ = writeln!(out, "мета {name}: {v}");
        }
    }
    for (role, person) in &doc.meta.signatures {
        let _ = writeln!(out, "мета подпись {role}: {person}");
    }
    let layout = &doc.meta.layout;
    if let Some(n) = layout.numbering {
        let _ = writeln!(out, "мета нумерация: {n:?}");
    }
    if let Some(f) = layout.frame {
        let _ = writeln!(out, "мета рамка: {f}");
    }
    if let Some(t) = layout.title_page {
        let _ = writeln!(out, "мета титульный лист: {t}");
    }
}

fn dump_blocks(blocks: &[Block<'_>], depth: usize, out: &mut String) {
    for block in blocks {
        dump_block(block, depth, out);
    }
}

fn line(out: &mut String, depth: usize, text: &str) {
    for _ in 0..depth {
        out.push_str("  ");
    }
    out.push_str(text);
    out.push('\n');
}

fn label_suffix(label: Option<&crate::ir::Label<'_>>) -> String {
    label.map(|l| format!(" {l}")).unwrap_or_default()
}

fn number_or_dash(n: Option<impl ToString>) -> String {
    n.map(|n| n.to_string()).unwrap_or_else(|| "—".to_owned())
}

fn dump_block(block: &Block<'_>, depth: usize, out: &mut String) {
    match block {
        Block::Section(s) => dump_section(s, depth, out),
        Block::Paragraph(p) => line(out, depth, &format!("абзац: {}", inlines(&p.content))),
        Block::List(l) => {
            let style = match l.style {
                ListStyle::Hyphen => "дефисы",
                ListStyle::Letters => "буквы",
                ListStyle::Numbers => "цифры",
            };
            line(out, depth, &format!("перечисление ({style})"));
            for item in &l.items {
                let marker = item.marker.as_deref().unwrap_or("?");
                line(out, depth + 1, &format!("элемент {marker}"));
                dump_blocks(&item.blocks, depth + 2, out);
            }
        }
        Block::Table(t) => {
            let caption = t
                .caption
                .as_ref()
                .map(|c| format!(" «{}»", inlines(c)))
                .unwrap_or_else(|| " (без наименования)".to_owned());
            let cols = t.header.len();
            line(
                out,
                depth,
                &format!(
                    "таблица {}{caption}{}: {cols} гр. × {} стр.",
                    number_or_dash(t.number.as_ref()),
                    label_suffix(t.label.as_ref()),
                    t.rows.len()
                ),
            );
            let row = |cells: &[Vec<Inline<'_>>]| {
                let cells: Vec<_> = cells.iter().map(|c| inlines(c)).collect();
                format!("| {} |", cells.join(" | "))
            };
            line(out, depth + 1, &row(&t.header));
            for r in &t.rows {
                line(out, depth + 1, &row(r));
            }
        }
        Block::Figure(f) => line(
            out,
            depth,
            &format!(
                "рисунок {} «{}»{}: {}{}",
                number_or_dash(f.number.as_ref()),
                inlines(&f.caption),
                label_suffix(f.label.as_ref()),
                f.src,
                match f.width {
                    None => String::new(),
                    Some(crate::ir::FigureWidth::Fraction(part)) => {
                        format!(", ширина {}%", part * 100.0)
                    }
                    Some(crate::ir::FigureWidth::Absolute(mm)) => format!(", ширина {} мм", mm.0),
                }
            ),
        ),
        Block::Formula(f) => line(
            out,
            depth,
            &format!(
                "формула ({}){}: {}",
                number_or_dash(f.number.as_ref()),
                label_suffix(f.label.as_ref()),
                f.tex
            ),
        ),
        Block::Note(c) => {
            line(out, depth, "примечание");
            dump_blocks(&c.children, depth + 1, out);
        }
        Block::Where(c) => {
            line(out, depth, "пояснения «где»");
            dump_blocks(&c.children, depth + 1, out);
        }
        Block::Code(c) => {
            let lang = c.lang.as_deref().unwrap_or("—");
            let lines = c.text.lines().count();
            line(out, depth, &format!("код ({lang}): {lines} стр."));
        }
        Block::Footnote(f) => {
            line(out, depth, &format!("сноска [^{}]", f.name));
            dump_blocks(&f.blocks, depth + 1, out);
        }
        Block::Landscape(c) => {
            line(out, depth, "альбомные листы");
            dump_blocks(&c.children, depth + 1, out);
        }
        Block::PageBreak(_) => line(out, depth, "разрыв страницы"),
    }
}

fn dump_section(s: &Section<'_>, depth: usize, out: &mut String) {
    let head = match s.kind {
        SectionKind::Appendix(status) => {
            let status = status.map(|s| s.as_str()).unwrap_or("статус?");
            format!(
                "приложение {} ({status})",
                number_or_dash(s.number.as_ref())
            )
        }
        SectionKind::Unnumbered(None) => "раздел без номера".to_owned(),
        SectionKind::Unnumbered(Some(e)) => format!("элемент .{}", e.class()),
        SectionKind::Regular => format!("раздел {}", number_or_dash(s.number.as_ref())),
    };
    line(
        out,
        depth,
        &format!(
            "{head} «{}»{} [h{}]",
            inlines(&s.title),
            label_suffix(s.label.as_ref()),
            s.level
        ),
    );
    dump_blocks(&s.children, depth + 1, out);
}

/// Строчные элементы в компактной записи: `*курсив*`, `{@tbl:x→1}` и т. п.
fn inlines(items: &[Inline<'_>]) -> String {
    let mut out = String::new();
    for item in items {
        match item {
            Inline::Text(t) => out.push_str(t),
            Inline::Emph(c) => {
                let _ = write!(out, "*{}*", inlines(c));
            }
            Inline::Strong(c) => {
                let _ = write!(out, "**{}**", inlines(c));
            }
            Inline::Sub(c) => {
                let _ = write!(out, "~{}~", inlines(c));
            }
            Inline::Sup(c) => {
                let _ = write!(out, "^{}^", inlines(c));
            }
            Inline::Code(t) => {
                let _ = write!(out, "`{t}`");
            }
            Inline::Math(t) => {
                let _ = write!(out, "${t}$");
            }
            Inline::Link { url, content } => {
                let _ = write!(out, "[{}]({url})", inlines(content));
            }
            Inline::Ref(r) => {
                let target = r.target.as_ref().map(|t| t.text.as_str()).unwrap_or("?");
                let _ = write!(out, "{{@{}→{target}}}", r.label.as_str());
            }
            Inline::FootnoteRef(name) => {
                let _ = write!(out, "[^{name}]");
            }
            Inline::SoftBreak => out.push(' '),
            Inline::HardBreak => out.push_str(" ↵ "),
        }
    }
    out
}
