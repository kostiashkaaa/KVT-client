//! Автопереключение: если через туннель перестали идти данные, KVT подключается к
//! следующему рабочему серверу подписки.
//!
//! Та же проверка обновляет честный статус (`tunnel`) — даже если автопереключение
//! выключено. Если данные не идут, а сеть просит войти (отель, кафе), сервер не
//! меняется: окно предлагает отключить VPN на время входа.
//!
//! Чтобы не создавать лишнего трафика, проверка — один маленький запрос раз в
//! минуту по уже открытому соединению. Сбой подтверждается ещё двумя попытками,
//! и только потом сервер считается нерабочим. Переключений не больше трёх за
//! полчаса: если не помогает, KVT сообщает об этом и больше не пытается.

use crate::catalog::Entry;
use crate::{connect_auto, display_name, health, query_status, save_choice, AppState};
use kvt_core::ipc::{Captive, Request, Response, ServiceStatus};
use kvt_core::probe::Verdict;
use kvt_core::tester::{Outcome, QuickResult};
use kvt_core::Server;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const INTERVAL: Duration = Duration::from_secs(60);
const RETRY_AFTER: Duration = Duration::from_secs(10);
const CONFIRMATIONS: usize = 2;
const MAX_INCIDENTS: usize = 3;
const INCIDENT_WINDOW: Duration = Duration::from_secs(30 * 60);
const CANDIDATES: usize = 3;

pub const EVENT: &str = "watchdog";
/// Выбор поменялся не из интерфейса (автопереключение, профиль сети).
pub const CHOICE_EVENT: &str = "choice-changed";

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    Switched {
        from: String,
        to: String,
    },
    NoNetwork,
    NoAlternative {
        server: String,
    },
    GaveUp,
    /// Сеть просит войти (страница входа), а kill switch или туннель не дают её открыть.
    CaptivePortal,
    /// Сервер, к которому были подключены, исчез из подписок — VPN отключён.
    ServerRemoved {
        server: String,
    },
    /// Провайдер убрал сервер, к которому были подключены, — KVT подключился к замене.
    ServerReplaced {
        from: String,
        to: String,
    },
}

/// Просит ли сеть войти. Проверяет служба: ей kill switch не мешает.
pub(crate) async fn captive() -> Captive {
    match crate::service_client::call(Request::CaptiveCheck).await {
        Ok(Response::Captive { state }) => state,
        _ => Captive::Offline,
    }
}

/// Порядок замены среди `keys` (уже в порядке предпочтения подписок): сначала
/// проверенные полной проверкой (рабочие, затем медленные, по задержке), затем
/// отвечающие на TCP-пинг. Известно неработающие — исключаются.
pub(crate) fn rank(
    outcomes: &HashMap<String, Outcome>,
    quick: &HashMap<String, QuickResult>,
    keys: &[String],
) -> Vec<String> {
    let mut proven: Vec<(u8, u64, usize)> = Vec::new();
    let mut pinged: Vec<(u64, usize)> = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        match outcomes.get(key) {
            Some(Outcome::Checked {
                verdict: Verdict::Works,
                latency_ms,
            }) => proven.push((0, latency_ms.unwrap_or(u64::MAX), i)),
            Some(Outcome::Checked {
                verdict: Verdict::Slow,
                latency_ms,
            }) => proven.push((1, latency_ms.unwrap_or(u64::MAX), i)),
            Some(Outcome::Checked { .. }) => {}
            Some(Outcome::Deferred { .. }) | None => {
                if let Some(QuickResult::Reachable { latency_ms }) = quick.get(key) {
                    pinged.push((*latency_ms, i));
                }
            }
        }
    }
    proven.sort();
    pinged.sort();
    proven
        .into_iter()
        .map(|(_, _, i)| keys[i].clone())
        .chain(pinged.into_iter().map(|(_, i)| keys[i].clone()))
        .collect()
}

/// Что делать с группой кандидатов: итог без TCP-пинга (только проверенные полной
/// проверкой) и какие серверы пинговать. Пингуем только тех, о ком нет полного итога
/// (`None` или отложенная проверка): для остальных `rank` на пинг не смотрит. Если
/// проверенных уже хватает до `CANDIDATES` с учётом набранных `have`, не пингуем
/// никого.
fn ping_plan(
    keys: &[String],
    outcomes: &HashMap<String, Outcome>,
    have: usize,
) -> (Vec<String>, Vec<usize>) {
    let ranked = rank(outcomes, &HashMap::new(), keys);
    if have + ranked.len() >= CANDIDATES {
        return (ranked, Vec::new());
    }
    let targets = keys
        .iter()
        .enumerate()
        .filter(|(_, key)| matches!(outcomes.get(*key), None | Some(Outcome::Deferred { .. })))
        .map(|(i, _)| i)
        .collect();
    (ranked, targets)
}

/// Раскладывает ответы TCP-пинга по ключам отфильтрованных целей, сохраняя их
/// соответствие `targets` и `keys`.
fn ping_results(
    keys: &[String],
    targets: &[usize],
    results: Vec<QuickResult>,
) -> HashMap<String, QuickResult> {
    targets
        .iter()
        .zip(results)
        .map(|(&i, result)| (keys[i].clone(), result))
        .collect()
}

/// Кандидаты на замену текущему серверу: сначала из той же подписки, потом из
/// остальных. TCP-пинг (без TLS) — только если полной проверки не хватило и только
/// для серверов без полного итога.
pub(crate) async fn alternatives(state: &AppState, current: Option<&Entry>) -> Vec<String> {
    let entries = state.servers.lock().map(|s| s.clone()).unwrap_or_default();
    let outcomes = state.outcomes.lock().map(|o| o.clone()).unwrap_or_default();
    // Повтор текущего сервера под другим названием — не замена; из нескольких
    // одинаковых кандидатов проверяется один.
    let now = kvt_core::netlog::now_ms() / 1000;
    let mut exits: HashSet<&str> = current.map(Entry::exit_key).into_iter().collect();
    let mut others = |same: bool| -> Vec<&Entry> {
        entries
            .iter()
            .filter(|e| e.can_probe(now))
            .filter(|e| current.is_none_or(|c| (c.sub == e.sub) == same))
            .filter(|e| exits.insert(e.exit_key()))
            .collect()
    };
    let tiers = if current.is_some() {
        vec![others(true), others(false)]
    } else {
        vec![others(true)]
    };

    let mut out = Vec::new();
    for tier in tiers {
        if tier.is_empty() {
            continue;
        }
        let keys: Vec<String> = tier.iter().map(|e| e.key.clone()).collect();
        let (initial, targets) = ping_plan(&keys, &outcomes, out.len());
        let mut ranked = initial;
        if !targets.is_empty() {
            let servers: Vec<Server> = targets.iter().map(|&i| tier[i].server.clone()).collect();
            // VPN подключён (иначе замена не нужна): пинг из приложения ушёл бы в TUN
            // и «ответил» бы за любой сервер. Пингует служба мимо туннеля; если она не
            // смогла — замена только среди проверенных полной проверкой.
            let first = state.doh_first();
            let doh = kvt_core::tester::Doh {
                first: &first,
                governor: &state.governor,
            };
            let results = match crate::ping_servers(&doh, &servers).await {
                Ok(results) => results,
                Err(e) => {
                    tracing::warn!(error = %e, "пинг кандидатов не удался");
                    Vec::new()
                }
            };
            let quick = ping_results(&keys, &targets, results);
            ranked = rank(&outcomes, &quick, &keys);
        }
        out.extend(ranked);
        if out.len() >= CANDIDATES {
            break;
        }
    }
    out.truncate(CANDIDATES);
    out
}

pub(crate) fn server_name(state: &AppState, key: &str) -> String {
    state
        .entry(key)
        .map(|e| display_name(&e.server))
        .unwrap_or_else(|| kvt_core::i18n::tr("сервер", "server").into())
}

/// Итог проверки туннеля в подключении `connection`.
enum TunnelCheck {
    /// Данные идут, задержка в миллисекундах.
    Works(u64),
    /// Сбой подтверждён несколькими попытками подряд.
    Failed,
    /// Подключение сменилось: ответ прежней проверки и её повторы уже не нужны.
    Stale,
}

/// Идут ли данные через туннель в подключении `connection`.
async fn tunnel_alive(state: &AppState, connection: u64) -> TunnelCheck {
    let current = || state.connection_id() == connection;
    if !current() {
        return TunnelCheck::Stale;
    }
    if let Ok(trace) = health::check(&state.health).await {
        return if current() {
            TunnelCheck::Works(trace.ms)
        } else {
            TunnelCheck::Stale
        };
    }
    for _ in 0..CONFIRMATIONS {
        if !current() {
            return TunnelCheck::Stale;
        }
        tokio::time::sleep(RETRY_AFTER).await;
        if !current() {
            return TunnelCheck::Stale;
        }
        if let Ok(trace) = health::check(&state.health).await {
            return if current() {
                TunnelCheck::Works(trace.ms)
            } else {
                TunnelCheck::Stale
            };
        }
    }
    if current() {
        TunnelCheck::Failed
    } else {
        TunnelCheck::Stale
    }
}

/// Подключается к серверу `key` и проверяет, что данные пошли. `epoch` — когда
/// начали замену: «Отключить» после него подключение не перебьёт (`connect_auto`).
pub(crate) async fn switch_to(
    app: &AppHandle,
    key: &str,
    epoch: u64,
) -> Result<(), crate::ConnectionError> {
    let state = app.state::<AppState>();
    crate::update_choice(app, |c| c.server = Some(key.to_owned()))?;
    let _ = app.emit(CHOICE_EVENT, ());
    connect_auto(app, epoch, false).await?;
    let connection = state.connection_id();
    let current = || state.same_connection(connection, Some(key));
    if !current() {
        return Err(crate::ConnectionError::Cancelled);
    }
    crate::tray::refresh(app).await;
    if !current() {
        return Err(crate::ConnectionError::Cancelled);
    }
    tokio::time::sleep(crate::tunnel::SETTLE).await;
    if !current() {
        return Err(crate::ConnectionError::Cancelled);
    }
    match tunnel_alive(&state, connection).await {
        TunnelCheck::Works(ms) if current() => {
            crate::tunnel::set(app, Some(true));
            crate::outcomes::worked(&state, key, ms);
            Ok(())
        }
        TunnelCheck::Failed if current() => {
            crate::tunnel::set(app, Some(false));
            Err(crate::ConnectionError::NoData)
        }
        TunnelCheck::Works(_) | TunnelCheck::Failed | TunnelCheck::Stale => {
            Err(crate::ConnectionError::Cancelled)
        }
    }
}

/// `epoch` — счётчик действий пользователя на момент, когда сбой начали проверять.
/// Если пользователь с тех пор отключился или сам выбрал сервер, ничего не делаем.
async fn handle_incident(app: &AppHandle, epoch: u64) {
    let state = app.state::<AppState>();
    let stale = || state.epoch() != epoch;
    if tokio::task::spawn_blocking(crate::netinfo::current)
        .await
        .ok()
        .flatten()
        .is_none()
    {
        let _ = app.emit(EVENT, Event::NoNetwork);
        return;
    }
    let current = state.selected();
    let from = current
        .as_ref()
        .map(|e| display_name(&e.server))
        .unwrap_or_default();
    let candidates = alternatives(&state, current.as_ref()).await;
    let tried = !candidates.is_empty();
    // Последний кандидат, через которого данные не пошли (он записан в выбор).
    let mut failed: Option<String> = None;
    for key in candidates {
        if stale() {
            tracing::info!(
                "пользователь сам подключился или отключился — автопереключение остановлено"
            );
            revert_failed(
                app,
                failed.as_deref(),
                current.as_ref().map(|e| e.key.as_str()),
            );
            return;
        }
        if switch_to(app, &key, epoch).await.is_ok() {
            if stale() {
                return;
            }
            let to = server_name(&state, &key);
            let _ = app.emit(EVENT, Event::Switched { from, to });
            return;
        }
        failed = Some(key);
    }
    // Замены не нашлось: возвращаем прежний сервер, иначе в окне остался бы выбран
    // последний неудачный кандидат, а уведомление говорило бы о другом.
    if stale() {
        revert_failed(
            app,
            failed.as_deref(),
            current.as_ref().map(|e| e.key.as_str()),
        );
        return;
    }
    if let (true, Some(original)) = (tried, current.as_ref()) {
        let _ = restore(app, &original.key, epoch).await;
    }
    let _ = app.emit(EVENT, Event::NoAlternative { server: from });
}

/// Пользователь вмешался, пока проверялся кандидат: подключаться не нужно, но
/// выбранным не должен остаться неудачный кандидат. Меняем выбор, только если
/// пользователь сам не выбрал другой сервер.
pub(crate) fn revert_failed(app: &AppHandle, failed: Option<&str>, original: Option<&str>) {
    let (Some(failed), Some(original)) = (failed, original) else {
        return;
    };
    let state = app.state::<AppState>();
    let saved = match state.choice.lock() {
        Ok(mut c) if c.server.as_deref() == Some(failed) => {
            c.server = Some(original.to_owned());
            save_choice(app, &c).is_ok()
        }
        _ => return,
    };
    if saved {
        let _ = app.emit(CHOICE_EVENT, ());
    }
}

/// Возвращает выбор на сервер `key` и подключается к нему без проверки туннеля.
async fn restore(app: &AppHandle, key: &str, epoch: u64) -> Result<(), crate::ConnectionError> {
    crate::update_choice(app, |c| c.server = Some(key.to_owned()))?;
    let _ = app.emit(CHOICE_EVENT, ());
    let result = connect_auto(app, epoch, true).await.map(|_| ());
    crate::tray::refresh(app).await;
    result
}

/// Автоматика собирается сменить сервер: `true` — лимит `MAX_INCIDENTS` за
/// `INCIDENT_WINDOW` не исчерпан, смена записана.
pub(crate) fn take_incident(state: &AppState) -> bool {
    let Ok(mut incidents) = state.incidents.lock() else {
        return false;
    };
    while incidents
        .front()
        .is_some_and(|t| t.elapsed() > INCIDENT_WINDOW)
    {
        incidents.pop_front();
    }
    if incidents.len() >= MAX_INCIDENTS {
        return false;
    }
    incidents.push_back(Instant::now());
    true
}

pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut gave_up = false;
        let mut portal_reported = false;
        // `connection_id` последнего сбоя, который уже обрабатывали. Сбой проверки
        // после подключения принимается без повторной проверки один раз на
        // подключение: иначе возврат на прежний сервер (тоже с проверкой) запускал бы
        // перебор заново без паузы.
        let mut handled_connection: Option<u64> = None;
        loop {
            let state = app.state::<AppState>();
            // Выход из сна будит проверку раньше срока.
            tokio::select! {
                () = tokio::time::sleep(INTERVAL) => {}
                () = state.watchdog_wake.notified() => {}
            }
            let enabled = state.choice.lock().map(|c| c.auto_switch).unwrap_or(false);
            let connection = state.connection_id();
            let key = state.selected().map(|entry| entry.key);
            let connected = matches!(
                query_status().await,
                Ok(Some(ServiceStatus::Connected { .. }))
            );
            if !connected {
                gave_up = false;
                portal_reported = false;
                continue;
            }
            // Пока спрашивали статус, подключение могло смениться.
            if !state.same_connection(connection, key.as_deref()) {
                continue;
            }
            let epoch = state.epoch();
            let failed_verify = state.verify_failed.lock().ok().and_then(|mut failed| {
                if *failed == Some(connection) {
                    failed.take()
                } else {
                    None
                }
            });
            // Не прошла проверка после возврата на прежний сервер — этот сбой уже
            // обработан, ждём обычной проверки через минуту.
            if failed_verify.is_some() && handled_connection == failed_verify {
                continue;
            }
            if failed_verify.is_none() {
                match tunnel_alive(&state, connection).await {
                    TunnelCheck::Works(ms) => {
                        if state.same_connection(connection, key.as_deref()) {
                            crate::tunnel::set(&app, Some(true));
                            if let Some(key) = key.as_deref() {
                                crate::outcomes::worked(&state, key, ms);
                            }
                            portal_reported = false;
                        }
                        continue;
                    }
                    TunnelCheck::Stale => continue,
                    TunnelCheck::Failed => {}
                }
            }
            // Пока подтверждали сбой (около 20 с), пользователь мог нажать «Отключить»
            // или выбрать другой сервер, а подключение — смениться: это уже не наш сбой.
            let stale =
                || state.epoch() != epoch || !state.same_connection(connection, key.as_deref());
            if stale() {
                continue;
            }
            crate::tunnel::set(&app, Some(false));
            // Сеть просит войти: другой сервер не поможет.
            if captive().await == Captive::Portal {
                if stale() {
                    continue;
                }
                if !portal_reported {
                    portal_reported = true;
                    tracing::info!("сеть просит войти — сервер не меняем");
                    let _ = app.emit(EVENT, Event::CaptivePortal);
                }
                continue;
            }
            if stale() {
                continue;
            }
            if !enabled {
                continue;
            }
            // Сервер уже меняет замена после обновления подписки — сбой посмотрим на
            // следующей проверке, уже с новым сервером.
            let Ok(_switching) = state.switching.try_lock() else {
                continue;
            };
            if !take_incident(&state) {
                if !gave_up {
                    gave_up = true;
                    let _ = app.emit(EVENT, Event::GaveUp);
                }
                continue;
            }
            handle_incident(&app, epoch).await;
            // Если возврат на прежний сервер запустил проверку, её сбой относится к
            // уже обработанному происшествию — не запускаем перебор заново. Если
            // пользователь успел вмешаться, его подключение не помечаем.
            if state.epoch() == epoch {
                handled_connection = Some(state.connection_id());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checked(verdict: Verdict, ms: u64) -> Outcome {
        Outcome::Checked {
            verdict,
            latency_ms: Some(ms),
        }
    }

    fn keys(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("k{i}")).collect()
    }

    #[test]
    fn proven_servers_first_then_pinged() {
        let outcomes: HashMap<String, Outcome> = [
            ("k0", checked(Verdict::Works, 300)),
            ("k1", checked(Verdict::DataFrozen, 100)),
            ("k3", checked(Verdict::Slow, 50)),
            ("k4", checked(Verdict::Works, 120)),
        ]
        .into_iter()
        .map(|(k, o)| (k.to_owned(), o))
        .collect();
        let quick: HashMap<String, QuickResult> = [
            ("k1", QuickResult::Reachable { latency_ms: 5 }),
            ("k2", QuickResult::Reachable { latency_ms: 80 }),
            ("k5", QuickResult::Reachable { latency_ms: 40 }),
        ]
        .into_iter()
        .map(|(k, q)| (k.to_owned(), q))
        .collect();
        // Замороженный k1 исключён, хоть и отвечает на пинг.
        assert_eq!(
            rank(&outcomes, &quick, &keys(6)),
            ["k4", "k0", "k3", "k5", "k2"]
        );
    }

    #[test]
    fn without_checks_uses_ping_only() {
        let quick: HashMap<String, QuickResult> = [
            ("k0", QuickResult::Unreachable),
            ("k1", QuickResult::Reachable { latency_ms: 90 }),
            ("k2", QuickResult::DnsFailed),
            ("k3", QuickResult::Reachable { latency_ms: 30 }),
        ]
        .into_iter()
        .map(|(k, q)| (k.to_owned(), q))
        .collect();
        assert_eq!(rank(&HashMap::new(), &quick, &keys(4)), ["k3", "k1"]);
        assert!(rank(&HashMap::new(), &HashMap::new(), &keys(4)).is_empty());
    }

    #[test]
    fn ping_only_unknown_or_deferred_candidates() {
        // Два проверенных рабочих, один отклонённый и один неизвестный: пингуем
        // только неизвестного, порядок ключей сохраняется.
        let candidates = keys(4);
        let outcomes: HashMap<String, Outcome> = [
            ("k0", checked(Verdict::Works, 300)),
            ("k1", checked(Verdict::Works, 100)),
            ("k2", checked(Verdict::DataFrozen, 50)),
        ]
        .into_iter()
        .map(|(k, o)| (k.to_owned(), o))
        .collect();
        let (ranked, targets) = ping_plan(&candidates, &outcomes, 0);
        assert_eq!(ranked, ["k1", "k0"]);
        assert_eq!(targets, [3]);
        // После пинга проверенные идут первыми, неизвестный — следом.
        let quick: HashMap<String, QuickResult> =
            [("k3", QuickResult::Reachable { latency_ms: 10 })]
                .into_iter()
                .map(|(k, q)| (k.to_owned(), q))
                .collect();
        assert_eq!(rank(&outcomes, &quick, &candidates), ["k1", "k0", "k3"]);

        // Отложенная проверка тоже пингуется; несколько целей — в порядке ключей.
        let outcomes: HashMap<String, Outcome> = [
            ("k0", checked(Verdict::Works, 300)),
            ("k1", checked(Verdict::Slow, 100)),
            (
                "k2",
                Outcome::Deferred {
                    retry_after_secs: 30,
                },
            ),
        ]
        .into_iter()
        .map(|(k, o)| (k.to_owned(), o))
        .collect();
        let candidates = keys(5);
        let (ranked, targets) = ping_plan(&candidates, &outcomes, 0);
        assert_eq!(ranked, ["k0", "k1"]);
        assert_eq!(targets, [2, 3, 4]);
        // Ответы пинга привязаны к отфильтрованным ключам, а не к позициям подряд.
        let results = vec![
            QuickResult::Reachable { latency_ms: 50 },
            QuickResult::Reachable { latency_ms: 20 },
            QuickResult::Unreachable,
        ];
        let quick = ping_results(&candidates, &targets, results);
        assert_eq!(
            quick.get("k2"),
            Some(&QuickResult::Reachable { latency_ms: 50 })
        );
        assert_eq!(
            quick.get("k3"),
            Some(&QuickResult::Reachable { latency_ms: 20 })
        );
        assert_eq!(quick.get("k4"), Some(&QuickResult::Unreachable));
        assert_eq!(
            rank(&outcomes, &quick, &candidates),
            ["k0", "k1", "k3", "k2"]
        );
    }

    #[test]
    fn no_ping_when_proven_candidates_are_enough() {
        let candidates = keys(4);
        let outcomes: HashMap<String, Outcome> = [
            ("k0", checked(Verdict::Works, 300)),
            ("k1", checked(Verdict::Works, 100)),
            ("k2", checked(Verdict::Slow, 400)),
            (
                "k3",
                Outcome::Deferred {
                    retry_after_secs: 30,
                },
            ),
        ]
        .into_iter()
        .map(|(k, o)| (k.to_owned(), o))
        .collect();
        let (ranked, targets) = ping_plan(&candidates, &outcomes, 0);
        assert_eq!(ranked, ["k1", "k0", "k2"]);
        assert!(targets.is_empty());

        // Двух из этой группы хватает вместе с уже набранным кандидатом.
        let (_, targets) = ping_plan(&candidates[..2], &outcomes, 1);
        assert!(targets.is_empty());
    }
}
