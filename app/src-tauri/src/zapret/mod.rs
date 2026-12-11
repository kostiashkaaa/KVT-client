//! zapret в приложении: выбор стратегии, проверка, автоподбор, диагностика и
//! обслуживание комплекта.
//!
//! Стратегии, конфликты и комплект знает служба (он лежит рядом с ней). Проверка
//! идёт отсюда: служба запускает winws2, а приложение проверяет цели (`targets`:
//! Discord и YouTube, как у Flowseal, или игровые платформы и хостинги в режиме
//! «Только для игр») обычными запросами — TLS 1.2 и TLS 1.3, как
//! `test zapret.ps1`, плюс загрузки больше 32 КБ, чтобы поймать заморозку после
//! первых 16–20 КБ. Цели — публичные сервисы, а не VPN-серверы, поэтому
//! NetGovernor здесь не нужен: столько же соединений открывает одна вкладка YouTube.

use crate::troubleshoot::{Step, StepState, Tone};
use crate::{connect_current, query_status, service_client, watchdog, AppState};
use kvt_core::i18n::tr;
use kvt_core::ipc::{
    Conflict, MaintenanceReport, Request, Response, ServiceStatus, ZapretInfo, ZapretPlan,
};
use kvt_core::trf;
use kvt_core::zapret::{GameFilter, Release, Strategy, YoutubeWs};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::os::windows::process::CommandExt as _;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};

mod autoselect;
mod check;
mod diagnose;
mod error;
mod probe;
mod targets;
mod watch;

// Команды окна (`generate_handler!` в main.rs) и то, что зовут трей и профили сетей,
// доступны как `zapret::…`, как до разбиения на модули.
pub use autoselect::*;
pub use check::*;
pub use diagnose::*;
pub use error::ZapretError;
pub use targets::CheckKind;
pub use watch::*;

/// Стратегия по умолчанию — основная у Flowseal.
pub const DEFAULT_STRATEGY: &str = "general";
pub const PROGRESS_EVENT: &str = "zapret-progress";
/// Итог проверки (ручной или автоматической).
pub const CHECK_EVENT: &str = "zapret-check";
/// Автопроверка что-то сделала сама или требует внимания.
pub const AUTO_EVENT: &str = "zapret-auto";

/// Загрузка проходит дальше окна заморозки, если отдала столько.
const DOWNLOAD_ENOUGH: u64 = 32 * 1024;
const TIMEOUT: Duration = Duration::from_secs(6);
const STALL: Duration = Duration::from_secs(4);
/// Сколько проверок можно провалить и считать, что всё работает (одна цель капризничает).
const TOLERANCE: u32 = 2;
/// Автопроверка: раз в полчаса и после смены сети.
const WATCH_INTERVAL: Duration = Duration::from_secs(30 * 60);
/// Ответ GitHub о последнем релизе живёт столько.
const RELEASE_CACHE: Duration = Duration::from_secs(6 * 3600);

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ZapretChoice {
    /// Выбранная вручную стратегия; `None` — основная.
    pub strategy: Option<String>,
    pub game_filter: GameFilter,
    /// Разрешить включать TCP timestamps для стратегий, которые их подделывают (`tcp_ts`).
    pub tcp_timestamps: bool,
    /// Режим YouTube WS: отдельный профиль для загрузки видео (по умолчанию как у Flowseal).
    pub youtube_ws: YoutubeWs,
    /// Итог автоподбора для каждой сети (ключ сети → стратегия).
    pub by_network: HashMap<String, String>,
    /// Обход по IP-списку Flowseal, а не только по доменам.
    pub ipset: bool,
    /// Проверять работу раз в полчаса и после смены сети.
    pub auto_check: bool,
    /// Если стратегия перестала работать — подобрать новую (в режиме «Zapret»).
    pub auto_pick: bool,
    /// Прокси для Telegram Desktop: работает, пока KVT подключён в любом режиме.
    pub telegram: bool,
    /// Путь прокси в «Гибриде»: сначала через VPN или всегда мимо него.
    pub telegram_route: kvt_core::tgproxy::Route,
    /// Линия Flowseal, под которую подобраны `by_network`. В файлах до перехода на 2.x
    /// поля нет (0): подбор был для winws (Flowseal 1.x) и сбрасывается ([`Self::migrate_engine`]).
    #[serde(default)]
    pub engine: u64,
    /// «Только для игр»: winws2 трогает лишь игровой трафик (профили по IP-списку), а
    /// YouTube и Discord идут как есть — например, через VPN на роутере. Проверка и
    /// автоподбор тогда смотрят на игровые платформы и хостинги.
    pub games_only: bool,
    /// Свои адреса серверов игр (домены или IP/подсети) — в IP-список zapret.
    pub game_hosts: Vec<String>,
    /// Итог автоподбора для игр — отдельно: стратегия, лучшая для YouTube, для игр может
    /// быть не лучшей.
    pub games_by_network: HashMap<String, String>,
}

impl Default for ZapretChoice {
    fn default() -> Self {
        Self {
            strategy: None,
            game_filter: GameFilter::Off,
            tcp_timestamps: true,
            youtube_ws: YoutubeWs::default(),
            by_network: HashMap::new(),
            ipset: false,
            auto_check: true,
            auto_pick: true,
            telegram: true,
            telegram_route: kvt_core::tgproxy::Route::default(),
            engine: kvt_core::zapret::ENGINE_MAJOR,
            games_only: false,
            game_hosts: Vec::new(),
            games_by_network: HashMap::new(),
        }
    }
}

impl ZapretChoice {
    /// Подбор стратегий для сетей сделан под прежнюю линию Flowseal: у стратегий 2.x те же
    /// имена, но другие приёмы, так что прежний итог ничего не говорит. Сбрасывается;
    /// `true` — было что сбрасывать (пользователю стоит сказать).
    pub fn migrate_engine(&mut self) -> bool {
        if self.engine >= kvt_core::zapret::ENGINE_MAJOR {
            return false;
        }
        self.engine = kvt_core::zapret::ENGINE_MAJOR;
        let had = !self.by_network.is_empty() || !self.games_by_network.is_empty();
        self.by_network.clear();
        self.games_by_network.clear();
        had
    }

    /// Настройки для «Гибрида»: мимо VPN там идут только YouTube и Discord, игры — через
    /// VPN, где winws2 их не видит. «Только для игр» в нём не действует: без профилей
    /// YouTube и Discord они шли бы напрямую без обхода.
    pub fn for_hybrid(&self) -> Self {
        Self {
            games_only: false,
            ..self.clone()
        }
    }

    /// Выбор, действующий в режиме `mode`: в «Гибриде» — как [`Self::for_hybrid`], потому
    /// что игры там идут через VPN, и работает подбор для сервисов. План подключения
    /// (`build_plan`) делает так же; трей и профили сетей сверяются с этим, а не с
    /// глобальным флагом `games_only`.
    pub fn for_mode(&self, mode: Option<&str>) -> Self {
        if mode == Some("hybrid") {
            self.for_hybrid()
        } else {
            self.clone()
        }
    }

    /// Что проверяют проверка и автоподбор.
    pub fn check_kind(&self) -> CheckKind {
        if self.games_only {
            CheckKind::Games
        } else {
            CheckKind::Services
        }
    }

    /// Итоги автоподбора для текущего режима (для игр — свои).
    pub fn picks(&self) -> &HashMap<String, String> {
        if self.games_only {
            &self.games_by_network
        } else {
            &self.by_network
        }
    }

    pub fn picks_mut(&mut self) -> &mut HashMap<String, String> {
        if self.games_only {
            &mut self.games_by_network
        } else {
            &mut self.by_network
        }
    }

    /// Игровой фильтр с учётом режима: «Только для игр» без него не имеет смысла —
    /// выключенный значит «TCP и UDP».
    pub fn effective_game_filter(&self) -> GameFilter {
        match self.game_filter {
            GameFilter::Off if self.games_only => GameFilter::All,
            other => other,
        }
    }

    /// Стратегия для сети: подобранная для неё, иначе выбранная, иначе основная.
    pub fn strategy_for(&self, network: Option<&str>) -> String {
        network
            .and_then(|k| self.picks().get(k))
            .or(self.strategy.as_ref())
            .cloned()
            .unwrap_or_else(|| DEFAULT_STRATEGY.to_owned())
    }

    /// Только списки Flowseal, своих доменов нет: zapret помогает лишь там, где
    /// блокируют по имени сайта, а в «Гибриде» до него доходят только YouTube и Discord.
    pub fn plan(&self, network: Option<&str>) -> ZapretPlan {
        ZapretPlan {
            strategy: self.strategy_for(network),
            game_filter: self.effective_game_filter(),
            tcp_timestamps: self.tcp_timestamps,
            youtube_ws: self.youtube_ws,
            domains: Vec::new(),
            // winws2 не трогает соединения прокси Telegram: подделка пакетов их рвёт.
            exclude_domains: if self.telegram {
                crate::tgproxy::zapret_exclusions()
            } else {
                Vec::new()
            },
            ipset: self.ipset,
            games_only: self.games_only,
            // Порт подбора ставится отдельно (`pick` во флоте), обычный запуск — 0.
            probe_port: 0,
            // Служба отвергла бы весь запуск из-за одной испорченной строки в настройках.
            game_hosts: self
                .game_hosts
                .iter()
                .filter(|h| kvt_core::zapret::valid_game_host(h))
                .take(kvt_core::zapret::MAX_GAME_HOSTS)
                .cloned()
                .collect(),
        }
    }
}

/// При запуске: подбор стратегий под прежнюю линию Flowseal сбрасывается и сразу
/// сохраняется (иначе сбрасывался бы при каждом запуске). Текст — для уведомления в окне.
pub fn migrate_choice(app: &AppHandle, choice: &mut crate::Choice) -> Option<String> {
    let before = choice.zapret.engine;
    let reset = choice.zapret.migrate_engine();
    if choice.zapret.engine == before {
        return None;
    }
    if let Err(e) = crate::save_choice(app, choice) {
        tracing::warn!(error = %e, "перенос настроек zapret не сохранился");
    }
    reset.then(|| {
        tracing::info!("подбор стратегий zapret сброшен: переход на Flowseal 2.x");
        tr(
            "zapret перешёл на Flowseal 2.0 (zapret2): стратегии, подобранные для сетей, сброшены — автопроверка подберёт их заново.",
            "zapret moved to Flowseal 2.0 (zapret2): strategies picked for networks were reset — the auto-check will pick them again.",
        )
        .to_owned()
    })
}

pub fn network_key(state: &AppState) -> Option<String> {
    state
        .network
        .lock()
        .ok()
        .and_then(|n| n.as_ref().map(|n| n.key.clone()))
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

async fn call(request: Request) -> Result<Response, ZapretError> {
    match service_client::call(request).await? {
        Response::Error { message } => Err(ZapretError::Remote(message)),
        other => Ok(other),
    }
}

/// Статус службы; не ответила — `ZapretError::Service`.
async fn status() -> Result<Option<ServiceStatus>, ZapretError> {
    Ok(query_status().await?)
}

async fn strategies() -> Result<Vec<Strategy>, ZapretError> {
    match call(Request::ZapretStrategies).await? {
        Response::Strategies { strategies } => Ok(strategies),
        _ => Err(ZapretError::Unexpected),
    }
}

async fn conflicts(request: Request) -> Result<Vec<Conflict>, ZapretError> {
    match call(request).await? {
        Response::Conflicts { conflicts } => Ok(conflicts),
        _ => Err(ZapretError::Unexpected),
    }
}

async fn info() -> Result<ZapretInfo, ZapretError> {
    match call(Request::ZapretInfo).await? {
        Response::ZapretInfo(info) => Ok(*info),
        _ => Err(ZapretError::Unexpected),
    }
}

#[tauri::command]
pub async fn zapret_strategies() -> Result<Vec<Strategy>, String> {
    Ok(strategies().await?)
}

#[tauri::command]
pub async fn zapret_conflicts() -> Result<Vec<Conflict>, String> {
    Ok(conflicts(Request::ZapretConflicts).await?)
}

/// Остановить чужие обходы — только по кнопке пользователя.
#[tauri::command]
pub async fn zapret_stop_conflicts() -> Result<Vec<Conflict>, String> {
    Ok(conflicts(Request::StopConflicts).await?)
}

#[tauri::command]
pub async fn zapret_info() -> Result<ZapretInfo, String> {
    Ok(info().await?)
}

/// Последний стабильный релиз Flowseal нашей линии 2.x и, если есть, версия следующей
/// (один запрос к API GitHub, ответ живёт 6 часов).
#[tauri::command]
pub async fn zapret_latest(force: bool, state: State<'_, AppState>) -> Result<Release, String> {
    Ok(latest(force, &state).await?)
}

async fn latest(force: bool, state: &AppState) -> Result<Release, ZapretError> {
    if !force {
        if let Some((at, release)) = state.zapret_release.lock().ok().and_then(|r| r.clone()) {
            if at.elapsed() < RELEASE_CACHE {
                return Ok(release);
            }
        }
    }
    // Запрос к GitHub — под теми же лимитами `NetGovernor`, что остальные запросы
    // окна (С-8 аудита): иначе обновление обходило бы паузы против заморозок ТСПУ.
    // `force` обходит только кэш ответа, а не допуск.
    let host = kvt_core::netlog::host_of(kvt_core::zapret::RELEASES_API);
    crate::fetch::acquire_for(
        &state.governor,
        &host,
        kvt_core::netlog::Purpose::Update,
        Duration::from_secs(30),
    )
    .await
    .map_err(|e| ZapretError::Release(e.to_string()))?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("KVT/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| ZapretError::Release(e.without_url().to_string()))?;
    let start = Instant::now();
    let body = async {
        let bytes = client
            .get(kvt_core::zapret::RELEASES_API)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?
            .bytes()
            .await
            .map_err(|e| e.without_url().to_string())?;
        // Список из 20 релизов — около 150 КБ; больше 2 МБ — не он.
        if bytes.len() > 2 * 1024 * 1024 {
            return Err(tr("слишком большой ответ", "response too large").to_owned());
        }
        Ok(bytes)
    }
    .await;
    {
        use kvt_core::netlog::{self, Origin, Outcome, Purpose, Route};
        let outcome = if body.is_ok() {
            Outcome::Ok
        } else {
            Outcome::Failed
        };
        netlog::record(
            netlog::Event::new(
                Origin::App,
                Purpose::Update,
                &netlog::host_of(kvt_core::zapret::RELEASES_API),
                Route::Direct,
                outcome,
            )
            .ms(start.elapsed())
            .detail(
                body.as_ref()
                    .err()
                    .map_or(tr("версия Flowseal", "Flowseal version"), String::as_str),
            ),
        );
    }
    let body = body.map_err(ZapretError::Release)?;
    let release = kvt_core::zapret::parse_releases(&body)?;
    if let Ok(mut cache) = state.zapret_release.lock() {
        *cache = Some((Instant::now(), release.clone()));
    }
    Ok(release)
}

/// Обновление и переустановка останавливают zapret — после них подключаемся как было.
async fn maintain(app: &AppHandle, request: Request) -> Result<MaintenanceReport, ZapretError> {
    let state = app.state::<AppState>();
    if state.zapret_picking.load(Ordering::SeqCst) {
        return Err(ZapretError::Picking);
    }
    let before = status().await?;
    let report = match call(request).await? {
        Response::Maintenance(report) => *report,
        _ => return Err(ZapretError::Unexpected),
    };
    // Обновлять было нечего — служба ничего не останавливала, VPN не рвём.
    if report.changed
        && matches!(
            before,
            Some(ServiceStatus::Connected { .. } | ServiceStatus::Zapret { .. })
        )
    {
        let _ = connect_current(app, true).await;
    }
    crate::tray::refresh(app).await;
    Ok(report)
}

#[tauri::command]
pub async fn zapret_update(app: AppHandle) -> Result<MaintenanceReport, String> {
    Ok(maintain(&app, Request::ZapretUpdate).await?)
}

#[tauri::command]
pub async fn zapret_repair(app: AppHandle) -> Result<MaintenanceReport, String> {
    Ok(maintain(&app, Request::ZapretRepair).await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kvt_core::ipc::DriverState;

    #[test]
    fn strategy_for_network_wins() {
        let mut c = ZapretChoice::default();
        assert_eq!(c.strategy_for(None), "general");
        c.strategy = Some("general (ALT4)".into());
        assert_eq!(c.strategy_for(Some("home")), "general (ALT4)");
        c.by_network
            .insert("home".into(), "general (FAKE TLS AUTO)".into());
        assert_eq!(c.strategy_for(Some("home")), "general (FAKE TLS AUTO)");
        assert_eq!(c.strategy_for(Some("cafe")), "general (ALT4)");
        assert!(c.tcp_timestamps && c.auto_check && c.auto_pick);
    }

    /// Подбор под Flowseal 1.x сбрасывается один раз; ручной выбор остаётся.
    #[test]
    fn picks_for_the_old_engine_are_reset_once() {
        let mut c: ZapretChoice = serde_json::from_str(
            r#"{"strategy":"general (ALT4)","byNetwork":{"home":"general (ALT2)"}}"#,
        )
        .unwrap();
        assert_eq!(c.engine, 0);
        assert_eq!(c.youtube_ws, YoutubeWs::Disorder);
        assert!(c.migrate_engine());
        assert!(c.by_network.is_empty());
        assert_eq!(c.strategy.as_deref(), Some("general (ALT4)"));
        c.by_network.insert("home".into(), "general (ALT9)".into());
        assert!(!c.migrate_engine());
        assert_eq!(c.by_network.len(), 1);
        // Новый выбор уже под текущую линию; файл без подбора — сбрасывать нечего.
        assert!(!ZapretChoice::default().migrate_engine());
        let mut empty: ZapretChoice = serde_json::from_str("{}").unwrap();
        assert!(!empty.migrate_engine());
        assert_eq!(empty.engine, kvt_core::zapret::ENGINE_MAJOR);
        // Режим YouTube WS доходит до службы.
        c.youtube_ws = YoutubeWs::Off;
        assert_eq!(c.plan(None).youtube_ws, YoutubeWs::Off);
    }

    /// Свои домены из прежних версий в settings.json не ломают выбор и в zapret
    /// не попадают: остаются только списки Flowseal.
    #[test]
    fn old_user_domains_are_ignored() {
        let c: ZapretChoice = serde_json::from_str(
            r#"{"strategy":"general (ALT4)","userDomains":["twitch.tv"],"excludeDomains":["bank.ru"],"telegram":false}"#,
        )
        .unwrap();
        assert_eq!(c.strategy.as_deref(), Some("general (ALT4)"));
        let p = c.plan(None);
        assert!(p.domains.is_empty());
        assert!(p.exclude_domains.is_empty());
    }

    /// С прокси Telegram winws2 не трогает его соединения.
    #[test]
    fn telegram_proxy_is_excluded_from_zapret() {
        let c = ZapretChoice::default();
        assert!(c.telegram);
        let p = c.plan(None);
        assert!(p.exclude_domains.contains(&"web.telegram.org".to_owned()));
        assert!(p.exclude_domains.iter().any(|d| d.ends_with(".co.uk")));
        assert!(p
            .exclude_domains
            .iter()
            .all(|d| kvt_core::zapret::valid_domain(d)));
    }

    const MAX_SCORE: u32 = 13;

    fn check(passed: u32) -> Check {
        Check {
            kind: CheckKind::Services,
            targets: Vec::new(),
            downloads: Vec::new(),
            passed,
            max: MAX_SCORE,
            latency_ms: 100,
        }
    }

    /// «Только для игр»: свой подбор для сетей, игровой фильтр не бывает выключен, в
    /// службу уходят только правильные свои адреса.
    #[test]
    fn games_only_has_its_own_picks_and_filter() {
        let mut c = ZapretChoice::default();
        c.by_network.insert("home".into(), "general (ALT4)".into());
        c.games_only = true;
        assert_eq!(c.check_kind(), CheckKind::Games);
        assert_eq!(c.strategy_for(Some("home")), "general");
        c.picks_mut().insert("home".into(), "general (ALT9)".into());
        assert_eq!(c.strategy_for(Some("home")), "general (ALT9)");
        assert_eq!(c.by_network["home"], "general (ALT4)");
        // «Гибрид» обходит YouTube и Discord как обычно, со стратегией для них.
        let hybrid = c.for_hybrid().plan(Some("home"));
        assert!(!hybrid.games_only);
        assert_eq!(hybrid.strategy, "general (ALT4)");
        assert_eq!(hybrid.game_filter, GameFilter::Off);
        c.game_hosts = vec![
            "eu.game.example.com".into(),
            "1.2.3.0/24".into(),
            "0.0.0.0/0".into(),
            "bad\nhost".into(),
        ];
        let p = c.plan(Some("home"));
        assert!(p.games_only);
        assert_eq!(p.game_filter, GameFilter::All);
        assert_eq!(p.game_hosts, ["eu.game.example.com", "1.2.3.0/24"]);
        c.game_filter = GameFilter::Udp;
        assert_eq!(c.plan(None).game_filter, GameFilter::Udp);
        c.games_only = false;
        c.game_filter = GameFilter::Off;
        assert_eq!(c.plan(None).game_filter, GameFilter::Off);
        // Сброс подбора при смене линии Flowseal касается и подбора для игр.
        c.engine = 0;
        assert!(c.migrate_engine());
        assert!(c.games_by_network.is_empty());
    }

    /// «Гибрид» работает со стратегиями для сервисов даже при включённом «Только для
    /// игр»: трей и профили сетей сверяются с этим (`for_mode`).
    #[test]
    fn hybrid_mode_uses_service_picks_even_with_games_only() {
        let mut c = ZapretChoice {
            games_only: true,
            ..Default::default()
        };
        c.by_network.insert("home".into(), "general (ALT4)".into());
        c.games_by_network
            .insert("home".into(), "general (ALT9)".into());
        let hybrid = c.for_mode(Some("hybrid"));
        assert_eq!(hybrid.strategy_for(Some("home")), "general (ALT4)");
        assert!(!hybrid.games_only);
        assert_eq!(
            c.for_mode(Some("zapret")).strategy_for(Some("home")),
            "general (ALT9)"
        );
        assert_eq!(
            c.for_mode(None).strategy_for(Some("home")),
            "general (ALT9)"
        );
    }

    #[test]
    fn health_threshold() {
        assert!(check(MAX_SCORE).healthy());
        assert!(check(MAX_SCORE - 2).healthy());
        assert!(!check(MAX_SCORE - 3).healthy());
    }

    /// Выбор между равными: больше прошедших проб, при равенстве — меньше задержка
    /// (сравнение из автоподбора — флот и очередь сводят итоги к этому кортежу).
    #[test]
    fn best_prefers_more_passed_then_lower_latency() {
        let better = |a: &Check, b: &Check| {
            (a.passed, std::cmp::Reverse(a.latency_ms))
                > (b.passed, std::cmp::Reverse(b.latency_ms))
        };
        let mut slow = check(10);
        slow.latency_ms = 900;
        assert!(better(&check(10), &slow));
        assert!(better(&check(11), &check(10)));
        assert!(!better(&slow, &check(10)));
    }

    fn info(ok: bool) -> ZapretInfo {
        ZapretInfo {
            version: "2.0.0".into(),
            bundled_version: "2.0.0".into(),
            updated: false,
            ok,
            problem: (!ok).then(|| "файл winws2.exe изменён".into()),
            strategies: if ok { 24 } else { 0 },
            rejected: vec![],
            driver: DriverState::Running,
        }
    }

    fn healthy_facts() -> ZapretFacts {
        ZapretFacts {
            service: Some(ServiceStatus::Zapret {
                strategy: "general (ALT4)".into(),
            }),
            info: Some(info(true)),
            running: Some("general (ALT4)".into()),
            timestamps_allowed: true,
            timestamps_enabled: Some(true),
            check: Some(check(MAX_SCORE)),
            ..Default::default()
        }
    }

    #[test]
    fn healthy_zapret() {
        let d = conclude(&healthy_facts());
        assert_eq!(d.tone, Tone::Ok);
        assert_eq!(d.fix, None);
        assert!(d.steps.iter().all(|s| s.state == StepState::Ok));
    }

    #[test]
    fn broken_files_suggest_repair() {
        let mut f = healthy_facts();
        f.info = Some(info(false));
        let d = conclude(&f);
        assert_eq!(d.fix, Some(ZapretFix::Repair));
        assert_eq!(d.title, "Файлы zapret повреждены");
    }

    #[test]
    fn crashed_winws_suggests_repair() {
        let mut f = healthy_facts();
        f.service = Some(ServiceStatus::Failed {
            reason: "zapret остановился (exit code: 1)".into(),
            blocked: false,
        });
        f.running = None;
        assert_eq!(conclude(&f).fix, Some(ZapretFix::Repair));
    }

    #[test]
    fn conflicts_come_first() {
        let mut f = healthy_facts();
        f.conflicts = vec![Conflict {
            service: true,
            name: "GoodbyeDPI".into(),
        }];
        f.check = Some(check(0));
        assert_eq!(conclude(&f).fix, Some(ZapretFix::StopConflicts));
    }

    #[test]
    fn disabled_zapret_offers_enable() {
        let mut f = healthy_facts();
        f.service = Some(ServiceStatus::Disconnected);
        f.running = None;
        assert_eq!(conclude(&f).fix, Some(ZapretFix::Enable));
    }

    #[test]
    fn failing_strategy_with_timestamps_off() {
        let mut f = healthy_facts();
        f.check = Some(check(3));
        f.needs_timestamps = true;
        f.timestamps_enabled = Some(false);
        assert_eq!(conclude(&f).fix, Some(ZapretFix::AllowTimestamps));
        f.needs_timestamps = false;
        let d = conclude(&f);
        assert_eq!(d.fix, Some(ZapretFix::Autoselect));
        assert!(d.detail.contains("ALT4"));
    }

    #[test]
    fn interferer_is_named() {
        let mut f = healthy_facts();
        f.check = Some(check(2));
        f.interferers = vec!["Killer Network Service — конфликтует с zapret".into()];
        let d = conclude(&f);
        assert!(d.detail.contains("Killer"));
        assert_eq!(d.fix, Some(ZapretFix::Autoselect));
    }

    /// Цели из этой сети: `cargo test -p kvt-app real_zapret_targets -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "ходит на Discord, YouTube, игровые платформы и хостинги"]
    async fn real_zapret_targets() {
        for kind in [CheckKind::Services, CheckKind::Games] {
            let c = measure(kind).await;
            println!("{kind:?}: {} из {}, {} мс", c.passed, c.max, c.latency_ms);
            for t in &c.targets {
                println!("{:28} TLS1.3 {:?} TLS1.2 {:?}", t.name, t.tls13, t.tls12);
            }
            for d in &c.downloads {
                println!("{:28} загрузка: {}", d.name, d.ok);
            }
        }
    }

    /// Последний релиз Flowseal нашей линии: `cargo test -p kvt-app real_flowseal_release -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "ходит в API GitHub"]
    async fn real_flowseal_release() {
        let body = reqwest::Client::builder()
            .user_agent("KVT-test")
            .build()
            .unwrap()
            .get(kvt_core::zapret::RELEASES_API)
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        let r = kvt_core::zapret::parse_releases(&body).unwrap();
        println!("{r:?}");
        assert!(kvt_core::zapret::valid_version(&r.version));
        assert!(r
            .version
            .starts_with(&format!("{}.", kvt_core::zapret::ENGINE_MAJOR)));
    }
}
