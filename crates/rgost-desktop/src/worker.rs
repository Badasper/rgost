//! Фоновая вёрстка: интерфейс не ждёт сборку.
//!
//! Поток получает запросы через канал, верстает, рисует страницы и отправляет
//! результаты обратно. Номер последней ревизии общий (`AtomicU64`): устаревшую
//! ревизию поток бросает между страницами.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use rgost::{Anchor, CheckReport, Engine, Pixels};

/// Разрешение страниц в окне, пикселей на дюйм.
pub const PPI: f32 = 110.0;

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
    jobs: Sender<Job>,
    /// Ответы.
    pub events: Receiver<Event>,
    latest: Arc<AtomicU64>,
}

impl Worker {
    /// Запускает поток; `wake` будит интерфейс, когда готов ответ.
    pub fn start(engine: Engine, wake: impl Fn() + Send + 'static) -> Self {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (event_tx, events) = mpsc::channel::<Event>();
        let latest = Arc::new(AtomicU64::new(0));
        let current = Arc::clone(&latest);
        std::thread::Builder::new()
            .name("rgost-layout".into())
            .spawn(move || run(engine, job_rx, event_tx, current, wake))
            .expect("поток вёрстки запускается");
        Self {
            jobs,
            events,
            latest,
        }
    }

    /// Отправляет текст на вёрстку.
    pub fn submit(&self, job: Job) {
        self.latest.store(job.revision, Ordering::SeqCst);
        let _ = self.jobs.send(job);
    }
}

fn run(
    engine: Engine,
    jobs: Receiver<Job>,
    events: Sender<Event>,
    latest: Arc<AtomicU64>,
    wake: impl Fn(),
) {
    while let Ok(mut job) = jobs.recv() {
        // Пока ждали, могли прийти правки новее — берём самую свежую.
        while let Ok(newer) = jobs.try_recv() {
            job = newer;
        }
        let stale = |rev: u64| rev < latest.load(Ordering::SeqCst);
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
                let _ = events.send(Event::Laid {
                    revision: job.revision,
                    pages,
                    report: preview.report,
                    anchors: preview.paged.anchors().to_vec(),
                    elapsed_ms: started.elapsed().as_millis(),
                });
                wake();
                for page in 1..=pages {
                    if stale(job.revision) {
                        break;
                    }
                    if let Ok(pixels) = preview.paged.page_rgba(page, PPI) {
                        let _ = events.send(Event::Page {
                            revision: job.revision,
                            page,
                            pixels,
                        });
                        wake();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn lays_out_and_draws_pages_and_skips_stale_revisions() {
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
        let mut page = None;
        while page.is_none() {
            match worker
                .events
                .recv_timeout(Duration::from_secs(30))
                .expect("ответ потока")
            {
                Event::Laid {
                    revision,
                    pages,
                    report,
                    ..
                } => laid = Some((revision, pages, report.errors())),
                Event::Page {
                    revision,
                    page: n,
                    pixels,
                } => page = Some((revision, n, pixels)),
                Event::Failed { message, .. } => panic!("{message}"),
            }
        }
        let (revision, pages, errors) = laid.expect("сначала приходит вёрстка");
        assert_eq!((revision, pages, errors), (2, 1, 0));
        let (revision, n, pixels) = page.unwrap();
        assert_eq!((revision, n), (2, 1));
        assert_eq!(
            pixels.rgba.len(),
            (pixels.width * pixels.height * 4) as usize
        );
    }
}
