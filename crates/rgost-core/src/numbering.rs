//! Нумерация разделов, приложений, таблиц, рисунков, формул и перечислений;
//! разрешение перекрёстных ссылок.

use std::collections::HashMap;

use crate::diag::{Diagnostic, Span};
use crate::ir::{
    AppendixDesignation, Block, Document, Inline, ListStyle, ObjectKind, ObjectNumber, RefTarget,
    Section, SectionKind, SectionNumber, plain_text,
};
use crate::profile::{Numbering, Profile};

/// Буквы русского алфавита для приложений — без Ё, З, Й, О, Ч, Ь, Ы, Ъ (п. 6.3.5).
const CYRILLIC: &str = "АБВГДЕЖИКЛМНПРСТУФХЦШЩЭЮЯ";
/// Латинские буквы — без I и O (п. 6.3.5).
const LATIN: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ";

/// Обозначение `index`-го приложения (с 0): А…Я, затем A…Z, затем 1, 2, …
pub fn appendix_designation(index: usize) -> AppendixDesignation {
    let cyr = CYRILLIC.chars().count();
    let lat = LATIN.chars().count();
    if let Some(c) = CYRILLIC.chars().nth(index) {
        AppendixDesignation::Cyrillic(c)
    } else if let Some(c) = LATIN.chars().nth(index - cyr) {
        AppendixDesignation::Latin(c)
    } else {
        AppendixDesignation::Arabic((index - cyr - lat + 1) as u32)
    }
}

/// Маркер `index`-го элемента перечисления (с 0).
pub fn list_marker(style: ListStyle, index: usize) -> String {
    match style {
        ListStyle::Hyphen => "-".to_owned(),
        ListStyle::Letters => {
            let letter = appendix_designation(index).to_string().to_lowercase();
            format!("{letter})")
        }
        ListStyle::Numbers => format!("{})", index + 1),
    }
}

/// Нумерует документ и разрешает ссылки. Возвращает диагностики.
pub fn number(doc: &mut Document<'_>, profile: &Profile) -> Vec<Diagnostic> {
    let mode = doc
        .meta
        .layout
        .numbering
        .unwrap_or(profile.numbering.objects);
    let mut n = Numberer {
        mode,
        top: 0,
        appendices: 0,
        prefix: None,
        tables: 0,
        figures: 0,
        formulas: 0,
        labels: HashMap::new(),
        diags: Vec::new(),
    };
    n.blocks(&mut doc.body, &Parent::Root);

    let Numberer {
        labels, mut diags, ..
    } = n;
    visit_inlines_mut(&mut doc.body, &mut |inline| {
        if let Inline::Ref(r) = inline {
            match labels.get(r.label.as_str()) {
                Some((target, _)) => r.target = Some(target.clone()),
                None => diags.push(Diagnostic::warning(
                    "ref::unresolved",
                    format!("ссылка на несуществующую метку {}", r.label),
                    r.span,
                )),
            }
        }
    });
    diags
}

enum Parent {
    Root,
    Numbered(SectionNumber),
    Unnumbered,
}

struct Numberer {
    mode: Numbering,
    /// Счётчик разделов верхнего уровня.
    top: u32,
    /// Сколько приложений уже обозначено.
    appendices: usize,
    /// Префикс номеров объектов: номер раздела или обозначение приложения.
    prefix: Option<String>,
    tables: u32,
    figures: u32,
    formulas: u32,
    labels: HashMap<String, (RefTarget, Span)>,
    diags: Vec<Diagnostic>,
}

impl Numberer {
    fn blocks(&mut self, blocks: &mut [Block<'_>], parent: &Parent) {
        let mut child_seq = 0;
        for block in blocks {
            match block {
                Block::Section(s) => {
                    let number = self.section_number(s, parent, &mut child_seq);
                    s.number = number.clone();
                    self.register_section(s);
                    let ctx = match number {
                        Some(n) => Parent::Numbered(n),
                        None => Parent::Unnumbered,
                    };
                    self.blocks(&mut s.children, &ctx);
                }
                Block::Table(t) => {
                    t.number = Some(self.next_object(ObjectKind::Table));
                    if let Some(label) = &t.label {
                        let text = t.number.as_ref().expect("только что задан").to_string();
                        self.register(label.as_str(), ObjectKind::Table, text, t.span);
                    }
                }
                Block::Figure(f) => {
                    f.number = Some(self.next_object(ObjectKind::Figure));
                    if let Some(label) = &f.label {
                        let text = f.number.as_ref().expect("только что задан").to_string();
                        self.register(label.as_str(), ObjectKind::Figure, text, f.span);
                    }
                }
                Block::Formula(f) => {
                    f.number = Some(self.next_object(ObjectKind::Formula));
                    if let Some(label) = &f.label {
                        let number = f.number.as_ref().expect("только что задан");
                        self.register(
                            label.as_str(),
                            ObjectKind::Formula,
                            format!("({number})"),
                            f.span,
                        );
                    }
                }
                Block::List(list) => {
                    for (i, item) in list.items.iter_mut().enumerate() {
                        item.marker = Some(list_marker(list.style, i));
                        self.blocks(&mut item.blocks, parent);
                    }
                }
                Block::Note(c) | Block::Where(c) | Block::Landscape(c) => {
                    self.blocks(&mut c.children, parent)
                }
                Block::Footnote(f) => self.blocks(&mut f.blocks, parent),
                Block::Paragraph(_) | Block::Code(_) | Block::PageBreak(_) => {}
            }
        }
    }

    fn section_number(
        &mut self,
        s: &Section<'_>,
        parent: &Parent,
        child_seq: &mut u32,
    ) -> Option<SectionNumber> {
        match (s.kind, parent) {
            (SectionKind::Unnumbered(_), _) | (_, Parent::Unnumbered) => None,
            (SectionKind::Appendix(_), _) => {
                let designation = appendix_designation(self.appendices);
                self.appendices += 1;
                self.start_scope(designation.to_string());
                Some(SectionNumber {
                    appendix: Some(designation),
                    parts: Vec::new(),
                })
            }
            (SectionKind::Regular, Parent::Root) => {
                self.top += 1;
                if self.mode == Numbering::PerSection {
                    self.start_scope(self.top.to_string());
                } else {
                    // После приложений обычные разделы снова без префикса.
                    self.prefix = None;
                }
                Some(SectionNumber {
                    appendix: None,
                    parts: vec![self.top],
                })
            }
            (SectionKind::Regular, Parent::Numbered(p)) => {
                *child_seq += 1;
                let mut parts = p.parts.clone();
                parts.push(*child_seq);
                Some(SectionNumber {
                    appendix: p.appendix,
                    parts,
                })
            }
        }
    }

    /// Новая область нумерации объектов: раздел (при нумерации в пределах
    /// раздела) или приложение (всегда).
    fn start_scope(&mut self, prefix: String) {
        self.prefix = Some(prefix);
        self.tables = 0;
        self.figures = 0;
        self.formulas = 0;
    }

    fn next_object(&mut self, kind: ObjectKind) -> ObjectNumber {
        let counter = match kind {
            ObjectKind::Table => &mut self.tables,
            ObjectKind::Figure => &mut self.figures,
            ObjectKind::Formula => &mut self.formulas,
            ObjectKind::Section | ObjectKind::Appendix => {
                unreachable!("разделы нумеруются отдельно")
            }
        };
        *counter += 1;
        ObjectNumber {
            prefix: self.prefix.clone(),
            seq: *counter,
        }
    }

    fn register_section(&mut self, s: &Section<'_>) {
        let Some(label) = &s.label else { return };
        let kind = match s.kind {
            SectionKind::Appendix(_) => ObjectKind::Appendix,
            _ => ObjectKind::Section,
        };
        let text = match &s.number {
            Some(n) => n.to_string(),
            None => format!("«{}»", plain_text(&s.title)),
        };
        self.register(label.as_str(), kind, text, s.span);
    }

    fn register(&mut self, label: &str, kind: ObjectKind, text: String, span: Span) {
        if self.labels.contains_key(label) {
            self.diags.push(Diagnostic::error(
                "label::duplicate",
                format!("метка #{label} уже определена выше"),
                span,
            ));
            return;
        }
        self.labels
            .insert(label.to_owned(), (RefTarget { kind, text }, span));
    }
}

/// Обходит все строчные элементы документа, включая вложенные.
pub fn visit_inlines_mut<'src>(blocks: &mut [Block<'src>], f: &mut impl FnMut(&mut Inline<'src>)) {
    for block in blocks {
        match block {
            Block::Section(s) => {
                visit_seq(&mut s.title, f);
                visit_inlines_mut(&mut s.children, f);
            }
            Block::Paragraph(p) => visit_seq(&mut p.content, f),
            Block::List(l) => {
                for item in &mut l.items {
                    visit_inlines_mut(&mut item.blocks, f);
                }
            }
            Block::Table(t) => {
                if let Some(c) = &mut t.caption {
                    visit_seq(c, f);
                }
                for cell in t.header.iter_mut().chain(t.rows.iter_mut().flatten()) {
                    visit_seq(cell, f);
                }
            }
            Block::Figure(fig) => visit_seq(&mut fig.caption, f),
            Block::Note(c) | Block::Where(c) | Block::Landscape(c) => {
                visit_inlines_mut(&mut c.children, f)
            }
            Block::Footnote(n) => visit_inlines_mut(&mut n.blocks, f),
            Block::Formula(_) | Block::Code(_) | Block::PageBreak(_) => {}
        }
    }
}

fn visit_seq<'src>(inlines: &mut [Inline<'src>], f: &mut impl FnMut(&mut Inline<'src>)) {
    for inline in inlines {
        f(inline);
        match inline {
            Inline::Emph(c)
            | Inline::Strong(c)
            | Inline::Sub(c)
            | Inline::Sup(c)
            | Inline::Link { content: c, .. } => visit_seq(c, f),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appendix_letters_skip_forbidden() {
        // 33 буквы алфавита минус 8 исключённых
        let cyr = CYRILLIC.chars().count();
        assert_eq!(cyr, 25);
        let letters: String = (0..cyr)
            .map(|i| appendix_designation(i).to_string())
            .collect();
        assert_eq!(letters, CYRILLIC);
        for forbidden in ['Ё', 'З', 'Й', 'О', 'Ч', 'Ь', 'Ы', 'Ъ'] {
            assert!(!letters.contains(forbidden));
        }
        assert_eq!(appendix_designation(cyr), AppendixDesignation::Latin('A'));
        assert_eq!(
            appendix_designation(cyr + 24),
            AppendixDesignation::Arabic(1)
        );
    }

    #[test]
    fn list_markers() {
        assert_eq!(list_marker(ListStyle::Hyphen, 5), "-");
        assert_eq!(list_marker(ListStyle::Letters, 0), "а)");
        // после «ж» идёт «и»: «з» пропускается
        assert_eq!(list_marker(ListStyle::Letters, 7), "и)");
        assert_eq!(list_marker(ListStyle::Numbers, 2), "3)");
    }
}
