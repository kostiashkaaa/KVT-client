//! HTTP-клиент службы для списков и комплекта zapret. Один клиент с пулом
//! соединений: все файлы с одного хоста идут через одно TLS-соединение.
//!
//! Если VPN подключён ([`NetClient::with_tunnel_fallback`]), запрос сначала идёт
//! напрямую — сокет привязан к адресу физического адаптера и минует TUN, — а
//! если не вышло, повторяется через туннель: эти адреса (`UPDATE_HOSTS`) план
//! маршрутизации отправляет через VPN. Часть провайдеров тормозит GitHub, и от
//! одного пути зависеть нельзя.

use kvt_core::captive;
use kvt_core::dns::names::Lookup;
use kvt_core::governor::{Decision, NetGovernor, NetPolicy};
use kvt_core::ipc::{
    Captive, PingTarget, Response, MAX_PING_TARGETS, PING_PER_WINDOW, PING_WINDOW,
};
use kvt_core::netlog::{self, Origin, Outcome, Purpose, Route};
use kvt_core::rulesync::Http;
use kvt_core::tester::Doh;
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

pub struct NetClient {
    /// Обычный клиент: без VPN — напрямую, с VPN — по маршрутизации (через туннель).
    client: reqwest::Client,
    /// Клиент в обход TUN — только при подключённом VPN.
    direct: Option<reqwest::Client>,
    /// Зачем служба ходит в сеть — для журнала запросов.
    purpose: Purpose,
    /// VPN подключён: обычный клиент идёт по маршрутизации через туннель, и SNI
    /// провайдеру не виден — NetGovernor ему не нужен.
    tunneled: bool,
    /// Хосты, на которые NetGovernor уже разрешил соединение мимо туннеля. Дальше
    /// запросы идут по тому же соединению из пула, новых TLS-рукопожатий нет.
    admitted: Mutex<HashSet<String>>,
}

/// Сколько ждать лимит NetGovernor перед загрузкой мимо туннеля.
const ADMIT_WAIT: Duration = Duration::from_secs(90);

fn build(local: Option<Ipv4Addr>) -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::limited(5))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .local_address(local.map(IpAddr::V4))
        // API GitHub требует User-Agent.
        .user_agent(concat!("KVT/", env!("CARGO_PKG_VERSION")))
        .build()
}

impl NetClient {
    pub fn new(purpose: Purpose) -> anyhow::Result<Self> {
        Ok(Self {
            client: build(None)?,
            direct: None,
            purpose,
            tunneled: false,
            admitted: Mutex::default(),
        })
    }

    /// VPN подключён: сначала напрямую мимо TUN, при неудаче — через туннель.
    pub fn with_tunnel_fallback(mut self) -> Self {
        self.direct = crate::wfp::physical_ipv4().and_then(|ip| build(Some(ip)).ok());
        self.tunneled = true;
        self
    }

    /// Разрешение NetGovernor на первое соединение с хостом `url` мимо туннеля
    /// (CLAUDE.md: лимиты на SNI против блокировок ТСПУ).
    async fn admit(&self, url: &str) -> Result<(), Throttled> {
        let host = netlog::host_of(url);
        if self.admitted.lock().is_ok_and(|h| h.contains(&host)) {
            return Ok(());
        }
        governed(&host, self.purpose, ADMIT_WAIT).await?;
        if let Ok(mut admitted) = self.admitted.lock() {
            admitted.insert(host);
        }
        Ok(())
    }

    fn record(&self, url: &str, route: Route, start: Instant, result: &Result<Vec<u8>, String>) {
        let outcome = if result.is_ok() {
            Outcome::Ok
        } else {
            Outcome::Failed
        };
        let mut event = netlog::Event::new(
            Origin::Service,
            self.purpose,
            &netlog::host_of(url),
            route,
            outcome,
        )
        .ms(start.elapsed());
        if let Err(e) = result {
            event = event.detail(e);
        }
        netlog::record(event);
    }
}

impl Http for NetClient {
    async fn get(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        if let Some(direct) = &self.direct {
            // NetGovernor не пустил напрямую — сразу через туннель.
            if self.admit(url).await.is_ok() {
                let start = Instant::now();
                let result = get_with(direct, url, max_bytes).await;
                self.record(url, Route::Direct, start, &result);
                if result.is_ok() {
                    return result;
                }
                tracing::info!(host = %netlog::host_of(url), "напрямую не вышло — повтор через туннель");
            }
            let start = Instant::now();
            let result = get_with(&self.client, url, max_bytes).await;
            self.record(url, Route::Tunnel, start, &result);
            return result;
        }
        if !self.tunneled {
            self.admit(url).await?;
        }
        let start = Instant::now();
        let result = get_with(&self.client, url, max_bytes).await;
        self.record(url, Route::Direct, start, &result);
        result
    }
}

/// NetGovernor службы не пустил запрос: лимит к хосту или заморозка ТСПУ.
#[derive(Debug, thiserror::Error)]
#[error(
    "{}",
    kvt_core::i18n::tr(
        "Слишком частые запросы к серверу загрузки — повторите позже",
        "Too many requests to the download server — try again later",
    )
)]
pub struct Throttled;

/// На границе с `kvt_core::rulesync::Http` (ошибки там — строки).
impl From<Throttled> for String {
    fn from(e: Throttled) -> Self {
        e.to_string()
    }
}

/// Ждёт разрешения NetGovernor службы на новое TLS-соединение с `host`: лимит —
/// не дольше `max_wait`, заморозку не ждёт. Отказ виден в «Журнале».
async fn governed(host: &str, purpose: Purpose, max_wait: Duration) -> Result<(), Throttled> {
    let deadline = Instant::now() + max_wait;
    loop {
        let now = Instant::now();
        let decision = GOVERNOR
            .lock()
            .map(|mut g| g.try_acquire(host, now))
            .unwrap_or(Decision::Allowed);
        match decision {
            Decision::Allowed => return Ok(()),
            Decision::RetryAt(at) if at <= deadline => {
                tokio::time::sleep_until(tokio::time::Instant::from_std(at)).await;
            }
            other => {
                netlog::record_hold(Origin::Service, purpose, host, Route::Direct, &other);
                return Err(Throttled);
            }
        }
    }
}

async fn get_with(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let mut resp = client.get(url).send().await.map_err(describe)?;
    if !resp.status().is_success() {
        return Err(kvt_core::trf!(
            "сервер ответил ошибкой {}",
            "the server returned error {}",
            resp.status().as_u16()
        ));
    }
    if resp.content_length().is_some_and(|l| l > max_bytes as u64) {
        return Err(kvt_core::i18n::tr("слишком большой ответ", "response too large").into());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(describe)? {
        if body.len() + chunk.len() > max_bytes {
            return Err(kvt_core::i18n::tr("слишком большой ответ", "response too large").into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Ошибка сети по-русски; исходный текст — в журнал службы.
fn describe(e: reqwest::Error) -> String {
    let e = e.without_url();
    tracing::debug!(error = %e, "ошибка сети");
    use kvt_core::i18n::tr;
    if e.is_timeout() {
        tr(
            "сервер не ответил вовремя",
            "the server didn't respond in time",
        )
        .into()
    } else if e.is_connect() {
        tr(
            "не удалось подключиться — сайт недоступен или заблокирован",
            "couldn't connect — the site is unreachable or blocked",
        )
        .into()
    } else if e.is_redirect() {
        tr("слишком много перенаправлений", "too many redirects").into()
    } else if e.is_body() || e.is_decode() {
        tr(
            "соединение оборвалось во время загрузки",
            "the connection dropped during download",
        )
        .into()
    } else {
        tr("ошибка сети", "network error").into()
    }
}

/// NetGovernor службы: запросы к резолверам DoH (имена серверов) и загрузки мимо
/// туннеля (`NetClient`).
static GOVERNOR: LazyLock<Mutex<NetGovernor>> =
    LazyLock::new(|| Mutex::new(NetGovernor::new(NetPolicy::default())));

/// TCP-пинг серверов напрямую через физический адаптер: окно при подключённом
/// VPN пингует через TUN, и тот принимает соединение сам — за 0 мс. Имена — через
/// DoH (`doh` — первый резолвер) тоже мимо туннеля: если VPN не работает, пинг
/// должен это показать, а не застрять на DNS.
pub async fn ping(targets: Vec<Option<PingTarget>>, doh: &str) -> Response {
    if targets.len() > MAX_PING_TARGETS {
        return Response::Error {
            message: kvt_core::i18n::tr(
                "Слишком много серверов для пинга за раз",
                "Too many servers to ping at once",
            )
            .into(),
        };
    }
    // Пинг идёт от SYSTEM мимо туннеля и kill switch — это не должно стать сканером
    // портов в руках чужой программы, внедрённой в окно: по одной команде за раз,
    // не больше `PING_PER_WINDOW` адресов в минуту, без служебных портов и адресов.
    let _one_at_a_time = PING_LOCK.lock().await;
    if !ping_budget(targets.len(), Instant::now()) {
        return Response::Error {
            message: kvt_core::i18n::tr(
                "Слишком много проверок подряд — повторите через минуту",
                "Too many checks in a row — try again in a minute",
            )
            .into(),
        };
    }
    let targets: Vec<Option<PingTarget>> =
        targets.into_iter().map(|t| t.filter(pingable)).collect();
    let Some(local) = crate::wfp::physical_ipv4() else {
        return Response::Error {
            message: kvt_core::i18n::tr(
                "Не найден сетевой адаптер для пинга мимо VPN",
                "No network adapter found to ping outside the VPN",
            )
            .into(),
        };
    };
    let targets: Vec<Option<(String, u16)>> = targets
        .into_iter()
        .map(|t| t.map(|t| (t.host, t.port)))
        .collect();
    Response::Ping {
        results: kvt_core::tester::ping_all(
            &targets,
            &Doh {
                first: doh,
                governor: &GOVERNOR,
            },
            Some(local),
            Origin::Service,
            Duration::from_secs(3),
            8,
        )
        .await,
    }
}

/// Пинг серверов — по одной команде за раз (`ping`).
static PING_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Когда и сколько адресов пинговали за последнее окно.
static PING_SPENT: Mutex<VecDeque<(Instant, usize)>> = Mutex::new(VecDeque::new());

/// Можно ли пингнуть ещё `count` адресов; если да — они записаны.
fn ping_budget(count: usize, now: Instant) -> bool {
    let Ok(mut spent) = PING_SPENT.lock() else {
        return false;
    };
    while spent
        .front()
        .is_some_and(|(at, _)| now.duration_since(*at) > PING_WINDOW)
    {
        spent.pop_front();
    }
    let used: usize = spent.iter().map(|(_, n)| n).sum();
    if used + count > PING_PER_WINDOW {
        return false;
    }
    spent.push_back((now, count));
    true
}

/// Порты RPC, NetBIOS и SMB: VPN-серверов на них не бывает.
const NOT_SERVER_PORTS: [u16; 6] = [0, 135, 137, 138, 139, 445];

/// Похоже на VPN-сервер: не служебный порт, не локальная сеть и только публичные адреса.
/// Доменные имена дополнительно проверяются после DoH-резолвинга в `names::resolve`.
fn pingable(t: &PingTarget) -> bool {
    if NOT_SERVER_PORTS.contains(&t.port) {
        return false;
    }
    let host = t.host.trim().trim_start_matches('[').trim_end_matches(']');
    match host.parse::<IpAddr>() {
        Ok(ip) => kvt_core::dns::is_public_ip(ip),
        Err(_) => !host.is_empty() && !kvt_core::dns::is_localhost_name(host),
    }
}

/// IP, в которые последний раз разрешились имена серверов (ключ — имя в нижнем
/// регистре). Нужны, когда DoH не отвечает: тогда подключение берёт прежние адреса,
/// а не спрашивает DNS провайдера.
static RESOLVED: Mutex<Option<HashMap<String, Vec<IpAddr>>>> = Mutex::new(None);

/// Последние известные IP имени (без запроса в сеть).
pub fn known_ips(host: &str) -> Vec<IpAddr> {
    RESOLVED
        .lock()
        .ok()
        .and_then(|r| r.as_ref()?.get(&host.to_ascii_lowercase()).cloned())
        .unwrap_or_default()
}

/// Адреса доменов серверов игр (свои адреса zapret): через DoH мимо туннеля, не дольше
/// `CONNECT_DOH_BUDGET`. Не нашлось — имени просто нет в IP-списке: запуск zapret
/// из-за этого не срывается, а системный DNS провайдера не спрашивается.
pub async fn game_ips(names: &[String]) -> Vec<IpAddr> {
    if names.is_empty() {
        return Vec::new();
    }
    let doh = Doh {
        first: "cloudflare",
        governor: &GOVERNOR,
    };
    let local = crate::wfp::physical_ipv4();
    let lookup = kvt_core::dns::names::resolve(names, &doh, local, Origin::Service);
    let found = tokio::time::timeout(CONNECT_DOH_BUDGET, lookup)
        .await
        .unwrap_or_default();
    let mut out = Vec::new();
    for name in names {
        match found.get(name) {
            Some(Lookup::Found(ips)) => out.extend(ips.iter().copied()),
            _ => tracing::warn!(host = %name, "zapret: адрес игры не найден через DoH"),
        }
    }
    out
}

/// Сколько подключение ждёт DoH, прежде чем взять прежние адреса.
const CONNECT_DOH_BUDGET: Duration = Duration::from_secs(5);

/// Адреса имён VPN-сервера (`Server::endpoints`; IP из ссылки не входят) для ядра,
/// маскировщика журналов и исключений zapret. Через DoH (`doh` — первый резолвер)
/// мимо туннеля, с адреса физического адаптера: прежний туннель при переподключении
/// может быть мёртв, а kill switch службу пропускает. DoH не ответил — один
/// повторный запрос, и только потом прежние адреса имени; их нет и kill switch
/// включён — системный DNS не спрашивается: имя VPN-сервера не должно уходить
/// провайдеру, понятнее отказать подключению (С-7 аудита). Без kill switch —
/// системный DNS (до 5 с) с предупреждением в журнале: без адреса не подключиться.
pub async fn server_ips(
    names: &[String],
    port: u16,
    doh: &str,
    kill_switch: bool,
) -> Vec<(String, Vec<IpAddr>)> {
    let names: Vec<String> = names
        .iter()
        .filter(|n| n.trim_matches(['[', ']']).parse::<IpAddr>().is_err())
        .cloned()
        .collect();
    if names.is_empty() {
        return Vec::new();
    }
    let doh = Doh {
        first: doh,
        governor: &GOVERNOR,
    };
    let local = crate::wfp::physical_ipv4();
    let lookup = kvt_core::dns::names::resolve(&names, &doh, local, Origin::Service);
    let found = tokio::time::timeout(CONNECT_DOH_BUDGET, lookup)
        .await
        .unwrap_or_default();
    let mut out = Vec::new();
    for name in names {
        let ips = match found.get(&name) {
            Some(Lookup::Found(ips)) => ips.clone(),
            // DoH ответил «такого имени нет» — системный DNS не спрашиваем.
            Some(Lookup::NotFound) => known_ips(&name),
            _ => {
                // DoH не успел или не ответил — один повторный запрос прежде, чем
                // что-либо ещё: возможна единичная заминка на пути к резолверу.
                let retry_names = [name.clone()];
                let again =
                    kvt_core::dns::names::resolve(&retry_names, &doh, local, Origin::Service);
                let again = tokio::time::timeout(CONNECT_DOH_BUDGET, again)
                    .await
                    .unwrap_or_default();
                match again.get(&name) {
                    Some(Lookup::Found(ips)) => ips.clone(),
                    Some(Lookup::NotFound) => known_ips(&name),
                    _ => fallback(&name, port, kill_switch).await,
                }
            }
        };
        if ips.is_empty() {
            continue;
        }
        if let Ok(mut r) = RESOLVED.lock() {
            r.get_or_insert_with(HashMap::new)
                .insert(name.to_ascii_lowercase(), ips.clone());
        }
        out.push((name, ips));
    }
    out
}

async fn fallback(host: &str, port: u16, kill_switch: bool) -> Vec<IpAddr> {
    let known = known_ips(host);
    if !known.is_empty() {
        tracing::info!("DoH не ответил — взяты прежние адреса сервера");
        return known;
    }
    if kill_switch {
        tracing::warn!(
            "DoH не ответил — при включённом kill switch системный DNS не спрашивается: \
             имени сервера не видно провайдеру, но адреса нет"
        );
        return Vec::new();
    }
    tracing::warn!("DoH не ответил — адрес сервера спрошен у системного DNS");
    let start = Instant::now();
    let mut found: Vec<IpAddr> = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::lookup_host((host, port)),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .map(|addrs| {
        addrs
            .map(|a| a.ip())
            .filter(|ip| kvt_core::dns::is_public_ip(*ip))
            .collect()
    })
    .unwrap_or_default();
    found.sort();
    found.dedup();
    record_lookup(host, !found.is_empty(), start);
    found
}

/// Системный DNS-запрос имени VPN-сервера (запасной путь, когда DoH не ответил) —
/// в журнал запросов, как и всё, что служба отправляет в сеть.
fn record_lookup(host: &str, ok: bool, start: Instant) {
    let outcome = if ok { Outcome::Ok } else { Outcome::Failed };
    netlog::record(
        netlog::Event::new(Origin::Service, Purpose::Dns, host, Route::Direct, outcome)
            .ms(start.elapsed())
            .detail(kvt_core::i18n::tr(
                "адрес сервера через системный DNS: DoH не ответил",
                "server address via system DNS: DoH didn't answer",
            )),
    );
}

/// Ответил ли по HTTPS хоть один DoH-резолвер из каталога KVT. IP задан заранее,
/// сертификат проверяется по имени — такой ответ не подделает ни страница входа,
/// ни провайдер. HTTP провайдер подменить может: у пользователя с перехватом DNS
/// запрос к `http://1.1.1.1` получал чужой ответ, KVT считал, что сеть просит
/// войти, и автопереключение не меняло мёртвый сервер (2026-11-07).
async fn https_reachable(local: Option<Ipv4Addr>) -> bool {
    let endpoints: Vec<_> = kvt_core::dns::RESOLVERS
        .iter()
        .filter_map(|r| r.doh)
        .collect();
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(5))
        .local_address(local.map(IpAddr::V4));
    for ep in &endpoints {
        builder = builder.resolve(ep.host, SocketAddr::from((ep.ip, 443)));
    }
    let Ok(client) = builder.build() else {
        return false;
    };
    let mut probes = tokio::task::JoinSet::new();
    for ep in endpoints {
        let client = client.clone();
        probes.spawn(async move {
            let start = Instant::now();
            let ok = client
                .get(format!("https://{}/", ep.host))
                .send()
                .await
                .is_ok();
            let outcome = if ok { Outcome::Ok } else { Outcome::Failed };
            netlog::record(
                netlog::Event::new(
                    Origin::Service,
                    Purpose::Captive,
                    ep.host,
                    Route::Direct,
                    outcome,
                )
                .ms(start.elapsed()),
            );
            ok
        });
    }
    // Первый же ответ решает; остальные запросы отменяются вместе с JoinSet.
    while let Some(done) = probes.join_next().await {
        if done.unwrap_or(false) {
            return true;
        }
    }
    false
}

/// Сколько ответа читать при проверке страницы входа: известные ответы — десятки
/// байт, а страница входа сети может прислать сколько угодно (память службы).
const CAPTIVE_BODY: usize = 64 * 1024;

/// Начало тела ответа, не больше `max` байт; остальное не читается. Длиннее
/// известного ответа — значит, не он, и для `captive::classify` начала хватает.
async fn head_of(mut resp: reqwest::Response, max: usize) -> String {
    let mut body = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        let room = max.saturating_sub(body.len());
        body.extend_from_slice(&chunk[..chunk.len().min(room)]);
        if body.len() >= max {
            break;
        }
    }
    String::from_utf8_lossy(&body).into_owned()
}

/// Просит ли сеть войти (отель, кафе). Запрос идёт напрямую через физический
/// адаптер: TUN и kill switch его не задерживают (служба в списке разрешённых).
/// Сначала HTTPS к известным серверам: если он проходит, страницы входа нет.
/// Иначе — HTTP-запрос с заранее известным ответом, как у Windows.
pub async fn captive_check() -> Captive {
    let local = crate::wfp::physical_ipv4();
    if https_reachable(local).await {
        tracing::info!(result = ?Captive::Online, "проверка страницы входа: HTTPS отвечает");
        return Captive::Online;
    }
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(6))
        .local_address(local.map(IpAddr::V4))
        .build()
    else {
        return Captive::Offline;
    };
    let mut result = Captive::Offline;
    for url in captive::PROBE_URLS {
        let start = Instant::now();
        let answer = match client.get(*url).send().await {
            Ok(resp) => {
                let status = resp.status().as_u16();
                // Куда отправляет чужой ответ — только хост, без пути и параметров.
                let location = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|u| reqwest::Url::parse(u).ok())
                    .and_then(|u| u.host_str().map(str::to_owned));
                let body = head_of(resp, CAPTIVE_BODY).await;
                let state = captive::classify(status, &body);
                if state == Captive::Portal {
                    tracing::info!(
                        status,
                        ?location,
                        bytes = body.len(),
                        "проверка страницы входа: чужой ответ по HTTP"
                    );
                }
                Some(state)
            }
            Err(_) => None,
        };
        let outcome = if answer.is_some() {
            Outcome::Ok
        } else {
            Outcome::Failed
        };
        netlog::record(
            netlog::Event::new(
                Origin::Service,
                Purpose::Captive,
                &netlog::host_of(url),
                Route::Direct,
                outcome,
            )
            .ms(start.elapsed()),
        );
        match answer {
            Some(state) => {
                result = state;
                break;
            }
            None => continue,
        }
    }
    tracing::info!(?result, "проверка страницы входа");
    result
}

#[cfg(test)]
mod tests {

    #[test]
    fn ping_skips_service_ports_and_addresses() {
        let t = |host: &str, port| PingTarget {
            host: host.into(),
            port,
        };
        assert!(pingable(&t("vpn.example.com", 443)));
        assert!(pingable(&t("203.0.113.5", 8443)));
        assert!(pingable(&t("[2001:db8::1]", 443)));
        assert!(!pingable(&t("vpn.example.com", 445)));
        assert!(!pingable(&t("203.0.113.5", 0)));
        assert!(!pingable(&t("127.0.0.1", 443)));
        assert!(!pingable(&t("10.0.0.1", 443)));
        assert!(!pingable(&t("172.16.0.1", 443)));
        assert!(!pingable(&t("192.168.1.1", 443)));
        assert!(!pingable(&t("169.254.169.254", 443)));
        assert!(!pingable(&t("[::1]", 443)));
        assert!(!pingable(&t("[fe80::1]", 443)));
        assert!(!pingable(&t("[fc00::1]", 443)));
        assert!(!pingable(&t("[::ffff:127.0.0.1]", 443)));
        assert!(!pingable(&t("0.0.0.0", 443)));
        assert!(!pingable(&t("255.255.255.255", 443)));
        assert!(!pingable(&t("224.0.0.1", 443)));
        assert!(!pingable(&t("LOCALHOST", 443)));
        assert!(!pingable(&t("foo.localhost.", 443)));
    }

    #[test]
    fn ping_budget_limits_targets_per_minute() {
        let start = Instant::now();
        assert!(ping_budget(PING_PER_WINDOW, start));
        assert!(!ping_budget(1, start + Duration::from_secs(30)));
        assert!(ping_budget(1, start + PING_WINDOW + Duration::from_secs(1)));
    }

    use super::*;

    /// Ходит в интернет: `cargo test -p kvt-service -- --ignored https_probe`.
    #[tokio::test]
    #[ignore]
    async fn https_probe_reaches_known_resolvers() {
        assert!(https_reachable(None).await);
        assert_eq!(captive_check().await, Captive::Online);
    }
}
