//! Наблюдение за файлом документа: события `notify` приходят в своём потоке,
//! сюда они попадают через канал и обрабатываются уже в tokio.

use std::sync::Arc;
use std::time::Duration;

use notify_debouncer_mini::notify::RecursiveMode;
use notify_debouncer_mini::{DebounceEventResult, Debouncer, new_debouncer};
use tokio::sync::mpsc;

use crate::state::Shared;

/// Держит наблюдатель живым, пока жив сервер.
pub struct Watch {
    _debouncer: Debouncer<notify_debouncer_mini::notify::RecommendedWatcher>,
}

/// Запускает наблюдение за каталогом файла.
pub fn start(shared: Arc<Shared>) -> Result<Watch, String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<()>();
    let target = shared
        .path
        .canonicalize()
        .unwrap_or_else(|_| shared.path.clone());
    let file_name = target.file_name().map(|n| n.to_owned());
    let mut debouncer = new_debouncer(
        Duration::from_millis(200),
        move |res: DebounceEventResult| {
            if let Ok(events) = res {
                if events
                    .iter()
                    .any(|e| e.path.file_name() == file_name.as_deref())
                {
                    let _ = tx.send(());
                }
            }
        },
    )
    .map_err(|e| e.to_string())?;
    let dir = target
        .parent()
        .map(|p| p.to_owned())
        .unwrap_or_else(|| ".".into());
    debouncer
        .watcher()
        .watch(&dir, RecursiveMode::NonRecursive)
        .map_err(|e| e.to_string())?;

    tokio::spawn(async move {
        while rx.recv().await.is_some() {
            shared.disk_changed();
        }
    });
    Ok(Watch {
        _debouncer: debouncer,
    })
}
