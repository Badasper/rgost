# rgost

CLI на Rust: оформление текстовых документов по ГОСТ Р 2.105-2019 с выводом в PDF.
Требования, решения и этапы — в [docs/PRD.md](docs/PRD.md). Побочная цель проекта — изучение
Rust, поэтому код пишем идиоматично и без срезания углов (см. PRD, 3.2).

## Структура

| Крейт | Назначение |
|-------|------------|
| `rgost-core` | Единицы (`Mm`, `Pt`), профиль оформления, IR документа |
| `rgost-parse` | Markdown + Pandoc-расширения → AST (M1) |
| `rgost-lint` | Правила `check` (M3) |
| `rgost-fonts` | Вшитые шрифты PT Astra Serif (OFL) |
| `rgost-render` | Бэкенд Typst (движок по умолчанию) |
| `rgost-layout` | Свой учебный движок вёрстки, `--engine native` (docs/native-engine.md) |
| `rgost` | Фасад: операции, общие для CLI и MCP |
| `rgost-mcp` | MCP-сервер поверх фасада |
| `rgost-edit` | `rgost edit`: редактор в браузере, axum + WebSocket (docs/editor.md) |
| `rgost-desktop` | `rgost desktop`: окно на egui без браузера (docs/editor.md) |
| `rgost-docx` | `rgost export` и `rgost import`: .docx для Word и LibreOffice, WordprocessingML вручную |
| `rgost-cli` | Бинарник `rgost` |

Общий интерфейс движков — трейты `Renderer`/`Paged` в `crates/rgost-core/src/output.rs`.
Изменение в своём движке сверяем с Typst: `render_page` той же страницы с `engine: "native"` и без.

Вёрстка: шаблон `crates/rgost-render/typst/gost.typ` (вшит через `include_str!`), генератор
разметки — `crates/rgost-render/src/codegen.rs`, перевод формул LaTeX → Typst —
`crates/rgost-render/src/math.rs`. Шрифт PT Astra Serif (OFL) — `crates/rgost-fonts/fonts/`.
Снимок разметки эталона (`tests/reference`) — `crates/rgost-render/tests/snapshots/`.

Числовые параметры стандарта живут только в `crates/rgost-core/profiles/gost-r-2.105-2019.toml`
со ссылками на пункты ГОСТ. В коде их не дублируем.

## Правило фасада

Каждая команда CLI и каждый инструмент MCP — тонкая обёртка над одной функцией из крейта
`rgost`. Новую операцию добавляем сразу в три места: функция в `rgost`, подкоманда в
`rgost-cli`, инструмент в `rgost-mcp` + тест в `crates/rgost-mcp/tests/tools.rs`.

## Проверка работы через MCP

Сервер `rgost` подключён в `.mcp.json` и запускается через `cargo run`, то есть всегда из
текущего кода. После правок кода его надо переподключить (`/mcp` → rgost → Reconnect),
иначе инструменты отвечают старой сборкой.

Как проверять изменение:
1. `profile` — убедиться, что параметры профиля те, что ожидаются.
2. `dump_ir` на `tests/reference/document.md` (эталон для тестов: в нём все поддерживаемые конструкции; `examples/demo` — витринный документ с рисунками) — разбор,
   нумерация, ссылки. Эталон должен разбираться без диагностик.
3. `build` — PDF собирается, число страниц и предупреждения ожидаемые (эталон — 6 стр., демо — 12 стр., без
   предупреждений).
4. `render_page` (исходник `.md` + номер страницы; `ppi` 60–80 для общего вида, 150 для штампа) —
   посмотреть вёрстку глазами: рамка, основная надпись, отступы, подписи таблиц и рисунков.
   Если что-то не так — `typst_markup` покажет разметку, которую получил шаблон.
5. `check` — диагностики правил ГОСТ; эталон и демо должны давать «ошибок: 0, предупреждений: 0».
   `rules` — список правил с кодами и пунктами стандарта.

Без MCP то же самое: `rgost render-page <md> --page N -o p.png` и посмотреть PNG.

Ошибки rgost приходят как результат инструмента с `isError: true` и полной цепочкой причин;
это нормальный ответ, а не сбой сервера.

В режиме `rgost mcp` stdout занят протоколом: никаких `println!` в коде, который может
выполняться под MCP. Логи — только в stderr.

## Правила check

Правила — `crates/rgost-lint/src/rules.rs`. Новое правило: тип с `impl Rule` (код `gost::…`,
пункт стандарта, описание), строка в `all_rules()`, позитивный и негативный тест в том же
файле. Требование брать из текста ГОСТ Р 2.105-2019, а не по памяти; если стандарт допускает
вариант («при его наличии», «допускается») — это не ошибка.

Гигиена текста (невидимые и управляющие символы, переводы строк, латиница в русских словах) —
не ГОСТ: правила `text::*` в `crates/rgost-lint/src/text.rs`, пункт «FR-41», только
предупреждения. Классы символов — `rgost_core::chars`; сообщения диагностик проходят через
`chars::visible` в `Diagnostic::new`, так что текст документа в них можно вставлять как есть.
Устойчивость к мусору — `crates/rgost/tests/monkey.rs` (зерно фиксировано, номер случая в
сообщении): новый вид мусора — строка в `GARBAGE`.

## Редактор

`rgost edit <doc.md> [--port N] [--no-open] [--engine native]` — сервер на 127.0.0.1, страница
вшита в бинарник (`crates/rgost-edit/static/index.html`): после правки страницы нужно пересобрать
и перезапустить `rgost edit`. Проверять во встроенном браузере: правка → замечания и страницы,
щелчок по замечанию → строка, Cmd+S → файл, правка файла извне → обновление или плашка конфликта.
Сквозной тест с WebSocket-клиентом — `crates/rgost-edit/tests/editor.rs`.

Десктопная версия проверяется снимком окна: `RGOST_DESKTOP_SCREENSHOT=<scratchpad>/win.png
rgost desktop <doc.md>` — окно само сохранит PNG и закроется (снимок экрана через macOS без
разрешения на запись экрана окна не видит); `RGOST_DESKTOP_LINE=N` ставит курсор на строку N,
`RGOST_DESKTOP_CLICK=страница:пункты` щёлкает по странице — на снимке видны подсветка блока и
выделение исходника (FR-28) на одном уровне; `RGOST_DESKTOP_LINE=N-M` и `CLICK=4:200,4:350`
(второй щелчок — с Shift) выделяют несколько блоков. Логика окна — в `model.rs` и `worker.rs`
с тестами, подсветка синтаксиса и парные элементы — `syntax.rs` (`RGOST_DESKTOP_LINE=N:C` —
курсор в столбце C без выделения); положения блоков — тест `anchors_locate_blocks_on_pages` в `rgost-render`.

## Экспорт в Word

`rgost export doc.md -o doc.docx`. Проверка без Word: `textutil -convert txt -stdout doc.docx`
(текст) и `qlmanage -t -s 1200 -o <dir> doc.docx` (миниатюра первой страницы через Quick Look —
без колонтитулов). Рамку и основные надписи видно только в Word или LibreOffice. Тесты пакета —
`crates/rgost-docx/tests/export.rs` (корректность каждого XML, ключевые части, воспроизводимость).

## Импорт из Word

`rgost import doc.docx -o каталог` (MCP: `import_docx`). Модуль — `crates/rgost-docx/src/import/`:
`package.rs` читает WordprocessingML в модель (абзацы, таблицы, поля, стили, нумерация списков),
`markdown.rs` угадывает по ней структуру и ссылки, `omml.rs` переводит формулы Word в LaTeX.
Новая эвристика — образец в `markdown.rs` и случай в «чужом» документе
`crates/rgost-docx/tests/import.rs` (снимки рядом, читать глазами после `INSTA_UPDATE=always`).
Круговой тест FR-37 там же: экспорт эталона → импорт → тот же IR и пустой отчёт.
Проверка на живом документе: импорт → `check` (итог печатается сразу) → `render_page` пары страниц.
Реальные `.docx` в `examples/` не коммитим (в `.gitignore`): там бывают личные данные.

## Snapshot-тесты парсера

Фикстуры — `crates/rgost-parse/tests/fixtures/*.md`, снимки — рядом в `snapshots/`. После
осознанного изменения вывода: `INSTA_UPDATE=always cargo test -p rgost-parse`, затем **прочитать**
изменившиеся снимки (`git diff`) — снимок фиксирует поведение, а не доказывает его правильность.

## Команды

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo run -q -p rgost-cli -- profile
```

Тулчейн закреплён в `rust-toolchain.toml` (1.99.1, профиль minimal).
