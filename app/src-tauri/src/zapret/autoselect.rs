//! Автоподбор стратегии: флот копий winws2 параллельно, каждая — проверкой
//! «провалов» базовой пробы через свой исходящий порт; лучшая запоминается
//! для текущей сети. Не поднялся флот — остаток по очереди, как раньше.

use super::*;

/// Копий в партии параллельного подбора.
const BATCH: usize = 6;
/// Порты флота. Вне динамического диапазона Windows (49152–65535), чтобы реже
/// пересекаться с чужими исходящими соединениями.
const PROBE_PORT_BASE: u16 = 40000;

// ── Автоподбор ──

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Progress {
    /// 0 — проверка без zapret, дальше — номер стратегии.
    index: usize,
    total: usize,
    title: String,
    score: Option<u32>,
    max: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tried {
    pub id: String,
    pub title: String,
    pub passed: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickResult {
    /// Что проверялось: сервисы или игры.
    pub kind: CheckKind,
    pub best: Option<String>,
    pub best_title: Option<String>,
    pub score: u32,
    pub max: u32,
    /// Сколько проверок проходит без zapret.
    pub baseline: u32,
    pub tested: usize,
    pub cancelled: bool,
    /// Все проверенные стратегии с результатом — для таблицы во вкладке Zapret.
    pub tried: Vec<Tried>,
}

/// Подбирает стратегию: сначала проверка без zapret, потом стратегии по порядку
/// Flowseal до первой, прошедшей все проверки. Итог запоминается для текущей сети.
#[tauri::command]
pub async fn zapret_autoselect(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PickResult, String> {
    Ok(autoselect(&app, &state).await?)
}

/// Можно ли начать подбор при этом состоянии службы. Подключённый VPN водил бы
/// проверки через туннель, а идущее подключение отменила бы первая же команда
/// «Отключить» (базовая проверка идёт без zapret) — VPN тогда не встал бы
/// вопреки пользователю.
fn pickable(status: Option<&ServiceStatus>) -> Result<(), ZapretError> {
    match status {
        None => Err(ZapretError::NoService),
        Some(ServiceStatus::Connected { .. }) => Err(ZapretError::VpnConnected),
        Some(ServiceStatus::Connecting) => Err(ZapretError::Connecting),
        Some(_) => Ok(()),
    }
}

pub(super) async fn autoselect(
    app: &AppHandle,
    state: &AppState,
) -> Result<PickResult, ZapretError> {
    let before = status().await?;
    pickable(before.as_ref())?;
    if state.zapret_picking.swap(true, Ordering::SeqCst) {
        return Err(ZapretError::AlreadyPicking);
    }
    state.zapret_cancel.store(false, Ordering::SeqCst);
    let result = pick(app, state, before).await;
    state.zapret_picking.store(false, Ordering::SeqCst);
    result
}

#[tauri::command]
pub fn zapret_autoselect_cancel(state: State<'_, AppState>) {
    state.zapret_cancel.store(true, Ordering::SeqCst);
}

pub(super) async fn pick(
    app: &AppHandle,
    state: &AppState,
    before: Option<ServiceStatus>,
) -> Result<PickResult, ZapretError> {
    // Подбор идёт минутами и сам переключает службу. Если за это время пользователь
    // подключился, отключился или сменил режим, подбор не трогает его выбор.
    let epoch = state.epoch();
    let acted = || state.epoch() != epoch;
    let strategies = strategies().await?;
    if strategies.is_empty() {
        return Err(ZapretError::NoStrategies);
    }
    let choice = state
        .choice
        .lock()
        .map_err(|_| ZapretError::State)?
        .zapret
        .clone();
    let network = network_key(state);
    let kind = choice.check_kind();
    let max = kind.max();
    let total = strategies.len();
    let progress = |index: usize, title: String, score: Option<u32>| {
        let _ = app.emit(
            PROGRESS_EVENT,
            Progress {
                index,
                total,
                title,
                score,
                max,
            },
        );
    };

    // Пользователь мог нажать «Подключить», пока собирались стратегии: «Отключить»
    // ниже отменил бы его запуск, и VPN не встал бы вопреки пользователю.
    if acted() {
        return Err(ZapretError::Interrupted);
    }
    // Без zapret: если всё и так открывается, подбирать нечего.
    let _ = call(Request::Disconnect).await;
    progress(0, tr("Без zapret", "Without zapret").into(), None);
    let baseline = measure(kind).await;
    progress(
        0,
        tr("Без zapret", "Without zapret").into(),
        Some(baseline.passed),
    );

    let mut best: Option<(Strategy, u32, u64)> = None;
    let mut tried: Vec<(usize, Tried)> = Vec::new();
    let mut cancelled = false;
    if baseline.passed < max {
        // Параллельный подбор проверяет только то, что без zapret не открылось:
        // остальное открыто и так, и флот копий не тратит на пустое минуты.
        let gaps = probe::Gaps::from_check(&baseline);
        let gap_max = gaps.max();
        let better = |best: &Option<(Strategy, u32, u64)>, passed: u32, latency: u64| {
            best.as_ref().is_none_or(|(_, p, l)| {
                (passed, std::cmp::Reverse(latency)) > (*p, std::cmp::Reverse(*l))
            })
        };
        let mut batch_start = 0usize;
        // Сколько стратегий ушло в параллельные партии: остаток — по очереди.
        let mut parallel_done = 0usize;
        'parallel: for batch in strategies.chunks(BATCH) {
            if state.zapret_cancel.load(Ordering::SeqCst) || acted() {
                cancelled = true;
                break;
            }
            // Копии летят параллельно: прогресс по каждой до результата.
            for (k, s) in batch.iter().enumerate() {
                progress(batch_start + k + 1, s.title.clone(), None);
            }
            // Порт занят чужой программой — стратегия осталась бы «не проверена»:
            // честнее пустить её по очереди.
            let mut plans = Vec::with_capacity(batch.len());
            for (k, s) in batch.iter().enumerate() {
                let port = PROBE_PORT_BASE + k as u16;
                if !probe::port_is_free(port).await {
                    break 'parallel;
                }
                let mut plan = choice.plan(network.as_deref());
                plan.strategy = s.id.clone();
                plan.probe_port = port;
                plans.push(plan);
            }
            if call(Request::ZapretProbeStart { plans }).await.is_err() {
                // Служба не подняла флот (нет прав, драйвер занят, другая версия):
                // оставшиеся стратегии — по очереди, как раньше.
                tracing::warn!("zapret: флот не поднялся — подбор по очереди");
                break 'parallel;
            }
            // Копии работают параллельно, пробы одной стратегии — подряд через её порт.
            let cancel = state.zapret_cancel.clone();
            let mut set = tokio::task::JoinSet::new();
            for (k, s) in batch.iter().enumerate() {
                let port = PROBE_PORT_BASE + k as u16;
                let gaps = gaps.clone();
                let cancel = cancel.clone();
                let title = s.title.clone();
                set.spawn(async move {
                    let (passed, latency) = probe::measure_gaps(kind, &gaps, port, &cancel).await;
                    (k, title, passed, latency)
                });
            }
            let mut batch_full = false;
            while let Some(Ok((k, title, passed, latency))) = set.join_next().await {
                progress(batch_start + k + 1, title.clone(), Some(passed));
                tried.push((
                    batch_start + k,
                    Tried {
                        id: batch[k].id.clone(),
                        title,
                        passed,
                    },
                ));
                if better(&best, passed, latency) {
                    best = Some((batch[k].clone(), passed, latency));
                }
                if passed == gap_max {
                    batch_full = true;
                }
            }
            let _ = call(Request::ZapretProbeStop).await;
            parallel_done = batch_start + batch.len();
            if batch_full {
                break;
            }
            if state.zapret_cancel.load(Ordering::SeqCst) || acted() {
                cancelled = true;
                break;
            }
            batch_start += batch.len();
        }
        // Последовательный остаток: флот не поднялся, порт занят, копия упала.
        if !cancelled {
            for (i, strategy) in strategies.iter().enumerate().skip(parallel_done) {
                if state.zapret_cancel.load(Ordering::SeqCst) || acted() {
                    cancelled = true;
                    break;
                }
                progress(i + 1, strategy.title.clone(), None);
                let mut plan = choice.plan(network.as_deref());
                plan.strategy = strategy.id.clone();
                if call(Request::StartZapret(Box::new(plan))).await.is_err() {
                    progress(i + 1, strategy.title.clone(), Some(0));
                    tried.push((
                        i,
                        Tried {
                            id: strategy.id.clone(),
                            title: strategy.title.clone(),
                            passed: 0,
                        },
                    ));
                    continue;
                }
                let check = measure(kind).await;
                let (passed, latency) = gaps.passed_in(&check);
                progress(i + 1, strategy.title.clone(), Some(passed));
                tried.push((
                    i,
                    Tried {
                        id: strategy.id.clone(),
                        title: strategy.title.clone(),
                        passed,
                    },
                ));
                if better(&best, passed, latency) {
                    best = Some((strategy.clone(), passed, latency));
                }
                if passed == gap_max {
                    break;
                }
            }
        }
    }
    // Стратегия, которая не открыла ни одного «провала», не нужна.
    let best = best.filter(|(_, passed, _)| *passed > 0);
    if acted() {
        // Служба уже работает так, как решил пользователь, — не останавливаем её.
        crate::tray::refresh(app).await;
        return Err(ZapretError::Interrupted);
    }

    if let Some((strategy, ..)) = &best {
        crate::update_choice(app, |c| {
            // Режим мог смениться за время подбора — итог идёт туда, для чего подбирали.
            if let Some(key) = &network {
                let picks = if kind == CheckKind::Games {
                    &mut c.zapret.games_by_network
                } else {
                    &mut c.zapret.by_network
                };
                picks.insert(key.clone(), strategy.id.clone());
            }
            c.zapret.strategy = Some(strategy.id.clone());
        })?;
        let _ = app.emit(watchdog::CHOICE_EVENT, ());
    }

    // Возвращаем как было. Победителя после запуска проверяем целиком: это и
    // честная запись для «Проверки», и подтверждение подбора — флот гонял только
    // «провалы», а заодно видно, не рвёт ли стратегия то, что и так работало.
    let restart = matches!(before, Some(ServiceStatus::Zapret { .. }));
    let _ = call(Request::Disconnect).await;
    let mut verified: Option<Check> = None;
    if let Some((strategy, ..)) = &best {
        let mut plan = choice.plan(network.as_deref());
        plan.strategy = strategy.id.clone();
        if call(Request::StartZapret(Box::new(plan))).await.is_ok() {
            verified = Some(measure(kind).await);
        }
    }
    let _ = call(Request::Disconnect).await;
    if restart {
        let plan = state
            .choice
            .lock()
            .map_err(|_| ZapretError::State)?
            .zapret
            .plan(network.as_deref());
        let _ = call(Request::StartZapret(Box::new(plan))).await;
    }
    crate::tray::refresh(app).await;
    if let Some((strategy, ..)) = &best {
        let check = verified.unwrap_or(Check {
            kind,
            targets: Vec::new(),
            downloads: Vec::new(),
            passed: 0,
            max,
            latency_ms: 0,
        });
        let record = CheckRecord {
            at: now_unix(),
            strategy: Some(strategy.id.clone()),
            check,
        };
        if let Ok(mut last) = state.zapret_last.lock() {
            *last = Some(record.clone());
        }
        let _ = app.emit(CHECK_EVENT, &record);
    }

    tried.sort_by_key(|(i, _)| *i);
    Ok(PickResult {
        kind,
        best_title: best.as_ref().map(|(s, ..)| s.title.clone()),
        score: best
            .as_ref()
            .map_or(baseline.passed, |(_, passed, _)| *passed),
        best: best.map(|(s, ..)| s.id),
        max,
        baseline: baseline.passed,
        tested: tried.len(),
        cancelled,
        tried: tried.into_iter().map(|(_, t)| t).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kvt_core::core_select::CoreKind;

    /// Подбор не проверяет сайты через подключённый VPN и не отменяет идущее
    /// подключение пользователя: оба состояния отвергаются до первой команды службе.
    #[test]
    fn busy_service_rejects_the_pick() {
        assert!(matches!(pickable(None), Err(ZapretError::NoService)));
        assert!(matches!(
            pickable(Some(&ServiceStatus::Connected {
                core: CoreKind::Xray,
                kill_switch: false
            })),
            Err(ZapretError::VpnConnected)
        ));
        assert!(matches!(
            pickable(Some(&ServiceStatus::Connecting)),
            Err(ZapretError::Connecting)
        ));
        assert_eq!(pickable(Some(&ServiceStatus::Disconnected)), Ok(()));
        assert!(pickable(Some(&ServiceStatus::Zapret {
            strategy: "general".into()
        }))
        .is_ok());
    }
}
