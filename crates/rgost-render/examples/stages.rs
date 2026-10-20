//! Этапы конвейера по отдельности: parse → нумерация → lint → codegen →
//! вёрстка (compile + метки) → PDF → PNG. Для замеров «до/после» правок
//! вёрстки.
//!
//! Время сравнивать только между прогонами этой же программы и на одной машине,
//! и помнить: первый прогон холодный, следующие попадают в кэш comemo
//! (раскладка, глифы, картинки), поэтому в одном процессе второй прогон
//! заметно быстрее. Для честного сравнения вариантов — разные процессы.
//!
//! Запуск:
//!   cargo run --release -p rgost-render --example stages
//!   cargo run --release -p rgost-render --example stages -- <файл.md> [прогонов]
//!
//! Без файла собирается синтетический документ на `RGOST_STAGES_PAGES` страниц
//! (по умолчанию 50): разделы, абзацы и таблицы без картинок.

use std::path::{Path, PathBuf};
use std::time::Instant;

use rgost_core::Profile;
use rgost_render::{RenderOptions, Renderer, TypstRenderer};

/// Синтетический документ: разделы с пунктами, абзацами и таблицами.
fn synthetic(pages: usize) -> String {
    let mut out = String::from(
        "+++\n[document]\ndesignation = \"АБВГ.000000.001\"\ntitle = \"Синтетика\"\n\n\
         [signatures]\ndeveloper = \"Иванов И. И.\"\n+++\n\n# Содержание {.unnumbered}\n",
    );
    for section in 1..=pages {
        out.push_str(&format!("\n# Раздел {section}\n\n"));
        for item in 1..=4 {
            out.push_str(&format!("## Пункт {section}.{item}\n\n"));
            for _ in 0..4 {
                out.push_str(
                    "Требование к системе: обработка заказов, хранение данных, журналирование \
                     событий и разграничение прав доступа пользователей. Значения параметров \
                     приведены в таблицах и проверяются при испытаниях.\n\n",
                );
            }
            if item % 2 == 0 {
                out.push_str(&format!(
                    "Table: Параметры {section}.{item} {{#tbl:p{section}_{item}}}\n\n\
                     | № | Наименование | Значение |\n|---|---|---|\n\
                     | 1 | Время отклика | 0,5 с |\n| 2 | Объём выборки | 1000 записей |\n\
                     | 3 | Период опроса | 1 мин |\n\nСм. таблицу @tbl:p{section}_{item}.\n\n"
                ));
            }
        }
    }
    out
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runs: usize = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(5);
    let pages: usize = std::env::var("RGOST_STAGES_PAGES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(50);

    let temp = std::env::temp_dir().join(format!("rgost-stages-{}", std::process::id()));
    let (src, root) = match args.first() {
        Some(path) => {
            let path = PathBuf::from(path);
            let src = std::fs::read_to_string(&path).expect("документ читается");
            let root = path.parent().unwrap_or(Path::new(".")).to_owned();
            (src, root)
        }
        None => {
            std::fs::create_dir_all(&temp).expect("временный каталог");
            (synthetic(pages), temp.clone())
        }
    };

    let profile = Profile::default();
    let mut parse = Vec::new();
    let mut lint = Vec::new();
    let mut codegen = Vec::new();
    let mut render = Vec::new();
    let mut pdf = Vec::new();
    let mut png = Vec::new();
    let mut pages_count = 0;

    // RGOST_STAGES_EDIT=1 — как в редакторе: на каждом прогоне в середину
    // документа вписывается символ, и кэш comemo попадает лишь частично.
    let editing = std::env::var("RGOST_STAGES_EDIT").as_deref() == Ok("1");
    let middle = src
        .char_indices()
        .map(|(i, _)| i)
        .find(|&i| i >= src.len() / 2 && src[i..].starts_with(". "))
        .unwrap_or(src.len());
    for run in 0..runs.max(1) {
        let src = if editing {
            format!("{} правка{run}{}", &src[..middle], &src[middle..])
        } else {
            src.clone()
        };
        let t = Instant::now();
        let parsed = rgost_parse::parse(&src);
        parse.push(ms(t));
        let mut doc = parsed.document;
        rgost_core::numbering::number(&mut doc, &profile);

        let t = Instant::now();
        let diagnostics = rgost_lint::lint(&doc, &src);
        lint.push(ms(t));
        std::hint::black_box(diagnostics.len());

        let t = Instant::now();
        let markup = rgost_render::codegen::generate(&doc, &profile, &root, 2026, true).markup;
        codegen.push(ms(t));
        std::hint::black_box(markup.len());

        let t = Instant::now();
        let rendered = TypstRenderer
            .render_with(&doc, &profile, &root, RenderOptions::FULL)
            .expect("вёрстка");
        render.push(ms(t));
        pages_count = rendered.page_count();

        let t = Instant::now();
        std::hint::black_box(rendered.pdf(None).expect("PDF").len());
        pdf.push(ms(t));

        let t = Instant::now();
        std::hint::black_box(rendered.page_png(1, 110.0).expect("PNG").len());
        png.push(ms(t));
    }
    let _ = std::fs::remove_dir_all(&temp);

    let report = |name: &str, times: &mut Vec<f64>| {
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "  {name:<28} медиана {:8.2} мс   min {:8.2}   max {:8.2}",
            times[times.len() / 2],
            times[0],
            times[times.len() - 1]
        );
    };
    println!("страниц: {pages_count}, прогонов: {runs}");
    report("parse", &mut parse);
    report("lint", &mut lint);
    report("codegen → main.typ", &mut codegen);
    report("вёрстка (compile + метки)", &mut render);
    report("PDF", &mut pdf);
    report("PNG стр. 1 @110 ppi", &mut png);
    if editing {
        println!("  с правкой текста на каждом прогоне (RGOST_STAGES_EDIT=1)");
    }
    println!("  первый прогон холодный, дальше — попадания в кэш comemo");
}
