//! Кнопки форматирования редактора: правки исходника Markdown по выделению.
//!
//! Позиции — в символах (как у курсора egui и `selectionStart` браузера после
//! перевода), а не в байтах. Каждая операция возвращает новый текст и новое
//! выделение, поэтому одинаково подходит обоим редакторам.

/// Результат правки: текст и выделение (символы, начало ≤ конец).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited {
    /// Новый текст.
    pub text: String,
    /// Новое выделение.
    pub selection: (usize, usize),
}

/// Начертание.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inline {
    /// Полужирный: `**текст**`.
    Bold,
    /// Курсив: `*текст*`.
    Italic,
    /// Нижний индекс: `~текст~`.
    Sub,
    /// Верхний индекс: `^текст^`.
    Sup,
}

impl Inline {
    fn marker(self) -> &'static str {
        match self {
            Self::Bold => "**",
            Self::Italic => "*",
            Self::Sub => "~",
            Self::Sup => "^",
        }
    }
}

fn byte(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(b, _)| b)
}

fn chars(text: &str) -> usize {
    text.chars().count()
}

fn ordered(selection: (usize, usize)) -> (usize, usize) {
    (selection.0.min(selection.1), selection.0.max(selection.1))
}

/// Включает или снимает начертание у выделения. Без выделения вставляет пару
/// маркеров и ставит курсор между ними. Пробелы по краям выделения остаются
/// снаружи маркеров — иначе Markdown их не поймёт.
pub fn toggle_inline(text: &str, selection: (usize, usize), style: Inline) -> Edited {
    let marker = style.marker();
    let m = chars(marker);
    let (start, end) = ordered(selection);
    let (sb, eb) = (byte(text, start), byte(text, end));
    let inner = &text[sb..eb];
    let lead = chars(inner) - chars(inner.trim_start());
    let trail = chars(inner) - chars(inner.trim_end());
    let (start, end) = if inner.trim().is_empty() {
        (start, end)
    } else {
        (start + lead, end - trail)
    };
    let (sb, eb) = (byte(text, start), byte(text, end));
    let (before, inner, after) = (&text[..sb], &text[sb..eb], &text[eb..]);

    // Курсив `*` не путать с краем полужирного `**`.
    let lone = |s: &str| style != Inline::Italic || !s.starts_with("**");
    let wrapped_outside = before.ends_with(marker)
        && after.starts_with(marker)
        && (style != Inline::Italic
            || !before.ends_with("**") && !after.starts_with("**")
            || before.ends_with("***") && after.starts_with("***"));
    if wrapped_outside {
        let text = format!(
            "{}{inner}{}",
            &before[..before.len() - marker.len()],
            &after[marker.len()..]
        );
        return Edited {
            text,
            selection: (start - m, end - m),
        };
    }
    let wrapped_inside = chars(inner) >= 2 * m
        && inner.starts_with(marker)
        && inner.ends_with(marker)
        && lone(inner);
    if wrapped_inside {
        let core = &inner[marker.len()..inner.len() - marker.len()];
        return Edited {
            text: format!("{before}{core}{after}"),
            selection: (start, end - 2 * m),
        };
    }
    Edited {
        text: format!("{before}{marker}{inner}{marker}{after}"),
        selection: (start + m, end + m),
    }
}

/// Строки, которых касается выделение: байтовый диапазон от начала первой до
/// конца последней (без перевода строки). Выделение, кончающееся в самом
/// начале строки, эту строку не захватывает.
fn line_span(text: &str, selection: (usize, usize)) -> (usize, usize) {
    let (start, end) = ordered(selection);
    let (sb, mut eb) = (byte(text, start), byte(text, end));
    if eb > sb && text[..eb].ends_with('\n') {
        eb -= 1;
    }
    let first = text[..sb].rfind('\n').map_or(0, |i| i + 1);
    let last = text[eb..].find('\n').map_or(text.len(), |i| eb + i);
    (first, last.max(first))
}

/// Меняет строки выделения функцией `f` и выделяет их целиком.
fn map_lines(text: &str, selection: (usize, usize), f: impl Fn(&str) -> String) -> Edited {
    let (first, last) = line_span(text, selection);
    let changed: Vec<String> = text[first..last].split('\n').map(f).collect();
    let changed = changed.join("\n");
    let start = chars(&text[..first]);
    Edited {
        selection: (start, start + chars(&changed)),
        text: format!("{}{changed}{}", &text[..first], &text[last..]),
    }
}

/// Строка без отступа и маркера списка: (отступ, маркер, текст).
fn split_item(line: &str) -> (&str, Option<ListKind>, &str) {
    let body = line.trim_start_matches(' ');
    let indent = &line[..line.len() - body.len()];
    if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| body.strip_prefix(m)) {
        return (indent, Some(ListKind::Bullet), rest);
    }
    let digits = body.chars().take_while(char::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        let rest = &body[digits..];
        if let Some(rest) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return (indent, Some(ListKind::Numbered), rest);
        }
    }
    (indent, None, body)
}

/// Вид списка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    /// Маркированный: `- пункт` (в документе — тире).
    Bullet,
    /// Нумерованный: `1. пункт` (в документе — «а)», «1)» по уровню).
    Numbered,
}

/// Делает строки выделения пунктами списка `kind`; если все они уже такие —
/// снимает список. Пустые строки между будущими пунктами убираются: это один
/// список, а не несколько списков из одного перечисления (п. 6.7.1).
pub fn toggle_list(text: &str, selection: (usize, usize), kind: ListKind) -> Edited {
    let (first, last) = line_span(text, selection);
    let all_already = text[first..last]
        .split('\n')
        .filter(|l| !l.trim().is_empty())
        .all(|l| split_item(l).1 == Some(kind));
    let marker = match kind {
        ListKind::Bullet => "- ",
        ListKind::Numbered => "1. ",
    };
    let lines: Vec<String> = text[first..last]
        .split('\n')
        .filter(|line| all_already || !line.trim().is_empty())
        .map(|line| {
            if line.trim().is_empty() {
                return line.to_owned();
            }
            let (indent, _, body) = split_item(line);
            let body = strip_heading(body);
            if all_already {
                format!("{indent}{body}")
            } else {
                format!("{indent}{marker}{body}")
            }
        })
        .collect();
    replace_lines(text, first, last, &lines.join("\n"))
}

fn replace_lines(text: &str, first: usize, last: usize, changed: &str) -> Edited {
    let start = chars(&text[..first]);
    Edited {
        selection: (start, start + chars(changed)),
        text: format!("{}{changed}{}", &text[..first], &text[last..]),
    }
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// Почему пункт нельзя сдвинуть глубже.
pub const NO_PARENT: &str = "глубже можно сдвинуть только пункт, над которым стоит пункт того же уровня — он станет родителем";

/// Сдвигает пункты выделения на уровень глубже или выше. Три пробела
/// подходят и под `- `, и под `1. `.
///
/// Глубже — только под пункт того же уровня над выделением (он становится
/// родителем). Если родительский список маркированный, он становится
/// нумерованным: дефисный список не делят на вложенные (п. 6.7.4).
pub fn shift_list(
    text: &str,
    selection: (usize, usize),
    deeper: bool,
) -> Result<Edited, &'static str> {
    let (first, last) = line_span(text, selection);
    if !deeper {
        let lines: Vec<String> = text[first..last]
            .split('\n')
            .map(|line| {
                let spaces = indent_of(line);
                line[spaces.min(3)..].to_owned()
            })
            .collect();
        return Ok(replace_lines(text, first, last, &lines.join("\n")));
    }
    let all: Vec<&str> = text.split('\n').collect();
    let first_line = text[..first].matches('\n').count();
    let last_line = first_line + text[first..last].matches('\n').count();
    let level = indent_of(all[first_line]);
    // Родитель — ближайший непустой пункт выше с тем же отступом.
    let parent = all[..first_line]
        .iter()
        .rposition(|l| !l.trim().is_empty() && indent_of(l) <= level)
        .filter(|&i| indent_of(all[i]) == level && split_item(all[i]).1.is_some())
        .ok_or(NO_PARENT)?;
    if split_item(all[first_line]).1.is_none() {
        return Err(NO_PARENT);
    }
    let mut lines: Vec<String> = all.iter().map(|l| (*l).to_owned()).collect();
    for line in &mut lines[first_line..=last_line] {
        if !line.trim().is_empty() {
            *line = format!("   {line}");
        }
    }
    // Весь родительский список: пункты того же отступа вокруг, с их вложенными.
    if split_item(all[parent]).1 == Some(ListKind::Bullet) {
        let in_list = |l: &str| {
            l.trim().is_empty()
                || indent_of(l) > level
                || (indent_of(l) == level && split_item(l).1.is_some())
        };
        let mut top = parent;
        while top > 0 && in_list(all[top - 1]) && !all[top - 1].trim().is_empty() {
            top -= 1;
        }
        let mut bottom = parent;
        while bottom + 1 < lines.len()
            && in_list(&lines[bottom + 1])
            && !lines[bottom + 1].trim().is_empty()
        {
            bottom += 1;
        }
        for line in &mut lines[top..=bottom] {
            if indent_of(line) == level
                && let (indent, Some(ListKind::Bullet), body) = split_item(line)
            {
                *line = format!("{indent}1. {body}");
            }
        }
    }
    // Выделение — сдвинутые строки.
    let start: usize = lines[..first_line].iter().map(|l| chars(l) + 1).sum();
    let len: usize = lines[first_line..=last_line]
        .iter()
        .map(|l| chars(l))
        .sum::<usize>()
        + (last_line - first_line);
    Ok(Edited {
        text: lines.join("\n"),
        selection: (start, start + len),
    })
}

fn strip_heading(line: &str) -> &str {
    let hashes = line.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        line[hashes..].trim_start()
    } else {
        line
    }
}

/// Делает строки выделения заголовком уровня `level` (1 — раздел, 2 —
/// подраздел, 3 — пункт); 0 — обычный текст. Маркер списка снимается.
pub fn set_heading(text: &str, selection: (usize, usize), level: u8) -> Edited {
    map_lines(text, selection, |line| {
        if line.trim().is_empty() {
            return line.to_owned();
        }
        let (_, _, body) = split_item(line);
        let body = strip_heading(body);
        match level {
            0 => body.to_owned(),
            n => format!("{} {body}", "#".repeat(usize::from(n.min(6)))),
        }
    })
}

/// Уровень заголовка строки с курсором (0 — не заголовок): для подписи кнопки.
pub fn heading_at(text: &str, cursor: usize) -> u8 {
    let (first, last) = line_span(text, (cursor, cursor));
    let line = &text[first..last];
    let hashes = line.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        u8::try_from(hashes).unwrap_or(0)
    } else {
        0
    }
}

/// Вставляет разрыв страницы `\\newpage` отдельным абзацем на место курсора.
pub fn insert_page_break(text: &str, selection: (usize, usize)) -> Edited {
    let (at, _) = ordered(selection);
    let (text, cursor) = crate::insert_block(text, at, "\\newpage");
    Edited {
        text,
        selection: (cursor, cursor),
    }
}

/// Помещает строки выделения на альбомные листы: `::: landscape` … `:::`
/// отдельными абзацами вокруг. Без выделения — пустой блок с курсором внутри.
pub fn wrap_landscape(text: &str, selection: (usize, usize)) -> Edited {
    let (start, end) = ordered(selection);
    if start == end {
        let (text, cursor) = crate::insert_block(text, start, "::: landscape\n\n:::");
        // Курсор — на пустой строке внутри блока.
        let inside = cursor - chars(":::") - 1;
        return Edited {
            text,
            selection: (inside, inside),
        };
    }
    let (first, last) = line_span(text, selection);
    let inner = &text[first..last];
    let before = &text[..first];
    let after = &text[last..];
    let lead = if before.is_empty() || before.ends_with("\n\n") {
        ""
    } else {
        "\n"
    };
    let trail = if after.starts_with("\n\n") || after.is_empty() {
        ""
    } else {
        "\n"
    };
    let wrapped = format!("{lead}::: landscape\n{inner}\n:::{trail}");
    let s = chars(before) + chars(lead) + chars("::: landscape\n");
    Edited {
        text: format!("{before}{wrapped}{after}"),
        selection: (s, s + chars(inner)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sel(text: &str, part: &str) -> (usize, usize) {
        let b = text.find(part).unwrap();
        let s = text[..b].chars().count();
        (s, s + part.chars().count())
    }

    #[test]
    fn bold_wraps_and_unwraps() {
        let text = "Это важный текст.";
        let on = toggle_inline(text, sel(text, "важный"), Inline::Bold);
        assert_eq!(on.text, "Это **важный** текст.");
        assert_eq!(on.selection, sel(&on.text, "важный"));
        let off = toggle_inline(&on.text, on.selection, Inline::Bold);
        assert_eq!(off.text, text);
        // Выделение вместе с маркерами тоже снимается.
        let off = toggle_inline(&on.text, sel(&on.text, "**важный**"), Inline::Bold);
        assert_eq!(off.text, text);
    }

    #[test]
    fn spaces_stay_outside_markers() {
        let text = "Это важный текст.";
        let on = toggle_inline(text, sel(text, " важный "), Inline::Italic);
        assert_eq!(on.text, "Это *важный* текст.");
    }

    #[test]
    fn empty_selection_inserts_pair() {
        let on = toggle_inline("ab", (1, 1), Inline::Sup);
        assert_eq!(on.text, "a^^b");
        assert_eq!(on.selection, (2, 2));
    }

    #[test]
    fn italic_inside_bold_is_added_not_removed() {
        let text = "**слово**";
        let on = toggle_inline(text, sel(text, "слово"), Inline::Italic);
        assert_eq!(on.text, "***слово***");
        let off = toggle_inline(&on.text, sel(&on.text, "слово"), Inline::Italic);
        assert_eq!(off.text, text);
    }

    #[test]
    fn lists_toggle_and_switch_kind() {
        let text = "Задачи:\nсбор данных;\nпередача.\n";
        let bullets = toggle_list(text, sel(text, "сбор данных;\nпередача."), ListKind::Bullet);
        assert_eq!(bullets.text, "Задачи:\n- сбор данных;\n- передача.\n");
        let numbered = toggle_list(&bullets.text, bullets.selection, ListKind::Numbered);
        assert_eq!(numbered.text, "Задачи:\n1. сбор данных;\n1. передача.\n");
        let plain = toggle_list(&numbered.text, numbered.selection, ListKind::Numbered);
        assert_eq!(plain.text, text);
    }

    #[test]
    fn list_levels_shift() {
        let text = "- а\n- б\n";
        let deeper = shift_list(text, sel(text, "б"), true).unwrap();
        // Дефисный родитель не делится на вложенные — становится нумерованным.
        assert_eq!(deeper.text, "1. а\n   - б\n");
        let back = shift_list(&deeper.text, sel(&deeper.text, "б"), false).unwrap();
        assert_eq!(back.text, "1. а\n- б\n");
    }

    #[test]
    fn deeper_needs_parent_item() {
        let text = "Текст:\n\n- а\n- б\n";
        assert_eq!(
            shift_list(text, sel(text, "а"), true),
            Err(NO_PARENT),
            "первый пункт"
        );
        let text = "Абзац.\n";
        assert_eq!(shift_list(text, (0, 0), true), Err(NO_PARENT), "не пункт");
        let text = "1. а\n   1. б\n   1. в\n";
        let deeper = shift_list(text, sel(text, "в"), true).unwrap();
        assert_eq!(deeper.text, "1. а\n   1. б\n      1. в\n");
    }

    #[test]
    fn list_from_paragraphs_is_one_tight_list() {
        let text = "Задачи:\n\nсбор;\n\nпередача.\n";
        let edited = toggle_list(text, sel(text, "сбор;\n\nпередача."), ListKind::Bullet);
        assert_eq!(edited.text, "Задачи:\n\n- сбор;\n- передача.\n");
    }

    #[test]
    fn headings_replace_level_and_list_marker() {
        let text = "Текст\n- Состав данных\nещё";
        let h2 = set_heading(text, sel(text, "Состав"), 2);
        assert_eq!(h2.text, "Текст\n## Состав данных\nещё");
        assert_eq!(heading_at(&h2.text, sel(&h2.text, "Состав").0), 2);
        let h1 = set_heading(&h2.text, sel(&h2.text, "Состав"), 1);
        assert_eq!(h1.text, "Текст\n# Состав данных\nещё");
        let plain = set_heading(&h1.text, sel(&h1.text, "Состав"), 0);
        assert_eq!(plain.text, "Текст\nСостав данных\nещё");
    }

    #[test]
    fn page_break_is_own_paragraph() {
        let text = "Первый абзац.\nВторой абзац.";
        let at = text.find("\nВторой").unwrap();
        let edited = insert_page_break(
            text,
            (text[..at].chars().count(), text[..at].chars().count()),
        );
        assert_eq!(edited.text, "Первый абзац.\n\n\\newpage\n\nВторой абзац.");
    }

    #[test]
    fn landscape_wraps_selected_lines() {
        let text = "Текст:\n\nTable: Т\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nДальше.";
        let table = sel(text, "Table: Т\n\n| a | b |\n|---|---|\n| 1 | 2 |");
        let edited = wrap_landscape(text, table);
        assert_eq!(
            edited.text,
            "Текст:\n\n::: landscape\nTable: Т\n\n| a | b |\n|---|---|\n| 1 | 2 |\n:::\n\nДальше."
        );
        let empty = wrap_landscape("Абзац.", (6, 6));
        assert_eq!(empty.text, "Абзац.\n\n::: landscape\n\n:::\n");
        let (c, _) = empty.selection;
        assert_eq!(
            empty.text.chars().skip(c).take(4).collect::<String>(),
            "\n:::"
        );
    }

    #[test]
    fn selection_ending_at_line_start_skips_that_line() {
        let text = "раз\nдва\n";
        let edited = toggle_list(text, (0, 4), ListKind::Bullet);
        assert_eq!(edited.text, "- раз\nдва\n");
    }
}
