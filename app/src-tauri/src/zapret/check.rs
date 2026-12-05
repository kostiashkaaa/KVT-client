//! Проверка zapret: цели (`targets`: Discord и YouTube или игровые платформы) по TLS 1.2
//! и 1.3 и загрузки больше 32 КБ, чтобы поймать заморозку после первых 16–20 КБ.

use super::*;

// ── Проверка ──

pub(super) fn client(tls12: bool) -> reqwest::Result<reqwest::Client> {
    let mut b = reqwest::Client::builder()
        .no_proxy()
        .timeout(TIMEOUT)
        .connect_timeout(Duration::from_secs(4))
        // Каждая проверка — новое соединение: иначе проверялась бы прошлая стратегия.
        .pool_max_idle_per_host(0);
    if tls12 {
        b = b.max_tls_version(reqwest::tls::Version::TLS_1_2);
    }
    b.build()
}

/// Ответ пришёл (любой код HTTP) — значит, рукопожатие и запрос прошли DPI.
///
/// Быстрый сбой повторяется один раз, как это делает браузер: YouTube WS Flowseal
/// (`wssize_first_retry`) намеренно сбрасывает первое соединение к новому адресу
/// googlevideo, чтобы следующее шло уже с маленьким окном TCP. Тайм-аут не повторяется:
/// то, что DPI глушит молча, со второго раза не откроется.
pub(super) async fn reachable(client: &reqwest::Client, url: &str) -> Option<u64> {
    let start = Instant::now();
    let mut result = client.get(url).send().await;
    let retried = should_retry(result.as_ref().err().map(reqwest::Error::is_timeout));
    if retried {
        result = client.get(url).send().await;
    }
    let detail = if retried && result.is_ok() {
        kvt_core::i18n::tr("со второй попытки", "on the second try")
    } else {
        ""
    };
    log_check(url, result.is_ok(), start, detail);
    result.ok().map(|_| start.elapsed().as_millis() as u64)
}

/// Повторять ли запрос: `None` — он удался, `Some(true)` — кончилось время.
fn should_retry(failed_by_timeout: Option<bool>) -> bool {
    failed_by_timeout == Some(false)
}

pub(super) fn log_check(url: &str, ok: bool, start: Instant, detail: &str) {
    use kvt_core::netlog::{self, Origin, Outcome, Purpose, Route};
    let outcome = if ok { Outcome::Ok } else { Outcome::Failed };
    netlog::record(
        netlog::Event::new(
            Origin::App,
            Purpose::Zapret,
            &netlog::host_of(url),
            Route::Direct,
            outcome,
        )
        .ms(start.elapsed())
        .detail(detail),
    );
}

/// Загрузка проходит дальше окна заморозки (16–20 КБ).
pub(super) async fn download_check(client: &reqwest::Client, url: &str) -> bool {
    let start = Instant::now();
    let ok = download_passes(client, url).await;
    let detail = if ok {
        kvt_core::i18n::tr("загрузка прошла", "download passed")
    } else {
        kvt_core::i18n::tr("загрузка оборвалась", "download dropped")
    };
    log_check(url, ok, start, detail);
    ok
}

pub(super) async fn download_passes(client: &reqwest::Client, url: &str) -> bool {
    let Ok(mut response) = client.get(url).send().await else {
        return false;
    };
    let mut bytes = 0u64;
    loop {
        match tokio::time::timeout(STALL, response.chunk()).await {
            Ok(Ok(Some(chunk))) => {
                bytes += chunk.len() as u64;
                if bytes >= DOWNLOAD_ENOUGH {
                    return true;
                }
            }
            // Файл кончился раньше порога — значит, не обрывали.
            Ok(Ok(None)) => return bytes > 0,
            _ => return false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetCheck {
    pub name: &'static str,
    /// Задержка по TLS 1.3 и TLS 1.2; `None` — не открылось.
    pub tls13: Option<u64>,
    pub tls12: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadCheck {
    pub name: &'static str,
    /// Загрузка больше 32 КБ прошла без обрыва.
    pub ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub kind: CheckKind,
    pub targets: Vec<TargetCheck>,
    pub downloads: Vec<DownloadCheck>,
    pub passed: u32,
    pub max: u32,
    /// Суммарная задержка успешных проверок — для выбора между равными.
    pub latency_ms: u64,
}

impl Check {
    pub(super) fn better_than(&self, other: &Check) -> bool {
        (self.passed, std::cmp::Reverse(self.latency_ms))
            > (other.passed, std::cmp::Reverse(other.latency_ms))
    }

    pub fn healthy(&self) -> bool {
        self.passed + TOLERANCE >= self.max
    }
}

/// Все проверки параллельно: около 6 секунд.
pub async fn measure(kind: CheckKind) -> Check {
    let name =
        |(ru, en, _): &(&'static str, &'static str, &'static str)| kvt_core::i18n::tr(ru, en);
    let mut targets: Vec<TargetCheck> = kind
        .targets()
        .iter()
        .map(|t| TargetCheck {
            name: name(t),
            tls13: None,
            tls12: None,
        })
        .collect();
    let mut downloads: Vec<DownloadCheck> = kind
        .downloads()
        .iter()
        .map(|t| DownloadCheck {
            name: name(t),
            ok: false,
        })
        .collect();
    let (Ok(modern), Ok(tls12)) = (client(false), client(true)) else {
        return Check {
            kind,
            targets,
            downloads,
            passed: 0,
            max: kind.max(),
            latency_ms: 0,
        };
    };
    let mut set = tokio::task::JoinSet::new();
    for (i, (_, _, url)) in kind.targets().iter().enumerate() {
        for (legacy, c) in [(false, modern.clone()), (true, tls12.clone())] {
            set.spawn(async move { (i, legacy, reachable(&c, url).await) });
        }
    }
    let mut loads = tokio::task::JoinSet::new();
    for (i, (_, _, url)) in kind.downloads().iter().enumerate() {
        let c = modern.clone();
        loads.spawn(async move { (i, download_check(&c, url).await) });
    }
    while let Some(Ok((i, legacy, ms))) = set.join_next().await {
        if legacy {
            targets[i].tls12 = ms;
        } else {
            targets[i].tls13 = ms;
        }
    }
    while let Some(Ok((i, ok))) = loads.join_next().await {
        downloads[i].ok = ok;
    }
    let ok: Vec<u64> = targets
        .iter()
        .flat_map(|t| [t.tls13, t.tls12])
        .flatten()
        .collect();
    let loaded = downloads.iter().filter(|d| d.ok).count() as u32;
    Check {
        kind,
        passed: ok.len() as u32 + loaded,
        latency_ms: ok.iter().sum(),
        targets,
        downloads,
        max: kind.max(),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckRecord {
    /// Unix-время проверки.
    pub at: u64,
    /// Стратегия во время проверки; `None` — zapret не работал.
    pub strategy: Option<String>,
    pub check: Check,
}

/// Стратегия, которая работает сейчас (в режиме «Zapret» или в гибриде).
pub(super) async fn running_strategy(state: &AppState) -> Option<String> {
    match query_status().await.ok().flatten()? {
        ServiceStatus::Zapret { strategy } => Some(strategy),
        ServiceStatus::Connected { .. } => {
            let choice = state.choice.lock().ok()?.clone();
            (choice.mode.as_deref() == Some("hybrid")).then(|| {
                choice
                    .zapret
                    .for_hybrid()
                    .strategy_for(network_key(state).as_deref())
            })
        }
        _ => None,
    }
}

pub(super) async fn check_now(app: &AppHandle) -> CheckRecord {
    let state = app.state::<AppState>();
    let strategy = running_strategy(&state).await;
    let (kind, hybrid) = state
        .choice
        .lock()
        .map(|c| (c.zapret.check_kind(), c.mode.as_deref() == Some("hybrid")))
        .unwrap_or_default();
    // В работающем «Гибриде» zapret обходит только YouTube и Discord — их и проверяем.
    let hybrid_running = hybrid
        && matches!(
            query_status().await.ok().flatten(),
            Some(ServiceStatus::Connected { .. })
        );
    let kind = if hybrid_running {
        CheckKind::Services
    } else {
        kind
    };
    let record = CheckRecord {
        at: now_unix(),
        strategy,
        check: measure(kind).await,
    };
    if let Ok(mut last) = state.zapret_last.lock() {
        *last = Some(record.clone());
    }
    let _ = app.emit(CHECK_EVENT, &record);
    record
}

/// «Проверить сейчас»: открываются ли Discord и YouTube (в режиме «Только для игр» —
/// игровые платформы и хостинги) с текущими настройками.
#[tauri::command]
pub async fn zapret_check(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<CheckRecord, String> {
    if state.zapret_picking.load(Ordering::SeqCst) {
        return Err(ZapretError::Picking.into());
    }
    Ok(check_now(&app).await)
}

#[tauri::command]
pub fn zapret_last(state: State<'_, AppState>) -> Option<CheckRecord> {
    state.zapret_last.lock().ok().and_then(|l| l.clone())
}

#[cfg(test)]
mod tests {
    use super::should_retry;

    /// Сброс соединения — повтор (так переподключается YouTube WS); тайм-аут — нет.
    #[test]
    fn only_quick_failures_are_retried() {
        assert!(should_retry(Some(false)));
        assert!(!should_retry(Some(true)));
        assert!(!should_retry(None));
    }
}
