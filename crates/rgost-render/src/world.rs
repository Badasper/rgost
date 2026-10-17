//! Окружение компиляции Typst (`World`): исходники, шрифты, файлы, дата.
//!
//! Файлов на диске у Typst два вида: сгенерированный `main.typ` и шаблон
//! `gost.typ` — оба виртуальные, в памяти. Изображения документа читаются с
//! диска относительно каталога исходника и не могут выйти за его пределы.

use std::path::PathBuf;
use std::sync::LazyLock;

use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};

/// Шаблон оформления по ГОСТ Р 2.105-2019.
pub const TEMPLATE: &str = include_str!("../typst/gost.typ");

/// Путь шаблона внутри проекта Typst; `main.typ` импортирует его.
pub const TEMPLATE_PATH: &str = "/gost.typ";

const MAIN_PATH: &str = "/main.typ";

struct Fonts {
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
}

/// Шрифты разбираются один раз на процесс: MCP-сервер собирает много раз.
/// PT Astra Serif — из `rgost-fonts`, запасные (и математический New Computer
/// Modern Math) — из typst-assets.
static FONTS: LazyLock<Fonts> = LazyLock::new(|| {
    let fonts: Vec<Font> = rgost_fonts::Style::ALL
        .into_iter()
        .map(rgost_fonts::pt_astra_serif)
        .chain(typst_assets::fonts())
        .flat_map(|data| Font::iter(Bytes::new(data)))
        .collect();
    Fonts {
        book: LazyHash::new(FontBook::from_fonts(&fonts)),
        fonts,
    }
});

static LIBRARY: LazyLock<LazyHash<Library>> =
    LazyLock::new(|| LazyHash::new(Library::builder().build()));

/// Окружение для одной компиляции.
pub struct GostWorld {
    main: Source,
    template: Source,
    /// Каталог исходника документа: относительно него ищутся изображения.
    root: PathBuf,
    today: Datetime,
}

impl GostWorld {
    /// Создаёт окружение для сгенерированной разметки.
    pub fn new(markup: String, root: PathBuf, today: Datetime) -> Self {
        Self {
            main: Source::new(file_id(MAIN_PATH), markup),
            template: Source::new(file_id(TEMPLATE_PATH), TEMPLATE.to_owned()),
            root,
            today,
        }
    }

    /// Сгенерированная разметка — для сообщений об ошибках.
    pub fn main_source(&self) -> &Source {
        &self.main
    }

    /// Шаблон — для сообщений об ошибках.
    pub fn template_source(&self) -> &Source {
        &self.template
    }
}

fn file_id(path: &str) -> FileId {
    let vpath = VirtualPath::new(path).expect("константный путь корректен");
    RootedPath::new(VirtualRoot::Project, vpath).intern()
}

impl World for GostWorld {
    fn library(&self) -> &LazyHash<Library> {
        &LIBRARY
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &FONTS.book
    }

    fn main(&self) -> FileId {
        self.main.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() {
            Ok(self.main.clone())
        } else if id == self.template.id() {
            Ok(self.template.clone())
        } else {
            Err(FileError::NotSource)
        }
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if !matches!(id.root(), VirtualRoot::Project) {
            return Err(FileError::AccessDenied);
        }
        let path = id
            .vpath()
            .realize(&self.root)
            .map_err(|_| FileError::AccessDenied)?;
        std::fs::read(&path)
            .map(Bytes::new)
            .map_err(|err| FileError::from_io(err, &path))
    }

    fn font(&self, index: usize) -> Option<Font> {
        FONTS.fonts.get(index).cloned()
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        Some(self.today)
    }
}

/// Сегодняшняя дата; `SOURCE_DATE_EPOCH` делает сборку воспроизводимой (FR-14).
pub fn today() -> Datetime {
    let (y, m, d) = rgost_core::date::today();
    Datetime::from_ymd(y, m, d).expect("дата из календарного алгоритма корректна")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pt_astra_serif_is_available() {
        let families: Vec<_> = FONTS.book.families().map(|(name, _)| name).collect();
        assert!(families.contains(&"PT Astra Serif"), "{families:?}");
    }
}
