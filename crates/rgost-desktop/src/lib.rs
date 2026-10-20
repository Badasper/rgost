//! `rgost desktop`: десктопный редактор на egui — без браузера и WebView.
//!
//! Слева исходник с номерами строк и метками замечаний, под ним замечания
//! `check`, справа свёрстанные страницы. Вёрстка — в фоновом потоке
//! ([`worker`]), состояние документа — в [`model`] (без интерфейса, с тестами).

mod app;
pub mod model;
pub mod syntax;
pub mod worker;

use std::path::PathBuf;

/// Открывает окно редактора и ждёт, пока его закроют.
pub fn run(path: Option<PathBuf>, engine: rgost::Engine) -> Result<(), eframe::Error> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("rgost")
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([700.0, 400.0]),
        // С возвратом из цикла событий (по умолчанию) winit крутит NSApp ещё
        // после уничтожения окна, и на macOS AppKit падает (SIGILL), снимая
        // наблюдателей Touch Bar с окна, которого уже нет. Окно — последнее,
        // что делает `rgost desktop`, так что процессу проще завершиться вместе с ним.
        run_and_return: false,
        ..Default::default()
    };
    eframe::run_native(
        "rgost",
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, path, engine)))),
    )
}
