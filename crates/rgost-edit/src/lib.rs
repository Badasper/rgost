//! `rgost edit`: редактор с живым предпросмотром в браузере (PRD, 6.6; docs/editor.md).

mod anchors;
mod protocol;
mod state;
mod watch;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::Bytes;
use axum::extract::DefaultBodyLimit;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};

pub use anchors::BlockAnchor;
pub use protocol::{ClientMsg, ServerMsg};
use state::Shared;

/// Страница редактора, вшитая в бинарник.
const INDEX: &str = include_str!("../static/index.html");

/// Ошибка запуска редактора.
#[derive(Debug, thiserror::Error)]
pub enum EditError {
    /// Не удалось прочитать документ.
    #[error("не удалось прочитать {path}: {source}")]
    Read {
        /// Путь.
        path: PathBuf,
        /// Причина.
        source: std::io::Error,
    },
    /// Не удалось занять порт.
    #[error("не удалось открыть порт: {0}")]
    Bind(std::io::Error),
    /// Не удалось следить за файлом.
    #[error("не удалось следить за файлом: {0}")]
    Watch(String),
    /// Сервер остановился с ошибкой.
    #[error("сервер редактора: {0}")]
    Serve(std::io::Error),
}

/// Параметры запуска.
#[derive(Debug, Clone)]
pub struct EditOptions {
    /// Документ.
    pub path: PathBuf,
    /// Порт на 127.0.0.1; 0 — любой свободный.
    pub port: u16,
    /// Движок вёрстки.
    pub engine: rgost::Engine,
}

/// Запущенный редактор: адрес известен до начала обслуживания.
pub struct Editor {
    listener: tokio::net::TcpListener,
    app: Router,
    _watch: watch::Watch,
}

impl Editor {
    /// Читает документ, занимает порт, начинает первую вёрстку и наблюдение.
    pub async fn start(opts: EditOptions) -> Result<Self, EditError> {
        let text = std::fs::read_to_string(&opts.path).map_err(|source| EditError::Read {
            path: opts.path.clone(),
            source,
        })?;
        let shared = Shared::new(opts.path, opts.engine, text.clone());
        shared.edit(text);
        let watch = watch::start(Arc::clone(&shared)).map_err(EditError::Watch)?;
        let app = Router::new()
            .route("/", get(index))
            .route("/ws", get(ws))
            .route("/page/{revision}/{file}", get(page))
            .route("/paste", post(paste))
            // Снимки экрана бывают по нескольку мегабайт.
            .layer(DefaultBodyLimit::max(32 * 1024 * 1024))
            .with_state(shared);
        // Только локальный адрес: редактор открывает доступ к файлам на диске.
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", opts.port))
            .await
            .map_err(EditError::Bind)?;
        Ok(Self {
            listener,
            app,
            _watch: watch,
        })
    }

    /// Адрес сервера.
    pub fn addr(&self) -> SocketAddr {
        self.listener
            .local_addr()
            .expect("адрес занятого порта известен")
    }

    /// Обслуживает запросы, пока процесс не прервут.
    pub async fn run(self) -> Result<(), EditError> {
        axum::serve(self.listener, self.app)
            .await
            .map_err(EditError::Serve)
    }
}

async fn index() -> Html<&'static str> {
    Html(INDEX)
}

/// `/page/{revision}/{n}.png`
async fn page(
    State(shared): State<Arc<Shared>>,
    Path((revision, file)): Path<(u64, String)>,
) -> Response {
    let Some(page) = file
        .strip_suffix(".png")
        .and_then(|n| n.parse::<usize>().ok())
    else {
        return (
            StatusCode::NOT_FOUND,
            "ожидается /page/{ревизия}/{страница}.png",
        )
            .into_response();
    };
    let result = tokio::task::spawn_blocking(move || shared.page_png(revision, page)).await;
    match result {
        Ok(Ok(png)) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                // Ревизия в адресе: картинку можно кэшировать навсегда.
                (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            ],
            png.as_ref().clone(),
        )
            .into_response(),
        Ok(Err(msg)) => (StatusCode::GONE, msg).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

/// `POST /paste`: картинка из буфера обмена → файл в `img/` рядом с документом.
/// Ответ — JSON `{"markdown": "![…](img/…)", "path": "img/…"}`.
async fn paste(State(shared): State<Arc<Shared>>, headers: HeaderMap, body: Bytes) -> Response {
    let mime = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let Some(ext) = rgost::image_extension(mime) else {
        let msg = format!("формат {mime} не поддерживается: вставьте PNG, JPEG, GIF или SVG");
        return (StatusCode::UNSUPPORTED_MEDIA_TYPE, msg).into_response();
    };
    let doc = shared.path.clone();
    let saved =
        tokio::task::spawn_blocking(move || rgost::save_pasted_image(&doc, &body, ext)).await;
    match saved {
        Ok(Ok(img)) => axum::Json(serde_json::json!({
            "markdown": img.markdown,
            "path": img.relative,
        }))
        .into_response(),
        Ok(Err(err)) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

async fn ws(State(shared): State<Arc<Shared>>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| session(socket, shared))
}

/// Одна вкладка браузера: принимает правки и пересылает рассылку сервера.
async fn session(mut socket: WebSocket, shared: Arc<Shared>) {
    let mut rx = shared.tx.subscribe();
    let mut greeting = vec![shared.loaded()];
    greeting.extend(shared.last_rendered());
    for msg in greeting {
        if send(&mut socket, &msg).await.is_err() {
            return;
        }
    }
    loop {
        tokio::select! {
            incoming = socket.recv() => {
                let Some(Ok(Message::Text(text))) = incoming else {
                    match incoming {
                        Some(Ok(_)) => continue,
                        _ => return, // вкладку закрыли
                    }
                };
                match serde_json::from_str::<ClientMsg>(&text) {
                    Ok(ClientMsg::Edit { text }) => shared.edit(text),
                    Ok(ClientMsg::Save) => {
                        let reply = shared.save();
                        let _ = shared.tx.send(reply);
                    }
                    Ok(ClientMsg::Reload) => shared.reload(),
                    Err(err) => {
                        let msg = ServerMsg::Error { message: format!("непонятное сообщение: {err}") };
                        if send(&mut socket, &msg).await.is_err() {
                            return;
                        }
                    }
                }
            }
            outgoing = rx.recv() => {
                match outgoing {
                    Ok(msg) => {
                        if send(&mut socket, &msg).await.is_err() {
                            return;
                        }
                    }
                    // Вкладка отстала — пропущенное не важно, следующее сообщение придёт.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                }
            }
        }
    }
}

async fn send(socket: &mut WebSocket, msg: &ServerMsg) -> Result<(), axum::Error> {
    let json = serde_json::to_string(msg).expect("сообщения сериализуются");
    socket.send(Message::Text(json.into())).await
}

/// Открывает адрес в браузере по умолчанию.
pub fn open_browser(url: &str) -> std::io::Result<()> {
    let mut cmd = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    } else {
        std::process::Command::new("xdg-open")
    };
    cmd.arg(url).spawn().map(|_| ())
}
