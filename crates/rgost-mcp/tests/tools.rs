//! Сквозная проверка MCP-сервера: настоящий клиент rmcp ходит к серверу по
//! in-memory каналу — так же, как агент по stdio.

use rgost_mcp::RgostServer;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Map, Value, json};

async fn connect() -> RunningService<RoleClient, ()> {
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let server = RgostServer::new().serve(server_io).await?;
        server.waiting().await?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
    });
    ().serve(client_io).await.expect("клиент подключился")
}

async fn call(
    client: &RunningService<RoleClient, ()>,
    tool: &'static str,
    args: Value,
) -> CallToolResult {
    let args: Map<String, Value> = serde_json::from_value(args).unwrap();
    client
        .call_tool(CallToolRequestParams::new(tool).with_arguments(args))
        .await
        .expect("вызов инструмента дошёл до сервера")
}

fn text(result: &CallToolResult) -> &str {
    &result.content[0].as_text().expect("текстовый ответ").text
}

#[tokio::test]
async fn lists_all_tools() {
    let client = connect().await;
    let mut names: Vec<_> = client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name.into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "build",
            "check",
            "dump_ir",
            "export_docx",
            "import_docx",
            "init",
            "profile",
            "render_page",
            "rules",
            "typst_markup"
        ]
    );
}

#[tokio::test]
async fn profile_returns_builtin_gost() {
    let client = connect().await;
    let result = call(&client, "profile", json!({})).await;
    assert_ne!(result.is_error, Some(true));
    let profile: Value = serde_json::from_str(text(&result)).unwrap();
    assert_eq!(profile["frame"]["left"], json!(20.0));
    assert_eq!(profile["numbering"]["objects"], json!("continuous"));
}

#[tokio::test]
async fn missing_profile_is_tool_error_with_cause() {
    let client = connect().await;
    let result = call(&client, "profile", json!({ "path": "нет-такого.toml" })).await;
    assert_eq!(result.is_error, Some(true));
    assert!(text(&result).starts_with("не удалось прочитать нет-такого.toml: "));
}

#[tokio::test]
async fn check_reports_in_text_and_json() {
    let client = connect().await;
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../rgost-parse/tests/fixtures/headings.md"
    );
    let result = call(&client, "check", json!({ "input": fixture })).await;
    assert_ne!(
        result.is_error,
        Some(true),
        "нарушения — не ошибка инструмента"
    );
    assert!(
        text(&result).contains("ошибка[gost::heading-level]"),
        "{}",
        text(&result)
    );

    let result = call(
        &client,
        "check",
        json!({ "input": fixture, "format": "json" }),
    )
    .await;
    let report: Value = serde_json::from_str(text(&result)).unwrap();
    assert!(report["errors"].as_u64().unwrap() >= 1);

    let demo = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/reference/document.md"
    );
    let result = call(&client, "check", json!({ "input": demo })).await;
    assert_eq!(
        text(&result),
        "ошибок: 0, предупреждений: 0\n",
        "демо-документ без замечаний"
    );
}

#[tokio::test]
async fn rules_lists_codes_and_clauses() {
    let client = connect().await;
    let result = call(&client, "rules", json!({})).await;
    let rules: Value = serde_json::from_str(text(&result)).unwrap();
    let codes: Vec<_> = rules
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["code"].as_str().unwrap())
        .collect();
    assert!(codes.contains(&"gost::table-ref"));
    assert!(
        rules
            .as_array()
            .unwrap()
            .iter()
            .all(|r| !r["clause"].as_str().unwrap().is_empty())
    );
}

#[tokio::test]
async fn dump_ir_numbers_demo_document() {
    let client = connect().await;
    let demo = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/reference/document.md"
    );
    let result = call(&client, "dump_ir", json!({ "input": demo })).await;
    assert_ne!(result.is_error, Some(true), "{}", text(&result));
    let ir = text(&result);
    assert!(ir.contains("раздел 2.2 «Расчёт стоимости»"));
    assert!(ir.contains("приложение А (обязательное) «Схемы подключения» #app:schemes"));
    assert!(ir.contains("{@eq:cost→(1)}"));
    assert!(
        !ir.contains("диагностики:"),
        "демо-документ без замечаний:\n{ir}"
    );
}

#[tokio::test]
async fn build_and_render_page_demo() {
    let client = connect().await;
    let demo = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/reference/document.md"
    );
    let out = std::env::temp_dir().join(format!("rgost-mcp-test-{}.pdf", std::process::id()));

    let built = call(
        &client,
        "build",
        json!({ "input": demo, "output": out.to_str().unwrap() }),
    )
    .await;
    assert_ne!(built.is_error, Some(true), "{}", text(&built));
    assert!(text(&built).contains("страниц: 6"), "{}", text(&built));
    assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF-"));
    let _ = std::fs::remove_file(&out);

    let page = call(
        &client,
        "render_page",
        json!({ "input": demo, "page": 2, "ppi": 40 }),
    )
    .await;
    assert_ne!(page.is_error, Some(true), "{}", text(&page));
    assert_eq!(text(&page), "страница 2 из 6");
    assert!(
        page.content[1].as_image().is_some(),
        "второй блок — изображение"
    );

    let missing = call(&client, "render_page", json!({ "input": demo, "page": 99 })).await;
    assert_eq!(missing.is_error, Some(true));
    assert_eq!(text(&missing), "в документе 6 стр., страницы 99 нет");
}

/// export_docx → import_docx: исходник возвращается и проходит check.
#[tokio::test]
async fn export_then_import_docx() {
    let client = connect().await;
    let demo = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/reference/document.md"
    );
    let base = std::env::temp_dir().join(format!("rgost-mcp-docx-{}", std::process::id()));
    let docx = base.with_extension("docx");
    let exported = call(
        &client,
        "export_docx",
        json!({ "input": demo, "output": docx.to_str().unwrap() }),
    )
    .await;
    assert_ne!(exported.is_error, Some(true), "{}", text(&exported));

    let args = json!({ "input": docx.to_str().unwrap(), "output_dir": base.to_str().unwrap() });
    let imported = call(&client, "import_docx", args.clone()).await;
    assert_ne!(imported.is_error, Some(true), "{}", text(&imported));
    assert!(
        text(&imported).contains("рисунков: 1"),
        "{}",
        text(&imported)
    );
    assert!(
        text(&imported).contains("check: ошибок 0"),
        "{}",
        text(&imported)
    );
    assert!(base.join("img/image1.png").exists());

    let again = call(&client, "import_docx", args).await;
    assert_eq!(again.is_error, Some(true), "без force не перезаписывает");
    let _ = std::fs::remove_dir_all(&base);
    let _ = std::fs::remove_file(&docx);
}

#[tokio::test]
async fn init_creates_skeleton_once() {
    let client = connect().await;
    let dir = std::env::temp_dir().join(format!("rgost-mcp-init-{}", std::process::id()));
    let args = json!({ "dir": dir.to_str().unwrap(), "kind": "РЭ" });

    let created = call(&client, "init", args.clone()).await;
    assert_ne!(created.is_error, Some(true), "{}", text(&created));
    let doc = std::fs::read_to_string(dir.join("document.md")).unwrap();
    assert!(doc.contains("subtitle = \"Руководство по эксплуатации\""));

    let again = call(&client, "init", args).await;
    assert_eq!(again.is_error, Some(true));
    assert!(text(&again).contains("уже существует"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn build_pdf_a_and_rejects_unknown_level() {
    let client = connect().await;
    let demo = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/reference/document.md"
    );
    let out = std::env::temp_dir().join(format!("rgost-mcp-pdfa-{}.pdf", std::process::id()));

    let built = call(
        &client,
        "build",
        json!({ "input": demo, "output": out.to_str().unwrap(), "pdf_a": "2b" }),
    )
    .await;
    assert_ne!(built.is_error, Some(true), "{}", text(&built));
    let bytes = std::fs::read(&out).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("pdfaid:part"));
    let _ = std::fs::remove_file(&out);

    let request = CallToolRequestParams::new("build")
        .with_arguments(serde_json::from_value(json!({ "input": demo, "pdf_a": "9z" })).unwrap());
    assert!(
        client.call_tool(request).await.is_err(),
        "неверный уровень — ошибка параметров"
    );
}

#[tokio::test]
async fn native_engine_renders_page() {
    let client = connect().await;
    let demo = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/reference/document.md"
    );
    let page = call(
        &client,
        "render_page",
        json!({ "input": demo, "page": 3, "ppi": 40, "engine": "native" }),
    )
    .await;
    assert_ne!(page.is_error, Some(true), "{}", text(&page));
    assert_eq!(text(&page), "страница 3 из 6");
    assert!(page.content[1].as_image().is_some());
}
