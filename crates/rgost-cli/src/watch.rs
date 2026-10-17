//! `rgost watch`: пересборка PDF при изменении исходников (FR-17).
//!
//! Наблюдатель файловой системы шлёт события в канал; основной поток ждёт их
//! и пересобирает документ. Повтор событий в пределах паузы склеивается.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use miette::{IntoDiagnostic, Result};
use notify_debouncer_mini::notify::RecursiveMode;
use notify_debouncer_mini::{DebounceEventResult, new_debouncer};

/// Изменения каких файлов вызывают пересборку.
const WATCHED: [&str; 6] = ["md", "toml", "png", "jpg", "jpeg", "svg"];

/// Пауза, в течение которой события склеиваются в одно.
const DEBOUNCE: Duration = Duration::from_millis(300);

/// Следит за каталогом исходника, пока процесс не прервут.
pub fn watch(input: &Path, output: Option<&Path>) -> Result<()> {
    let pdf = output
        .map(Path::to_owned)
        .unwrap_or_else(|| input.with_extension("pdf"));
    let dir = input
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_owned();

    rebuild(input, &pdf);

    let (tx, rx) = mpsc::channel::<DebounceEventResult>();
    let mut debouncer = new_debouncer(DEBOUNCE, tx).into_diagnostic()?;
    debouncer
        .watcher()
        .watch(&dir, RecursiveMode::Recursive)
        .into_diagnostic()?;
    eprintln!("слежу за {} (Ctrl+C — выход)", dir.display());

    for result in rx {
        match result {
            Ok(events) => {
                let changed: Vec<PathBuf> = events
                    .into_iter()
                    .map(|e| e.path)
                    .filter(|p| is_watched(p))
                    .collect();
                if let Some(first) = changed.first() {
                    eprintln!("\nизменён {}", first.display());
                    rebuild(input, &pdf);
                }
            }
            Err(err) => eprintln!("ошибка наблюдения: {err}"),
        }
    }
    Ok(())
}

/// Свой PDF и посторонние файлы пересборку не вызывают — иначе каждая сборка
/// запускала бы следующую.
fn is_watched(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| WATCHED.contains(&e.to_lowercase().as_str()))
}

/// Собирает PDF и печатает итог; ошибки не прерывают наблюдение.
fn rebuild(input: &Path, pdf: &Path) {
    let started = Instant::now();
    match rgost::build(input, Some(pdf), rgost::BuildOptions::default()) {
        Ok(report) => {
            eprint!("{}", report.diagnostics);
            eprintln!(
                "собрано: {} ({} стр., {} мс)",
                report.pdf.display(),
                report.pages,
                started.elapsed().as_millis()
            );
        }
        Err(err) => eprintln!("не собрано: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watches_sources_but_not_output() {
        assert!(is_watched(Path::new("doc.md")));
        assert!(is_watched(Path::new("img/scheme.SVG")));
        assert!(!is_watched(Path::new("doc.pdf")));
        assert!(!is_watched(Path::new("Makefile")));
    }
}
