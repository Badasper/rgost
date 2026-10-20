//! Перевод формул из LaTeX-подобной записи Markdown в математику Typst.
//!
//! Поддерживается подмножество, которого хватает техническим документам:
//! индексы и степени, `\frac`, `\sqrt`, греческие буквы, операторы и
//! отношения, `\text`. Неизвестные команды выводятся текстом с предупреждением.

/// Результат перевода.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    /// Код для Typst (без окружающих `$`).
    pub typst: String,
    /// Что не удалось перевести.
    pub warnings: Vec<String>,
}

/// Переводит формулу.
pub fn latex_to_typst(src: &str) -> Converted {
    let tokens = tokenize(src);
    let mut conv = Conv {
        tokens: &tokens,
        pos: 0,
        warnings: Vec::new(),
    };
    let mut out = String::new();
    conv.seq(&mut out, None);
    Converted {
        typst: out.split_whitespace().collect::<Vec<_>>().join(" "),
        warnings: conv.warnings,
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok<'a> {
    Cmd(&'a str),
    Open,
    Close,
    Sup,
    Sub,
    Char(char),
    Space,
}

fn tokenize(src: &str) -> Vec<Tok<'_>> {
    let mut out = Vec::new();
    let mut chars = src.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let tok = match c {
            '\\' => {
                let start = i + 1;
                let mut end = start;
                while let Some(&(j, n)) = chars.peek() {
                    if n.is_ascii_alphabetic() {
                        end = j + 1;
                        chars.next();
                    } else {
                        break;
                    }
                }
                if end == start {
                    // \, \; \! \\ \{ и т. п. — односимвольные команды
                    match chars.next() {
                        Some((j, n)) => Tok::Cmd(&src[start..j + n.len_utf8()]),
                        None => Tok::Char('\\'),
                    }
                } else {
                    Tok::Cmd(&src[start..end])
                }
            }
            '{' => Tok::Open,
            '}' => Tok::Close,
            '^' => Tok::Sup,
            '_' => Tok::Sub,
            c if c.is_whitespace() => Tok::Space,
            c => Tok::Char(c),
        };
        out.push(tok);
    }
    out
}

struct Conv<'t, 'a> {
    tokens: &'t [Tok<'a>],
    pos: usize,
    warnings: Vec<String>,
}

impl Conv<'_, '_> {
    /// Последовательность до `}` (если `until` задан) или до конца.
    fn seq(&mut self, out: &mut String, until: Option<()>) {
        while let Some(tok) = self.tokens.get(self.pos) {
            if *tok == Tok::Close {
                if until.is_some() {
                    self.pos += 1;
                    return;
                }
                self.warnings.push("лишняя `}`".into());
                self.pos += 1;
                continue;
            }
            self.atom(out);
        }
        if until.is_some() {
            self.warnings.push("не закрыта `{`".into());
        }
    }

    /// Аргумент команды или индекса: `{...}` или один элемент.
    fn arg(&mut self) -> String {
        while self.tokens.get(self.pos) == Some(&Tok::Space) {
            self.pos += 1;
        }
        let mut out = String::new();
        match self.tokens.get(self.pos) {
            Some(Tok::Open) => {
                self.pos += 1;
                self.seq(&mut out, Some(()));
            }
            Some(_) => self.atom(&mut out),
            None => self.warnings.push("у команды нет аргумента".into()),
        }
        out.trim().to_owned()
    }

    fn atom(&mut self, out: &mut String) {
        let tok = self.tokens[self.pos].clone();
        self.pos += 1;
        match tok {
            Tok::Space => out.push(' '),
            Tok::Open => {
                let mut inner = String::new();
                self.seq(&mut inner, Some(()));
                out.push_str(&inner);
            }
            Tok::Close => {}
            Tok::Sup | Tok::Sub => {
                let arg = self.arg();
                // Индекс должен примыкать к базе: `x^2`, а не `x ^2`.
                out.truncate(out.trim_end().len());
                out.push(if tok == Tok::Sup { '^' } else { '_' });
                push_group(out, &arg);
            }
            Tok::Char(c) => self.char(c, out),
            Tok::Cmd(name) => self.command(name, out),
        }
    }

    fn char(&mut self, c: char, out: &mut String) {
        match c {
            // В Typst `/` — дробь; в LaTeX — просто знак деления.
            '/' => out.push_str(" slash "),
            '"' | '#' | '$' | '@' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_ascii_alphanumeric() => {
                // Подряд идущие буквы в LaTeX — произведение переменных,
                // в Typst — одно имя (`mc`, `x2`). Разделяем пробелом.
                if c.is_ascii_alphabetic() || ends_with_letter(out) {
                    separate(out);
                }
                out.push(c);
            }
            c if c.is_alphabetic() => {
                // Кириллица и прочие буквы — как текст: «руб», «шт».
                let mut word = String::from(c);
                while let Some(Tok::Char(n)) = self.tokens.get(self.pos) {
                    if n.is_alphabetic() && !n.is_ascii_alphabetic() {
                        word.push(*n);
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                separate(out);
                out.push_str(&format!("\"{word}\" "));
            }
            c => out.push(c),
        }
    }

    fn command(&mut self, name: &str, out: &mut String) {
        match name {
            "frac" | "dfrac" | "tfrac" => {
                let (a, b) = (self.arg(), self.arg());
                out.push_str(&format!(" frac({a}, {b}) "));
            }
            // Биномиальный коэффициент: бином Ньютона, формула Бернулли.
            "binom" | "dbinom" | "tbinom" => {
                let (n, k) = (self.arg(), self.arg());
                out.push_str(&format!(" binom({n}, {k}) "));
            }
            "sqrt" => {
                if self.tokens.get(self.pos) == Some(&Tok::Char('[')) {
                    self.pos += 1;
                    let mut index = String::new();
                    while let Some(tok) = self.tokens.get(self.pos) {
                        self.pos += 1;
                        if *tok == Tok::Char(']') {
                            break;
                        }
                        self.pos -= 1;
                        self.atom(&mut index);
                    }
                    let body = self.arg();
                    out.push_str(&format!(" root({}, {body}) ", index.trim()));
                } else {
                    let body = self.arg();
                    out.push_str(&format!(" sqrt({body}) "));
                }
            }
            "text" | "mathrm" | "textrm" | "operatorname" => {
                let text = self.raw_group();
                out.push_str(&format!(" \"{}\" ", text.replace('"', "\\\"")));
            }
            "mathbf" | "bm" | "boldsymbol" => {
                let body = self.arg();
                out.push_str(&format!(" bold({body}) "));
            }
            // Рукописные буквы: знаки преобразований Фурье и Лапласа.
            "mathcal" => {
                let body = self.arg();
                out.push_str(&format!(" cal({body}) "));
            }
            "left" | "right" | "big" | "Big" | "bigg" | "Bigg" => {}
            "\\" => out.push_str(" \\ "),
            "," | ":" | ">" => out.push_str(" thin "),
            ";" => out.push_str(" med "),
            "!" => {}
            "quad" => out.push_str(" quad "),
            "qquad" => out.push_str(" wide "),
            "{" | "}" | "%" | "&" | "_" | "#" | "$" => {
                out.push('\\');
                out.push_str(name);
            }
            "|" => out.push_str(" ‖ "),
            other => match symbol(other) {
                Some(sym) => {
                    separate(out);
                    out.push_str(sym);
                    out.push(' ');
                }
                None => {
                    self.warnings
                        .push(format!("неизвестная команда `\\{other}` выведена текстом"));
                    out.push_str(&format!(" \"{other}\" "));
                }
            },
        }
    }

    /// Содержимое `{...}` как есть — для `\text`.
    fn raw_group(&mut self) -> String {
        while self.tokens.get(self.pos) == Some(&Tok::Space) {
            self.pos += 1;
        }
        if self.tokens.get(self.pos) != Some(&Tok::Open) {
            return String::new();
        }
        self.pos += 1;
        let mut text = String::new();
        let mut depth = 0;
        while let Some(tok) = self.tokens.get(self.pos) {
            self.pos += 1;
            match tok {
                Tok::Open => depth += 1,
                Tok::Close if depth == 0 => break,
                Tok::Close => depth -= 1,
                Tok::Char(c) => text.push(*c),
                Tok::Space => text.push(' '),
                Tok::Sup => text.push('^'),
                Tok::Sub => text.push('_'),
                Tok::Cmd(c) => text.push_str(c),
            }
        }
        text
    }
}

/// Пробел перед новым именем, если иначе оно склеится с предыдущим.
fn separate(out: &mut String) {
    if out.ends_with(|c: char| c.is_alphanumeric() || c == '"' || c == ')') {
        out.push(' ');
    }
}

fn ends_with_letter(out: &str) -> bool {
    out.ends_with(|c: char| c.is_ascii_alphabetic())
}

/// Индекс или степень: один символ как есть, остальное — в скобках.
fn push_group(out: &mut String, arg: &str) {
    if arg.chars().count() == 1 || arg.chars().all(|c| c.is_ascii_digit()) {
        out.push_str(arg);
    } else {
        out.push('(');
        out.push_str(arg);
        out.push(')');
    }
    out.push(' ');
}

fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => "alpha",
        "beta" => "beta",
        "gamma" => "gamma",
        "delta" => "delta",
        "epsilon" => "epsilon.alt",
        "varepsilon" => "epsilon",
        "zeta" => "zeta",
        "eta" => "eta",
        "theta" => "theta",
        "vartheta" => "theta.alt",
        "iota" => "iota",
        "kappa" => "kappa",
        "lambda" => "lambda",
        "mu" => "mu",
        "nu" => "nu",
        "xi" => "xi",
        "pi" => "pi",
        "rho" => "rho",
        "sigma" => "sigma",
        "tau" => "tau",
        "upsilon" => "upsilon",
        "phi" => "phi.alt",
        "varphi" => "phi",
        "chi" => "chi",
        "psi" => "psi",
        "omega" => "omega",
        "Gamma" => "Gamma",
        "Delta" => "Delta",
        "Theta" => "Theta",
        "Lambda" => "Lambda",
        "Xi" => "Xi",
        "Pi" => "Pi",
        "Sigma" => "Sigma",
        "Phi" => "Phi",
        "Psi" => "Psi",
        "Omega" => "Omega",
        "sum" => "sum",
        "prod" => "product",
        "int" => "integral",
        "iint" => "integral.double",
        "oint" => "integral.cont",
        "lim" => "lim",
        "max" => "max",
        "min" => "min",
        "sin" => "sin",
        "cos" => "cos",
        "tan" => "tan",
        "tg" => "tg",
        "ctg" => "ctg",
        "arcsin" => "arcsin",
        "arccos" => "arccos",
        // В Typst нет русских обозначений обратных тригонометрических функций.
        "arctg" => "op(\"arctg\")",
        "arcctg" => "op(\"arcctg\")",
        "log" => "log",
        "lg" => "lg",
        "ln" => "ln",
        "exp" => "exp",
        "cdot" => "dot.op",
        "times" => "times",
        "div" => "div",
        "pm" => "plus.minus",
        "mp" => "minus.plus",
        "le" | "leq" => "<=",
        "ge" | "geq" => ">=",
        "ne" | "neq" => "!=",
        "approx" => "approx",
        "equiv" => "equiv",
        "sim" => "tilde.op",
        "propto" => "prop",
        "infty" => "infinity",
        "partial" => "diff",
        "nabla" => "nabla",
        "to" | "rightarrow" => "arrow.r",
        "leftarrow" => "arrow.l",
        "Rightarrow" => "arrow.r.double",
        "cdots" => "dots.c",
        "ldots" | "dots" => "dots",
        "circ" => "compose",
        "degree" => "degree",
        "in" => "in",
        "subset" => "subset",
        "cup" => "union",
        "cap" => "sect",
        "forall" => "forall",
        "exists" => "exists",
        "angle" => "angle",
        "perp" => "perp",
        "parallel" => "parallel",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(src: &str) -> String {
        let c = latex_to_typst(src);
        assert!(c.warnings.is_empty(), "{src}: {:?}", c.warnings);
        c.typst
    }

    #[test]
    fn letters_become_separate_variables() {
        assert_eq!(t("mc^2"), "m c^2");
        assert_eq!(t("p_i q_i"), "p_i q_i");
    }

    #[test]
    fn sums_fracs_and_roots() {
        assert_eq!(t(r"C = \sum_{i=1}^{n} p_i q_i"), "C = sum_(i=1)^n p_i q_i");
        assert_eq!(t(r"\frac{a+b}{2}"), "frac(a+b, 2)");
        assert_eq!(t(r"\sqrt{x}"), "sqrt(x)");
        assert_eq!(t(r"\sqrt[3]{x}"), "root(3, x)");
        assert_eq!(t(r"x_{10}^{2n}"), "x_10^(2 n)");
    }

    #[test]
    fn binomials_and_transforms() {
        assert_eq!(
            t(r"(a+b)^n = \sum_{k=0}^{n} \binom{n}{k} a^{n-k} b^k"),
            "(a+b)^n = sum_(k=0)^n binom(n, k) a^(n-k) b^k"
        );
        assert_eq!(
            t(r"\mathcal{L}\{f\}(s) = \int_0^{\infty} f(t) e^{-st} dt"),
            "cal(L) \\{f\\}(s) = integral_0^(infinity) f(t) e^(-s t) d t"
        );
    }

    #[test]
    fn slash_is_division_not_fraction() {
        assert_eq!(t("t = s / v"), "t = s slash v");
    }

    #[test]
    fn symbols_and_text() {
        assert_eq!(t(r"\alpha \le \pi \cdot r"), "alpha <= pi dot.op r");
        assert_eq!(t("x2 + 2x"), "x 2 + 2 x");
        assert_eq!(t(r"\rho, \text{кг/м}^3"), "rho , \"кг/м\"^3");
        assert_eq!(t("p_i, руб"), "p_i , \"руб\"");
    }

    #[test]
    fn unknown_command_warns() {
        let c = latex_to_typst(r"\foo x");
        assert_eq!(c.typst, "\"foo\" x");
        assert_eq!(c.warnings.len(), 1);
    }
}
