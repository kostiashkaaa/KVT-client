//! Пробы с заданного исходящего порта — параллельный подбор стратегий.
//!
//! Флот копий winws2 (одна на стратегию) перехватывает только свой порт: фильтр
//! `--wf-tcp-out=<порт>` совпадает и по исходящему порту (`SrcPort`), и по порту
//! адресата. Пробы одной стратегии идут **последовательно** — порт один, сокет
//! каждый раз открывается заново с тем же портом (`SO_REUSEADDR`: после обрыва
//! порт ещё в TIME_WAIT). TLS — Schannel, как у обычной проверки и браузера.
//! Проверяются только «провалы» базовой пробы: остальное и так открывается, и в
//! этом выигрыш параллельного подбора — минуты превращаются в десятки секунд.

use super::{log_check, CheckKind, DOWNLOAD_ENOUGH, STALL, TIMEOUT};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpSocket, TcpStream};
use tokio_native_tls::TlsConnector;

/// Как у `check::reachable`: коннект до 4 с, всё остальное — до `TIMEOUT`.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);

/// Что из проверок не прошло без zapret: параллельный подбор гоняет только это.
#[derive(Debug, Clone, Default)]
pub(super) struct Gaps {
    /// Цель (`kind.targets()`) и версия TLS: `(индекс, tls12)`.
    pub targets: Vec<(usize, bool)>,
    /// Индексы загрузок (`kind.downloads()`).
    pub downloads: Vec<usize>,
}

impl Gaps {
    pub fn from_check(check: &super::Check) -> Self {
        let mut targets = Vec::new();
        for (i, t) in check.targets.iter().enumerate() {
            if t.tls13.is_none() {
                targets.push((i, false));
            }
            if t.tls12.is_none() {
                targets.push((i, true));
            }
        }
        let downloads = check
            .downloads
            .iter()
            .enumerate()
            .filter(|(_, d)| !d.ok)
            .map(|(i, _)| i)
            .collect();
        Self { targets, downloads }
    }

    /// Сколько проб в этих «провалах».
    pub fn max(&self) -> u32 {
        (self.targets.len() + self.downloads.len()) as u32
    }

    /// Сколько «провалов» прошло в полной проверке (последовательный этап
    /// подбора) и с какой суммарной задержкой.
    pub fn passed_in(&self, check: &super::Check) -> (u32, u64) {
        let mut passed = 0u32;
        let mut latency = 0u64;
        for (idx, tls12) in &self.targets {
            let t = &check.targets[*idx];
            let ms = if *tls12 { t.tls12 } else { t.tls13 };
            if let Some(ms) = ms {
                passed += 1;
                latency += ms;
            }
        }
        for idx in &self.downloads {
            if check.downloads[*idx].ok {
                passed += 1;
            }
        }
        (passed, latency)
    }
}

/// Разбор адреса цели: хост и путь. Цели — https, как в `targets.rs`.
fn split_url(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    (!host.is_empty()).then_some((host, path))
}

/// Быстрый сброс или молчаливая глушилка: сброс браузер повторяет, глушилка — нет.
enum Failure {
    Refused,
    Quiet,
}

/// TCP к хосту с заданного локального порта.
async fn connect(host: &str, port: u16) -> Result<TcpStream, Failure> {
    let addrs = tokio::net::lookup_host((host.to_owned(), 443))
        .await
        .map_err(|_| Failure::Refused)?;
    let addr = addrs
        .into_iter()
        .find(SocketAddr::is_ipv4)
        .ok_or(Failure::Refused)?;
    let socket = TcpSocket::new_v4().map_err(|_| Failure::Refused)?;
    // Повтор пробы из того же порта: прежний сокет ещё в TIME_WAIT.
    let _ = socket.set_reuseaddr(true);
    let local = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port);
    // Порт занят — окно не смогло привязаться: честнее «не прошла», чем падение.
    socket.bind(local).map_err(|_| Failure::Refused)?;
    match tokio::time::timeout(CONNECT_TIMEOUT, socket.connect(addr)).await {
        Ok(Ok(stream)) => Ok(stream),
        Ok(Err(_)) => Err(Failure::Refused),
        Err(_) => Err(Failure::Quiet),
    }
}

/// TLS: Schannel, как у браузера; `tls12` — максимум TLS 1.2 (вторая проба цели).
fn connector(tls12: bool) -> Option<TlsConnector> {
    let mut builder = native_tls::TlsConnector::builder();
    if tls12 {
        builder.max_protocol_version(Some(native_tls::Protocol::Tlsv12));
    }
    builder
        .build()
        .ok()
        .map(tokio_native_tls::TlsConnector::from)
}

/// Один запрос через порт с начала попытки. `enough` — сколько байтов достаточно
/// (`1` — любой ответ, `DOWNLOAD_ENOUGH` — загрузка). Конец файла раньше порога —
/// тоже успех: не обрывали (семантика `download_passes`).
async fn request(url: &str, port: u16, tls12: bool, enough: u64) -> Result<(), Failure> {
    let Some((host, path)) = split_url(url) else {
        return Err(Failure::Refused);
    };
    let tcp = connect(host, port).await?;
    let Some(connector) = connector(tls12) else {
        return Err(Failure::Refused);
    };
    let mut tls = match tokio::time::timeout(TIMEOUT, connector.connect(host, tcp)).await {
        Ok(Ok(tls)) => tls,
        Ok(Err(_)) => return Err(Failure::Refused),
        Err(_) => return Err(Failure::Quiet),
    };
    let get = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: KVT\r\nAccept: */*\r\nConnection: close\r\n\r\n"
    );
    match tokio::time::timeout(TIMEOUT, tls.write_all(get.as_bytes())).await {
        Ok(Ok(())) => {}
        Ok(Err(_)) => return Err(Failure::Refused),
        Err(_) => return Err(Failure::Quiet),
    }
    let mut read = 0u64;
    let mut chunk = [0u8; 16 * 1024];
    loop {
        match tokio::time::timeout(STALL, tls.read(&mut chunk)).await {
            Ok(Ok(0)) => {
                // Пустой ответ — сервер закрылся сразу: быстрый сброс.
                return if read > 0 {
                    Ok(())
                } else {
                    Err(Failure::Refused)
                };
            }
            Ok(Ok(n)) => {
                read += n as u64;
                if read >= enough {
                    return Ok(());
                }
            }
            Ok(Err(_)) => return Err(Failure::Refused),
            Err(_) => return Err(Failure::Quiet),
        }
    }
}

/// Проба цели: быстрый сброс повторяется один раз, как это делает браузер
/// (YouTube WS Flowseal рвёт первое соединение к новому адресу). Заморозка и
/// молчаливая глушилка — не повторяются: со второго раза не откроется.
async fn probe(url: &str, port: u16, tls12: bool) -> Option<u64> {
    let start = Instant::now();
    let ms = |start: &Instant| start.elapsed().as_millis() as u64;
    match request(url, port, tls12, 1).await {
        Ok(()) => Some(ms(&start)),
        Err(Failure::Refused) => request(url, port, tls12, 1).await.ok().map(|_| ms(&start)),
        Err(Failure::Quiet) => None,
    }
}

/// Загрузка дальше окна заморозки (16–20 КБ).
async fn download(url: &str, port: u16) -> bool {
    request(url, port, false, DOWNLOAD_ENOUGH).await.is_ok()
}

/// Пробы «провалов» через порт одной стратегии — последовательно: порт один.
/// Возвращает, сколько прошло, и суммарную задержку успешных (для выбора
/// между равными, как `Check::latency_ms`).
pub(super) async fn measure_gaps(
    kind: CheckKind,
    gaps: &Gaps,
    port: u16,
    cancel: &Arc<AtomicBool>,
) -> (u32, u64) {
    let mut passed = 0u32;
    let mut latency = 0u64;
    for (idx, tls12) in &gaps.targets {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let (_, _, url) = kind.targets()[*idx];
        let started = Instant::now();
        let ok = probe(url, port, *tls12).await;
        log_check(
            url,
            ok.is_some(),
            started,
            kvt_core::i18n::tr("подбор, параллельная копия", "picking, parallel copy"),
        );
        if let Some(ms) = ok {
            passed += 1;
            latency += ms;
        }
    }
    for idx in &gaps.downloads {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let (_, _, url) = kind.downloads()[*idx];
        let started = Instant::now();
        let ok = download(url, port).await;
        log_check(
            url,
            ok,
            started,
            kvt_core::i18n::tr("подбор, параллельная копия", "picking, parallel copy"),
        );
        if ok {
            passed += 1;
        }
    }
    (passed, latency)
}

/// Привязка порта перед стартом партии: если он занят, копия не увидит проб —
/// честнее проверить до запуска и пустить стратегию по очереди, а не молча.
pub(super) async fn port_is_free(port: u16) -> bool {
    let Ok(socket) = TcpSocket::new_v4() else {
        return false;
    };
    let _ = socket.set_reuseaddr(true);
    let local = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port);
    // Привязаться вышло — порт свободен (или в TIME_WAIT, что нам и нужно).
    socket.bind(local).is_ok()
}
