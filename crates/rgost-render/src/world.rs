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

/// Шрифты, вшитые в бинарник: PT Astra Serif и запасные из typst-assets
/// (в том числе математический New Computer Modern Math).
const PT_ASTRA_SERIF: [&[u8]; 4] = [
    include_bytes!("../fonts/PTAstraSerif-Regular.ttf"),
    include_bytes!("../fonts/PTAstraSerif-Bold.ttf"),
    include_bytes!("../fonts/PTAstraSerif-Italic.ttf"),
    include_bytes!("../fonts/PTAstraSerif-BoldItalic.ttf"),
];

struct Fonts {
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
}

/// Шрифты разбираются один раз на процесс: MCP-сервер собирает много раз.
static FONTS: LazyLock<Fonts> = LazyLock::new(|| {
    let fonts: Vec<Font> = PT_ASTRA_SERIF
        .into_iter()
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
    let secs = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0)
        });
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    Datetime::from_ymd(y, m, d).expect("дата из календарного алгоритма корректна")
}

/// Дни от 1970-01-01 → (год, месяц, день). Алгоритм Говарда Хиннанта.
fn civil_from_days(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y as i32, m as u8, d as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(20_743), (2026, 10, 17));
    }

    #[test]
    fn pt_astra_serif_is_available() {
        let families: Vec<_> = FONTS.book.families().map(|(name, _)| name).collect();
        assert!(families.contains(&"PT Astra Serif"), "{families:?}");
    }
}
