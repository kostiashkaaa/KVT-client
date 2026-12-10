//! Вкладка «Компоненты» в настройках: состояние всего, от чего зависит работа
//! KVT (ядра, Wintun, списки, прокси Telegram), и «Восстановить» — докачать
//! отсутствующие или изменённые ядра и Wintun до версий, закреплённых в этой
//! сборке. Восстановление делает служба (`kvt-service::components`); окно
//! показывает и спрашивает. Комплект zapret рассказывает о себе сам
//! (`zapret_info`) — вкладка зовёт обе команды.

use crate::service_client;
use crate::tgproxy;
use kvt_core::i18n::tr;
use kvt_core::ipc::{ComponentsRepairReport, ComponentsReport, Request, Response};
use serde::Serialize;
use tauri::AppHandle;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComponentsView {
    /// Ядра и Wintun против манифеста сборки, свежесть списков (от службы).
    cores: ComponentsReport,
    /// Прокси Telegram: версия, скачана ли обновлением, цела ли программа.
    tgproxy: TgProxyHealth,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TgProxyHealth {
    version: String,
    /// Скачана кнопкой «Обновить прокси», а не из поставки KVT.
    updated: bool,
    /// Файл цел: хэш сходится с закреплённым (поставка) или записанным при
    /// установке (скачанный).
    intact: bool,
}

/// Состояние компонентов. Служба не отвечает — ошибка целиком: вкладка честно
/// скажет «служба KVT не отвечает», как страница zapret.
#[tauri::command]
pub async fn components_status(app: AppHandle) -> Result<ComponentsView, String> {
    // Хэш прокси (5 МБ) — не в потоке команды; служба отвечает параллельно.
    let app_handle = app.clone();
    let health = tauri::async_runtime::spawn_blocking(move || tgproxy::health(&app_handle))
        .await
        .map_err(|e| e.to_string())?;
    let report = service_client::call(Request::ComponentsStatus)
        .await
        .map_err(|e| e.to_string())?;
    let cores = match report {
        Response::Components(report) => *report,
        Response::Error { message } => return Err(message),
        _ => {
            return Err(tr(
                "служба ответила не тем: окно и служба разных версий — переустановите KVT",
                "the service answered unexpectedly; the window and service are different versions — reinstall KVT",
            )
            .into())
        }
    };
    Ok(ComponentsView {
        cores,
        tgproxy: TgProxyHealth {
            version: health.0,
            updated: health.1,
            intact: health.2,
        },
    })
}

/// «Восстановить»: служба скачает и поставит отсутствующие или изменённые
/// ядра и Wintun до версий из манифеста сборки. Качает минуты.
#[tauri::command]
pub async fn components_repair() -> Result<ComponentsRepairReport, String> {
    let report = service_client::call(Request::ComponentsRepair)
        .await
        .map_err(|e| e.to_string())?;
    match report {
        Response::ComponentsRepaired(report) => Ok(*report),
        Response::Error { message } => Err(message),
        _ => Err(tr(
            "служба ответила не тем: окно и служба разных версий — переустановите KVT",
            "the service answered unexpectedly; the window and service are different versions — reinstall KVT",
        )
        .into()),
    }
}
