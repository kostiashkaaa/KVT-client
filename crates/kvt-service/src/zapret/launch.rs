//! Запуск winws2: списки и подстановки, TCP timestamps, адреса VPN-серверов и сам процесс
//! (`Winws`).

use crate::dirs::{secure_dir, Paths};

use super::bundle::{active_bundle, scan_strategies, verify_code};
use super::stage::copy_files;
use super::system::{wait_driver_ready, wait_driver_released};
use super::ZapretError;
use super::{CREATE_NO_WINDOW, MAX_LIST};
use crate::supervisor::{spawn_supervised, Log, ProcessError};
use crate::win::Job;
use kvt_core::ipc::ZapretPlan;
use kvt_core::zapret::{self, GameFilter, RenderContext};
use std::net::IpAddr;
use std::os::windows::process::CommandExt as _;
use std::path::Path;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::process::{Child, Command};

pub struct Winws {
    child: Child,
    _job: Job,
    pub strategy: String,
}

/// Сколько ждать выхода winws2 после `kill`.
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);
/// Сколько ждать, пока драйвер WinDivert освободится после остановки, не дольше этого.
/// В журнале System выгрузка после закрытия handle занимала до 16–20 с.
const DRIVER_TIMEOUT: Duration = Duration::from_secs(20);
/// Остановка старше этого — драйвер давно выгружен или его держит другая программа.
const RECENT_STOP: Duration = Duration::from_secs(15);
/// Пауза перед повтором, если winws2 не открыл WinDivert.
const RETRY_PAUSE: Duration = Duration::from_secs(1);

/// Когда последний раз завершился (или был остановлен) winws2 KVT.
///
/// winws2 помечает службу WinDivert на удаление, но драйвер выгружается только после
/// остановки службы. Поэтому после выхода winws2 служба может ещё оставаться — если
/// она работает (Running), новый winws2 откроет тот же драйвер сразу; ждём, только
/// если служба застряла в остановке. Отметку ставит `Drop`: её не пропустит ни один
/// путь остановки, включая падение самого winws2.
static LAST_STOP: Mutex<Option<Instant>> = Mutex::new(None);

pub(super) fn mark_stopped() {
    if let Ok(mut last) = LAST_STOP.lock() {
        *last = Some(Instant::now());
    }
}

fn stopped_recently() -> bool {
    LAST_STOP
        .lock()
        .ok()
        .and_then(|last| *last)
        .is_some_and(|t| t.elapsed() < RECENT_STOP)
}

/// Если winws2 KVT недавно остановлен — дождаться, пока служба WinDivert не застрянет
/// в остановке (работающий драйвер новый winws2 переиспользует без ожидания).
pub async fn settle() {
    if stopped_recently() {
        wait_driver_ready(DRIVER_TIMEOUT).await;
    }
}

/// winws2 не открыл WinDivert: строка из его вывода (FormatMessage по-английски).
pub(super) fn windivert_busy(last: &str) -> bool {
    last.contains("windivert: error opening filter")
}

/// STATUS_DLL_INIT_FAILED: код выхода, когда не инициализировалась DLL (у winws2 —
/// cygwin1.dll). `status` — `ExitStatus` текстом: `exit code: 0xc0000142`.
pub(super) fn dll_init_failed(status: &str) -> bool {
    status.to_ascii_lowercase().contains("0xc0000142")
}

impl Drop for Winws {
    fn drop(&mut self) {
        mark_stopped();
    }
}

impl Winws {
    /// Завершает winws2 и ждёт выхода процесса: его handle WinDivert закрыт, когда
    /// `stop` вернулся (или вышел таймаут — тогда добьёт `Job`).
    pub async fn stop(mut self) {
        let started = Instant::now();
        let _ = self.child.start_kill();
        match tokio::time::timeout(EXIT_TIMEOUT, self.child.wait()).await {
            Ok(_) => tracing::info!(
                ms = started.elapsed().as_millis() as u64,
                "zapret: winws2 завершился"
            ),
            Err(_) => tracing::warn!("zapret: winws2 не завершился за 5 с"),
        }
    }

    pub fn exited(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(kvt_core::trf!(
                "zapret остановился ({status})",
                "zapret stopped ({status})"
            )),
            _ => None,
        }
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }
}

/// Списки Flowseal копируются в защищённый каталог, рядом — свои `*-user.txt`.
///
/// `ipset-all.txt` — IP-список, по которому выбирают трафик игровой фильтр и обход по
/// адресам: полный список Flowseal (`full`) и свои адреса игр (`extra`). Пустым он не
/// бывает: пустой winws2 понимает как «все адреса», поэтому без них — заглушка.
fn prepare_lists(
    paths: &Paths,
    bundle: &Path,
    lists: &zapret::UserLists,
    full: bool,
    extra: &[String],
) -> Result<(), ZapretError> {
    secure_dir(&paths.zapret_lists)?;
    let source = bundle.join("lists");
    copy_files(
        &source,
        &paths.zapret_lists,
        |n| n.ends_with(".txt") && !n.ends_with("-user.txt"),
        MAX_LIST,
    )?;
    let ipset = paths.zapret_lists.join("ipset-all.txt");
    if full {
        // Режим Flowseal «loaded»: полный IP-список вместо заглушки.
        std::fs::copy(source.join("ipset-all.txt.backup"), &ipset)
            .map_err(|_| ZapretError::NoFullIpset)?;
    }
    if !extra.is_empty() {
        let base = if full {
            std::fs::read_to_string(&ipset).map_err(|_| ZapretError::NoFullIpset)?
        } else {
            String::new()
        };
        std::fs::write(&ipset, with_addresses(base, extra))
            .map_err(|e| ZapretError::List("ipset-all.txt".to_owned(), e.to_string()))?;
    }
    for (name, text) in [
        ("list-general-user.txt", &lists.general),
        ("list-exclude-user.txt", &lists.exclude),
        ("ipset-exclude-user.txt", &lists.ipset_exclude),
    ] {
        std::fs::write(paths.zapret_lists.join(name), text)
            .map_err(|e| ZapretError::List(name.to_owned(), e.to_string()))?;
    }
    Ok(())
}

/// То же, что делает Flowseal при каждом запуске; у нас — только с разрешения.
/// Абсолютный путь: запуск по имени нашёл бы файл рядом со службой.
fn enable_tcp_timestamps() {
    let _ = std::process::Command::new(crate::win::system_exe("netsh.exe"))
        .args(["interface", "tcp", "set", "global", "timestamps=enabled"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

/// Адреса VPN-серверов, которые winws2 не трогает (в гибриде).
#[derive(Debug, Default)]
pub struct ServerAddresses {
    pub domains: Vec<String>,
    pub ips: Vec<IpAddr>,
}

/// Адреса VPN-серверов: IP как есть, домены — как домены и их адреса, которые служба
/// уже нашла (`net::server_ips`).
pub fn server_addresses(servers: &[String], resolved: &[(String, Vec<IpAddr>)]) -> ServerAddresses {
    let mut out = ServerAddresses::default();
    for s in servers {
        if let Ok(ip) = s.parse::<IpAddr>() {
            out.ips.push(ip);
            continue;
        }
        let host = s.to_ascii_lowercase();
        if zapret::valid_domain(&host) {
            out.domains.push(host);
        }
    }
    out.ips
        .extend(resolved.iter().flat_map(|(_, ips)| ips.iter().copied()));
    out.ips.sort();
    out.ips.dedup();
    out
}

/// IP-список и свои адреса после него, по строке на адрес.
pub(super) fn with_addresses(mut text: String, extra: &[String]) -> String {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for line in extra {
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// Свои адреса игр строками IP-списка: IP и подсети как есть, домены — их адреса
/// через DoH (`net::game_ips`).
async fn game_addresses(hosts: &[String]) -> Vec<String> {
    let (addresses, names): (Vec<&String>, Vec<&String>) =
        hosts.iter().partition(|h| zapret::valid_address(h));
    let names: Vec<String> = names.into_iter().cloned().collect();
    let mut out: Vec<String> = addresses.into_iter().cloned().collect();
    out.extend(
        crate::net::game_ips(&names)
            .await
            .into_iter()
            .map(|ip| ip.to_string()),
    );
    out.sort();
    out.dedup();
    out
}

pub(super) fn with_separator(dir: &Path) -> String {
    let mut s = dir.to_string_lossy().into_owned();
    if !s.ends_with('\\') {
        s.push('\\');
    }
    s
}

/// Запускает winws2. `servers` — адреса VPN-серверов (в гибриде, см.
/// [`server_addresses`]), `interface` — физический интерфейс, если рядом работает TUN.
pub async fn start(
    paths: &Paths,
    plan: &ZapretPlan,
    domains: &[String],
    servers: &ServerAddresses,
    interface: Option<u32>,
    log: &Log,
) -> Result<Winws, ZapretError> {
    if !zapret::valid_id(&plan.strategy) {
        return Err(ZapretError::UnknownStrategy(plan.strategy.clone()));
    }
    let bundle = active_bundle(paths);
    let strategy = scan_strategies(&bundle)
        .0
        .into_iter()
        .find(|s| s.id == plan.strategy)
        .ok_or_else(|| ZapretError::StrategyMissing(plan.strategy.clone()))?;
    let bin = bundle.join("bin");
    verify_code(&bundle).map_err(|e| ZapretError::Damaged(Box::new(e)))?;

    let lists = zapret::user_lists(
        domains,
        &plan.exclude_domains,
        &servers.domains,
        &servers.ips,
    )?;
    let extra = game_addresses(&plan.game_hosts).await;
    // Игровым профилям Flowseal список нужен всегда: они выбирают трафик только по нему.
    let full = plan.ipset || plan.games_only || plan.game_filter != GameFilter::Off;
    prepare_lists(paths, &bundle, &lists, full, &extra)?;
    if strategy.needs_timestamps && plan.tcp_timestamps {
        enable_tcp_timestamps();
    }

    let args = zapret::render(
        &strategy,
        &RenderContext {
            lua: &with_separator(&bundle.join("lua")),
            lists: &with_separator(&paths.zapret_lists),
            game: plan.game_filter,
            youtube_ws: plan.youtube_ws,
            interface,
            games_only: plan.games_only,
            // Флот подбора: план с портом — копия ловит только пробы с него.
            probe_port: (plan.probe_port != 0).then_some(plan.probe_port),
        },
    );
    settle().await;
    let spawn = || {
        // Рабочий каталог — `bin`: оттуда blobs.lua читает фейки.
        let mut cmd = Command::new(bin.join("winws2.exe"));
        cmd.args(&args).current_dir(&bin);
        spawn_supervised(cmd, log, "zapret", None, || false)
    };
    let (child, job) = match spawn().await {
        // Драйвер мог выгружаться после чужого winws2 или неудачной попытки: ещё раз,
        // когда выгрузится. Один повтор — если WinDivert держит другая программа
        // (например, античит игры), ошибка не пройдёт от ожидания.
        Err(ProcessError::ExitedEarly { last, .. }) if windivert_busy(&last) => {
            tracing::warn!("zapret: WinDivert занят, повтор после выгрузки драйвера");
            wait_driver_released(DRIVER_TIMEOUT).await;
            tokio::time::sleep(RETRY_PAUSE).await;
            match spawn().await {
                // Занят и после ожидания — драйвер держит другая программа: без
                // сырого вывода winws2 объясняем, что делать.
                Err(ProcessError::ExitedEarly { last, .. }) if windivert_busy(&last) => {
                    tracing::warn!("zapret: WinDivert остался занят — его держит другая программа");
                    return Err(ZapretError::WinDivertBusy);
                }
                other => other?,
            }
        }
        // cygwin1.dll изредка не инициализируется (адрес, который ей нужен, занят) —
        // процесс умирает без вывода. Следующий запуск получает другую раскладку.
        Err(ProcessError::ExitedEarly { status, .. }) if dll_init_failed(&status) => {
            tracing::warn!(%status, "zapret: winws2 не запустился (cygwin), повтор");
            tokio::time::sleep(Duration::from_millis(300)).await;
            spawn().await?
        }
        other => other?,
    };
    tracing::info!(strategy = %strategy.id, ?interface, youtube_ws = ?plan.youtube_ws, "zapret запущен");
    Ok(Winws {
        child,
        _job: job,
        strategy: strategy.id,
    })
}
