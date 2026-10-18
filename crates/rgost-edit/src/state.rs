//! Состояние редактора: текст, ревизии, последняя вёрстка, кэш PNG.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rgost::{Engine, Paged};
use tokio::sync::broadcast;

use crate::anchors::block_anchors;
use crate::protocol::ServerMsg;

/// Разрешение PNG страниц в редакторе, пикселей на дюйм.
pub const PPI: f32 = 110.0;

/// Общее состояние, разделяемое задачами сервера.
pub struct Shared {
    /// Файл документа.
    pub path: PathBuf,
    /// Движок вёрстки.
    pub engine: Engine,
    /// Изменяемая часть.
    pub inner: Mutex<Inner>,
    /// Рассылка сообщений всем открытым вкладкам.
    pub tx: broadcast::Sender<ServerMsg>,
}

/// Изменяемая часть состояния.
pub struct Inner {
    /// Текст в редакторе.
    pub text: String,
    /// Текст, совпадающий с файлом на диске.
    pub saved: String,
    /// Последняя выданная ревизия.
    pub revision: u64,
    /// Последняя успешно свёрстанная ревизия.
    pub current: Option<(u64, Arc<dyn Paged>)>,
    /// PNG страниц текущей ревизии: номер страницы → байты.
    pub pngs: HashMap<usize, Arc<Vec<u8>>>,
    /// Последнее сообщение о вёрстке — для вкладок, открытых позже.
    pub last: Option<ServerMsg>,
}

impl Shared {
    /// Состояние для файла с текстом `text`.
    pub fn new(path: PathBuf, engine: Engine, text: String) -> Arc<Self> {
        let (tx, _) = broadcast::channel(64);
        Arc::new(Self {
            path,
            engine,
            inner: Mutex::new(Inner {
                saved: text.clone(),
                text,
                revision: 0,
                current: None,
                pngs: HashMap::new(),
                last: None,
            }),
            tx,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        // Паника в другой задаче не должна навсегда закрыть редактор.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Снимок для нового подключения.
    pub fn loaded(&self) -> ServerMsg {
        let inner = self.lock();
        ServerMsg::Loaded {
            path: self.path.display().to_string(),
            text: inner.text.clone(),
            dirty: inner.text != inner.saved,
        }
    }

    /// Последнее сообщение о вёрстке (для нового подключения).
    pub fn last_rendered(&self) -> Option<ServerMsg> {
        self.lock().last.clone()
    }

    /// Принимает новый текст и запускает его вёрстку.
    pub fn edit(self: &Arc<Self>, text: String) {
        let revision = {
            let mut inner = self.lock();
            inner.text = text.clone();
            inner.revision += 1;
            inner.revision
        };
        self.render(revision, text);
    }

    /// Верстает ревизию в пуле блокирующих задач; устаревший результат отбрасывает.
    pub fn render(self: &Arc<Self>, revision: u64, text: String) {
        let shared = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let started = Instant::now();
            let result = rgost::preview(&shared.path, &text, shared.engine);
            let elapsed_ms = started.elapsed().as_millis();
            let mut inner = shared.lock();
            if revision < inner.revision {
                return; // пока собирали, пришла правка новее
            }
            let msg = match result {
                Ok(preview) => {
                    let pages = preview.paged.page_count();
                    let anchors = block_anchors(&text, preview.paged.anchors());
                    inner.current = Some((revision, Arc::from(preview.paged)));
                    inner.pngs.clear();
                    ServerMsg::Rendered {
                        revision,
                        pages,
                        report: preview.report.json_value(),
                        elapsed_ms,
                        ppi: PPI,
                        anchors,
                    }
                }
                Err(err) => ServerMsg::Failed {
                    revision,
                    message: error_chain(&err),
                },
            };
            inner.last = Some(msg.clone());
            drop(inner);
            let _ = shared.tx.send(msg);
        });
    }

    /// PNG страницы `page` (с 1) ревизии `revision`, если она ещё текущая.
    pub fn page_png(&self, revision: u64, page: usize) -> Result<Arc<Vec<u8>>, String> {
        let paged = {
            let inner = self.lock();
            match &inner.current {
                Some((rev, paged)) if *rev == revision => {
                    if let Some(png) = inner.pngs.get(&page) {
                        return Ok(Arc::clone(png));
                    }
                    Arc::clone(paged)
                }
                _ => return Err(format!("ревизия {revision} устарела")),
            }
        };
        // Рисуем без блокировки: другие страницы и правки не ждут.
        let png = Arc::new(paged.page_png(page, PPI).map_err(|e| e.to_string())?);
        let mut inner = self.lock();
        if matches!(&inner.current, Some((rev, _)) if *rev == revision) {
            inner.pngs.insert(page, Arc::clone(&png));
        }
        Ok(png)
    }

    /// Записывает текст на диск.
    pub fn save(&self) -> ServerMsg {
        let text = self.lock().text.clone();
        match std::fs::write(&self.path, &text) {
            Ok(()) => {
                self.lock().saved = text;
                ServerMsg::Saved
            }
            Err(err) => ServerMsg::Error {
                message: format!("не удалось записать {}: {err}", self.path.display()),
            },
        }
    }

    /// Реакция на изменение файла на диске (FR-29).
    pub fn disk_changed(self: &Arc<Self>) {
        let Ok(disk) = std::fs::read_to_string(&self.path) else {
            return;
        };
        let msg = {
            let mut inner = self.lock();
            if disk == inner.text {
                // Наша же запись или правка, совпавшая с редактором.
                inner.saved = disk;
                return;
            }
            if inner.text != inner.saved {
                ServerMsg::Conflict
            } else {
                inner.saved = disk.clone();
                ServerMsg::External { text: disk.clone() }
            }
        };
        let external = matches!(msg, ServerMsg::External { .. });
        let _ = self.tx.send(msg);
        if external {
            self.edit(disk);
        }
    }

    /// Принять версию с диска, отбросив правки редактора.
    pub fn reload(self: &Arc<Self>) {
        let Ok(disk) = std::fs::read_to_string(&self.path) else {
            return;
        };
        self.lock().saved = disk.clone();
        let _ = self.tx.send(ServerMsg::External { text: disk.clone() });
        self.edit(disk);
    }
}

/// Сообщение ошибки вместе с причинами.
fn error_chain(err: &dyn std::error::Error) -> String {
    let mut msg = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        msg.push_str(": ");
        msg.push_str(&cause.to_string());
        source = cause.source();
    }
    msg
}
