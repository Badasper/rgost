//! Заглушить правило `check` из редактора: правки исходника (FR-9).
//!
//! «Здесь» — комментарий `<!-- rgost-allow: код -->` у строки с замечанием,
//! «во всём документе» — код в `[lint] allow` метаданных `+++`.

/// Добавляет директиву для строки, где стоит байт `at`. В конце строки с
/// текстом (абзац, пункт списка) комментарий действует только на неё; перед
/// заголовком, рисунком, формулой, подписью таблицы — отдельной строкой выше
/// (в конце строки он испортил бы атрибуты `{#…}` или таблицу).
pub fn allow_here(text: &str, at: usize, code: &str) -> String {
    let at = at.min(text.len());
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let line = &text[start..end];
    let comment = format!("<!-- rgost-allow: {code} -->");
    // Уже есть директива на этой строке — дописываем код в неё.
    if let Some(pos) = line.find("<!-- rgost-allow:") {
        let close = line[pos..].find("-->").map(|i| start + pos + i);
        if let Some(close) = close {
            if line[pos..].contains(code) {
                return text.to_owned();
            }
            let before = text[..close].trim_end();
            return format!("{before}, {code} {}", &text[close..]);
        }
    }
    let body = line.trim_start();
    let own_line = body.starts_with(['#', '!', '|', '$', ':'])
        || body.starts_with("Table:")
        || body.trim_end().ends_with('}')
        || body.is_empty();
    if own_line {
        let indent = &line[..line.len() - body.len()];
        format!("{}{indent}{comment}\n{}", &text[..start], &text[start..])
    } else {
        format!("{} {comment}{}", text[..end].trim_end(), &text[end..])
    }
}

/// Добавляет код в `[lint] allow` метаданных `+++` (создаёт таблицу или
/// блок метаданных, если их нет).
pub fn allow_everywhere(text: &str, code: &str) -> String {
    let quoted = format!("\"{code}\"");
    let Some(rest) = text.strip_prefix("+++\n") else {
        return format!("+++\n[lint]\nallow = [{quoted}]\n+++\n\n{text}");
    };
    let Some(close) = rest.find("\n+++").map(|i| i + 4) else {
        return text.to_owned();
    };
    let meta = &rest[..close];
    if let Some(lint) = meta.find("[lint]") {
        let section_end = meta[lint + 6..]
            .find("\n[")
            .map_or(meta.len(), |i| lint + 6 + i);
        let section = &meta[lint..section_end];
        if let Some(open) = section.find("allow = [") {
            let list_start = 4 + lint + open + "allow = [".len();
            let list_end = text[list_start..].find(']').map(|i| list_start + i);
            let Some(list_end) = list_end else {
                return text.to_owned();
            };
            let list = text[list_start..list_end].trim();
            if list.contains(&quoted) {
                return text.to_owned();
            }
            let joined = if list.is_empty() {
                quoted
            } else {
                format!("{list}, {quoted}")
            };
            return format!("{}{joined}{}", &text[..list_start], &text[list_end..]);
        }
        let insert = 4 + lint + "[lint]".len();
        return format!("{}\nallow = [{quoted}]{}", &text[..insert], &text[insert..]);
    }
    let insert = 4 + close - 3;
    format!(
        "{}\n[lint]\nallow = [{quoted}]\n{}",
        text[..insert].trim_end(),
        &text[insert..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_item_gets_trailing_comment() {
        let text = "Есть:\n\n- Генезис — центр;\n- база.\n";
        let at = text.find("Генезис").unwrap();
        assert_eq!(
            allow_here(text, at, "gost::list-item-case"),
            "Есть:\n\n- Генезис — центр; <!-- rgost-allow: gost::list-item-case -->\n- база.\n"
        );
    }

    #[test]
    fn attributes_and_tables_get_comment_line_above() {
        let text = "Текст.\n\n![Схема](a.png){#fig:a}\n";
        let at = text.find("![").unwrap();
        assert_eq!(
            allow_here(text, at, "gost::figure-ref"),
            "Текст.\n\n<!-- rgost-allow: gost::figure-ref -->\n![Схема](a.png){#fig:a}\n"
        );
    }

    #[test]
    fn second_code_joins_existing_comment() {
        let text = "- Генезис <!-- rgost-allow: a -->\n";
        assert_eq!(
            allow_here(text, 2, "b"),
            "- Генезис <!-- rgost-allow: a, b -->\n"
        );
        assert_eq!(allow_here(text, 2, "a"), text, "код уже есть");
    }

    #[test]
    fn everywhere_edits_front_matter() {
        let plain = "# Р\n";
        assert_eq!(
            allow_everywhere(plain, "x"),
            "+++\n[lint]\nallow = [\"x\"]\n+++\n\n# Р\n"
        );
        let meta = "+++\n[document]\ntitle = \"Т\"\n+++\n\n# Р\n";
        let once = allow_everywhere(meta, "x");
        assert_eq!(
            once,
            "+++\n[document]\ntitle = \"Т\"\n[lint]\nallow = [\"x\"]\n+++\n\n# Р\n"
        );
        let twice = allow_everywhere(&once, "y");
        assert!(twice.contains("allow = [\"x\", \"y\"]"), "{twice}");
        assert_eq!(allow_everywhere(&twice, "y"), twice);
    }
}
