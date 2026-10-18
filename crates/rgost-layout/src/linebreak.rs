//! Разбиение абзаца на строки: жадный алгоритм «первый подходящий» с
//! переносами по слогам (hypher) и выключкой по ширине.
//!
//! Слово может состоять из нескольких кусков разного начертания
//! («**полу**жирный»); переносится только слово из одного куска.

use rgost_fonts::Style;

use crate::shape::{Shaped, shape};
use crate::text::Run;

/// Выравнивание строк абзаца.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// По ширине; последняя строка — влево.
    Justify,
    /// Влево.
    Left,
    /// По центру.
    Center,
}

/// Параметры абзаца.
#[derive(Debug, Clone, Copy)]
pub struct ParStyle {
    /// Кегль, пт.
    pub size: f32,
    /// Ширина набора, пт.
    pub width: f32,
    /// Отступ первой строки, пт.
    pub first_indent: f32,
    /// Выравнивание.
    pub align: Align,
    /// Разрешены ли переносы (в заголовках — нет, п. 6.6.2).
    pub hyphenate: bool,
}

/// Свёрстанная строка: куски с координатой x от левого края набора.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Куски текста.
    pub runs: Vec<(f32, Shaped)>,
}

/// Минимальная длина слова для переноса и минимум букв по краям.
const MIN_WORD: usize = 5;
const MIN_EDGE: usize = 2;

#[derive(Debug, Clone)]
enum Token {
    Word(Vec<Shaped>),
    Space(f32),
    Break,
}

impl Token {
    fn width(&self) -> f32 {
        match self {
            Token::Word(parts) => parts.iter().map(|p| p.width).sum(),
            Token::Space(w) => *w,
            Token::Break => 0.0,
        }
    }
}

/// Слова и пробелы из прогонов.
fn tokenize(runs: &[Run], size: f32) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut word: Vec<Shaped> = Vec::new();
    let flush = |word: &mut Vec<Shaped>, tokens: &mut Vec<Token>| {
        if !word.is_empty() {
            tokens.push(Token::Word(std::mem::take(word)));
        }
    };
    for run in runs {
        match run {
            Run::Break => {
                flush(&mut word, &mut tokens);
                tokens.push(Token::Break);
            }
            Run::Text(text, style) => {
                let mut rest = text.as_str();
                while !rest.is_empty() {
                    let ws = rest.len() - rest.trim_start().len();
                    if ws > 0 {
                        flush(&mut word, &mut tokens);
                        if !matches!(tokens.last(), Some(Token::Space(_))) {
                            tokens.push(Token::Space(shape(" ", *style, size).width));
                        }
                        rest = &rest[ws..];
                        continue;
                    }
                    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                    word.push(shape(&rest[..end], *style, size));
                    rest = &rest[end..];
                }
            }
        }
    }
    flush(&mut word, &mut tokens);
    tokens
}

/// Строка в процессе набора.
#[derive(Default)]
struct Builder {
    tokens: Vec<Token>,
    width: f32,
}

impl Builder {
    fn is_empty(&self) -> bool {
        !self.tokens.iter().any(|t| matches!(t, Token::Word(_)))
    }

    fn push(&mut self, token: Token) {
        self.width += token.width();
        self.tokens.push(token);
    }

    /// Убирает пробелы в конце строки.
    fn trim(&mut self) {
        while let Some(Token::Space(w)) = self.tokens.last() {
            self.width -= w;
            self.tokens.pop();
        }
    }
}

/// Разбивает абзац на строки.
pub fn break_lines(runs: &[Run], ps: &ParStyle) -> Vec<Line> {
    let tokens = tokenize(runs, ps.size);
    let mut lines = Vec::new();
    let mut cur = Builder::default();
    let available = |lines: &Vec<Line>| {
        if lines.is_empty() {
            ps.width - ps.first_indent
        } else {
            ps.width
        }
    };

    let mut queue: std::collections::VecDeque<Token> = tokens.into();
    while let Some(token) = queue.pop_front() {
        match token {
            Token::Space(_) if cur.is_empty() => {}
            Token::Space(_) => cur.push(token),
            Token::Break => {
                cur.trim();
                lines.push(finish(cur, ps, lines.is_empty(), false));
                cur = Builder::default();
            }
            Token::Word(_) => {
                let avail = available(&lines);
                if cur.width + token.width() <= avail || cur.is_empty() && !ps.hyphenate {
                    cur.push(token);
                    continue;
                }
                // Не влезает: пробуем перенести часть слова.
                if ps.hyphenate {
                    if let Some((head, tail)) = hyphenate(&token, avail - cur.width) {
                        cur.push(head);
                        cur.trim();
                        lines.push(finish(cur, ps, lines.is_empty(), true));
                        cur = Builder::default();
                        queue.push_front(tail);
                        continue;
                    }
                }
                if cur.is_empty() {
                    // Слово длиннее строки: выводим как есть.
                    cur.push(token);
                    continue;
                }
                cur.trim();
                lines.push(finish(cur, ps, lines.is_empty(), true));
                cur = Builder::default();
                queue.push_front(token);
            }
        }
    }
    cur.trim();
    if !cur.tokens.is_empty() || lines.is_empty() {
        lines.push(finish(cur, ps, lines.is_empty(), false));
    }
    lines
}

/// Переносит слово по слогам так, чтобы голова с дефисом заняла не больше `room`.
fn hyphenate(token: &Token, room: f32) -> Option<(Token, Token)> {
    let Token::Word(parts) = token else {
        return None;
    };
    let [part] = parts.as_slice() else {
        return None;
    };
    let word = part.text.as_str();
    // Перенос только по буквам: знаки препинания по краям не трогаем.
    let core_end = word
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_alphabetic())
        .map(|(i, c)| i + c.len_utf8())?;
    let core = &word[..core_end];
    if core.chars().count() < MIN_WORD || !core.chars().all(|c| is_cyrillic(c) || c == '-') {
        return None;
    }
    let lower = core.to_lowercase();
    let mut points = Vec::new();
    let mut chars = 0;
    for syllable in hypher::hyphenate_bounded(&lower, hypher::Lang::Russian, MIN_EDGE, MIN_EDGE) {
        chars += syllable.chars().count();
        points.push(chars);
    }
    points.pop(); // после последнего слога переносить некуда
    // Байтовые смещения точек переноса за один проход по слову.
    let bytes: Vec<usize> = {
        let mut starts = word.char_indices().map(|(i, _)| i);
        let mut prev = 0;
        points
            .iter()
            .filter_map(|&at| {
                let byte = starts.nth(at - prev)?;
                prev = at + 1;
                Some(byte)
            })
            .collect()
    };
    let head = |byte: usize| shape(&format!("{}-", &word[..byte]), part.style, part.size);
    // Голова тем шире, чем дальше перенос, поэтому самый дальний подходящий
    // ищется двоичным поиском: перебор с конца на слове из тысяч букв
    // формировал бы голову тысячи раз на каждой строке.
    let fits = bytes.partition_point(|&byte| head(byte).width <= room);
    let byte = *bytes.get(fits.checked_sub(1)?)?;
    let tail = shape(&word[byte..], part.style, part.size);
    Some((Token::Word(vec![head(byte)]), Token::Word(vec![tail])))
}

fn is_cyrillic(c: char) -> bool {
    matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')
}

/// Расставляет куски строки по x с учётом отступа и выравнивания.
fn finish(b: Builder, ps: &ParStyle, first: bool, justify: bool) -> Line {
    let indent = if first { ps.first_indent } else { 0.0 };
    let avail = ps.width - indent;
    let gaps = b
        .tokens
        .iter()
        .filter(|t| matches!(t, Token::Space(_)))
        .count();
    let extra = (avail - b.width).max(0.0);
    let (start, stretch) = match ps.align {
        Align::Justify if justify && gaps > 0 => (indent, extra / gaps as f32),
        Align::Center => (indent + extra / 2.0, 0.0),
        _ => (indent, 0.0),
    };
    let mut x = start;
    let mut runs = Vec::new();
    for token in b.tokens {
        match token {
            Token::Word(parts) => {
                for part in parts {
                    let w = part.width;
                    runs.push((x, part));
                    x += w;
                }
            }
            Token::Space(w) => x += w + stretch,
            Token::Break => {}
        }
    }
    Line { runs }
}

/// Текст одной строки — для тестов и отладки.
pub fn line_text(line: &Line) -> String {
    let mut out = String::new();
    let mut prev_end: Option<f32> = None;
    for (x, s) in &line.runs {
        if prev_end.is_some_and(|e| x - e > 0.5) {
            out.push(' ');
        }
        out.push_str(&s.text);
        prev_end = Some(x + s.width);
    }
    out
}

/// Регулярное начертание для простых случаев.
pub fn plain(text: &str) -> Vec<Run> {
    vec![Run::Text(text.to_owned(), Style::Regular)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(width: f32) -> ParStyle {
        ParStyle {
            size: 12.0,
            width,
            first_indent: 0.0,
            align: Align::Justify,
            hyphenate: true,
        }
    }

    #[test]
    fn short_text_is_one_line() {
        let lines = break_lines(&plain("Короткий текст."), &style(400.0));
        assert_eq!(lines.len(), 1);
        assert_eq!(line_text(&lines[0]), "Короткий текст.");
    }

    #[test]
    fn long_text_breaks_and_justifies() {
        let text = "Система должна поддерживать создание, изменение и отмену заказов, а также журналирование действий пользователей и резервное копирование данных.";
        let ps = style(200.0);
        let lines = break_lines(&plain(text), &ps);
        assert!(lines.len() >= 4, "{}", lines.len());
        // все строки, кроме последней, растянуты до ширины набора
        for line in &lines[..lines.len() - 1] {
            let (x, last) = line.runs.last().unwrap();
            assert!(
                (x + last.width - ps.width).abs() < 0.5,
                "{}",
                line_text(line)
            );
        }
        // ни одна строка не шире набора
        for line in &lines {
            let (x, last) = line.runs.last().unwrap();
            assert!(x + last.width <= ps.width + 0.01);
        }
        // текст не потерян: склеиваем строки, убирая переносы
        let joined: String = lines
            .iter()
            .map(line_text)
            .map(|l| l.strip_suffix('-').map(str::to_owned).unwrap_or(l + " "))
            .collect();
        assert_eq!(joined.trim(), text);
    }

    #[test]
    fn hyphenates_long_russian_word() {
        let lines = break_lines(&plain("Сверхнепредсказуемость"), &style(80.0));
        assert!(lines.len() >= 2);
        assert!(
            line_text(&lines[0]).ends_with('-'),
            "{}",
            line_text(&lines[0])
        );
    }

    #[test]
    fn very_long_word_is_hyphenated_quickly() {
        let word = "ы".repeat(5000);
        let start = std::time::Instant::now();
        let lines = break_lines(&plain(&word), &style(400.0));
        assert!(lines.len() > 10);
        let joined: String = lines
            .iter()
            .map(|l| line_text(l).trim_end_matches('-').to_owned())
            .collect();
        assert_eq!(joined, word, "текст не потерян");
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }

    #[test]
    fn headings_are_not_hyphenated() {
        let mut ps = style(80.0);
        ps.hyphenate = false;
        let lines = break_lines(&plain("Сверхнепредсказуемость"), &ps);
        assert_eq!(lines.len(), 1, "слово целиком, даже если не влезает");
    }

    #[test]
    fn first_line_indent_and_center() {
        let mut ps = style(300.0);
        ps.first_indent = 35.0;
        let lines = break_lines(&plain("Абзац"), &ps);
        assert_eq!(lines[0].runs[0].0, 35.0);
        ps.first_indent = 0.0;
        ps.align = Align::Center;
        let lines = break_lines(&plain("Абзац"), &ps);
        let (x, s) = &lines[0].runs[0];
        assert!((x * 2.0 + s.width - 300.0).abs() < 0.01);
    }

    #[test]
    fn mixed_styles_in_one_word() {
        let runs = vec![
            Run::Text("полу".into(), Style::Bold),
            Run::Text("жирный текст".into(), Style::Regular),
        ];
        let lines = break_lines(&runs, &style(400.0));
        assert_eq!(line_text(&lines[0]), "полужирный текст");
        assert_eq!(lines[0].runs[0].1.style, Style::Bold);
    }
}
