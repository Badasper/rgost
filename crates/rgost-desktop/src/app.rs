//! Окно редактора на egui: меню, исходник с номерами строк, замечания, страницы.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Color32, ColorImage, Id, Key, KeyboardShortcut, Modifiers, RichText, TextureHandle,
    TextureOptions, ViewportCommand,
};
use notify_debouncer_mini::notify::RecursiveMode;
use notify_debouncer_mini::{DebounceEventResult, Debouncer, new_debouncer};
use rgost::{Anchor, CheckReport, Engine, Severity};

use crate::model::{
    DiskChange, Doc, anchor_rect, anchors_between, anchors_in, blocks_chars, byte_to_char,
    char_to_byte, line_char_range,
};
use crate::syntax::Kind;
use crate::worker::{Event, Job, Worker};

/// Кнопка панели форматирования.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Inline(rgost::format::Inline),
    Heading(u8),
    List(rgost::format::ListKind),
    Shift {
        deeper: bool,
    },
    /// Разрыв страницы `\\newpage`.
    PageBreak,
    /// Выделенное — на альбомные листы (`::: landscape`).
    Landscape,
}

/// Действие в окне проблем: номер замечания в отчёте.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Problem {
    Jump(usize),
    MuteHere(usize),
    MuteAll(usize),
}

/// Уровни заголовка в списке панели: уровень и подпись.
const HEADINGS: [(u8, &str); 4] = [
    (0, "Обычный текст"),
    (1, "Раздел"),
    (2, "Подраздел"),
    (3, "Пункт"),
];

/// Пауза ввода перед пересборкой.
const DEBOUNCE: Duration = Duration::from_millis(120);

/// Пауза ввода перед проверкой правилами: проверка без вёрстки занимает
/// миллисекунды, поэтому подчёркивания обновляются почти сразу.
const CHECK_DEBOUNCE: Duration = Duration::from_millis(60);

const TEXT_ID: &str = "rgost-source";

type FileWatcher = Debouncer<notify_debouncer_mini::notify::RecommendedWatcher>;

/// Состояние окна.
pub struct App {
    doc: Doc,
    worker: Worker,
    revision: u64,
    /// Когда была последняя правка, ещё не отправленная на вёрстку.
    pending_since: Option<Instant>,
    /// Когда была последняя правка, ещё не отправленная на проверку.
    check_since: Option<Instant>,
    /// Счётчик правок текста: номер правки у проверок и отчётов.
    edits: u64,
    /// Номер правки, текст которой ушёл на последнюю вёрстку.
    layout_edits: u64,
    /// Номер правки, для которой получен показанный отчёт.
    report_edits: u64,
    report: Option<CheckReport>,
    pages: Vec<Option<TextureHandle>>,
    /// Для какой ревизии нарисована страница (по индексу): 0 — ещё нет.
    page_shown: Vec<Option<u64>>,
    /// Для какой ревизии страницу уже попросили — чтобы не просить каждый кадр.
    page_requested: Vec<Option<u64>>,
    /// Страницы, видимые в прошлом кадре: снимок окна ждёт именно их.
    visible: Vec<usize>,
    status: String,
    failed: Option<String>,
    /// Версия файла с диска, пришедшая при несохранённых правках.
    conflict: Option<String>,
    /// Выделение в исходнике (символы), которое нужно поставить в следующем кадре.
    goto: Option<(usize, usize)>,
    /// Прокрутить исходник к символу.
    reveal: Option<usize>,
    /// Отладка: щелчки по страницам (страница, пункты от верха), когда придёт
    /// вёрстка; второй и следующие — с Shift.
    pending_clicks: Vec<(usize, f32)>,
    /// Ширина страницы в окне, доля ширины панели.
    zoom: f32,
    /// Где на страницах блоки исходника (FR-28).
    anchors: Vec<Anchor>,
    /// Выделение в исходнике, байты `(начало, конец)`; у курсора они равны.
    cursor: Option<(usize, usize)>,
    /// Блоки под выделением — подсвечиваются на страницах, в порядке документа.
    focus: Vec<Anchor>,
    /// Где по высоте окна начало первого подсвеченного блока в исходнике:
    /// страницы ставят подсветку на тот же уровень.
    focus_y: Option<f32>,
    /// До этого момента страницы подгоняют подсветку к уровню исходника
    /// каждый кадр: исходник сам может доехать до курсора кадром позже.
    align_until: Option<Instant>,
    /// `focus_y` прошлого кадра — заметить, что исходник ещё прокручивается.
    aligned_y: Option<f32>,
    /// На какой высоте окна показать строку `reveal` — уровень блока на странице.
    reveal_level: Option<f32>,
    /// Блок, с которого начато выделение на странице (для Shift и протяжки).
    page_pick: Option<Anchor>,
    /// Прокрутить страницы к блоку под курсором в следующем кадре.
    scroll_to_focus: bool,
    /// Окно проблем открыто.
    problems_open: bool,
    /// Размеры страниц в пунктах (из вёрстки).
    page_sizes: Vec<(f32, f32)>,
    /// Прокрутка исходника в прошлом кадре — заметить прокрутку колесом.
    source_offset: f32,
    /// Прокрутить страницы к блоку (вслед за прокруткой исходника).
    sync_pages: Option<Anchor>,
    /// До этого момента прокрутка исходника — от перехода или курсора, а не
    /// от пользователя: страницы за ней не едут.
    sync_quiet_until: Option<Instant>,
    /// Отладка: прокрутить исходник к строке (как колесом, без курсора).
    pending_scroll_line: Option<usize>,
    /// Прокрутка страниц в прошлом кадре — заметить прокрутку колесом.
    pages_offset: f32,
    /// До этого момента прокрутка страниц — программная: исходник за ней не едет.
    pages_quiet_until: Option<Instant>,
    /// Прокрутить исходник к байту (вслед за прокруткой страниц).
    sync_source: Option<usize>,
    /// Отладка: прокрутить страницы к листу N (как колесом).
    pending_pages_scroll: Option<usize>,
    /// Подсветка синтаксиса последнего текста: хеш текста и куски.
    syntax: Option<(u64, std::sync::Arc<crate::syntax::Highlight>)>,
    /// Замечание под правым щелчком — для контекстного меню.
    menu_problem: Option<usize>,
    /// Отладка: «щёлкнуть» по N-й проблеме (с 1), когда придёт вёрстка.
    pending_problem: Option<usize>,
    ask_on_close: bool,
    watcher: Option<(FileWatcher, Receiver<()>)>,
    error: Option<String>,
    /// Отладка: снять окно в PNG, когда страницы готовы, и закрыться
    /// (`RGOST_DESKTOP_SCREENSHOT=путь`) — чтобы агент мог проверить интерфейс.
    screenshot: Option<(PathBuf, Instant, bool)>,
}

impl App {
    /// Создаёт окно; `path` — файл для открытия.
    pub fn new(cc: &eframe::CreationContext<'_>, path: Option<PathBuf>, engine: Engine) -> Self {
        let ctx = cc.egui_ctx.clone();
        let worker = Worker::start(engine, move || ctx.request_repaint());
        let mut app = Self {
            doc: Doc::default(),
            worker,
            revision: 0,
            pending_since: None,
            check_since: None,
            edits: 0,
            layout_edits: 0,
            report_edits: 0,
            report: None,
            pages: Vec::new(),
            page_shown: Vec::new(),
            page_requested: Vec::new(),
            visible: Vec::new(),
            status: "откройте документ: Файл → Открыть…".to_owned(),
            failed: None,
            conflict: None,
            goto: None,
            reveal: None,
            pending_clicks: Vec::new(),
            zoom: 0.95,
            anchors: Vec::new(),
            cursor: None,
            focus: Vec::new(),
            focus_y: None,
            align_until: None,
            aligned_y: None,
            reveal_level: None,
            page_pick: None,
            scroll_to_focus: false,
            problems_open: true,
            page_sizes: Vec::new(),
            source_offset: 0.0,
            sync_pages: None,
            sync_quiet_until: None,
            pending_scroll_line: None,
            pages_offset: 0.0,
            pages_quiet_until: None,
            sync_source: None,
            pending_pages_scroll: None,
            menu_problem: None,
            syntax: None,
            pending_problem: None,
            ask_on_close: false,
            watcher: None,
            error: None,
            screenshot: std::env::var_os("RGOST_DESKTOP_SCREENSHOT")
                .map(|p| (PathBuf::from(p), Instant::now(), false)),
        };
        if let Some(path) = path {
            app.open(&path);
        }
        // Отладка вместе со снимком: курсор на строку N исходника (или выделение
        // строк «N-M») либо щелчок по странице «страница:пункты от верха».
        // «N:C» — курсор в столбце C строки N, без выделения.
        app.goto = std::env::var("RGOST_DESKTOP_LINE").ok().and_then(|v| {
            if let Some((line, col)) = v.split_once(':') {
                let (start, _) = line_char_range(&app.doc.text, line.parse().ok()?);
                let at = start + col.parse::<usize>().ok()?;
                return Some((at, at));
            }
            let (from, to) = v.split_once('-').unwrap_or((&v, &v));
            let (start, _) = line_char_range(&app.doc.text, from.parse().ok()?);
            let (_, end) = line_char_range(&app.doc.text, to.parse().ok()?);
            Some((start, end))
        });
        app.pending_pages_scroll = std::env::var("RGOST_DESKTOP_PAGES_SCROLL")
            .ok()
            .and_then(|n| n.parse().ok());
        app.pending_scroll_line = std::env::var("RGOST_DESKTOP_SCROLL")
            .ok()
            .and_then(|n| n.parse().ok());
        app.pending_problem = std::env::var("RGOST_DESKTOP_PROBLEM")
            .ok()
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| n.checked_sub(1));
        // На снимке видно только главное окно — окно проблем встраиваем в него
        // (RGOST_DESKTOP_EMBED=0 — оставить отдельным, как у пользователя).
        if app.screenshot.is_some() && std::env::var("RGOST_DESKTOP_EMBED").as_deref() != Ok("0") {
            cc.egui_ctx.set_embed_viewports(true);
        }
        // «3:200,4:100» — щелчок и щелчок с Shift: выделение нескольких блоков.
        app.pending_clicks = std::env::var("RGOST_DESKTOP_CLICK")
            .map(|v| {
                v.split(',')
                    .filter_map(|c| {
                        let (page, y) = c.split_once(':')?;
                        Some((page.parse().ok()?, y.parse().ok()?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        app
    }

    fn open(&mut self, path: &Path) {
        match Doc::open(path) {
            Ok(doc) => {
                self.doc = doc;
                self.pages.clear();
                self.page_shown.clear();
                self.page_requested.clear();
                self.visible.clear();
                self.report = None;
                self.conflict = None;
                self.watch(path);
                self.edits += 1;
                self.submit_check();
                self.submit();
            }
            Err(err) => self.error = Some(format!("не удалось открыть {}: {err}", path.display())),
        }
    }

    /// Следит за файлом: события приходят в своём потоке, сюда — через канал.
    fn watch(&mut self, path: &Path) {
        let (tx, rx) = mpsc::channel();
        let name = path.file_name().map(|n| n.to_owned());
        let debouncer = new_debouncer(
            Duration::from_millis(200),
            move |res: DebounceEventResult| {
                if let Ok(events) = res {
                    if events.iter().any(|e| e.path.file_name() == name.as_deref()) {
                        let _ = tx.send(());
                    }
                }
            },
        );
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_owned();
        self.watcher = debouncer.ok().and_then(|mut d| {
            d.watcher().watch(&dir, RecursiveMode::NonRecursive).ok()?;
            Some((d, rx))
        });
    }

    fn submit(&mut self) {
        let Some(path) = self.doc.path.clone() else {
            return;
        };
        self.revision += 1;
        self.pending_since = None;
        self.layout_edits = self.edits;
        self.worker.submit(Job {
            revision: self.revision,
            path,
            text: self.doc.text.clone(),
        });
    }

    /// Проверка правилами без вёрстки (быстрый отклик подчёркиваний).
    fn submit_check(&mut self) {
        let Some(path) = self.doc.path.clone() else {
            return;
        };
        self.check_since = None;
        self.worker.submit_check(Job {
            revision: self.edits,
            path,
            text: self.doc.text.clone(),
        });
    }

    /// Текст изменился: проверить почти сразу, сверстать после паузы ввода.
    fn edited(&mut self) {
        self.edits += 1;
        let now = Instant::now();
        self.pending_since = Some(now);
        self.check_since = Some(now);
    }

    fn save(&mut self) {
        match self.doc.save() {
            Ok(()) => self.error = None,
            Err(err) => self.error = Some(format!("не удалось сохранить: {err}")),
        }
    }

    fn pick_and_open(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Документ rgost", &["md"])
            .pick_file()
        {
            self.open(&path);
        }
    }

    /// Ответы фонового потока и наблюдателя за файлом.
    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.worker.events.try_recv() {
            match event {
                Event::Checked { revision, report } => {
                    if revision >= self.report_edits {
                        self.report = Some(report);
                        self.report_edits = revision;
                    }
                }
                Event::Laid {
                    revision,
                    pages,
                    report,
                    anchors,
                    sizes,
                    elapsed_ms,
                } if revision == self.revision => {
                    self.page_sizes = sizes;
                    self.pages.resize_with(pages, || None);
                    self.page_shown.resize_with(pages, || None);
                    self.page_requested.resize_with(pages, || None);
                    self.anchors = anchors;
                    // После пересборки блок мог сдвинуться — подсветка следует
                    // за ним, но страницы не прыгают, пока курсор в том же блоке.
                    let had_focus = !self.focus.is_empty();
                    self.focus = self
                        .cursor
                        .map(|(start, end)| anchors_in(&self.anchors, start, end))
                        .unwrap_or_default();
                    // Курсор встал раньше, чем пришла вёрстка, — показать его блок.
                    if !had_focus && !self.focus.is_empty() {
                        self.scroll_to_focus = true;
                    }
                    let clicks = std::mem::take(&mut self.pending_clicks);
                    for (k, &(page, y)) in clicks.iter().enumerate() {
                        self.select_on_page(page, y, k > 0);
                    }
                    if !clicks.is_empty() {
                        // Настоящий щелчок — по видимой странице; отладочный — нет.
                        self.scroll_to_focus = true;
                    }
                    self.status = format!("{pages} стр. · {elapsed_ms} мс");
                    // Отчёт вёрстки (с замечаниями вёрстки) — если он не старше
                    // уже показанного отчёта быстрой проверки.
                    if self.layout_edits >= self.report_edits {
                        self.report = Some(report);
                        self.report_edits = self.layout_edits;
                    }
                    self.failed = None;
                }
                Event::Page {
                    revision,
                    page,
                    pixels,
                } if revision == self.revision => {
                    let image = ColorImage::from_rgba_premultiplied(
                        [pixels.width as usize, pixels.height as usize],
                        &pixels.rgba,
                    );
                    let slot = &mut self.pages[page - 1];
                    match slot {
                        // Та же текстура — без мигания при обновлении.
                        Some(texture) => texture.set(image, TextureOptions::LINEAR),
                        None => {
                            *slot = Some(ctx.load_texture(
                                format!("page-{page}"),
                                image,
                                TextureOptions::LINEAR,
                            ));
                        }
                    }
                    self.page_shown[page - 1] = Some(revision);
                }
                Event::Failed { revision, message } if revision == self.revision => {
                    self.failed = Some(message);
                }
                _ => {} // ответ на устаревшую ревизию
            }
        }
        let changed = self
            .watcher
            .as_ref()
            .is_some_and(|(_, rx)| rx.try_iter().count() > 0);
        if changed {
            if let Some(disk) = self
                .doc
                .path
                .as_ref()
                .and_then(|p| std::fs::read_to_string(p).ok())
            {
                match self.doc.disk_changed(disk) {
                    DiskChange::Same => {}
                    DiskChange::Replaced => {
                        self.edits += 1;
                        self.submit_check();
                        self.submit();
                    }
                    DiskChange::Conflict(disk) => self.conflict = Some(disk),
                }
            }
        }
        if self
            .check_since
            .is_some_and(|t| t.elapsed() >= CHECK_DEBOUNCE)
        {
            self.submit_check();
        }
        if let Some(t) = self.check_since {
            ctx.request_repaint_after(CHECK_DEBOUNCE.saturating_sub(t.elapsed()));
        }
        if self.pending_since.is_some_and(|t| t.elapsed() >= DEBOUNCE) {
            self.submit();
        }
        if let Some(t) = self.pending_since {
            ctx.request_repaint_after(DEBOUNCE.saturating_sub(t.elapsed()));
        }
    }

    /// Cmd/Ctrl+V с картинкой в буфере: egui присылает `PasteImage`. Картинка
    /// сохраняется в `img/` рядом с документом, на место курсора встаёт абзац
    /// `![Описание рисунка](img/…)`.
    fn paste_images(&mut self, ctx: &egui::Context) {
        for image in pasted_images(ctx) {
            let Some(doc_path) = self.doc.path.clone() else {
                self.error =
                    Some("сначала откройте документ: картинка сохраняется рядом с ним".into());
                continue;
            };
            let Some(png) = encode_png(&image) else {
                self.error = Some("не удалось закодировать картинку из буфера".into());
                continue;
            };
            match rgost::save_pasted_image(&doc_path, &png, "png") {
                Ok(saved) => self.insert_at_cursor(ctx, &saved.markdown),
                Err(err) => self.error = Some(format!("не удалось сохранить картинку: {err}")),
            }
        }
    }

    /// Вставляет абзац на место курсора редактора и ставит курсор за него.
    fn insert_at_cursor(&mut self, ctx: &egui::Context, block: &str) {
        let id = Id::unique(TEXT_ID);
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        let at = state
            .cursor
            .char_range()
            .map(|r| r.primary.index.0)
            .unwrap_or_else(|| self.doc.text.chars().count());
        let (text, cursor) = rgost::insert_block(&self.doc.text, at, block);
        self.doc.text = text;
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(cursor),
            )));
        state.store(ctx, id);
        self.edited();
        self.error = None;
    }

    /// Отладочный снимок окна (см. поле `screenshot`).
    fn debug_screenshot(&mut self, ctx: &egui::Context) {
        let Some((path, started, requested)) = &mut self.screenshot else {
            return;
        };
        let ready = !self.visible.is_empty()
            && self
                .visible
                .iter()
                .all(|&page| self.page_shown.get(page - 1) == Some(&Some(self.revision)));
        if *requested || !(ready || started.elapsed() > Duration::from_secs(20)) {
            ctx.request_repaint_after(Duration::from_millis(200));
            return;
        }
        let wait = std::env::var("RGOST_DESKTOP_WAIT_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1500);
        if started.elapsed() < Duration::from_millis(wait) {
            ctx.request_repaint_after(Duration::from_millis(200));
            return;
        }
        *requested = true;
        let path = path.clone();
        let close = ctx.clone();
        ctx.request_screenshot(move |image| {
            let [w, h] = image.size;
            let saved = tiny_skia::IntSize::from_wh(w as u32, h as u32)
                .and_then(|size| tiny_skia::Pixmap::from_vec(image.as_raw().to_vec(), size))
                .map(|pixmap| pixmap.save_png(&path));
            match saved {
                Some(Ok(())) => eprintln!("снимок окна: {}", path.display()),
                _ => eprintln!("не удалось сохранить снимок окна {}", path.display()),
            }
            close.send_viewport_cmd(ViewportCommand::Close);
            close.request_repaint();
        });
    }

    /// Выделение в исходнике (символы) — для кнопок форматирования.
    fn selection(&self, ctx: &egui::Context) -> (usize, usize) {
        let end = self.doc.text.chars().count();
        egui::TextEdit::load_state(ctx, Id::unique(TEXT_ID))
            .and_then(|s| s.cursor.char_range())
            .map(|r| {
                let (a, b) = (r.primary.index.0, r.secondary.index.0);
                (a.min(b).min(end), a.max(b).min(end))
            })
            .unwrap_or((end, end))
    }

    /// Применяет кнопку панели к выделению и возвращает фокус в текст.
    fn format(&mut self, ctx: &egui::Context, action: Format) {
        use rgost::format;
        let selection = self.selection(ctx);
        let text = &self.doc.text;
        let edited = match action {
            Format::Inline(style) => format::toggle_inline(text, selection, style),
            Format::Heading(level) => format::set_heading(text, selection, level),
            Format::List(kind) => format::toggle_list(text, selection, kind),
            Format::PageBreak => format::insert_page_break(text, selection),
            Format::Landscape => format::wrap_landscape(text, selection),
            Format::Shift { deeper } => match format::shift_list(text, selection, deeper) {
                Ok(edited) => edited,
                Err(why) => {
                    self.error = Some(why.to_owned());
                    return;
                }
            },
        };
        self.error = None;
        if edited.text != self.doc.text {
            self.doc.text = edited.text;
            self.edited();
        }
        self.goto = Some(edited.selection);
    }

    /// Панель форматирования над исходником.
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        use rgost::format::{Inline, ListKind};
        let mut action = None;
        let cursor = self.selection(ui.ctx()).0;
        let level = rgost::format::heading_at(&self.doc.text, cursor);
        ui.add_enabled_ui(self.doc.path.is_some(), |ui| {
            ui.horizontal_wrapped(|ui| {
                let current = HEADINGS
                    .iter()
                    .find(|(l, _)| *l == level)
                    .map_or("Заголовок", |(_, name)| name);
                egui::ComboBox::from_id_salt("heading-level")
                    .selected_text(current)
                    .width(130.0)
                    .show_ui(ui, |ui| {
                        for (l, name) in HEADINGS {
                            if ui.selectable_label(l == level, name).clicked() {
                                action = Some(Format::Heading(l));
                            }
                        }
                    })
                    .response
                    .on_hover_text("Уровень заголовка строки: раздел #, подраздел ##, пункт ###");
                ui.separator();
                let buttons = [
                    (
                        RichText::new("Ж").strong(),
                        "Полужирный",
                        Some("B"),
                        Inline::Bold,
                    ),
                    (
                        RichText::new("К").italics(),
                        "Курсив",
                        Some("I"),
                        Inline::Italic,
                    ),
                    (RichText::new("x₂"), "Нижний индекс: ~x~", None, Inline::Sub),
                    (
                        RichText::new("x²"),
                        "Верхний индекс: ^x^",
                        None,
                        Inline::Sup,
                    ),
                ];
                for (label, hint, key, style) in buttons {
                    let hint = match key {
                        Some(k) => format!("{hint}   {}", shortcut(k)),
                        None => hint.to_owned(),
                    };
                    if ui.button(label).on_hover_text(hint).clicked() {
                        action = Some(Format::Inline(style));
                    }
                }
                ui.separator();
                if ui
                    .button("• Список")
                    .on_hover_text("Маркированный список (в документе — тире)")
                    .clicked()
                {
                    action = Some(Format::List(ListKind::Bullet));
                }
                if ui
                    .button("1. Список")
                    .on_hover_text("Нумерованный список (в документе — а), б), …)")
                    .clicked()
                {
                    action = Some(Format::List(ListKind::Numbered));
                }
                if ui
                    .button("Выше")
                    .on_hover_text("Пункт списка на уровень выше")
                    .clicked()
                {
                    action = Some(Format::Shift { deeper: false });
                }
                if ui
                    .button("Глубже")
                    .on_hover_text("Пункт списка на уровень глубже")
                    .clicked()
                {
                    action = Some(Format::Shift { deeper: true });
                }
                ui.separator();
                if ui
                    .button("Разрыв страницы")
                    .on_hover_text("\\newpage: дальше — с нового листа")
                    .clicked()
                {
                    action = Some(Format::PageBreak);
                }
                if ui
                    .button("Альбомный лист")
                    .on_hover_text(
                        "::: landscape — выделенное на листах вдоль длинной стороны (п. 6.8.6)",
                    )
                    .clicked()
                {
                    action = Some(Format::Landscape);
                }
            });
        });
        if let Some(action) = action {
            self.format(ui.ctx(), action);
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use rgost::format::Inline;
        let bold = KeyboardShortcut::new(Modifiers::COMMAND, Key::B);
        let italic = KeyboardShortcut::new(Modifiers::COMMAND, Key::I);
        if self.doc.path.is_some() {
            if ctx.input_mut(|i| i.consume_shortcut(&bold)) {
                self.format(ctx, Format::Inline(Inline::Bold));
            }
            if ctx.input_mut(|i| i.consume_shortcut(&italic)) {
                self.format(ctx, Format::Inline(Inline::Italic));
            }
        }
        let save = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
        let open = KeyboardShortcut::new(Modifiers::COMMAND, Key::O);
        if ctx.input_mut(|i| i.consume_shortcut(&save)) {
            self.save();
        }
        if ctx.input_mut(|i| i.consume_shortcut(&open)) {
            self.pick_and_open();
        }
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("Файл", |ui| {
                if ui.button(format!("Открыть…   {}", shortcut("O"))).clicked() {
                    self.pick_and_open();
                }
                let save = egui::Button::new(format!("Сохранить   {}", shortcut("S")));
                if ui.add_enabled(self.doc.path.is_some(), save).clicked() {
                    self.save();
                }
            });
            ui.menu_button("Вид", |ui| {
                ui.add(egui::Slider::new(&mut self.zoom, 0.4..=1.0).text("ширина страниц"));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(&self.status);
                if let Some(report) = &self.report {
                    // Значков ✖ и ⚠ нет во встроенных шрифтах egui — пишем словами.
                    let label = format!(
                        "Проблемы: ошибок {}, предупреждений {}",
                        report.errors(),
                        report.warnings()
                    );
                    let color = if report.errors() > 0 {
                        err_color(ui)
                    } else if report.warnings() > 0 {
                        warn_color(ui)
                    } else {
                        ui.visuals().text_color()
                    };
                    if ui
                        .selectable_label(self.problems_open, RichText::new(label).color(color))
                        .on_hover_text("Открыть или закрыть окно проблем")
                        .clicked()
                    {
                        self.problems_open = !self.problems_open;
                    }
                }
                let state = if self.doc.is_dirty() {
                    "изменено"
                } else {
                    "сохранено"
                };
                if self.doc.path.is_some() {
                    ui.label(RichText::new(state).weak());
                }
            });
        });
    }

    fn banners(&mut self, ui: &mut egui::Ui) {
        if let Some(message) = self.error.clone().or_else(|| self.failed.clone()) {
            ui.colored_label(err_color(ui), message);
        }
        if self.conflict.is_some() {
            ui.horizontal(|ui| {
                ui.colored_label(
                    warn_color(ui),
                    "Файл изменён на диске, а здесь есть несохранённые правки.",
                );
                if ui.button("Взять с диска").clicked() {
                    if let Some(disk) = self.conflict.take() {
                        self.doc.take_disk(disk);
                        self.edits += 1;
                        self.submit_check();
                        self.submit();
                    }
                }
                if ui.button("Оставить мои").clicked() {
                    self.conflict = None;
                }
            });
        }
    }

    /// Окно проблем: список замечаний `check`. Щелчок — фокус в главное окно
    /// на место проблемы; «Заглушить» — директива `rgost-allow` здесь или
    /// `[lint] allow` во всём документе.
    fn problems(&mut self, ui: &mut egui::Ui) {
        let Some(report) = &self.report else {
            ui.label(RichText::new("Документ ещё не проверен").weak());
            return;
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("ошибок {}", report.errors())).color(err_color(ui)));
            ui.label(
                RichText::new(format!("предупреждений {}", report.warnings()))
                    .color(warn_color(ui)),
            );
        });
        ui.separator();
        if report.diagnostics.is_empty() {
            ui.label(RichText::new("Замечаний нет").weak());
            return;
        }
        // Отладка: «щелчок» по проблеме из этого же окна — путь как у мыши.
        let pending = self.pending_problem.take().map(Problem::Jump);
        let action = problem_list(ui, report).0.or(pending);
        if let Some(action) = action {
            self.problem_action(ui.ctx(), action);
        }
    }

    fn problem_action(&mut self, ctx: &egui::Context, action: Problem) {
        let Some(report) = &self.report else { return };
        match action {
            Problem::Jump(i) => {
                let mark = crate::model::marks(&self.doc.text, &report.diagnostics)
                    .into_iter()
                    .find(|m| m.diagnostic == i);
                self.goto = Some(match mark {
                    Some(m) => (
                        byte_to_char(&self.doc.text, m.range.start),
                        byte_to_char(&self.doc.text, m.range.end),
                    ),
                    // Замечание ко всему документу — к метаданным в начале.
                    None => line_char_range(&self.doc.text, 1),
                });
                // Щелчок пришёл из окна проблем: главное окно само не
                // перерисуется, пока над ним нет событий, — будим его и
                // переводим фокус ОС, а фокус ввода ставит `goto` в его кадре.
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Focus);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            }
            Problem::MuteHere(i) => {
                let Some(d) = report.diagnostics.get(i) else {
                    return;
                };
                self.doc.text = rgost::allow::allow_here(&self.doc.text, d.span.start, d.code);
                self.edited();
            }
            Problem::MuteAll(i) => {
                let Some(d) = report.diagnostics.get(i) else {
                    return;
                };
                self.doc.text = rgost::allow::allow_everywhere(&self.doc.text, d.code);
                self.edited();
            }
        }
    }

    fn source(&mut self, ui: &mut egui::Ui) {
        let marks: std::collections::HashMap<usize, Severity> = self
            .report
            .as_ref()
            .map(|r| {
                let index = rgost::LineIndex::new(&r.source);
                let mut m = std::collections::HashMap::new();
                for d in &r.diagnostics {
                    let line = index.line_col(d.span.start).0;
                    let e = m.entry(line).or_insert(d.severity);
                    if d.severity == Severity::Error {
                        *e = Severity::Error;
                    }
                }
                m
            })
            .unwrap_or_default();
        let id = Id::unique(TEXT_ID);
        if let Some((start, end)) = self.goto.take() {
            match egui::TextEdit::load_state(ui.ctx(), id) {
                Some(mut state) => {
                    let range = egui::text::CCursorRange::two(
                        egui::text::CCursor::new(start),
                        egui::text::CCursor::new(end),
                    );
                    state.cursor.set_char_range(Some(range));
                    state.store(ui.ctx(), id);
                    ui.ctx().memory_mut(|m| m.request_focus(id));
                    self.reveal = Some(start);
                }
                // Поле ещё ни разу не показано — курсор встал бы в конец текста.
                None => {
                    self.goto = Some((start, end));
                    ui.ctx().request_repaint();
                }
            }
        }
        // Номера строк и текст в одной прокрутке — всегда на одной высоте.
        let cursor_before = self.cursor;
        // Исходник прокручен к выделению программно — страницы за ним не едут.
        let mut revealed = false;
        let mut top_byte = None;
        let mut source_clip = None;
        let area = egui::ScrollArea::both()
            .id_salt("source")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let lines = self.doc.text.split('\n').count();
                    // Номера — по строкам файла, а не по рядам на экране: длинная
                    // строка переносится, и у продолжения номера нет.
                    let font = egui::TextStyle::Monospace.resolve(ui.style());
                    let gutter_width = ui
                        .painter()
                        .layout_no_wrap("• 0000 ".into(), font.clone(), Color32::WHITE)
                        .size()
                        .x;
                    let (gutter, _) =
                        ui.allocate_exact_size(egui::vec2(gutter_width, 0.0), egui::Sense::hover());
                    // Места замечаний подчёркнуты, как у линтера в редакторе кода.
                    let underlines = self
                        .report
                        .as_ref()
                        .map(|r| crate::model::marks(&self.doc.text, &r.diagnostics))
                        .unwrap_or_default();
                    let palette = Palette::new(ui.visuals());
                    let (err, warn) = (err_color(ui), warn_color(ui));
                    // Пара к элементу под курсором (не при выделении).
                    let cursor = self.cursor.filter(|(a, b)| a == b).map(|(a, _)| a);
                    let syntax = &mut self.syntax;
                    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                        let text = buf.as_str();
                        let highlight = cached_highlight(syntax, text);
                        let pair = cursor
                            .filter(|&c| c <= text.len())
                            .and_then(|c| crate::syntax::pair_at(&highlight, text, c));
                        let job = underlined_job(
                            text,
                            &underlines,
                            &highlight.spans,
                            pair,
                            &font,
                            &palette,
                            (err, warn),
                            wrap,
                        );
                        ui.fonts_mut(|f| f.layout_job(job))
                    };
                    let output = egui::TextEdit::multiline(&mut self.doc.text)
                        .id(id)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(lines.max(30))
                        .frame(egui::Frame::NONE)
                        .layouter(&mut layouter)
                        .show(ui);
                    // Подсказка у подчёркнутого места: что не так и какой пункт ГОСТ.
                    if let (Some(report), Some(pos)) =
                        (self.report.as_ref(), output.response.hover_pos())
                    {
                        let cursor = output.galley.cursor_from_pos(pos - output.galley_pos);
                        let byte = char_to_byte(&self.doc.text, cursor.index.0);
                        let hit: Vec<&rgost::Diagnostic> = underlines
                            .iter()
                            .filter(|m| m.range.contains(&byte))
                            .filter_map(|m| report.diagnostics.get(m.diagnostic))
                            .collect();
                        if output.response.secondary_clicked() {
                            self.menu_problem = underlines
                                .iter()
                                .find(|m| m.range.contains(&byte))
                                .map(|m| m.diagnostic);
                        }
                        if !hit.is_empty() {
                            output
                                .response
                                .response
                                .clone()
                                .on_hover_ui_at_pointer(|ui| {
                                    ui.set_max_width(420.0);
                                    for d in hit {
                                        let color = match d.severity {
                                            Severity::Error => err_color(ui),
                                            Severity::Warning => warn_color(ui),
                                        };
                                        ui.label(RichText::new(&d.message).color(color));
                                        // «п. 6.9.3» — пункт ГОСТ Р 2.105; если стандарт назван, как есть.
                                        let clause = d
                                            .clause
                                            .map(|c| {
                                                if c.contains("ГОСТ") || !c.starts_with("п.") {
                                                    format!("{c} · ")
                                                } else {
                                                    format!("{c} ГОСТ Р 2.105-2019 · ")
                                                }
                                            })
                                            .unwrap_or_default();
                                        ui.label(
                                            RichText::new(format!("{clause}{}", d.code))
                                                .weak()
                                                .small(),
                                        );
                                        if let Some(note) = &d.note {
                                            ui.label(RichText::new(note).small());
                                        }
                                    }
                                });
                        }
                    }
                    // Правый щелчок по подчёркнутому месту — заглушить правило.
                    let mut muted = None;
                    if let Some(i) = self.menu_problem {
                        let code = self
                            .report
                            .as_ref()
                            .and_then(|r| r.diagnostics.get(i))
                            .map(|d| d.code)
                            .unwrap_or("");
                        output.response.response.clone().context_menu(|ui| {
                            ui.label(RichText::new(code).weak().small());
                            if ui.button("Заглушить здесь").clicked() {
                                muted = Some(Problem::MuteHere(i));
                                ui.close();
                            }
                            if ui.button("Заглушить во всём документе").clicked()
                            {
                                muted = Some(Problem::MuteAll(i));
                                ui.close();
                            }
                        });
                    }
                    if let Some(action) = muted {
                        self.menu_problem = None;
                        self.problem_action(ui.ctx(), action);
                    }
                    let mut line = 1;
                    let mut starts_line = true;
                    for row in &output.galley.rows {
                        if starts_line {
                            let color = match marks.get(&line) {
                                Some(Severity::Error) => err_color(ui),
                                Some(Severity::Warning) => warn_color(ui),
                                None => ui.visuals().weak_text_color(),
                            };
                            let mark = if marks.contains_key(&line) {
                                "• "
                            } else {
                                ""
                            };
                            ui.painter().text(
                                egui::pos2(gutter.right() - 6.0, output.galley_pos.y + row.pos.y),
                                egui::Align2::RIGHT_TOP,
                                format!("{mark}{line}"),
                                font.clone(),
                                color,
                            );
                            line += 1;
                        }
                        starts_line = row.ends_with_newline;
                    }
                    if output.response.changed() {
                        self.edited();
                    }
                    // Выделение поставлено программно — показать его в прокрутке:
                    // со страницы — на уровне блока на странице, иначе посередине.
                    let level = self.reveal_level.take();
                    if let Some(at) = self.reveal.take() {
                        revealed = true;
                        let rect = output
                            .galley
                            .pos_from_cursor(egui::text::CCursor::new(at))
                            .translate(output.galley_pos.to_vec2());
                        match level {
                            Some(y) => ui.scroll_to_rect_animation(
                                level_target(rect, y, ui.clip_rect()),
                                Some(egui::Align::Min),
                                egui::style::ScrollAnimation::none(),
                            ),
                            None => ui.scroll_to_rect(rect.expand(24.0), Some(egui::Align::Center)),
                        }
                    }
                    if output.response.has_focus()
                        && let Some(range) = output.cursor_range
                    {
                        let a = char_to_byte(&self.doc.text, range.primary.index.0);
                        let b = char_to_byte(&self.doc.text, range.secondary.index.0);
                        let selection = (a.min(b), a.max(b));
                        if self.cursor != Some(selection) {
                            self.cursor = Some(selection);
                            self.follow_cursor();
                        }
                    }
                    // Уровень начала первого подсвеченного блока — для страниц.
                    self.focus_y = self.focus.first().map(|a| {
                        let at = byte_to_char(&self.doc.text, a.offset);
                        output
                            .galley
                            .pos_from_cursor(egui::text::CCursor::new(at))
                            .translate(output.galley_pos.to_vec2())
                            .top()
                    });
                    // Отладка: прокрутка к строке, как колесом (курсор на месте).
                    // Ждём вёрстку (без положений блоков страницам некуда ехать)
                    // и конца программных прокруток — иначе это не колесо.
                    let settled = self.goto.is_none()
                        // С RGOST_DESKTOP_LINE — после того, как курсор встал.
                        && (std::env::var_os("RGOST_DESKTOP_LINE").is_none()
                            || self.focus_y.is_some())
                        && [self.sync_quiet_until, self.align_until]
                            .iter()
                            .flatten()
                            .all(|&t| Instant::now() >= t);
                    if !settled && self.pending_scroll_line.is_some() {
                        ui.ctx().request_repaint();
                    }
                    if !self.anchors.is_empty()
                        && settled
                        && let Some(line) = self.pending_scroll_line.take()
                    {
                        let (start, _) = line_char_range(&self.doc.text, line);
                        let rect = output
                            .galley
                            .pos_from_cursor(egui::text::CCursor::new(start))
                            .translate(output.galley_pos.to_vec2());
                        ui.scroll_to_rect(rect, Some(egui::Align::Min));
                    }
                    // Вслед за прокруткой страниц: начало их верхнего блока — к
                    // верху исходника. Эта прокрутка — не пользователя: страницы
                    // за ней обратно не едут.
                    if let Some(byte) = self.sync_source.take() {
                        let at = byte_to_char(&self.doc.text, byte);
                        let rect = output
                            .galley
                            .pos_from_cursor(egui::text::CCursor::new(at))
                            .translate(output.galley_pos.to_vec2());
                        ui.scroll_to_rect(rect, Some(egui::Align::Min));
                        self.sync_quiet_until = Some(Instant::now() + Duration::from_millis(250));
                    }
                    source_clip = Some(ui.clip_rect());
                    // Верхняя видимая строка исходника — для прокрутки страниц вслед.
                    let top = (ui.clip_rect().top() - output.galley_pos.y).max(0.0);
                    let at = output.galley.cursor_from_pos(egui::vec2(0.0, top));
                    top_byte = Some(char_to_byte(&self.doc.text, at.index.0));
                });
            });
        // Исходник прокрутили (колесом, полосой), а курсор не двигали. Выделенный
        // блок виден — страницы держат его подсветку на том же уровне; не виден —
        // едут к блоку верхней видимой строки.
        let offset = area.state.clamped_offset().y;
        let scrolled = (offset - self.source_offset).abs() > 0.5;
        self.source_offset = offset;
        if self.cursor != cursor_before || self.scroll_to_focus || revealed {
            self.sync_quiet_until = Some(Instant::now() + Duration::from_millis(250));
        }
        let quiet = self.sync_quiet_until.is_some_and(|t| Instant::now() < t);
        let focus_seen = self
            .focus_y
            .zip(source_clip)
            .is_some_and(|(y, clip)| clip.y_range().contains(y));
        if scrolled && !quiet && focus_seen {
            self.align_until = Some(Instant::now() + Duration::from_millis(200));
        } else if scrolled
            && !quiet
            && let Some(byte) = top_byte
        {
            self.sync_pages = rgost::anchor_at(&self.anchors, byte).copied();
            self.pages_quiet_until = Some(Instant::now() + Duration::from_millis(250));
        }
    }

    /// Курсор или выделение переехали: подсветить их блоки; если блоки другие —
    /// прокрутить страницы к ним.
    fn follow_cursor(&mut self) {
        let next = self
            .cursor
            .map(|(start, end)| anchors_in(&self.anchors, start, end))
            .unwrap_or_default();
        let ends = |v: &[Anchor]| v.first().zip(v.last()).map(|(a, b)| (a.offset, b.offset));
        if ends(&next) != ends(&self.focus) {
            self.scroll_to_focus = !next.is_empty();
        }
        self.focus = next;
    }

    /// Щелчок по странице: блок под точкой подсвечивается и выделяется в
    /// исходнике, исходник прокручивается к нему (FR-28, страница → исходник).
    /// С `extend` (Shift) — все блоки от начатого раньше до этого.
    fn select_on_page(&mut self, page: usize, y: f32, extend: bool) {
        let Some(anchor) = rgost::anchor_at_point(&self.anchors, page, y).copied() else {
            return;
        };
        let pick = match self.page_pick {
            Some(pick) if extend => pick,
            _ => {
                self.page_pick = Some(anchor);
                anchor
            }
        };
        self.select_blocks(anchors_between(&self.anchors, &pick, &anchor));
    }

    /// Подсвечивает блоки и выделяет их исходник.
    fn select_blocks(&mut self, blocks: Vec<Anchor>) {
        let Some((start, end)) = blocks_chars(&self.doc.text, &self.anchors, &blocks) else {
            return;
        };
        self.focus = blocks;
        // Курсор уже на этих блоках — страницы не прыгают вслед за выделением.
        self.cursor = Some((
            char_to_byte(&self.doc.text, start),
            char_to_byte(&self.doc.text, end),
        ));
        self.goto = Some((start, end));
    }

    fn pages(&mut self, ui: &mut egui::Ui) {
        let focus = std::mem::take(&mut self.focus);
        let mut scroll = std::mem::take(&mut self.scroll_to_focus);
        let now = Instant::now();
        if scroll && !self.pages.is_empty() {
            self.align_until = Some(now + Duration::from_millis(200));
        }
        // Исходник ещё плавно едет к курсору — подгонять, пока не встанет.
        let moving = match (self.focus_y, self.aligned_y) {
            (Some(a), Some(b)) => (a - b).abs() > 0.5,
            _ => false,
        };
        if moving && self.align_until.is_some_and(|t| now < t) {
            self.align_until = Some(now + Duration::from_millis(200));
        }
        self.aligned_y = self.focus_y;
        // Подсветка — на уровне начала блока в исходнике, пока тот доезжает.
        let aligning = self.align_until.is_some_and(|t| now < t) && self.focus_y.is_some();
        if aligning {
            ui.ctx().request_repaint();
        }
        let focus_y = self.focus_y;
        let mut sync = self.sync_pages.take();
        let mut clicked = None;
        let mut drag = None;
        // Прямоугольники листов в окне — перевести точку окна в точку листа.
        let mut page_rects: Vec<egui::Rect> = Vec::new();
        // Где в окне подсветка первого выделенного блока, если её видно.
        let mut mark_y = None;
        // Какие страницы видны в этом кадре: только их и просим у потока вёрстки,
        // и только их текстуры держим в памяти.
        let mut visible: Vec<usize> = Vec::new();
        let programmatic = scroll || aligning || sync.is_some();
        let mut jump_to_page = self
            .pending_pages_scroll
            .filter(|_| !self.anchors.is_empty());
        let mut jumped = false;
        // Точка вверху панели: страница и пункты от верха листа.
        let mut top_point: Option<(usize, f32)> = None;
        let area = egui::ScrollArea::vertical()
            .id_salt("pages")
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    let width = ui.available_width() * self.zoom;
                    let page_count = self.pages.len();
                    for (i, page) in self.pages.iter().enumerate() {
                        // Пропорции — свои у каждого листа: альбомный шире, чем выше.
                        let (page_w, page_h) =
                            self.page_sizes.get(i).copied().unwrap_or((595.28, 841.89));
                        let size = egui::vec2(width, width * page_h / page_w);
                        // Страницу не видно — не просим её у потока вёрстки:
                        // растры всех страниц на каждую правку слишком дороги.
                        if ui.is_rect_visible(egui::Rect::from_min_size(ui.cursor().min, size)) {
                            visible.push(i + 1);
                        }
                        // Ширина листа в пунктах — по картинке; пока её нет — A4.
                        let page_pt = page_w;
                        let rect = match page {
                            Some(texture) => {
                                let image = egui::Image::from_texture((texture.id(), size))
                                    .sense(egui::Sense::click_and_drag());
                                let response = ui.add(image);
                                if response.clicked()
                                    && let Some(pos) = response.interact_pointer_pos()
                                {
                                    let scale = response.rect.width() / page_pt;
                                    let shift = ui.input(|i| i.modifiers.shift);
                                    clicked =
                                        Some((i + 1, (pos.y - response.rect.top()) / scale, shift));
                                }
                                // Протяжка — выделение блоков, в том числе через листы.
                                let pointer = ui
                                    .input(|i| (i.pointer.press_origin(), i.pointer.latest_pos()));
                                if response.drag_started() {
                                    drag = pointer.0.map(Drag::Start);
                                } else if response.dragged() {
                                    drag = pointer.1.map(Drag::Move);
                                } else if response.drag_stopped() {
                                    drag = pointer.1.map(Drag::Stop);
                                }
                                response
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .rect
                            }
                            None => {
                                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                                ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
                                rect
                            }
                        };
                        page_rects.push(rect);
                        let scale_here = rect.width() / page_pt;
                        if top_point.is_none() && rect.bottom() > ui.clip_rect().top() {
                            let y = (ui.clip_rect().top() - rect.top()).max(0.0) / scale_here;
                            top_point = Some((i + 1, y));
                        }
                        if jump_to_page == Some(i + 1) {
                            ui.scroll_to_rect(rect, Some(egui::Align::Min));
                            jump_to_page = None;
                            jumped = true;
                        }
                        // Прокрутка вслед за исходником: верх блока — к верху панели.
                        if let Some(anchor) = sync.filter(|a| a.page == i + 1) {
                            let scale = rect.width() / page_pt;
                            let y = rect.top() + anchor.top * scale;
                            let target = egui::Rect::from_min_max(
                                egui::pos2(rect.left(), y - 12.0),
                                egui::pos2(rect.right(), y),
                            );
                            ui.scroll_to_rect(target, Some(egui::Align::Min));
                            sync = None;
                        }
                        for (k, anchor) in focus.iter().enumerate().filter(|(_, a)| a.page == i + 1)
                        {
                            let scale = rect.width() / page_pt;
                            let (x0, y0, x1, y1) =
                                anchor_rect(anchor, (rect.left(), rect.top()), scale);
                            let mark =
                                egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
                            let color = ui.visuals().selection.bg_fill;
                            ui.painter()
                                .rect_filled(mark, 2.0, color.gamma_multiply(0.25));
                            ui.painter().rect_filled(
                                egui::Rect::from_min_max(
                                    mark.min,
                                    egui::pos2(mark.min.x + 3.0, mark.max.y),
                                ),
                                0.0,
                                color,
                            );
                            if k == 0 {
                                mark_y = Some(mark.top())
                                    .filter(|&y| ui.clip_rect().y_range().contains(y));
                            }
                            // Первый блок — на уровень его начала в исходнике.
                            if k == 0 && (scroll || aligning) {
                                match focus_y {
                                    // Без анимации: подсветка идёт вровень с исходником.
                                    Some(y) => ui.scroll_to_rect_animation(
                                        level_target(mark, y, ui.clip_rect()),
                                        Some(egui::Align::Min),
                                        egui::style::ScrollAnimation::none(),
                                    ),
                                    None => ui.scroll_to_rect(mark, Some(egui::Align::Center)),
                                }
                                scroll = false;
                            }
                        }
                        ui.label(RichText::new(format!("{}", i + 1)).weak().small());
                        // Тонкая линия между листами — украшение окна: страницы
                        // рисуются отдельными растрами, в PDF её нет.
                        if i + 1 < page_count {
                            let (line, _) = ui
                                .allocate_exact_size(egui::vec2(width, 5.0), egui::Sense::hover());
                            let color = ui
                                .visuals()
                                .widgets
                                .noninteractive
                                .bg_stroke
                                .color
                                .gamma_multiply(0.6);
                            ui.painter().hline(
                                line.x_range().shrink(8.0),
                                line.center().y,
                                egui::Stroke::new(1.0, color),
                            );
                        }
                        ui.add_space(12.0);
                    }
                });
            });
        // Страницы ещё не пришли — прокрутим, когда появятся.
        self.scroll_to_focus |= scroll;
        if jumped {
            self.pending_pages_scroll = None;
        }
        // Страницы прокрутили колесом: исходник едет к блоку вверху панели.
        if programmatic {
            self.pages_quiet_until = Some(Instant::now() + Duration::from_millis(250));
        }
        let offset = area.state.clamped_offset().y;
        let scrolled = (offset - self.pages_offset).abs() > 0.5;
        self.pages_offset = offset;
        let quiet = self.pages_quiet_until.is_some_and(|t| Instant::now() < t);
        // Подсветку видно — исходник держит её блок на том же уровне.
        if scrolled
            && !quiet
            && let (Some(y), Some(first)) = (mark_y, focus.first())
        {
            self.reveal = Some(byte_to_char(&self.doc.text, first.offset));
            self.reveal_level = Some(y);
        } else if scrolled
            && !quiet
            && let Some((page, y)) = top_point
            && let Some(anchor) = rgost::anchor_at_point(&self.anchors, page, y)
        {
            self.sync_source = Some(anchor.offset);
        }
        self.focus = focus;
        // Точка окна → лист и пункты от его верха.
        let to_page = |pos: egui::Pos2| {
            let i = page_rects
                .iter()
                .position(|r| pos.y < r.bottom())
                .unwrap_or(page_rects.len().checked_sub(1)?);
            let rect = page_rects[i];
            let (page_w, page_h) = self.page_sizes.get(i).copied().unwrap_or((595.28, 841.89));
            let y = ((pos.y - rect.top()) / (rect.width() / page_w)).clamp(0.0, page_h);
            Some((i + 1, y))
        };
        let drag = drag.and_then(|d| Some((d, to_page(d.pos())?)));
        let mut selected = false;
        if let Some((page, y, shift)) = clicked {
            self.select_on_page(page, y, shift);
            selected = true;
        }
        match drag {
            Some((Drag::Start(_), (page, y))) => {
                self.page_pick = rgost::anchor_at_point(&self.anchors, page, y).copied();
            }
            Some((Drag::Move(_), (page, y))) => {
                if let (Some(pick), Some(here)) = (
                    self.page_pick,
                    rgost::anchor_at_point(&self.anchors, page, y),
                ) {
                    self.focus = anchors_between(&self.anchors, &pick, here);
                }
            }
            Some((Drag::Stop(_), (page, y))) => {
                self.select_on_page(page, y, true);
                selected = true;
            }
            None => {}
        }
        // Исходник встанет так, чтобы первый выделенный блок был на уровне
        // своей подсветки на странице.
        if selected && let Some(first) = self.focus.first() {
            self.reveal_level = page_rects.get(first.page - 1).map(|rect| {
                let (page_w, _) = self
                    .page_sizes
                    .get(first.page - 1)
                    .copied()
                    .unwrap_or((595.28, 841.89));
                rect.top() + first.top * rect.width() / page_w
            });
        }
        self.visible = visible;
        self.request_visible_pages();
    }

    /// Просит у потока вёрстки видимые страницы, которых ещё нет, и выгружает
    /// текстуры далёких: документ на 60 страниц — это ~280 МБ пикселей.
    fn request_visible_pages(&mut self) {
        let revision = self.revision;
        let (first, last) = match (self.visible.first(), self.visible.last()) {
            (Some(&a), Some(&b)) => (a, b),
            _ => return,
        };
        for &page in &self.visible {
            let i = page - 1;
            if i < self.page_shown.len() && self.page_shown[i] == Some(revision) {
                continue;
            }
            if i < self.page_requested.len() && self.page_requested[i] == Some(revision) {
                continue;
            }
            if i < self.page_requested.len() {
                self.page_requested[i] = Some(revision);
            }
            self.worker.request_page(revision, page);
        }
        // Текстуры далёких страниц выгружаем: держим только видимые и соседние.
        for i in 0..self.pages.len() {
            let page = i + 1;
            let near = page + 1 >= first && page <= last + 1;
            if !near && self.page_shown.get(i).copied().flatten().is_some() {
                self.pages[i] = None;
                self.page_shown[i] = None;
                self.page_requested[i] = None;
            }
        }
    }

    fn confirm_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested())
            && self.doc.is_dirty()
            && !self.ask_on_close
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.ask_on_close = true;
        }
        if !self.ask_on_close {
            return;
        }
        let modal = egui::Modal::new(Id::unique("rgost-close")).show(ctx, |ui| {
            ui.heading("Сохранить изменения?");
            ui.label("В документе есть несохранённые правки.");
            ui.horizontal(|ui| {
                if ui.button("Сохранить").clicked() {
                    self.save();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                if ui.button("Не сохранять").clicked() {
                    self.doc.saved = self.doc.text.clone();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                if ui.button("Отмена").clicked() {
                    self.ask_on_close = false;
                }
            });
        });
        if modal.should_close() {
            self.ask_on_close = false;
        }
    }
}

/// Список проблем. Строка кликабельна целиком: выделение текста в окне
/// отключено, иначе подпись забирает щелчок себе (выделяет текст), и строка
/// его не получает. Возвращает действие и прямоугольники строк (для тестов).
fn problem_list(ui: &mut egui::Ui, report: &CheckReport) -> (Option<Problem>, Vec<egui::Rect>) {
    ui.style_mut().interaction.selectable_labels = false;
    let index = rgost::LineIndex::new(&report.source);
    let mut action = None;
    let mut rows = Vec::new();
    egui::ScrollArea::vertical()
        .id_salt("problems")
        .auto_shrink(false)
        .show(ui, |ui| {
            for (i, d) in report.diagnostics.iter().enumerate() {
                let (line, col) = index.line_col(d.span.start);
                let color = match d.severity {
                    Severity::Error => err_color(ui),
                    Severity::Warning => warn_color(ui),
                };
                let clause = d.clause.map(|c| format!(" · {c}")).unwrap_or_default();
                let row = ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{line}:{col}")).monospace().weak());
                    ui.label(RichText::new("•").strong().color(color));
                    ui.label(&d.message);
                    ui.label(RichText::new(format!("{}{clause}", d.code)).weak().small());
                });
                let row = row
                    .response
                    .interact(egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if row.hovered() {
                    ui.painter().rect_filled(
                        row.rect.expand(2.0),
                        3.0,
                        ui.visuals()
                            .widgets
                            .hovered
                            .weak_bg_fill
                            .gamma_multiply(0.5),
                    );
                }
                rows.push(row.rect);
                let row = match &d.note {
                    Some(note) => row.on_hover_text(note),
                    None => row,
                };
                if row.clicked() {
                    action = Some(Problem::Jump(i));
                }
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    if ui
                        .small_button("Перейти")
                        .on_hover_text("выделить место проблемы в тексте")
                        .clicked()
                    {
                        action = Some(Problem::Jump(i));
                    }
                    if d.span.end > 0
                        && ui
                            .small_button("Заглушить здесь")
                            .on_hover_text("комментарий <!-- rgost-allow: … --> у этой строки")
                            .clicked()
                    {
                        action = Some(Problem::MuteHere(i));
                    }
                    if ui
                        .small_button("Во всём документе")
                        .on_hover_text("код правила в [lint] allow метаданных +++")
                        .clicked()
                    {
                        action = Some(Problem::MuteAll(i));
                    }
                });
                ui.add_space(4.0);
            }
        });
    (action, rows)
}

/// Цвета исходника — палитра gruvbox, тёмная или светлая по теме окна.
struct Palette {
    fg: Color32,
    red: Color32,
    green: Color32,
    yellow: Color32,
    blue: Color32,
    purple: Color32,
    aqua: Color32,
    orange: Color32,
    gray: Color32,
    /// Фон парных элементов под курсором.
    pair: Color32,
}

impl Palette {
    fn new(visuals: &egui::Visuals) -> Self {
        let c = Color32::from_rgb;
        if visuals.dark_mode {
            Self {
                fg: c(0xeb, 0xdb, 0xb2),
                red: c(0xfb, 0x49, 0x34),
                green: c(0xb8, 0xbb, 0x26),
                yellow: c(0xfa, 0xbd, 0x2f),
                blue: c(0x83, 0xa5, 0x98),
                purple: c(0xd3, 0x86, 0x9b),
                aqua: c(0x8e, 0xc0, 0x7c),
                orange: c(0xfe, 0x80, 0x19),
                gray: c(0x92, 0x83, 0x74),
                pair: c(0x66, 0x5c, 0x54),
            }
        } else {
            Self {
                fg: c(0x3c, 0x38, 0x36),
                red: c(0x9d, 0x00, 0x06),
                green: c(0x79, 0x74, 0x0e),
                yellow: c(0xb5, 0x76, 0x14),
                blue: c(0x07, 0x66, 0x78),
                purple: c(0x8f, 0x3f, 0x71),
                aqua: c(0x42, 0x7b, 0x58),
                orange: c(0xaf, 0x3a, 0x03),
                gray: c(0x92, 0x83, 0x74),
                pair: c(0xd5, 0xc4, 0xa1),
            }
        }
    }

    fn color(&self, kind: Option<Kind>) -> Color32 {
        match kind {
            None => self.fg,
            Some(Kind::Keyword) => self.red,
            Some(Kind::Heading | Kind::Section | Kind::Footnote) => self.yellow,
            Some(Kind::Class | Kind::Math) => self.purple,
            Some(Kind::Attr | Kind::Ref) => self.aqua,
            Some(Kind::Code | Kind::Str) => self.green,
            Some(Kind::Marker) => self.orange,
            Some(Kind::Link | Kind::Key) => self.blue,
            Some(Kind::Comment | Kind::Punct) => self.gray,
        }
    }
}

/// Подсветка текста: пересчитывается, только когда текст изменился.
fn cached_highlight(
    cache: &mut Option<(u64, std::sync::Arc<crate::syntax::Highlight>)>,
    text: &str,
) -> std::sync::Arc<crate::syntax::Highlight> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    let key = hasher.finish();
    match cache {
        Some((k, h)) if *k == key => h.clone(),
        _ => {
            let h = std::sync::Arc::new(crate::syntax::highlight(text));
            *cache = Some((key, h.clone()));
            h
        }
    }
}

/// Текст исходника для поля ввода: цвета синтаксиса, фон парных элементов
/// под курсором, подчёркнутые места замечаний.
#[allow(clippy::too_many_arguments)]
fn underlined_job(
    text: &str,
    marks: &[crate::model::Mark],
    spans: &[(std::ops::Range<usize>, Kind)],
    pair: Option<(std::ops::Range<usize>, std::ops::Range<usize>)>,
    font: &egui::FontId,
    palette: &Palette,
    (err, warn): (Color32, Color32),
    wrap: f32,
) -> egui::text::LayoutJob {
    let fits = |r: &std::ops::Range<usize>| {
        r.end <= text.len() && text.is_char_boundary(r.start) && text.is_char_boundary(r.end)
    };
    let mut cuts: Vec<usize> = vec![0, text.len()];
    for m in marks.iter().filter(|m| fits(&m.range)) {
        cuts.extend([m.range.start, m.range.end]);
    }
    for (r, _) in spans.iter().filter(|(r, _)| fits(r)) {
        cuts.extend([r.start, r.end]);
    }
    let pair: Vec<std::ops::Range<usize>> = pair
        .map(|(a, b)| vec![a, b])
        .unwrap_or_default()
        .into_iter()
        .filter(fits)
        .collect();
    for r in &pair {
        cuts.extend([r.start, r.end]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap;
    for cut in cuts.windows(2) {
        let (a, b) = (cut[0], cut[1]);
        // Куски не пересекаются и идут по порядку: последний начавшийся до `a`.
        let i = spans.partition_point(|(r, _)| r.start <= a);
        let kind = i
            .checked_sub(1)
            .map(|i| &spans[i])
            .filter(|(r, _)| b <= r.end)
            .map(|(_, k)| *k);
        let mut format = egui::TextFormat::simple(font.clone(), palette.color(kind));
        if pair.iter().any(|r| r.start <= a && b <= r.end) {
            format.background = palette.pair;
        }
        let covering = marks
            .iter()
            .filter(|m| m.range.start <= a && b <= m.range.end);
        if let Some(error) = covering.map(|m| m.error).reduce(|x, y| x || y) {
            format.underline = egui::Stroke::new(1.5, if error { err } else { warn });
        }
        job.append(&text[a..b], 0.0, format);
    }
    job
}

/// Картинки, вставленные в этом кадре (Cmd/Ctrl+V с картинкой в буфере).
fn pasted_images(ctx: &egui::Context) -> Vec<std::sync::Arc<ColorImage>> {
    ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                egui::Event::PasteImage(image) => Some(image.clone()),
                _ => None,
            })
            .collect()
    })
}

/// PNG из картинки egui (premultiplied RGBA — как и у tiny-skia).
fn encode_png(image: &ColorImage) -> Option<Vec<u8>> {
    let [w, h] = image.size;
    let size = tiny_skia::IntSize::from_wh(w as u32, h as u32)?;
    tiny_skia::Pixmap::from_vec(image.as_raw().to_vec(), size)?
        .encode_png()
        .ok()
}

/// Подпись сочетания клавиш без символа ⌘ (его нет во встроенных шрифтах).
/// Протяжка мышью по страницам: точки окна.
#[derive(Clone, Copy)]
enum Drag {
    Start(egui::Pos2),
    Move(egui::Pos2),
    Stop(egui::Pos2),
}

impl Drag {
    fn pos(self) -> egui::Pos2 {
        match self {
            Drag::Start(p) | Drag::Move(p) | Drag::Stop(p) => p,
        }
    }
}

/// Цель прокрутки (по верху), после которой `rect` окажется на высоте `y`
/// окна — в пределах видимой области `clip`, не вплотную к её краям.
fn level_target(rect: egui::Rect, y: f32, clip: egui::Rect) -> egui::Rect {
    let d = (y - clip.top()).clamp(8.0, (clip.height() - 40.0).max(8.0));
    egui::Rect::from_min_max(
        egui::pos2(clip.left(), rect.top() - d),
        egui::pos2(clip.right(), rect.top() - d + 1.0),
    )
}

fn shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("Cmd+{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

fn err_color(ui: &egui::Ui) -> Color32 {
    ui.visuals().error_fg_color
}

fn warn_color(ui: &egui::Ui) -> Color32 {
    ui.visuals().warn_fg_color
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        self.paste_images(ctx);
        self.shortcuts(ctx);
        self.debug_screenshot(ctx);
        ctx.send_viewport_cmd(ViewportCommand::Title(self.doc.title()));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("menu").show(ui, |ui| {
            self.menu(ui);
            self.banners(ui);
        });
        egui::Panel::left("source-panel")
            .resizable(true)
            .default_size(ctx.content_rect().width() * 0.5)
            .show(ui, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    self.toolbar(ui);
                    ui.separator();
                    self.source(ui);
                });
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().extreme_bg_color)
                    .inner_margin(12.0),
            )
            .show(ui, |ui| self.pages(ui));
        if self.problems_open {
            let builder = egui::ViewportBuilder::default()
                .with_title("Проблемы — rgost")
                .with_inner_size([560.0, 460.0]);
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("rgost-problems"),
                builder,
                |ui, _class| {
                    egui::CentralPanel::default().show(ui, |ui| self.problems(ui));
                    if ui.ctx().input(|i| i.viewport().close_requested()) {
                        self.problems_open = false;
                    }
                },
            );
        }
        self.confirm_close(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Настоящий щелчок мышью по тексту сообщения переходит к проблеме, а не
    /// выделяет текст подписи (так было: щелчок до строки не доходил).
    #[test]
    fn click_on_problem_message_jumps() {
        let src = "# Р\n\n![Схема](a.png){#fig:a}\n";
        let report = CheckReport {
            path: "doc.md".into(),
            source: src.into(),
            diagnostics: vec![
                rgost::Diagnostic::warning(
                    "gost::figure-ref",
                    "на рисунок 1 нет ссылки в тексте",
                    rgost::Span::new(7, 12),
                ),
                rgost::Diagnostic::warning(
                    "gost::unused-label",
                    "на метку #fig:a нет ссылок",
                    rgost::Span::new(7, 12),
                ),
            ],
        };
        let ctx = egui::Context::default();
        let frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 400.0),
                )),
                ..Default::default()
            };
            let mut result = (None, Vec::new());
            let mut out = ctx.run_ui(input, |ui| result = problem_list(ui, &report));
            out.textures_delta.clear();
            result
        };
        let (_, rows) = frame(Vec::new());
        // Щёлкаем в середину второй строки — по тексту сообщения.
        let at = rows[1].center();
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(at), button(true)]);
        let (action, _) = frame(vec![button(false)]);
        assert_eq!(action, Some(Problem::Jump(1)));
        // Кнопка «Перейти» — под строкой, слева.
        let at = egui::pos2(rows[0].left() + 40.0, rows[0].bottom() + 12.0);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(at), button(true)]);
        let (action, _) = frame(vec![button(false)]);
        assert_eq!(action, Some(Problem::Jump(0)), "кнопка «Перейти»");
    }

    #[test]
    fn paste_image_event_is_picked_up_and_encoded() {
        let ctx = egui::Context::default();
        let image = std::sync::Arc::new(ColorImage::filled([4, 2], Color32::RED));
        let input = egui::RawInput {
            events: vec![egui::Event::PasteImage(image)],
            ..Default::default()
        };
        let mut found = Vec::new();
        let mut output = ctx.run_ui(input, |ui| found = pasted_images(ui.ctx()));
        // Без рендера атлас шрифтов из кадра не применяется — сбрасываем явно.
        output.textures_delta.clear();
        assert_eq!(found.len(), 1);
        let png = encode_png(&found[0]).expect("кодируется");
        assert!(png.starts_with(b"\x89PNG"));
    }
}
