//! Запуск и остановка ядра. Конфиг строится службой из проверенного плана,
//! проверяется самим ядром, живёт на диске только до старта ядра (в каталоге,
//! доступном лишь SYSTEM и администраторам), а процесс ядра помещается в
//! Job Object и не переживает службу.

use crate::dirs::secure_dir;
pub use crate::dirs::Paths;
use crate::net::NetClient;
use crate::wfp::{self, DnsGuard, KillSwitch};
use crate::win::Job;
use kvt_core::compile::{compile, CompileInput, TUN_INTERFACE};
use kvt_core::core_errors::{self, Triggered};
use kvt_core::core_select::CoreKind;
use kvt_core::ipc::{ConnectPlan, ZapretPlan};
use kvt_core::rulesync;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};

mod adapter;
mod checked;
mod error;
mod killswitch;
mod process;
mod recovery;

use adapter::*;
use checked::*;
pub use error::{ConnectError, ProcessError};
use killswitch::*;
pub use process::spawn_supervised;
use process::*;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Сколько ждём после запуска, чтобы поймать мгновенное падение ядра. VPN-ядро
/// отпускается раньше — как только маршрут в интернет пошёл через его TUN.
const STARTUP_GRACE: Duration = Duration::from_secs(2);
/// Как часто во время `STARTUP_GRACE` смотрим, не готов ли процесс.
const READY_POLL: Duration = Duration::from_millis(50);
const LOG_LINES: usize = 200;
/// Сколько байт строки вывода ядра хранить (см. `clip`).
const MAX_LINE: usize = 1024;
/// Адрес, по маршруту к которому видно, куда сейчас идёт интернет: в старый TUN,
/// в новый или в физический адаптер.
const ROUTE_PROBE: std::net::Ipv4Addr = std::net::Ipv4Addr::new(8, 8, 8, 8);
pub type Log = Arc<Mutex<VecDeque<String>>>;

fn recent(log: &Log, n: usize) -> Vec<String> {
    let log = log.lock().map(|l| l.clone()).unwrap_or_default();
    log.iter().rev().take(n).rev().cloned().collect()
}

/// То, что нужно командам без состояния подключения (журналы, сведения о zapret,
/// конфликты): служба отвечает на них, не дожидаясь блокировки, которую держит
/// подключение или установка обновления.
#[derive(Clone)]
pub struct Shared {
    paths: Paths,
    log: Log,
    zapret_pid: Arc<AtomicU32>,
}

impl Shared {
    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    pub fn recent_log(&self, n: usize) -> Vec<String> {
        recent(&self.log, n)
    }

    pub fn zapret_pid(&self) -> Option<u32> {
        Some(self.zapret_pid.load(Ordering::Relaxed)).filter(|&pid| pid != 0)
    }

    /// Стереть отметку kill switch, не дожидаясь блокировки состояния: служба
    /// останавливается штатно, и после запуска закрывать интернет не нужно.
    pub fn forget_kill_switch(&self) {
        clear_marker(&self.paths.run.join(KILL_SWITCH_MARKER));
    }

    /// Дописать SID владельца в отметку kill switch, если она стоит: после сбоя
    /// службы (`restore_kill_switch`) закрытым интернетом управляет включивший.
    /// Отметки нет — ничего не писать: её появление включило бы kill switch после
    /// падения без него. Открывается без права создания: отметку могли стереть
    /// между проверкой и записью (остановка службы не ждёт блокировки состояния),
    /// и новая включила бы kill switch там, где его не было.
    pub fn mark_kill_switch_owner(&self, sid: &str) {
        use std::io::Write as _;
        let marker = self.paths.run.join(KILL_SWITCH_MARKER);
        let written = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&marker)
            .and_then(|mut file| {
                file.write_all(sid.as_bytes())
                    .map_err(std::io::Error::other)
            });
        // `NotFound` — отметку уже стёрли («Отключить», остановка): SID не нужен,
        // и новой записи быть не должно.
        if let Err(e) = written {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(error = %e, "SID владельца kill switch не записан");
            }
        }
    }
}

/// Сработавшее правило ошибок ядра, которое ещё не обработано.
pub type Issues = Arc<Mutex<Option<Triggered>>>;

struct Running {
    child: Child,
    _job: Job,
    /// Какое ядро работает: «Восстановить» на вкладке «Компоненты» не подменяет
    /// файл работающего ядра и `wintun.dll`, пока VPN подключён.
    core: CoreKind,
    /// DNS мимо туннеля закрыт, пока работает ядро (`wfp::DnsGuard`).
    dns_guard: Option<DnsGuard>,
}

/// Файл, который удаляется при выходе из области видимости — в том числе когда
/// запуск брошен на `.await` (отмена подключения).
struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub struct Supervisor {
    paths: Paths,
    running: Option<Running>,
    /// Живёт отдельно от процесса ядра: если ядро упало, блокировка остаётся
    /// до явного «Отключить».
    kill_switch: Option<KillSwitch>,
    /// winws: в гибриде рядом с ядром, в режиме zapret — один. Менять только через
    /// `set_zapret`: его pid читают команды без блокировки (`Shared`).
    zapret: Option<crate::zapret::Winws>,
    zapret_pid: Arc<AtomicU32>,
    /// Флот копий параллельного подбора: каждая ловит только свой исходящий
    /// порт (окно привязывает пробу к нему). Живёт только во время подбора.
    probe_fleet: Vec<crate::zapret::Winws>,
    log: Log,
    issues: Issues,
    /// Последний план подключения — для переподключения по ошибке ядра.
    last_plan: Option<ConnectPlan>,
    /// По ошибке ядра уже переподключались (делается один раз на подключение).
    reconnected: bool,
    /// Конфиги, которые ядро уже приняло: повторно не проверяются.
    checked: CheckedConfigs,
    /// Ядро не смогло настроить IPv6 у адаптера: до перезапуска службы TUN
    /// собирается только с IPv4, чтобы следующие подключения не ждали 15 попыток.
    ipv6_failed: bool,
    /// Ядро завершилось с ошибкой, после которой положено переподключиться:
    /// `exited` положил её в `issues`, `handle_issue` переподключит.
    retry_after_exit: bool,
    /// До какого момента открыт выход тестовому ядру (`open_probe`): окно могло
    /// закрыться, не сказав `ProbeClose`.
    probe_until: Option<Instant>,
    /// SID пользователя, чей kill switch восстановлен после сбоя службы
    /// (`restore_kill_switch`): управлять закрытым интернетом может он.
    restored_owner: Option<String>,
    /// SID пользователя Windows, начавшего текущий запуск: попадает в отметку
    /// kill switch в момент её создания, чтобы сбой службы во время запуска не
    /// оставил восстановленный kill switch без хозяина.
    start_owner: Option<String>,
}

/// Код правила из `presets/core-errors.json`: ядро не может задать адаптеру IPv6.
const TUN_IPV6: &str = "tun_ipv6";

impl Supervisor {
    pub fn new(paths: Paths) -> Self {
        Self {
            paths,
            running: None,
            kill_switch: None,
            zapret: None,
            probe_fleet: Vec::new(),
            zapret_pid: Arc::default(),
            log: Log::default(),
            issues: Issues::default(),
            last_plan: None,
            reconnected: false,
            ipv6_failed: false,
            checked: CheckedConfigs::default(),
            retry_after_exit: false,
            probe_until: None,
            restored_owner: None,
            start_owner: None,
        }
    }

    /// SID пользователя Windows, начинающего подключение или zapret: его
    /// `mark_kill_switch` запишет в отметку kill switch при создании — не должно
    /// быть окна, где отметка уже стоит, а включившего в ней нет (сбой службы в
    /// это окно — и закрытым интернетом управлял бы любой пользователь).
    pub fn set_start_owner(&mut self, sid: &str) {
        self.start_owner = Some(sid.to_owned());
    }

    /// SID пользователя, чей kill switch восстановлен после сбоя службы, — для
    /// `Owner::restored` в pipe: пока интернет закрыт, управлять им может он.
    pub fn restored_owner(&self) -> Option<String> {
        self.restored_owner.clone()
    }

    pub fn recent_log(&self, n: usize) -> Vec<String> {
        recent(&self.log, n)
    }

    /// Для команд без блокировки состояния (см. `Shared`).
    pub fn shared(&self) -> Shared {
        Shared {
            paths: self.paths.clone(),
            log: Arc::clone(&self.log),
            zapret_pid: Arc::clone(&self.zapret_pid),
        }
    }

    fn set_zapret(&mut self, winws: Option<crate::zapret::Winws>) {
        let pid = winws.as_ref().and_then(crate::zapret::Winws::pid);
        self.zapret_pid.store(pid.unwrap_or(0), Ordering::Relaxed);
        self.zapret = winws;
    }

    /// Остановить winws2 и дождаться выхода: следующий запуск не должен застать его
    /// handle WinDivert открытым. `true` — он работал.
    async fn stop_zapret(&mut self) -> bool {
        self.zapret_pid.store(0, Ordering::Relaxed);
        match self.zapret.take() {
            Some(winws) => {
                winws.stop().await;
                true
            }
            None => false,
        }
    }

    /// Запуск или переподключение. При смене сервера с kill switch прежние фильтры
    /// держатся, пока не встанут новые: интернет на это время закрыт, но мимо
    /// туннеля не уходит ни одного пакета. Подуровни WFP у сессий разные, поэтому
    /// два набора фильтров не конфликтуют.
    pub async fn start(&mut self, plan: &ConnectPlan) -> Result<(), ConnectError> {
        self.reconnected = false;
        self.connect(plan).await
    }

    async fn connect(&mut self, plan: &ConnectPlan) -> Result<(), ConnectError> {
        self.last_plan = Some(plan.clone());
        let previous = if plan.kill_switch {
            self.kill_switch.take()
        } else {
            None
        };
        // Прежние фильтры (смена сервера, переподключение, восстановление после сбоя)
        // уже закрывают окно запуска — переходной версии не нужно.
        let held = previous.is_some();
        let result = self.start_inner(plan, held).await;
        if result.is_err() {
            // Ядро не поднялось — zapret без него в гибриде не нужен.
            self.stop_zapret().await;
        }
        if let (true, Some(previous)) = (result.is_err(), previous) {
            if self.kill_switch.is_none() {
                // Защиту включали до переподключения — не снимаем её из-за сбоя.
                self.kill_switch = Some(previous);
                self.mark_kill_switch(true);
                return result.map_err(|e| ConnectError::KillSwitchKept(Box::new(e)));
            }
        }
        result
    }

    async fn start_inner(&mut self, plan: &ConnectPlan, held: bool) -> Result<(), ConnectError> {
        // Адреса имён сервера — через DoH, не DNS провайдера: их получают ядро (само
        // имя не резолвит), маскировщик журналов и (в гибриде) исключения winws.
        hide_server_addresses(&plan.server);
        let endpoints = plan.server.endpoints();
        // `kill_switch_active`: при восстановленной защите (сбой службы) системный
        // DNS не спрашивается вовсе — имя сервера не должно уходить провайдеру.
        let hosts = crate::net::server_ips(
            &endpoints,
            plan.server.port,
            plan.dns.remote_id(),
            self.kill_switch_active(),
        )
        .await;
        kvt_core::redact::add_servers(
            hosts
                .iter()
                .flat_map(|(_, ips)| ips.iter().map(std::net::IpAddr::to_string)),
        );
        let servers = match &plan.zapret {
            Some(_) => crate::zapret::server_addresses(&endpoints, &hosts),
            None => crate::zapret::ServerAddresses::default(),
        };
        self.stop_running().await;
        remove_stale_wintun_devices().await;
        wait_adapter_removed().await;
        plan.routing.validate()?;
        if !crate::win::is_elevated() {
            tracing::error!("служба без прав администратора — TUN не создать");
            return Err(ConnectError::NoRightsTun);
        }
        secure_dir(&self.paths.rules)?;
        secure_dir(&self.paths.run)?;

        // Списки. Все файлы на месте — подключаемся сразу, а новые версии (раз в сутки)
        // качаем в фоне после подключения: применятся при следующем. Раньше первое
        // подключение за день ждало GitHub, а у части провайдеров он медленный.
        // Каких-то файлов нет — качаем сейчас: без них ядро не запустится.
        let files = rulesync::required_files(&plan.routing, plan.core);
        let complete = files
            .iter()
            .all(|f| self.paths.rules.join(&f.local).exists());
        let (background, force) = if complete {
            (files, false)
        } else {
            let http = NetClient::new(kvt_core::netlog::Purpose::Rules)
                .map_err(|e| ConnectError::Net(e.to_string()))?;
            let report = rulesync::sync(&http, &self.paths.rules, &files, unix_now(), false).await;
            for (file, err) in &report.failed {
                tracing::warn!(file, err, "список не обновлён");
            }
            if !report.updated.is_empty() {
                self.checked.forget();
            }
            if let Some(missing) = files
                .iter()
                .find(|f| !self.paths.rules.join(&f.local).exists())
            {
                return Err(ConnectError::RulesMissing(missing.local.to_string()));
            }
            // Прежние версии на месте, но обновить не вышло: повторим через туннель,
            // когда он поднимется.
            let retry: Vec<rulesync::RuleFile> = files
                .iter()
                .filter(|f| report.failed.iter().any(|(n, _)| *n == f.local))
                .cloned()
                .collect();
            (retry, true)
        };

        if let Some(zp) = &plan.zapret {
            // winws — до ядра, пока трафик ещё идёт через физический интерфейс.
            let interface = physical_interface().await;
            let winws = crate::zapret::start(
                &self.paths,
                zp,
                &plan.routing.zapret_hostlist(),
                // И сервер загрузки XHTTP: winws не должен трогать соединения ядра.
                &servers,
                interface,
                &self.log,
            )
            .await?;
            self.set_zapret(Some(winws));
        }

        let rules = self.paths.rules.to_string_lossy().replace('\\', "/");
        let disabled = crate::win::ipv6_disabled_components();
        let ipv6 = kvt_core::compile::ipv6_enabled(disabled) && !self.ipv6_failed;
        if !ipv6 {
            tracing::info!(
                disabled_components = ?disabled,
                failed = self.ipv6_failed,
                "IPv6 у адаптера недоступен: TUN только с IPv4"
            );
        }
        let compiled = compile(
            plan.core,
            &CompileInput {
                server: &plan.server,
                routing: &plan.routing,
                dns: &plan.dns,
                rule_set_dir: &rules,
                ipv6,
                hosts: &hosts,
            },
        )?;
        let config = serde_json::to_vec(&compiled.config)
            .map_err(|e| ConnectError::Config(e.to_string()))?;
        let fingerprint = config_fingerprint(plan.core, &config);

        let spec = CoreSpec::new(plan.core, &self.paths);
        let config_path = self.paths.run.join(spec.config_name);
        // Секреты на диске не задерживаются: файл удаляется, как только ядро его
        // прочитало (или не запустилось), — и когда запуск отменён на полпути.
        let config_file = RemoveOnDrop(config_path);
        std::fs::write(&config_file.0, config).map_err(|e| ConnectError::Config(e.to_string()))?;
        if let Ok(mut issues) = self.issues.lock() {
            *issues = None;
        }
        // Kill switch — с этого момента, а не после подъёма туннеля: рукопожатие ядра
        // и ожидание адаптера длятся секунды, и всё это время трафик приложений
        // иначе идёт напрямую через провайдера. Списки и DoH уже позади (их качает
        // сама служба, и она в разрешённых). `held` — смена сервера или переподключение:
        // прежние фильтры уже держат окно. После адаптера на место переходной встанет
        // полная версия — с разрешением интерфейса TUN, без щели между ними.
        if plan.kill_switch && !held {
            if let Err(e) = self.enable_kill_switch(None) {
                // Защиту обещали, но включить не смогли — не начинаем подключение.
                tracing::error!(error = %e, "kill switch не включился");
                return Err(ConnectError::KillSwitch(Box::new(e)));
            }
        }
        let result = self
            .check_and_spawn(&spec, &config_file.0, fingerprint)
            .await;
        drop(config_file);
        let (child, job) = result?;
        self.running = Some(Running {
            child,
            _job: job,
            core: spec.core,
            dns_guard: None,
        });

        // Ядро уже проверило, что интернет пошёл через его TUN, — адаптер на месте.
        let luid = match self.wait_tun().await {
            Ok(luid) => luid,
            Err(e) => {
                // Туннель не поднялся: остановить ядро, но интернет не открывать —
                // kill switch держит его с момента «Подключить» (fail-closed).
                self.stop_processes().await;
                return Err(e);
            }
        };
        if let Err(e) = self.enable_dns_guard(luid, !ipv6) {
            // Как и с kill switch: не оставляем соединение, у которого DNS уходит мимо.
            // Защита при этом не снимается.
            self.stop_processes().await;
            tracing::error!(error = %e, "DNS мимо туннеля не закрыт");
            return Err(ConnectError::DnsGuard(Box::new(e)));
        }
        if plan.kill_switch {
            if let Err(e) = self.enable_kill_switch(Some(luid)) {
                // Защиту обещали, но включить не смогли — не оставляем «полузащищённое» соединение.
                self.stop_processes().await;
                tracing::error!(error = %e, "kill switch не включился");
                return Err(ConnectError::KillSwitch(Box::new(e)));
            }
        }
        tracing::info!(core = ?plan.core, kill_switch = plan.kill_switch, "подключено");
        if !background.is_empty() {
            spawn_rules_sync(
                self.paths.rules.clone(),
                background,
                force,
                self.checked.clone(),
            );
        }
        Ok(())
    }

    /// VPN-ядро сейчас работает.
    pub fn vpn_running(&self) -> bool {
        self.running.is_some()
    }

    /// Какое ядро сейчас работает (`None` — VPN не подключён). Для «Восстановить»
    /// на вкладке «Компоненты»: файл работающего ядра занят и не подменяется.
    pub fn running_core(&self) -> Option<CoreKind> {
        self.running.as_ref().map(|r| r.core)
    }

    /// Ждёт интерфейс TUN. Он появляется не мгновенно после старта ядра: Wintun сам
    /// ждёт устройство до 15 с. Ждём дольше, но не дольше, чем живёт ядро.
    async fn wait_tun(&mut self) -> Result<u64, ConnectError> {
        for _ in 0..200 {
            if let Some(luid) = wfp::interface_luid(TUN_INTERFACE) {
                return Ok(luid);
            }
            let exited = self
                .running
                .as_mut()
                .is_none_or(|r| matches!(r.child.try_wait(), Ok(Some(_))));
            if exited {
                let last = self.recent_log(1).pop().unwrap_or_default();
                return Err(ConnectError::CoreStopped(last));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(ConnectError::TunTimeout)
    }

    async fn check_and_spawn(
        &self,
        spec: &CoreSpec,
        config: &Path,
        fingerprint: u64,
    ) -> Result<(Child, Job), ConnectError> {
        let start = std::time::Instant::now();
        if !self.checked.contains(fingerprint) {
            let check = Command::new(&spec.exe)
                .args(spec.check_args(config))
                .envs(spec.env.clone())
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .await
                .map_err(|e| ProcessError::Spawn {
                    what: spec.exe.display().to_string(),
                    cause: e.to_string(),
                })?;
            if !check.status.success() {
                let text =
                    String::from_utf8_lossy(&[check.stdout, check.stderr].concat()).into_owned();
                let detail = tail(&kvt_core::redact::text(&text), 3);
                tracing::error!(%detail, "ядро отвергло конфигурацию");
                return Err(ConnectError::CoreRejected(detail));
            }
            self.checked.remember(fingerprint);
        }
        let checked = start.elapsed();
        let mut cmd = Command::new(&spec.exe);
        cmd.args(spec.run_args(config))
            .envs(spec.env.clone())
            .current_dir(&self.paths.run);
        // Готово, когда интернет пошёл через новый TUN. Если адаптер остался от
        // прежнего ядра (уборка не удалась), по маршруту этого не понять — тогда
        // ждём весь `STARTUP_GRACE`, как раньше.
        let fresh = wfp::interface_luid(TUN_INTERFACE).is_none();
        let spawned = spawn_supervised(
            cmd,
            &self.log,
            kvt_core::i18n::tr("ядро", "core"),
            Some((spec.core, Arc::clone(&self.issues))),
            move || fresh && route_through_tun(),
        )
        .await;
        if spawned.is_ok() {
            tracing::info!(
                check_ms = checked.as_millis() as u64,
                start_ms = (start.elapsed() - checked).as_millis() as u64,
                "ядро запущено"
            );
        }
        Ok(spawned?)
    }

    /// Только zapret, без VPN: winws на всех интерфейсах.
    pub async fn start_zapret(&mut self, plan: &ZapretPlan) -> Result<String, ConnectError> {
        self.stop().await;
        if !crate::win::is_elevated() {
            return Err(ConnectError::NoRightsZapret);
        }
        let winws = crate::zapret::start(
            &self.paths,
            plan,
            &plan.domains,
            &crate::zapret::ServerAddresses::default(),
            None,
            &self.log,
        )
        .await?;
        let strategy = winws.strategy.clone();
        self.set_zapret(Some(winws));
        Ok(strategy)
    }

    /// Флот копий параллельного подбора (`ZapretProbeStart`): каждая копия —
    /// план с исходящим портом, winws2 ловит только пробы окна с него. Статус
    /// службы не меняется — окно само знает, что идёт подбор.
    pub async fn start_probe_fleet(&mut self, plans: &[ZapretPlan]) -> Result<(), ConnectError> {
        if !crate::win::is_elevated() {
            return Err(ConnectError::NoRightsZapret);
        }
        for plan in plans {
            let winws = crate::zapret::start(
                &self.paths,
                plan,
                &plan.domains,
                &crate::zapret::ServerAddresses::default(),
                None,
                &self.log,
            )
            .await?;
            tracing::info!(strategy = %winws.strategy, port = plan.probe_port, "копия флота запущена");
            self.probe_fleet.push(winws);
        }
        Ok(())
    }

    /// Остановить флот (`ZapretProbeStop`, отмена, «Отключить») и дождаться
    /// выгрузки WinDivert: следующая партия не споткнётся о FWP_E_IN_USE.
    pub async fn stop_probe_fleet(&mut self) {
        let fleet = std::mem::take(&mut self.probe_fleet);
        if !fleet.is_empty() {
            for winws in fleet {
                winws.stop().await;
            }
            crate::zapret::settle().await;
            tracing::info!("флот подбора остановлен");
        }
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    pub fn zapret_pid(&self) -> Option<u32> {
        self.zapret.as_ref().and_then(|z| z.pid())
    }

    /// Всё остановить и выключить kill switch: «Отключить», отмена, выход службы.
    /// Отметка стирается и тогда, когда kill switch уже снят: отмена переподключения
    /// бросает прежний kill switch вместе с недоделанным запуском.
    pub async fn stop(&mut self) {
        self.stop_running().await;
        self.mark_kill_switch(false);
    }

    /// Остановка внутри запуска. Прежний kill switch при переподключении держит
    /// `connect`, и его отметка остаётся.
    async fn stop_running(&mut self) {
        self.stop_processes().await;
        if self.kill_switch.take().is_some() {
            self.mark_kill_switch(false);
            tracing::info!("kill switch выключен");
        }
    }

    /// Остановить ядро и zapret, не трогая kill switch. Неудача на пути подключения
    /// не открывает интернет: с включённым kill switch он закрыт с момента
    /// «Подключить» и остаётся закрытым до «Отключить» или другой команды окна.
    async fn stop_processes(&mut self) {
        if let Some(mut running) = self.running.take() {
            let _ = running.child.kill().await;
            tracing::info!("ядро остановлено");
        }
        // Флот подбора живёт только во время него, но «Отключить» или выход
        // службы не должны оставлять копии перехватчиками проб.
        self.stop_probe_fleet().await;
        if self.stop_zapret().await {
            tracing::info!("zapret остановлен");
        }
        // Правило ошибок прежнего ядра не должно переподключить то, что остановлено.
        if let Ok(mut issues) = self.issues.lock() {
            *issues = None;
        }
        self.retry_after_exit = false;
    }
}

/// Адрес сервера — маскировщику журналов до запуска ядра: в строках ядра его не
/// придётся угадывать. Сервер загрузки XHTTP (`downloadSettings`) скрывается так же;
/// IP имён добавляются, когда их найдёт `net::server_ips`, а прежние — сразу.
///
/// Адреса только добавляются: прежнее ядро ещё допишет строки о прежнем сервере.
fn hide_server_addresses(server: &kvt_core::Server) {
    let endpoints = server.endpoints();
    kvt_core::redact::add_servers(&endpoints);
    kvt_core::redact::set_secrets(server.secrets());
    for host in &endpoints {
        kvt_core::redact::add_servers(
            crate::net::known_ips(host)
                .iter()
                .map(std::net::IpAddr::to_string),
        );
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Обновление списков после подключения: сначала напрямую мимо TUN, при неудаче —
/// через туннель. Ядро уже работает на прежних версиях; новые применятся при
/// следующем подключении. `force` — повтор того, что не скачалось перед
/// подключением; иначе качается только то, чему подошёл срок (раз в сутки).
fn spawn_rules_sync(
    dir: PathBuf,
    files: Vec<rulesync::RuleFile>,
    force: bool,
    checked: CheckedConfigs,
) {
    tokio::spawn(async move {
        // Даём TUN и маршрутам подняться.
        tokio::time::sleep(Duration::from_secs(5)).await;
        let Ok(http) = NetClient::new(kvt_core::netlog::Purpose::Rules) else {
            return;
        };
        let http = http.with_tunnel_fallback();
        let report = rulesync::sync(&http, &dir, &files, unix_now(), force).await;
        for (file, err) in &report.failed {
            tracing::warn!(file, err, "список не обновился после подключения");
        }
        for file in &report.updated {
            tracing::info!(file, "список обновлён после подключения");
        }
        if !report.updated.is_empty() {
            checked.forget();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn supervisor() -> Supervisor {
        let tmp = std::env::temp_dir().join("kvt-supervisor-test");
        Supervisor::new(Paths {
            cores: tmp.clone(),
            rules: tmp.clone(),
            run: tmp.clone(),
            zapret: tmp.clone(),
            zapret_lists: tmp.clone(),
            zapret_update: tmp,
        })
    }

    /// Ядро завершилось с ошибкой, после которой положено переподключиться:
    /// `Status` переподключение не делает и правило не съедает — его делает
    /// отдельная задача, а «Отключить» стирает правило, и переподключаться нечего.
    #[tokio::test]
    async fn reconnect_waits_for_its_task_and_disconnect_drops_it() {
        let mut sup = supervisor();
        *sup.issues.lock().unwrap() = Some(Triggered {
            code: "wintun_busy".into(),
            text: "адаптер занят".into(),
            action: core_errors::Action::Reconnect,
        });
        sup.retry_after_exit = true;
        assert!(sup.reconnect_pending());
        assert_eq!(sup.handle_issue(false).await, None);
        assert!(
            sup.reconnect_pending(),
            "правило должно дождаться переподключения"
        );

        sup.stop().await;
        assert!(!sup.reconnect_pending());
        assert_eq!(sup.handle_issue(true).await, None);
    }

    /// Отметка kill switch создаётся сразу с SID включившего: не должно быть
    /// окна, где отметка уже стоит, а хозяина в ней нет — запуск идёт десятки
    /// секунд, сбой службы в это окно, и восстановленным kill switch управлял
    /// бы любой локальный пользователь.
    #[tokio::test]
    async fn kill_switch_marker_is_created_with_owner_sid() {
        let tmp = std::env::temp_dir().join("kvt-supervisor-marker-test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let mut sup = Supervisor::new(Paths {
            cores: tmp.clone(),
            rules: tmp.clone(),
            run: tmp.clone(),
            zapret: tmp.clone(),
            zapret_lists: tmp.clone(),
            zapret_update: tmp.clone(),
        });
        sup.set_start_owner("S-1-5-21-1");
        sup.mark_kill_switch(true);
        let marker = tmp.join(KILL_SWITCH_MARKER);
        assert_eq!(
            std::fs::read_to_string(&marker).unwrap_or_default().trim(),
            "S-1-5-21-1",
            "SID — в момент создания отметки, не после запуска"
        );
        // Переподключение (отметка уже есть) не стирает SID.
        sup.mark_kill_switch(true);
        assert_eq!(
            std::fs::read_to_string(&marker).unwrap_or_default().trim(),
            "S-1-5-21-1"
        );
        // «Отключить» стирает отметку вместе с сеансом.
        sup.stop().await;
        assert!(!marker.exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// pid winws для команд без блокировки: нет winws — нет pid.
    #[test]
    fn shared_has_no_zapret_pid_without_winws() {
        let sup = supervisor();
        assert_eq!(sup.shared().zapret_pid(), None);
        assert!(sup.shared().recent_log(10).is_empty());
    }
}
