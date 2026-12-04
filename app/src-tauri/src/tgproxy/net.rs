//! Запросы окна к GitHub для прокси Telegram: список доменов Cloudflare и проверка, вышла
//! ли новая версия прокси. Всё — под лимитами `NetGovernor` и с записью в «Журнал».

use super::error::TgProxyError;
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

/// Архив релиза: github.com отдаёт перенаправление на хранилище файлов GitHub, другие
/// адреса и http не принимаются. Размер ограничен по ходу загрузки, а не после неё.
pub(super) async fn download(
    governor: &Mutex<NetGovernor>,
    url: &str,
    max: usize,
    what: &str,
) -> Result<Vec<u8>, TgProxyError> {
    let host = netlog::host_of(url);
    crate::fetch::acquire_for(governor, &host, Purpose::Update, Duration::from_secs(30)).await?;
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("too many redirects");
        }
        if github_file_host(attempt.url()) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    });
    let client = reqwest::Client::builder()
        .https_only(true)
        .redirect(policy)
        .timeout(Duration::from_secs(120))
        .user_agent(concat!("KVT/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| TgProxyError::io(e.without_url()))?;
    let start = Instant::now();
    let mut via = None;
    let body = async {
        let mut resp = client
            .get(url)
            .send()
            .await
            .map_err(|e| TgProxyError::io(e.without_url()))?;
        via = resp.url().host_str().map(str::to_owned);
        if !resp.status().is_success() {
            return Err(TgProxyError::Status(resp.status().as_u16()));
        }
        let mut out = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| TgProxyError::io(e.without_url()))?
        {
            if out.len() + chunk.len() > max {
                return Err(TgProxyError::TooLarge);
            }
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }
    .await;
    let (outcome, detail) = match &body {
        Ok(_) => (
            Outcome::Ok,
            match via.filter(|h| *h != host) {
                Some(via) => format!("{what} ({via})"),
                None => what.to_owned(),
            },
        ),
        Err(e) => (Outcome::Failed, e.to_string()),
    };
    netlog::record(
        netlog::Event::new(Origin::App, Purpose::Update, &host, Route::Direct, outcome)
            .ms(start.elapsed())
            .detail(detail),
    );
    body
}

/// Куда github.com может перенаправить за файлом релиза.
fn github_file_host(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|h| h == "github.com" || h.ends_with(".githubusercontent.com"))
}

/// Сведения о последнем релизе прокси для обновления (без кэша: перед установкой — свежие).
pub(super) async fn release(state: &AppState) -> Result<Vec<u8>, TgProxyError> {
    get(
        &state.governor,
        kvt_core::tgproxy::RELEASES_API,
        Purpose::Update,
        MAX_RELEASE,
        tr("релиз прокси Telegram", "Telegram proxy release"),
    )
    .await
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

#[cfg(test)]
mod tests {
    use super::github_file_host;

    #[test]
    fn downloads_follow_only_github_hosts() {
        let ok = |u: &str| github_file_host(&reqwest::Url::parse(u).unwrap());
        assert!(ok("https://github.com/valnesfjord/x"));
        assert!(ok("https://objects.githubusercontent.com/a"));
        assert!(ok("https://release-assets.githubusercontent.com/a"));
        assert!(!ok("http://objects.githubusercontent.com/a"));
        assert!(!ok("https://githubusercontent.com.evil.example/a"));
        assert!(!ok("https://evilgithubusercontent.com/a"));
        assert!(!ok("https://example.com/a"));
    }
}
