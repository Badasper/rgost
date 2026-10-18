//! Сквозной тест редактора: настоящий сервер на свободном порту и
//! WebSocket-клиент, как у браузера.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rgost_edit::{EditOptions, Editor};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;

const DOC: &str = "+++\n[document]\ndesignation = \"А\"\ntitle = \"Т\"\n[layout]\nframe = false\ntitle_page = false\n+++\n\n# Раздел\n\nТекст.\n";

/// Следующее сообщение указанного типа (остальные пропускаются).
async fn next_of<S>(ws: &mut S, kind: &str) -> Value
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let wait = async {
        loop {
            let Some(Ok(Message::Text(text))) = ws.next().await else {
                continue;
            };
            let msg: Value = serde_json::from_str(&text).unwrap();
            if msg["type"] == kind {
                return msg;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), wait)
        .await
        .unwrap_or_else(|_| panic!("не дождались сообщения {kind}"))
}

/// GET по HTTP/1.1 без сторонних клиентов: (статус-строка, тело).
async fn get(addr: std::net::SocketAddr, path: &str) -> (String, Vec<u8>) {
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    (
        head.lines().next().unwrap().to_owned(),
        raw[split + 4..].to_vec(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn edit_check_render_save() {
    let dir = std::env::temp_dir().join(format!("rgost-edit-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("document.md");
    std::fs::write(&path, DOC).unwrap();

    let editor = Editor::start(EditOptions {
        path: path.clone(),
        port: 0,
        engine: rgost::Engine::Typst,
    })
    .await
    .unwrap();
    let addr = editor.addr();
    assert!(addr.ip().is_loopback(), "только локальный адрес");
    tokio::spawn(editor.run());

    let (status, body) = get(addr, "/").await;
    assert!(status.contains("200"), "{status}");
    assert!(String::from_utf8_lossy(&body).contains("rgost — редактор"));

    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();
    let loaded = next_of(&mut ws, "loaded").await;
    assert_eq!(loaded["text"], DOC);
    assert_eq!(loaded["dirty"], false);
    let first = next_of(&mut ws, "rendered").await;
    assert_eq!(first["pages"], 1);
    assert_eq!(first["report"]["errors"], 0);

    // Якоря блоков (FR-28): позиции — в единицах UTF-16, как в textarea.
    let utf16: Vec<u16> = DOC.encode_utf16().collect();
    let blocks: Vec<String> = first["anchors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            assert_eq!(a["page"], 1);
            assert!(a["top"].as_f64() < a["bottom"].as_f64(), "{a}");
            let at = |key: &str| a[key].as_u64().unwrap() as usize;
            String::from_utf16(&utf16[at("start")..at("end")]).unwrap()
        })
        .collect();
    assert!(blocks.contains(&"# Раздел".to_owned()), "{blocks:?}");
    assert!(blocks.contains(&"Текст.".to_owned()), "{blocks:?}");
    assert!(first["ppi"].as_f64().unwrap() > 0.0);

    // Правка с нарушением: точка в конце заголовка.
    let edited = DOC.replace("# Раздел", "# Раздел.");
    let msg = json!({ "type": "edit", "text": edited }).to_string();
    ws.send(Message::Text(msg.into())).await.unwrap();
    let rendered = next_of(&mut ws, "rendered").await;
    assert_eq!(rendered["report"]["errors"], 1);
    assert_eq!(
        rendered["report"]["diagnostics"][0]["code"],
        "gost::heading-period"
    );
    assert_eq!(rendered["report"]["diagnostics"][0]["line"], 10);

    // Страница текущей ревизии — PNG; устаревшая ревизия — 410.
    let revision = rendered["revision"].as_u64().unwrap();
    let (status, png) = get(addr, &format!("/page/{revision}/1.png")).await;
    assert!(status.contains("200"), "{status}");
    assert!(png.starts_with(b"\x89PNG"));
    let (status, _) = get(addr, &format!("/page/{}/1.png", revision - 1)).await;
    assert!(status.contains("410"), "{status}");

    // Сохранение пишет текст редактора в файл.
    ws.send(Message::Text(json!({ "type": "save" }).to_string().into()))
        .await
        .unwrap();
    next_of(&mut ws, "saved").await;
    assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);

    // Вставка картинки: файл в img/, в ответе — абзац Markdown.
    let png = b"\x89PNG\r\n\x1a\nfake";
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let head = format!(
        "POST /paste HTTP/1.1\r\nHost: localhost\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        png.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(png).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let reply = String::from_utf8_lossy(&raw);
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    let body: Value = serde_json::from_str(reply.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let rel = body["path"].as_str().unwrap();
    assert!(rel.starts_with("img/pasted-"));
    assert_eq!(std::fs::read(dir.join(rel)).unwrap(), png);
    assert_eq!(body["markdown"], format!("![Описание рисунка]({rel})"));

    let _ = std::fs::remove_dir_all(&dir);
}
