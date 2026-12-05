//! Команды обслуживания и запуска `zapret` в обработчике IPC.

use super::{Shared, State};
use kvt_core::ipc::{Response, ServiceStatus, ZapretPlan};

/// Проверка до запуска чего-либо: имя стратегии и домены — без путей и спецсимволов.
pub(super) fn invalid_zapret(plan: &ZapretPlan) -> Option<String> {
    if !kvt_core::zapret::valid_id(&plan.strategy) {
        return Some(kvt_core::trf!(
            "неизвестная стратегия «{}»",
            "unknown strategy “{}”",
            plan.strategy
        ));
    }
    if plan.game_hosts.len() > kvt_core::zapret::MAX_GAME_HOSTS {
        return Some(kvt_core::trf!(
            "слишком много адресов игр: больше {}",
            "too many game addresses: more than {}",
            kvt_core::zapret::MAX_GAME_HOSTS
        ));
    }
    if let Some(h) = plan
        .game_hosts
        .iter()
        .find(|h| !kvt_core::zapret::valid_game_host(h))
    {
        return Some(kvt_core::trf!(
            "недопустимый адрес игры «{h}»",
            "invalid game address “{h}”"
        ));
    }
    plan.domains
        .iter()
        .chain(&plan.exclude_domains)
        .find(|d| !kvt_core::zapret::valid_domain(d))
        .map(|d| kvt_core::trf!("недопустимый домен «{d}»", "invalid domain “{d}”"))
}

/// «Обновить zapret», шаг 1 — без блокировки состояния: узнать последний релиз и
/// скачать архив (до нескольких минут), пока VPN и winws работают: GitHub бывает
/// доступен только через туннель. `Err` — ответ окну: обновлять нечего или ошибка.
pub async fn fetch_zapret_update(
    shared: &Shared,
    vpn_running: bool,
) -> Result<crate::zapret::Prepared, Response> {
    let http = match crate::net::NetClient::new(kvt_core::netlog::Purpose::Update) {
        Ok(h) if vpn_running => h.with_tunnel_fallback(),
        Ok(h) => h,
        Err(e) => {
            return Err(Response::Error {
                message: e.to_string(),
            })
        }
    };
    match crate::zapret::fetch_update(shared.paths(), &http).await {
        // Обновлять нечего — подключение не трогаем.
        Ok(Err(report)) => Err(Response::Maintenance(Box::new(report))),
        Ok(Ok(prepared)) => Ok(prepared),
        Err(e) => Err(Response::Error {
            message: e.to_string(),
        }),
    }
}

/// Шаг 2 обновления (`prepared`) или переустановка (`None`). Они трогают файлы,
/// которыми пользуется winws, поэтому сначала всё останавливается; переподключает
/// приложение.
pub async fn install_zapret(
    state: &mut State,
    prepared: Option<crate::zapret::Prepared>,
) -> Response {
    let paths = state.supervisor.paths().clone();
    state.supervisor.stop().await;
    // Файлы комплекта (cygwin1.dll, WinDivert64.sys) свободны, когда winws2 вышел и
    // драйвер выгрузился.
    crate::zapret::settle().await;
    state.status = ServiceStatus::Disconnected;
    state.session = None;
    // Обновление останавливает сеанс, как «Отключить», — журнал ему больше не нужен.
    kvt_core::netlog::clear();
    // Распаковка, копирование и tasklist идут секунды — не на потоке обработки:
    // блокировку состояния держим, но служба продолжает отвечать на остальное.
    let result = match prepared {
        Some(prepared) => {
            crate::zapret::blocking(move || crate::zapret::install_update(&paths, prepared)).await
        }
        None => {
            // Драйвер общий: пока им пользуется чужой winws, его не трогаем.
            let scan = paths.clone();
            let foreign = tokio::task::spawn_blocking(move || {
                crate::zapret::conflicts(&scan, None)
                    .iter()
                    .any(|(c, _)| !c.service)
            })
            .await
            // Не узнали — считаем, что чужой есть: драйвер не трогаем.
            .unwrap_or(true);
            crate::zapret::repair(&paths, !foreign).await
        }
    };
    match result {
        Ok(report) => Response::Maintenance(Box::new(report)),
        Err(e) => Response::Error {
            message: e.to_string(),
        },
    }
}

pub(super) async fn start_zapret(state: &mut State, plan: &ZapretPlan) -> Response {
    if let Some(message) = invalid_zapret(plan) {
        return Response::Error { message };
    }
    state.begin();
    state.status = ServiceStatus::Connecting;
    match state.supervisor.start_zapret(plan).await {
        Ok(strategy) => {
            state.status = ServiceStatus::Zapret { strategy };
            state.status_response()
        }
        Err(e) => {
            let message = e.to_string();
            state.status = ServiceStatus::Failed {
                reason: message.clone(),
                blocked: state.supervisor.kill_switch_active(),
            };
            state.session = None;
            Response::Error { message }
        }
    }
}
