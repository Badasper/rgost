//! Фоновая вёрстка: интерфейс не ждёт сборку.
//!
//! Поток получает запросы через канал: сверстать ревизию и нарисовать страницу.
//! После вёрстки он держит свёрстанный документ и рисует только те страницы,
//! которые просит окно (видимые): документ на 60 страниц — это 60 растров по
//! ~9 мс и ~280 МБ пикселей, и делать их все на каждую правку незачем.
//! Номер последней ревизии общий (`AtomicU64`): устаревшее окно бросает.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use rgost::{Anchor, CheckReport, Engine, Paged, Pixels};

/// Разрешение страниц в окне, пикселей на дюйм.
pub const PPI: f32 = 110.0;

/// Запрос из окна в поток вёрстки.
pub enum Request {
    /// Сверстать текст (`Job::revision` — номер ревизии).
    Lay(Job),
    /// Нарисовать страницу `page` (с 1) ревизии `revision`.
    Page {
        /// Номер ревизии.
        revision: u64,
        /// Страница, с 1.
        page: usize,
    },
}

/// Запрос на вёрстку.
pub struct Job {
    /// Номер ревизии.
    pub revision: u64,
    /// Файл (для путей к изображениям и сообщений).
    pub path: PathBuf,
    /// Текст.
    pub text: String,
}

/// Ответ потока.
pub enum Event {
    /// Текст проверен правилами `check` — без вёрстки, за миллисекунды:
    /// подчёркивания и окно проблем обновляются, не дожидаясь страниц.
    Checked {
        /// Номер правки, для которой проверен текст.
        revision: u64,
        /// Замечания.
        report: CheckReport,
    },
    /// Ревизия свёрстана и проверена.
    Laid {
        /// Номер ревизии.
        revision: u64,
        /// Число страниц.
        pages: usize,
        /// Замечания.
        report: CheckReport,
        /// Где на страницах блоки исходника.
        anchors: Vec<Anchor>,
        /// Размеры страниц, пункты: альбомные листы шире, чем выше.
        sizes: Vec<(f32, f32)>,
        /// Время вёрстки, мс.
        elapsed_ms: u128,
    },
    /// Нарисована страница (с 1).
    Page {
        /// Номер ревизии.
        revision: u64,
        /// Страница.
        page: usize,
        /// Пиксели.
        pixels: Pixels,
    },
    /// Ревизию свёрстать не удалось.
    Failed {
        /// Номер ревизии.
        revision: u64,
        /// Сообщение.
        message: String,
    },
}

/// Связь с фоновым потоком.
pub struct Worker {
    requests: Sender<Request>,
    checks: Sender<Job>,
    /// Ответы.
    pub events: Receiver<Event>,
    latest: Arc<AtomicU64>,
}

impl Worker {
    /// Запускает поток; `wake` будит интерфейс, когда готов ответ.
    pub fn start(engine: Engine, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (requests, request_rx) = mpsc::channel::<Request>();
        let (event_tx, events) = mpsc::channel::<Event>();
        let latest = Arc::new(AtomicU64::new(0));
        let current = Arc::clone(&latest);
        let wake = Arc::new(wake);
        let (checks, check_rx) = mpsc::channel::<Job>();
        let (check_tx, check_wake) = (event_tx.clone(), Arc::clone(&wake));
        std::thread::Builder::new()
            .name("rgost-check".into())
            .spawn(move || run_checks(check_rx, check_tx, move || check_wake()))
            .expect("поток проверки запускается");
        std::thread::Builder::new()
            .name("rgost-layout".into())
            .spawn(move || run(engine, request_rx, event_tx, current, move || wake()))
            .expect("поток вёрстки запускается");
        Self {
            requests,
            checks,
            events,
            latest,
        }
    }

    /// Отправляет текст на проверку правилами (без вёрстки).
    pub fn submit_check(&self, job: Job) {
        let _ = self.checks.send(job);
    }

    /// Отправляет текст на вёрстку.
    pub fn submit(&self, job: Job) {
        self.latest.store(job.revision, Ordering::SeqCst);
        let _ = self.requests.send(Request::Lay(job));
    }

    /// Просит нарисовать страницу `page` (с 1) свёрстанной ревизии.
    pub fn request_page(&self, revision: u64, page: usize) {
        let _ = self.requests.send(Request::Page { revision, page });
    }
}

fn run(
    engine: Engine,
    requests: Receiver<Request>,
    events: Sender<Event>,
    latest: Arc<AtomicU64>,
    wake: impl Fn(),
) {
    // Свёрстанный документ последней ревизии: страницы рисуются из него по запросу.
    let mut current: Option<(u64, Arc<dyn Paged>)> = None;
    // Запросы страниц, пришедшие, пока шла вёрстка: их увидит новый документ.
    let mut pending_pages: Vec<(u64, usize)> = Vec::new();
    let stale = |rev: u64| rev < latest.load(Ordering::SeqCst);

    while let Ok(request) = requests.recv() {
        let job = match request {
            Request::Page { revision, page } => {
                draw(&current, revision, page, &events, &wake);
                continue;
            }
            Request::Lay(job) => {
                // Пока ждали, могли прийти правки новее — берём самую свежую.
                // Запросы страниц не теряем: их отрисуем из нового документа.
                let mut job = job;
                while let Ok(next) = requests.try_recv() {
                    match next {
                        Request::Lay(newer) => job = newer,
                        Request::Page { revision, page } => pending_pages.push((revision, page)),
                    }
                }
                job
            }
        };
        if stale(job.revision) {
            continue;
        }
        let started = Instant::now();
        match rgost::preview(&job.path, &job.text, engine) {
            Err(err) => {
                let _ = events.send(Event::Failed {
                    revision: job.revision,
                    message: err.to_string(),
                });
                wake();
            }
            Ok(preview) => {
                let pages = preview.paged.page_count();
                current = Some((job.revision, Arc::from(preview.paged)));
                let _ = events.send(Event::Laid {
                    revision: job.revision,
                    pages,
                    report: preview.report,
                    anchors: current
                        .as_ref()
                        .map(|(_, paged)| paged.anchors().to_vec())
                        .unwrap_or_default(),
                    sizes: current
                        .as_ref()
                        .map(|(_, paged)| (1..=pages).map(|p| paged.page_size(p)).collect())
                        .unwrap_or_default(),
                    elapsed_ms: started.elapsed().as_millis(),
                });
                wake();
                for (revision, page) in pending_pages.drain(..) {
                    if revision == job.revision && !stale(revision) {
                        draw(&current, revision, page, &events, &wake);
                    }
                }
            }
        }
    }
}

/// Поток проверки: правила `check` без вёрстки. Пока шла проверка, могли прийти
/// правки новее — проверяется только самая свежая.
fn run_checks(jobs: Receiver<Job>, events: Sender<Event>, wake: impl Fn()) {
    while let Ok(mut job) = jobs.recv() {
        while let Ok(newer) = jobs.try_recv() {
            job = newer;
        }
        let report = rgost::check_source(&job.path, &job.text);
        let _ = events.send(Event::Checked {
            revision: job.revision,
            report,
        });
        wake();
    }
}

/// Рисует страницу `page` ревизии `revision`, если она ещё актуальна.
fn draw(
    current: &Option<(u64, Arc<dyn Paged>)>,
    revision: u64,
    page: usize,
    events: &Sender<Event>,
    wake: &impl Fn(),
) {
    let Some((laid, paged)) = current else {
        return;
    };
    if *laid != revision {
        return; // страница устаревшей ревизии: окно попросит заново
    }
    if let Ok(pixels) = paged.page_rgba(page, PPI) {
        let _ = events.send(Event::Page {
            revision,
            page,
            pixels,
        });
        wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Проверка правилами отвечает сама, без вёрстки, и проверяет только
    /// самую свежую из скопившихся правок.
    #[test]
    fn checks_text_without_layout() {
        let worker = Worker::start(Engine::Typst, || {});
        let path = PathBuf::from("doc.md");
        let started = Instant::now();
        worker.submit_check(Job {
            revision: 7,
            path,
            text: "# Раздел.\n".into(),
        });
        match worker
            .events
            .recv_timeout(Duration::from_secs(10))
            .expect("ответ проверки")
        {
            Event::Checked { revision, report } => {
                assert_eq!(revision, 7);
                assert!(
                    report
                        .diagnostics
                        .iter()
                        .any(|d| d.code == "gost::heading-period"),
                    "{:?}",
                    report.diagnostics
                );
            }
            _ => panic!("первым приходит отчёт проверки, вёрстки не было"),
        }
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn lays_out_and_draws_requested_pages_and_skips_stale_revisions() {
        let worker = Worker::start(Engine::Native, || {});
        let path = PathBuf::from("doc.md");
        let doc = "+++\n[layout]\nframe = false\ntitle_page = false\n+++\n\n# Раздел\n\nТекст.\n";
        // Две правки подряд: первая устаревает, отвечать должна только вторая.
        worker.submit(Job {
            revision: 1,
            path: path.clone(),
            text: doc.into(),
        });
        worker.submit(Job {
            revision: 2,
            path,
            text: doc.replace("Текст.", "Другой текст."),
        });
        let mut laid = None;
        while laid.is_none() {
            match worker
                .events
                .recv_timeout(Duration::from_secs(30))
                .expect("ответ потока")
            {
                // Ответ на устаревшую ревизию окно пропускает — так же и тест.
                Event::Laid {
                    revision,
                    pages,
                    report,
                    ..
                } if revision == 2 => laid = Some((revision, pages, report.errors())),
                Event::Laid { .. } | Event::Checked { .. } => {}
                Event::Page { .. } => panic!("страницы рисуются только по запросу"),
                Event::Failed { message, .. } => panic!("{message}"),
            }
        }
        let (revision, pages, errors) = laid.expect("сначала приходит вёрстка");
        assert_eq!((revision, pages, errors), (2, 1, 0));

        // Страницу просим — и получаем её для текущей ревизии.
        worker.request_page(2, 1);
        let (revision, page, pixels) = loop {
            if let Event::Page {
                revision,
                page,
                pixels,
            } = worker
                .events
                .recv_timeout(Duration::from_secs(30))
                .expect("ответ потока")
            {
                break (revision, page, pixels);
            }
        };
        assert_eq!((revision, page), (2, 1));
        assert_eq!(
            pixels.rgba.len(),
            (pixels.width * pixels.height * 4) as usize
        );

        // Страница устаревшей ревизии не рисуется вовсе.
        worker.request_page(1, 1);
        assert!(
            worker
                .events
                .recv_timeout(Duration::from_millis(300))
                .is_err(),
            "устаревшая ревизия не отвечает страницей"
        );
    }
}
