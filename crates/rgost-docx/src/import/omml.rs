//! Формулы редактора Word (OMML, `m:oMath`) → LaTeX из поднабора, который
//! понимает rgost (`crates/rgost-render/src/math.rs`).

use super::dom::Element;

/// У OMML значения свойств — в `m:val`, а не в `w:val`.
trait MathProps {
    fn m_val(&self, name: &str) -> Option<&str>;
    fn m_flag(&self, name: &str) -> bool;
}

impl MathProps for Element {
    fn m_val(&self, name: &str) -> Option<&str> {
        self.child(name).and_then(|e| e.attr("m:val"))
    }

    fn m_flag(&self, name: &str) -> bool {
        self.child(name)
            .is_some_and(|e| !matches!(e.attr("m:val"), Some("0" | "false" | "off")))
    }
}

/// Переводит `m:oMath` или `m:oMathPara` в LaTeX.
pub fn to_latex(math: &Element) -> String {
    let mut out = String::new();
    seq(math, &mut out);
    tidy(&out)
}

/// Дети элемента подряд.
fn seq(e: &Element, out: &mut String) {
    for child in e.elems() {
        node(child, out);
    }
}

/// Аргумент в фигурных скобках, если он длиннее одного знака.
fn group(e: Option<&Element>) -> String {
    let mut s = String::new();
    if let Some(e) = e {
        seq(e, &mut s);
    }
    let s = tidy(&s);
    if s.chars().count() == 1 {
        s
    } else {
        format!("{{{s}}}")
    }
}

fn node(e: &Element, out: &mut String) {
    let arg = |name: &str| group(e.child(name));
    match e.name.as_str() {
        "m:r" => run(e, out),
        "m:f" => {
            let linear = e
                .child("m:fPr")
                .and_then(|p| p.m_val("m:type"))
                .is_some_and(|t| matches!(t, "lin" | "skw"));
            if linear {
                out.push_str(&format!("{} / {}", arg("m:num"), arg("m:den")));
            } else {
                out.push_str(&format!(
                    "\\frac{}{}",
                    brace(arg("m:num")),
                    brace(arg("m:den"))
                ));
            }
        }
        "m:sSub" => out.push_str(&format!("{}_{}", arg("m:e"), arg("m:sub"))),
        "m:sSup" => out.push_str(&format!("{}^{}", arg("m:e"), arg("m:sup"))),
        "m:sSubSup" => out.push_str(&format!("{}_{}^{}", arg("m:e"), arg("m:sub"), arg("m:sup"))),
        "m:sPre" => out.push_str(&format!(
            "{{}}_{}^{}{}",
            arg("m:sub"),
            arg("m:sup"),
            arg("m:e")
        )),
        "m:rad" => {
            let hide = e.child("m:radPr").is_some_and(|p| p.m_flag("m:degHide"));
            let deg = plain(e.child("m:deg"));
            if hide || deg.is_empty() {
                out.push_str(&format!("\\sqrt{}", brace(arg("m:e"))));
            } else {
                out.push_str(&format!("\\sqrt[{deg}]{}", brace(arg("m:e"))));
            }
        }
        "m:nary" => {
            let pr = e.child("m:naryPr");
            let chr = pr
                .and_then(|p| p.m_val("m:chr"))
                .and_then(|c| c.chars().next())
                .unwrap_or('∫');
            let op = match chr {
                '∑' => "\\sum",
                '∏' => "\\prod",
                '∫' => "\\int",
                '∬' => "\\iint",
                '∮' => "\\oint",
                '⋃' => "\\cup",
                '⋂' => "\\cap",
                _ => "",
            };
            if op.is_empty() {
                out.push(chr);
            } else {
                out.push_str(op);
            }
            let hidden = |name: &str| pr.is_some_and(|p| p.flag(name));
            let sub = e.child("m:sub").map(Element::text).unwrap_or_default();
            let sup = e.child("m:sup").map(Element::text).unwrap_or_default();
            if !hidden("m:subHide") && !sub.trim().is_empty() {
                out.push_str(&format!("_{}", arg("m:sub")));
            }
            if !hidden("m:supHide") && !sup.trim().is_empty() {
                out.push_str(&format!("^{}", arg("m:sup")));
            }
            out.push(' ');
            out.push_str(&plain(e.child("m:e")));
        }
        "m:d" => {
            let pr = e.child("m:dPr");
            let val = |name: &str, default: &str| {
                pr.and_then(|p| p.child(name))
                    .map(|c| c.attr("m:val").unwrap_or("").to_owned())
                    .unwrap_or_else(|| default.to_owned())
            };
            let (beg, end, sep) = (
                val("m:begChr", "("),
                val("m:endChr", ")"),
                val("m:sepChr", "|"),
            );
            let parts: Vec<String> = e
                .elems()
                .filter(|c| c.name == "m:e")
                .map(|c| plain(Some(c)))
                .collect();
            out.push_str(&format!(
                "{}{}{}",
                delimiter(&beg),
                parts.join(&format!(" {} ", delimiter(&sep))),
                delimiter(&end)
            ));
        }
        "m:func" => {
            let name = plain(e.child("m:fName"));
            out.push_str(&name);
            out.push(' ');
            out.push_str(&arg("m:e"));
        }
        "m:acc" => {
            let chr = e
                .child("m:accPr")
                .and_then(|p| p.m_val("m:chr"))
                .unwrap_or("\u{302}");
            let cmd = match chr {
                "\u{307}" => "\\dot",
                "\u{308}" => "\\ddot",
                "\u{305}" | "\u{304}" | "¯" => "\\bar",
                "\u{20D7}" | "→" => "\\vec",
                "\u{303}" | "~" => "\\tilde",
                _ => "\\hat",
            };
            out.push_str(&format!("{cmd}{}", brace(arg("m:e"))));
        }
        "m:bar" => {
            let top = e
                .child("m:barPr")
                .and_then(|p| p.m_val("m:pos"))
                .is_some_and(|p| p == "top");
            let cmd = if top { "\\overline" } else { "\\underline" };
            out.push_str(&format!("{cmd}{}", brace(arg("m:e"))));
        }
        "m:limLow" => out.push_str(&format!("{}_{}", arg("m:e"), arg("m:lim"))),
        "m:limUpp" => out.push_str(&format!("{}^{}", arg("m:e"), arg("m:lim"))),
        "m:eqArr" => {
            let rows: Vec<String> = e
                .elems()
                .filter(|c| c.name == "m:e")
                .map(|c| plain(Some(c)))
                .collect();
            out.push_str(&rows.join(" \\\\ "));
        }
        "m:m" => {
            let rows: Vec<String> = e
                .elems()
                .filter(|r| r.name == "m:mr")
                .map(|r| {
                    r.elems()
                        .filter(|c| c.name == "m:e")
                        .map(|c| plain(Some(c)))
                        .collect::<Vec<_>>()
                        .join(" & ")
                })
                .collect();
            out.push_str(&format!(
                "\\begin{{matrix}} {} \\end{{matrix}}",
                rows.join(" \\\\ ")
            ));
        }
        // Свойства и служебные элементы не выводятся.
        name if name.ends_with("Pr") => {}
        "w:bookmarkStart" | "w:bookmarkEnd" | "m:ctrlPr" => {}
        // m:oMath, m:e, m:box, m:borderBox, m:groupChr, m:phant и прочие — содержимое.
        _ => seq(e, out),
    }
}

fn plain(e: Option<&Element>) -> String {
    let mut s = String::new();
    if let Some(e) = e {
        seq(e, &mut s);
    }
    tidy(&s)
}

fn brace(s: String) -> String {
    if s.starts_with('{') {
        s
    } else {
        format!("{{{s}}}")
    }
}

fn delimiter(c: &str) -> String {
    match c {
        "{" => "\\{".into(),
        "}" => "\\}".into(),
        "‖" => "\\|".into(),
        "〈" | "⟨" => "\\langle".into(),
        "〉" | "⟩" => "\\rangle".into(),
        other => other.into(),
    }
}

/// Текст `m:r`: обычный шрифт (`m:sty p`) из нескольких букв — имя функции
/// или текст; буквы и операторы — команды LaTeX.
fn run(r: &Element, out: &mut String) {
    let text: String = r
        .elems()
        .filter(|e| e.name == "m:t" || e.name == "w:t")
        .map(Element::text)
        .collect();
    if text.is_empty() {
        return;
    }
    let upright = r
        .child("m:rPr")
        .and_then(|p| p.m_val("m:sty"))
        .is_some_and(|s| s == "p")
        || r.child("m:rPr").is_some_and(|p| p.m_flag("m:nor"));
    let word = text.trim();
    if upright && word.chars().count() > 1 && word.chars().all(char::is_alphabetic) {
        if FUNCTIONS.contains(&word) {
            out.push_str(&format!("\\{word} "));
        } else if word.chars().all(|c| c.is_ascii_alphabetic()) {
            out.push_str(&format!("\\mathrm{{{word}}}"));
        } else {
            // Кириллица в формуле: «руб», «шт», «max» по-русски — текстом.
            out.push_str(&format!("\\text{{{word}}}"));
        }
        return;
    }
    for c in text.chars() {
        match symbol(c) {
            Some(cmd) => {
                out.push_str(cmd);
                out.push(' ');
            }
            None => match c {
                '{' | '}' | '%' | '&' | '#' | '$' | '_' => {
                    out.push('\\');
                    out.push(c);
                }
                '\u{2212}' => out.push('-'),
                c => out.push(c),
            },
        }
    }
}

const FUNCTIONS: [&str; 18] = [
    "sin", "cos", "tan", "tg", "ctg", "arcsin", "arccos", "arctg", "arcctg", "log", "lg", "ln",
    "exp", "lim", "max", "min", "cot", "sqrt",
];

fn symbol(c: char) -> Option<&'static str> {
    Some(match c {
        'α' => "\\alpha",
        'β' => "\\beta",
        'γ' => "\\gamma",
        'δ' => "\\delta",
        'ε' => "\\varepsilon",
        'ϵ' => "\\epsilon",
        'ζ' => "\\zeta",
        'η' => "\\eta",
        'θ' => "\\theta",
        'ϑ' => "\\vartheta",
        'ι' => "\\iota",
        'κ' => "\\kappa",
        'λ' => "\\lambda",
        'μ' => "\\mu",
        'ν' => "\\nu",
        'ξ' => "\\xi",
        'π' => "\\pi",
        'ρ' => "\\rho",
        'σ' => "\\sigma",
        'τ' => "\\tau",
        'υ' => "\\upsilon",
        'φ' => "\\varphi",
        'ϕ' => "\\phi",
        'χ' => "\\chi",
        'ψ' => "\\psi",
        'ω' => "\\omega",
        'Γ' => "\\Gamma",
        'Δ' => "\\Delta",
        'Θ' => "\\Theta",
        'Λ' => "\\Lambda",
        'Ξ' => "\\Xi",
        'Π' => "\\Pi",
        'Σ' => "\\Sigma",
        'Φ' => "\\Phi",
        'Ψ' => "\\Psi",
        'Ω' => "\\Omega",
        '·' | '⋅' => "\\cdot",
        '×' => "\\times",
        '÷' => "\\div",
        '±' => "\\pm",
        '∓' => "\\mp",
        '≤' => "\\leq",
        '≥' => "\\geq",
        '≠' => "\\neq",
        '≈' => "\\approx",
        '≡' => "\\equiv",
        '∼' => "\\sim",
        '∝' => "\\propto",
        '∞' => "\\infty",
        '∂' => "\\partial",
        '∇' => "\\nabla",
        '→' => "\\rightarrow",
        '←' => "\\leftarrow",
        '⇒' => "\\Rightarrow",
        '…' => "\\dots",
        '⋯' => "\\cdots",
        '∘' => "\\circ",
        '°' => "\\degree",
        '∈' => "\\in",
        '⊂' => "\\subset",
        '∪' => "\\cup",
        '∩' => "\\cap",
        '∀' => "\\forall",
        '∃' => "\\exists",
        '∠' => "\\angle",
        '⊥' => "\\perp",
        '∥' => "\\parallel",
        _ => return None,
    })
}

/// Схлопывает повторные пробелы.
fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::dom;

    fn latex(xml: &str) -> String {
        let src = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{xml}</m:oMath>"#
        );
        to_latex(&dom::parse("t", src.as_bytes()).unwrap())
    }

    fn r(t: &str) -> String {
        format!("<m:r><m:t>{t}</m:t></m:r>")
    }

    #[test]
    fn fraction_sum_and_subscripts() {
        let sum = format!(
            "<m:nary><m:naryPr><m:chr m:val=\"∑\"/></m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e><m:sSub><m:e>{}</m:e><m:sub>{}</m:sub></m:sSub></m:e></m:nary>",
            r("i=1"),
            r("n"),
            r("p"),
            r("i")
        );
        assert_eq!(latex(&format!("{}{sum}", r("C="))), "C=\\sum_{i=1}^n p_i");
        let frac = format!(
            "<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>",
            r("s"),
            r("v")
        );
        assert_eq!(latex(&frac), "\\frac{s}{v}");
    }

    #[test]
    fn greek_roots_and_functions() {
        let rad = format!(
            "<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/><m:e>{}</m:e></m:rad>",
            r("2α")
        );
        assert_eq!(latex(&rad), "\\sqrt{2\\alpha}");
        let func = format!(
            "<m:func><m:fName><m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><m:t>sin</m:t></m:r></m:fName><m:e>{}</m:e></m:func>",
            r("x")
        );
        assert_eq!(latex(&func), "\\sin x");
        let d = format!("<m:d><m:e>{}</m:e></m:d>", r("a+b"));
        assert_eq!(latex(&d), "(a+b)");
    }
}
