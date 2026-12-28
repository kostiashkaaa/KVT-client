//! Честный статус: «сервер принял подключение» и «сайты открываются» — разные
//! состояния. После подключения KVT проверяет, что через туннель идут данные
//! (`health::check`), и если нет — окно показывает предупреждение, а не «Подключено».
//! Дальше состояние обновляет автопереключение (раз в минуту).

use crate::{health, AppState};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

pub const EVENT: &str = "tunnel-state";
/// Служба отвечает «подключено», когда интернет уже идёт через TUN (или через 2 с
/// после запуска ядра, если этого не видно); секунда — ядру на DNS и соединение с
/// сервером. Не успело — следующая попытка через `BETWEEN`.
pub const SETTLE: Duration = Duration::from_secs(1);
const ATTEMPTS: usize = 3;
const BETWEEN: Duration = Duration::from_secs(3);

/// Запоминает состояние и сообщает окну (`None` — не проверяли или VPN выключен).
pub fn set(app: &AppHandle, ok: Option<bool>) {
    let state = app.state::<AppState>();
    let changed = state
        .tunnel
        .lock()
        .map(|mut t| std::mem::replace(&mut *t, ok) != ok)
        .unwrap_or(false);
    if changed {
        if ok == Some(false) {
            tracing::warn!("сервер принял подключение, но данные через туннель не идут");
        }
        let _ = app.emit(EVENT, ok);
    }
}

/// Проверка после подключения: несколько попыток, первая — через пару секунд.
/// `connection` и ключ сервера запоминаются на старте: если подключение сменилось,
/// запоздавшие ответы и повторы прежней проверки отбрасываются.
pub fn spawn_verify(app: AppHandle, connection: u64, key: Option<String>) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let current = || state.same_connection(connection, key.as_deref());
        tokio::time::sleep(SETTLE).await;
        if !current() {
            return;
        }
        let mut worked = None;
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                if !current() {
                    return;
                }
                tokio::time::sleep(BETWEEN).await;
                if !current() {
                    return;
                }
            }
            if let Ok(trace) = health::check(&state.health).await {
                worked = Some(trace.ms);
                break;
            }
        }
        // Пока шла проверка, могли отключиться или переподключиться.
        if !current() {
            return;
        }
        if !matches!(
            crate::query_status().await,
            Ok(Some(kvt_core::ipc::ServiceStatus::Connected { .. }))
        ) {
            return;
        }
        if !current() {
            return;
        }
        set(&app, Some(worked.is_some()));
        match worked {
            Some(ms) => {
                if let Some(key) = key.as_deref() {
                    crate::outcomes::worked(&state, key, ms);
                }
            }
            // Сбой уже подтверждён несколькими попытками: автопереключение берётся
            // за него сразу, а не на следующей минутной проверке.
            None => {
                if let Ok(mut failed) = state.verify_failed.lock() {
                    *failed = Some(connection);
                }
                state.watchdog_wake.notify_one();
            }
        }
    });
}

/// Состояние для окна, открытого заново.
#[tauri::command]
pub fn tunnel_state(state: State<'_, AppState>) -> Option<bool> {
    state.tunnel.lock().ok().and_then(|t| *t)
}
