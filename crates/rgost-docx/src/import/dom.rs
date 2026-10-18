//! Маленькое XML-дерево поверх quick-xml: части `.docx` невелики, а обходить
//! дерево рекурсивными функциями проще, чем держать состояние потокового разбора.
//!
//! Имена элементов хранятся как записаны, с префиксом: `w:p`, `m:oMath`. Word,
//! LibreOffice и Google Docs пишут стандартные префиксы, на них и рассчитываем.

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

/// Узел дерева.
#[derive(Debug, Clone)]
pub enum Node {
    /// Элемент.
    Elem(Element),
    /// Текст (сущности уже раскрыты).
    Text(String),
}

/// Элемент с атрибутами и детьми.
#[derive(Debug, Clone, Default)]
pub struct Element {
    /// Имя с префиксом.
    pub name: String,
    /// Атрибуты: имя с префиксом → значение.
    pub attrs: Vec<(String, String)>,
    /// Дети по порядку.
    pub children: Vec<Node>,
}

impl Element {
    /// Значение атрибута.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// Дочерние элементы.
    pub fn elems(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Elem(e) => Some(e),
            Node::Text(_) => None,
        })
    }

    /// Первый дочерний элемент с именем.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elems().find(|e| e.name == name)
    }

    /// Первый потомок с именем (поиск в глубину).
    pub fn find(&self, name: &str) -> Option<&Element> {
        self.elems().find_map(|e| {
            if e.name == name {
                Some(e)
            } else {
                e.find(name)
            }
        })
    }

    /// Все потомки с именем, по порядку документа.
    pub fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a Element>) {
        for e in self.elems() {
            if e.name == name {
                out.push(e);
            } else {
                e.find_all(name, out);
            }
        }
    }

    /// `w:val` дочернего элемента: `<w:pStyle w:val="Heading1"/>` → `Heading1`.
    pub fn child_val(&self, name: &str) -> Option<&str> {
        self.child(name).and_then(|e| e.attr("w:val"))
    }

    /// Признак-переключатель вида `<w:b/>`: есть и не выключен через `w:val`.
    pub fn flag(&self, name: &str) -> bool {
        self.child(name)
            .is_some_and(|e| !matches!(e.attr("w:val"), Some("0" | "false" | "off" | "none")))
    }

    /// Весь текст внутри, без разметки.
    pub fn text(&self) -> String {
        let mut out = String::new();
        self.collect_text(&mut out);
        out
    }

    fn collect_text(&self, out: &mut String) {
        for child in &self.children {
            match child {
                Node::Text(t) => out.push_str(t),
                Node::Elem(e) => e.collect_text(out),
            }
        }
    }
}

/// Ошибка разбора XML.
#[derive(Debug, thiserror::Error)]
#[error("{part}: {message}")]
pub struct XmlError {
    /// Часть пакета.
    pub part: String,
    /// Что не так.
    pub message: String,
}

/// Разбирает XML в дерево; возвращает корневой элемент.
pub fn parse(part: &str, xml: &[u8]) -> Result<Element, XmlError> {
    let err = |message: String| XmlError {
        part: part.to_owned(),
        message,
    };
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    // Стек открытых элементов; на дне — фиктивный корень.
    let mut stack = vec![Element::default()];
    let mut buf = Vec::new();
    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|e| err(e.to_string()))?;
        match event {
            Event::Start(e) => stack.push(element(&e).map_err(err)?),
            Event::Empty(e) => {
                let elem = element(&e).map_err(err)?;
                push(&mut stack, Node::Elem(elem));
            }
            Event::End(_) => {
                let done = stack.pop().filter(|_| !stack.is_empty());
                let Some(done) = done else {
                    return Err(err("лишний закрывающий тег".into()));
                };
                push(&mut stack, Node::Elem(done));
            }
            Event::Text(t) => {
                let text = t.decode().map_err(|e| err(e.to_string()))?;
                push_text(&mut stack, &text);
            }
            Event::CData(t) => {
                let text = t.decode().map_err(|e| err(e.to_string()))?;
                push_text(&mut stack, &text);
            }
            Event::GeneralRef(r) => {
                let ch = match r.resolve_char_ref().map_err(|e| err(e.to_string()))? {
                    Some(ch) => ch.to_string(),
                    None => {
                        let name = r.decode().map_err(|e| err(e.to_string()))?;
                        match name.as_ref() {
                            "amp" => "&",
                            "lt" => "<",
                            "gt" => ">",
                            "quot" => "\"",
                            "apos" => "'",
                            _ => "",
                        }
                        .to_owned()
                    }
                };
                push_text(&mut stack, &ch);
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    let root = stack
        .pop()
        .filter(|_| stack.is_empty())
        .ok_or_else(|| err("не закрыты теги".into()))?;
    root.children
        .into_iter()
        .find_map(|n| match n {
            Node::Elem(e) => Some(e),
            Node::Text(_) => None,
        })
        .ok_or_else(|| err("пустой документ".into()))
}

fn element(e: &BytesStart<'_>) -> Result<Element, String> {
    let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
    let mut attrs = Vec::new();
    for a in e.attributes() {
        let a = a.map_err(|e| e.to_string())?;
        let key = String::from_utf8_lossy(a.key.as_ref()).into_owned();
        let value = a.unescape_value().map_err(|e| e.to_string())?.into_owned();
        attrs.push((key, value));
    }
    Ok(Element {
        name,
        attrs,
        children: Vec::new(),
    })
}

fn push(stack: &mut [Element], node: Node) {
    if let Some(top) = stack.last_mut() {
        top.children.push(node);
    }
}

/// Текст склеивается с предыдущим текстовым узлом: сущности приходят отдельными
/// событиями, а потребителю нужен цельный `w:t`.
fn push_text(stack: &mut [Element], text: &str) {
    let Some(top) = stack.last_mut() else { return };
    if let Some(Node::Text(prev)) = top.children.last_mut() {
        prev.push_str(text);
    } else {
        top.children.push(Node::Text(text.to_owned()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tree_with_entities() {
        let root = parse(
            "t",
            br#"<?xml version="1.0"?><w:p a="1 &amp; 2"><w:r><w:t>A &lt; B&#x2014;C</w:t></w:r><w:b/></w:p>"#,
        )
        .unwrap();
        assert_eq!(root.name, "w:p");
        assert_eq!(root.attr("a"), Some("1 & 2"));
        assert_eq!(root.text(), "A < B—C");
        assert!(root.flag("w:b"));
        assert!(root.find("w:t").is_some());
    }
}
