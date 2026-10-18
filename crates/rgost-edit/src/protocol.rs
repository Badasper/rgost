//! Сообщения WebSocket между браузером и сервером (JSON с полем `type`).

use serde::{Deserialize, Serialize};

use crate::anchors::BlockAnchor;

/// От браузера.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    /// Новый текст документа (после паузы ввода).
    Edit {
        /// Весь текст.
        text: String,
    },
    /// Записать текущий текст в файл.
    Save,
    /// Принять версию с диска после конфликта.
    Reload,
}

/// От сервера.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    /// Начальное состояние при подключении.
    Loaded {
        /// Путь файла.
        path: String,
        /// Текст.
        text: String,
        /// Есть ли несохранённые правки.
        dirty: bool,
    },
    /// Ревизия свёрстана: страницы берутся по `/page/{revision}/{n}.png`.
    Rendered {
        /// Номер ревизии.
        revision: u64,
        /// Число страниц.
        pages: usize,
        /// Отчёт `check` в формате `rgost check --format json`.
        report: serde_json::Value,
        /// Время сборки, мс.
        elapsed_ms: u128,
        /// Разрешение PNG страниц, пикселей на дюйм: по нему пиксели картинки
        /// переводятся в пункты якорей.
        ppi: f32,
        /// Где на страницах блоки исходника (FR-28); у движка без якорей пусто.
        anchors: Vec<BlockAnchor>,
    },
    /// Ревизию свёрстать не удалось.
    Failed {
        /// Номер ревизии.
        revision: u64,
        /// Сообщение.
        message: String,
    },
    /// Файл записан.
    Saved,
    /// Файл изменился на диске, правок в редакторе не было — текст заменён.
    External {
        /// Новый текст.
        text: String,
    },
    /// Файл изменился на диске, а в редакторе есть несохранённые правки.
    Conflict,
    /// Ошибка операции (например, записи).
    Error {
        /// Сообщение.
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shapes() {
        let edit: ClientMsg = serde_json::from_str(r##"{"type":"edit","text":"# А"}"##).unwrap();
        assert_eq!(
            edit,
            ClientMsg::Edit {
                text: "# А".into()
            }
        );
        let saved = serde_json::to_string(&ServerMsg::Saved).unwrap();
        assert_eq!(saved, r#"{"type":"saved"}"#);
    }
}
