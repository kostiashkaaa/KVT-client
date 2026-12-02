//! Запросы окна к GitHub для прокси Telegram: список доменов Cloudflare и проверка, вышла
//! ли новая версия прокси. Всё — под лимитами `NetGovernor` и с записью в «Журнал».

use super::TgProxyError;
use crate::AppState;
use kvt_core::governor::NetGovernor;
use kvt_core::i18n::tr;
use kvt_core::netlog::{self, Origin, Outcome, Purpose, Route};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Ответ GitHub о последней версии прокси живёт столько.
const LATEST_CACHE: Duration = Duration::from_secs(6 * 3600);
/// Ответ `releases/latest` — десятки килобайт (список файлов релиза); больше — не он.
const MAX_RELEASE: usize = 256 * 1024;

static LATEST: Mutex<Option<(Instant, String)>> = Mutex::new(None);

/// GET по https: допуск `NetGovernor`, тело не больше `max` байт, запись в «Журнал» с
/// пояснением `what` (при ошибке — её текст).
pub(super) async fn get(
    governor: &Mutex<NetGovernor>,
    url: &str,
    purpose: Purpose,
    max: usize,
    what: &str,
) -> Result<Vec<u8>, TgProxyError> {
    let host = netlog::host_of(url);
    crate::fetch::acquire_for(governor, &host, purpose, Duration::from_secs(30)).await?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("KVT/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| TgProxyError::io(e.without_url()))?;
    let start = Instant::now();
    let body = async {
        let resp = client
            .get(url)
            .send()
            .await
            .map_err(|e| TgProxyError::io(e.without_url()))?;
        if !resp.status().is_success() {
            return Err(TgProxyError::Status(resp.status().as_u16()));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| TgProxyError::io(e.without_url()))?;
        if bytes.len() > max {
            return Err(TgProxyError::TooLarge);
        }
        Ok(bytes.to_vec())
    }
    .await;
    let (outcome, detail) = match &body {
        Ok(_) => (Outcome::Ok, what.to_owned()),
        Err(e) => (Outcome::Failed, e.to_string()),
    };
    netlog::record(
        netlog::Event::new(Origin::App, purpose, &host, Route::Direct, outcome)
            .ms(start.elapsed())
            .detail(detail),
    );
    body
}

/// Последняя вышедшая версия прокси (один запрос к API GitHub, ответ живёт 6 часов;
/// `force` обходит только кэш, а не допуск `NetGovernor`).
pub(super) async fn latest(force: bool, state: &AppState) -> Result<String, TgProxyError> {
    if !force {
        let cached = LATEST.lock().ok().and_then(|c| c.clone());
        if let Some((at, version)) = cached {
            if at.elapsed() < LATEST_CACHE {
                return Ok(version);
            }
        }
    }
    let body = get(
        &state.governor,
        kvt_core::tgproxy::RELEASES_API,
        Purpose::Update,
        MAX_RELEASE,
        tr("версия прокси Telegram", "Telegram proxy version"),
    )
    .await?;
    let version = kvt_core::tgproxy::parse_release_version(&body).ok_or(TgProxyError::BadAnswer)?;
    if let Ok(mut cache) = LATEST.lock() {
        *cache = Some((Instant::now(), version.clone()));
    }
    Ok(version)
}
