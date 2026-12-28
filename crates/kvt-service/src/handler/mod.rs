//! Обработка команд. Не зависит от транспорта (pipe), поэтому покрыта тестами.

mod zapret;

pub use zapret::{fetch_zapret_update, install_zapret};
use zapret::{invalid_zapret, probe_start, start_zapret};

use crate::session::Session;
use crate::supervisor::{Shared, Supervisor};
use kvt_core::core_select::CoreKind;
use kvt_core::ipc::{ConnectPlan, Request, Response, ServiceStatus, PROTOCOL_VERSION};

pub struct State {
    supervisor: Supervisor,
    status: ServiceStatus,
    /// Время и трафик с «Подключить»; `None` — ничего не запущено.
    session: Option<Session>,
}

impl State {
    pub fn new(supervisor: Supervisor) -> Self {
        // Kill switch восстановлен после сбоя службы (`restore_kill_switch`). Причину
        // пишет `status_response`: язык окна служба узнаёт только из Hello.
        let status = if supervisor.kill_switch_active() {
            ServiceStatus::Failed {
                reason: String::new(),
                blocked: true,
            }
        } else {
            ServiceStatus::Disconnected
        };
        Self {
            supervisor,
            status,
            session: None,
        }
    }

    /// Актуальный статус: если ядро упало само или в его журнале сработало
    /// правило ошибок, это видно сразу. Переподключение по ошибке (`reconnect`)
    /// идёт секунды — его делает только `reconnect_or_cancel`.
    async fn refresh(&mut self, reconnect: bool) {
        let reason = match self.supervisor.exited() {
            Some(reason) => Some(reason),
            None => self.supervisor.handle_issue(reconnect).await,
        };
        if let Some(mut reason) = reason {
            let blocked = self.supervisor.kill_switch_active();
            if blocked {
                reason.push_str(kvt_core::i18n::tr(
                    " Kill switch держит интернет закрытым — нажмите «Отключить» или подключитесь заново.",
                    " The kill switch is keeping the internet blocked — press “Disconnect” or connect again.",
                ));
            }
            self.failed(reason, blocked);
        }
    }

    /// Сеанс кончился ошибкой: статус `Failed`, сеанс закрыт. Без kill switch
    /// журнал сеанса стирается: такой статус `access::busy` считает свободным, и
    /// хосты VPN-серверов из журнала мог бы прочитать любой локальный пользователь
    /// (`NetLog`). С kill switch интернет закрыт, статус «занят» — владелец ищет
    /// причину в журнале, и сотрёт его обычное «Отключить» (`abort`/`Disconnect`).
    fn failed(&mut self, reason: String, blocked: bool) {
        if !blocked {
            kvt_core::netlog::clear();
        }
        self.status = ServiceStatus::Failed { reason, blocked };
        self.session = None;
    }

    /// Работает VPN или zapret (или идёт переподключение) — сеанс продолжается.
    fn active(&self) -> bool {
        matches!(
            self.status,
            ServiceStatus::Connected { .. }
                | ServiceStatus::Zapret { .. }
                | ServiceStatus::Connecting
        )
    }

    /// Перед запуском: при работающем сеансе — дочитать счётчики прежнего
    /// адаптера (сейчас ядро его удалит), иначе начать новый сеанс.
    fn begin(&mut self) {
        let active = self.active();
        match self.session.as_mut() {
            Some(session) if active => session.sample(),
            _ => self.session = Some(Session::new()),
        }
    }

    pub fn status_response(&mut self) -> Response {
        let active = self.active();
        let session = match self.session.as_mut() {
            Some(session) if active => {
                session.sample();
                Some(session.info())
            }
            _ => None,
        };
        let mut status = self.status.clone();
        // Фактический kill switch — из supervisor: настройка применяется при
        // переподключении, а прямые пробы окна смотрят на реальность, не на выбор.
        if let ServiceStatus::Connected { kill_switch, .. } = &mut status {
            *kill_switch = self.supervisor.kill_switch_active();
        }
        if let ServiceStatus::Failed {
            reason,
            blocked: true,
        } = &mut status
        {
            if reason.is_empty() {
                *reason = kvt_core::i18n::tr(
                    "Служба KVT перезапустилась после сбоя. Kill switch держит интернет закрытым — подключитесь заново или нажмите «Отключить».",
                    "The KVT service restarted after a failure. The kill switch is keeping the internet blocked — connect again or press “Disconnect”.",
                )
                .into();
            }
        }
        Response::Status { status, session }
    }

    pub async fn shutdown(&mut self) {
        self.supervisor.stop().await;
        // Драйвер WinDivert не выгружается сам после выхода winws2 и не даёт
        // установщику заменить WinDivert64.sys — останавливаем его при выходе службы.
        let paths = self.supervisor.paths().clone();
        match tokio::task::spawn_blocking(move || crate::zapret::remove_driver_if_unused(&paths))
            .await
        {
            Ok(Ok(())) => tracing::info!("драйвер WinDivert выгружен"),
            Ok(Err(e)) => tracing::warn!(error = %e, "драйвер WinDivert не выгружен"),
            Err(_) => tracing::warn!("выгрузка драйвера WinDivert прервана"),
        }
    }

    pub fn shared(&self) -> Shared {
        self.supervisor.shared()
    }

    pub fn status(&self) -> &ServiceStatus {
        &self.status
    }

    /// Ядро, которое работает сейчас: «Восстановить» на вкладке «Компоненты» не
    /// подменяет его файл и `wintun.dll`, пока ядро запущено.
    pub fn running_core(&self) -> Option<CoreKind> {
        self.supervisor.running_core()
    }

    #[cfg(test)]
    pub(crate) fn with_status(mut self, status: ServiceStatus) -> Self {
        self.status = status;
        self
    }

    /// Ядро сообщило об ошибке, после которой положено переподключиться.
    pub fn reconnect_pending(&self) -> bool {
        self.supervisor.reconnect_pending()
    }

    /// SID пользователя Windows, начавшего запуск: его supervisor запишет в
    /// отметку kill switch в момент создания — если служба упадёт во время
    /// запуска, восстановленным kill switch сможет управлять только включивший.
    pub fn set_start_owner(&mut self, sid: &str) {
        self.supervisor.set_start_owner(sid);
    }

    /// Закрыть адреса, открытые тестовому ядру, если их срок вышел: вызывается и
    /// фоновым таймером (`pipe::serve`), а не только командой «Статус».
    pub fn expire_probe(&mut self) {
        self.supervisor.expire_probe();
    }

    /// Всё остановлено по «Отключить», прервавшему запуск или переподключение.
    async fn abort(&mut self) {
        tracing::info!("подключение отменено");
        self.supervisor.stop().await;
        self.status = ServiceStatus::Disconnected;
        self.session = None;
        // Сеанс кончился — журнал его запросов больше не нужен, а после
        // «Отключить» статус не занят и читать журнал мог бы любой пользователь.
        kvt_core::netlog::clear();
    }
}

/// Ответ о несовпадении версий окна и службы. `pipe` отдаёт его же на любую
/// команду, пришедшую до принятого «Hello»: версия протокола сверяется только
/// в приветствии.
pub fn version_error() -> Response {
    Response::Error {
        message: kvt_core::i18n::tr(
            "Окно KVT и служба разных версий. Переустановите KVT — они обновятся вместе.",
            "The KVT window and service are different versions. Reinstall KVT so they update together.",
        )
        .into(),
    }
}

/// Ответ на Hello: сверка версии протокола, состояние не нужно.
pub fn hello(request: &Request) -> Response {
    match request {
        Request::Hello {
            protocol_version,
            lang,
        } if *protocol_version == PROTOCOL_VERSION => {
            // Тексты для окна — на его языке. Клиент у службы один (kvt.exe).
            kvt_core::i18n::set(*lang);
            Response::Hello {
                protocol_version: PROTOCOL_VERSION,
                service_version: env!("CARGO_PKG_VERSION").to_owned(),
            }
        }
        _ => version_error(),
    }
}

/// Команды, которым не нужно состояние подключения: служба отвечает на них сразу, не
/// дожидаясь блокировки, которую держит «Подключить» (качает списки, ждёт адаптер)
/// или установка обновления zapret. Иначе журнал, меню трея, проверка страницы входа
/// и экспорт диагностики висели бы всё это время. `Err` — команде нужно состояние.
pub async fn stateless(shared: &Shared, request: Request) -> Result<Response, Request> {
    let response = match request {
        request @ Request::Hello { .. } => hello(&request),
        Request::Ping { targets, doh } => crate::net::ping(targets, &doh).await,
        Request::NetLog => Response::NetLog {
            events: kvt_core::netlog::snapshot(),
        },
        Request::ServiceLog => fit_service_log(
            crate::logging::tail(),
            kvt_core::redact::text(&shared.recent_log(200).join("\n")),
        ),
        Request::CaptiveCheck => Response::Captive {
            state: crate::net::captive_check().await,
        },
        Request::ZapretStrategies => Response::Strategies {
            strategies: crate::zapret::strategies(shared.paths()),
        },
        Request::ComponentsStatus => {
            // Хэши ~130 МБ — не на потоке обработки.
            let paths = shared.paths().clone();
            match tokio::task::spawn_blocking(move || crate::components::report(&paths)).await {
                Ok(report) => Response::Components(Box::new(report)),
                Err(_) => Response::Error {
                    message: kvt_core::i18n::tr(
                        "Работа прервалась. Повторите; если не выйдет — сохраните диагностику.",
                        "The work was interrupted. Try again; if it fails, save diagnostics.",
                    )
                    .into(),
                },
            }
        }
        Request::ZapretInfo => {
            // Хэши программ комплекта и запрос к диспетчеру служб — не на потоке обработки.
            let paths = shared.paths().clone();
            match tokio::task::spawn_blocking(move || crate::zapret::info(&paths)).await {
                Ok(info) => Response::ZapretInfo(Box::new(info)),
                Err(_) => Response::Error {
                    message: crate::zapret::interrupted(),
                },
            }
        }
        Request::ZapretConflicts => {
            // tasklist работает секунды — не держим поток обработки.
            let shared = shared.clone();
            let found = tokio::task::spawn_blocking(move || {
                crate::zapret::conflicts(shared.paths(), shared.zapret_pid())
            })
            .await
            .unwrap_or_default();
            Response::Conflicts {
                conflicts: found.into_iter().map(|(c, _)| c).collect(),
            }
        }
        Request::AuditFix(fix) => {
            // PowerShell и sc.exe работают секунды — не держим поток обработки.
            match tokio::task::spawn_blocking(move || crate::audit::fix(&fix)).await {
                Ok(Ok(())) => Response::Ok,
                Ok(Err(e)) => Response::Error {
                    message: e.to_string(),
                },
                Err(_) => Response::Error {
                    message: kvt_core::i18n::tr(
                        "Исправление прервалось. Повторите; если не выйдет — сохраните диагностику.",
                        "The fix was interrupted. Try again; if it fails, save diagnostics.",
                    )
                    .into(),
                },
            }
        }
        request => return Err(request),
    };
    Ok(response)
}

/// Журнал службы и строки ядра — в один кадр IPC. Больше `MAX_FRAME_LEN` ответ не
/// ушёл бы вовсе, и экспорт диагностики получил бы «служба не ответила»: поэтому
/// отбрасывается старая половина журнала (а если и этого мало — строк ядра), пока
/// ответ не поместится.
fn fit_service_log(mut log: String, mut core: String) -> Response {
    loop {
        let response = Response::ServiceLog {
            log: log.clone(),
            core: core.clone(),
        };
        if kvt_core::ipc::encode(&response).is_ok() {
            return response;
        }
        if !log.is_empty() {
            drop_older_half(&mut log);
        } else if !core.is_empty() {
            drop_older_half(&mut core);
        } else {
            return response;
        }
    }
}

/// Убирает первую половину текста — до начала строки после середины (перевод
/// строки — всегда граница символа UTF-8).
fn drop_older_half(text: &mut String) {
    let half = text.len() / 2;
    let cut = text.as_bytes()[half..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(text.len(), |i| half + i + 1);
    text.drain(..cut);
}

pub async fn handle(state: &mut State, request: Request) -> Response {
    let request = match stateless(&state.shared(), request).await {
        Ok(response) => return response,
        Err(request) => request,
    };
    match request {
        Request::Status => {
            state.supervisor.expire_probe();
            state.refresh(false).await;
            state.status_response()
        }
        Request::ProbeOpen { ips } => match state.supervisor.open_probe(&ips) {
            Ok(()) => Response::Ok,
            Err(e) => Response::Error {
                message: e.to_string(),
            },
        },
        Request::ProbeClose => {
            state.supervisor.close_probe();
            Response::Ok
        }
        Request::Connect(plan) => connect(state, &plan).await,
        Request::StartZapret(plan) => start_zapret(state, &plan).await,
        Request::ZapretProbeStart { plans } => probe_start(state, &plans).await,
        Request::ZapretProbeStop => {
            state.supervisor.stop_probe_fleet().await;
            Response::Ok
        }
        Request::ZapretUpdate => {
            let vpn = state.supervisor.vpn_running();
            match fetch_zapret_update(&state.shared(), vpn).await {
                Ok(prepared) => install_zapret(state, Some(prepared)).await,
                Err(response) => response,
            }
        }
        Request::ZapretRepair => install_zapret(state, None).await,
        Request::StopConflicts => {
            // tasklist и пауза после остановки — не на потоке обработки.
            let paths = state.supervisor.paths().clone();
            let own = state.supervisor.zapret_pid();
            Response::Conflicts {
                conflicts: tokio::task::spawn_blocking(move || {
                    crate::zapret::stop_conflicts(&paths, own)
                })
                .await
                .unwrap_or_default(),
            }
        }
        Request::Disconnect => {
            state.supervisor.stop().await;
            state.status = ServiceStatus::Disconnected;
            state.session = None;
            // Журнал запросов сеанса (хосты подписок, SNI серверов) не должен
            // оставаться читаемым любому локальному пользователю после остановки.
            kvt_core::netlog::clear();
            Response::Ok
        }
        // Остальное обслуживает `stateless`.
        _ => Response::Error {
            message: kvt_core::i18n::tr("неизвестная команда", "unknown command").into(),
        },
    }
}

/// Команда, которую можно прервать: `Connect` и `StartZapret` качают списки и ждут
/// адаптер десятки секунд, и «Отключить» не должно ждать их конца. Когда `cancel`
/// завершается, недоделанный запуск бросается (дочерние процессы закрываются вместе
/// с ним — `kill_on_drop` и job object), а всё запущенное останавливается.
pub async fn handle_or_cancel(
    state: &mut State,
    request: Request,
    cancel: impl std::future::Future<Output = ()>,
) -> Response {
    let done = tokio::select! {
        // Отмена — первой: «Отключить», пришедшее раньше, не даёт начать запуск.
        biased;
        () = cancel => None,
        response = handle(state, request) => Some(response),
    };
    match done {
        Some(response) => response,
        None => {
            state.abort().await;
            Response::Error {
                message: kvt_core::ipc::cancelled().into(),
            }
        }
    }
}

/// Переподключение по ошибке ядра (`State::reconnect_pending`). Идёт отдельно от
/// команд окна и прерывается «Отключить», как обычный запуск.
pub async fn reconnect_or_cancel(state: &mut State, cancel: impl std::future::Future<Output = ()>) {
    let done = tokio::select! {
        biased;
        () = cancel => false,
        () = state.refresh(true) => true,
    };
    if !done {
        state.abort().await;
    }
}

async fn connect(state: &mut State, plan: &ConnectPlan) -> Response {
    // Служба не доверяет приложению: план проверяется повторно.
    if let Err(e) = plan.routing.validate() {
        return Response::Error {
            message: e.to_string(),
        };
    }
    if let Err(e) = plan.dns.validate() {
        return Response::Error {
            message: e.to_string(),
        };
    }
    if let Some(message) = plan.zapret.as_ref().and_then(invalid_zapret) {
        return Response::Error { message };
    }
    // Конфиг ядра служба соберёт из этих полей и запустит от SYSTEM: `extra` XHTTP
    // мог бы задать пути к файлам (`masterKeyLog`), адрес — что угодно.
    if let Err(e) = kvt_core::parser::check_server(&plan.server) {
        return Response::Error {
            message: kvt_core::compile::CompileError::from(e).to_string(),
        };
    }
    // Ядро служба выбирает сама по серверу, как окно: форк для AmneziaWG
    // (`sing-box-awg.exe`) не должен запускаться для чужих серверов.
    let expected = kvt_core::core_select::select_core(&plan.server).core;
    if plan.core != expected {
        tracing::warn!(requested = ?plan.core, ?expected, "план с чужим ядром отклонён");
        return Response::Error {
            message: kvt_core::i18n::tr(
                "Окно выбрало не то ядро для этого сервера — обновите KVT",
                "The window picked the wrong core for this server — update KVT",
            )
            .into(),
        };
    }
    state.begin();
    state.status = ServiceStatus::Connecting;
    match state.supervisor.start(plan).await {
        Ok(()) => {
            state.status = ServiceStatus::Connected {
                core: plan.core,
                kill_switch: state.supervisor.kill_switch_active(),
            };
            state.status_response()
        }
        Err(e) => {
            let message = e.to_string();
            tracing::warn!(%message, "подключение не удалось");
            let blocked = state.supervisor.kill_switch_active();
            state.failed(message.clone(), blocked);
            Response::Error { message }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::Paths;
    use kvt_core::core_select::CoreKind;
    use kvt_core::ipc::ZapretPlan;
    use kvt_core::parser::{parse_uri, Entry};
    use kvt_core::routing::{Action, Layer, Matcher, RoutingPlan, Rule};

    fn state() -> State {
        let tmp = std::env::temp_dir().join("kvt-handler-test");
        State::new(Supervisor::new(Paths {
            cores: tmp.clone(),
            rules: tmp.clone(),
            run: tmp.clone(),
            zapret: tmp.clone(),
            zapret_lists: tmp.clone(),
            zapret_update: tmp,
        }))
    }

    /// Без восстановленного kill switch служба стартует отключённой; восстановленный
    /// (`restore_kill_switch`) виден окну как «интернет закрыт» с причиной.
    #[test]
    fn restored_kill_switch_status_has_reason() {
        let mut st = state();
        assert!(matches!(st.status, ServiceStatus::Disconnected));
        st.status = ServiceStatus::Failed {
            reason: String::new(),
            blocked: true,
        };
        let Response::Status {
            status: ServiceStatus::Failed { reason, blocked },
            ..
        } = st.status_response()
        else {
            panic!("ожидался статус Failed");
        };
        assert!(blocked);
        assert!(reason.contains("Kill switch"), "{reason}");
    }

    /// Журналы и сведения — без состояния (служба отвечает, не дожидаясь подключения);
    /// запуск, остановка и обслуживание zapret — только под блокировкой.
    #[tokio::test]
    async fn stateless_requests_do_not_need_state() {
        let shared = state().shared();
        assert!(matches!(
            stateless(&shared, Request::NetLog).await,
            Ok(Response::NetLog { .. })
        ));
        assert!(matches!(
            stateless(&shared, Request::ServiceLog).await,
            Ok(Response::ServiceLog { .. })
        ));
        for request in [
            Request::Status,
            Request::Disconnect,
            Request::StopConflicts,
            Request::ZapretUpdate,
            Request::ZapretRepair,
        ] {
            assert!(stateless(&shared, request).await.is_err());
        }
    }

    /// Журнал больше кадра IPC ужимается со старого конца, а не рвёт соединение.
    #[test]
    fn oversized_service_log_is_trimmed() {
        let line = "строка журнала службы \"с кавычками\" и C:\\путями\n";
        let log = line.repeat(kvt_core::ipc::MAX_FRAME_LEN / line.len() * 2);
        let core = "ядро\n".repeat(10);
        let response = fit_service_log(log.clone() + "последняя\n", core.clone());
        assert!(kvt_core::ipc::encode(&response).is_ok());
        let Response::ServiceLog {
            log: kept,
            core: kept_core,
        } = response
        else {
            panic!("ожидался ServiceLog");
        };
        assert!(kept.len() < log.len() && kept.ends_with("последняя\n"));
        assert!(kept.starts_with("строка"), "обрезано по началу строки");
        assert_eq!(kept_core, core);

        // Небольшой журнал не трогается.
        let small = fit_service_log("a\nb\n".into(), String::new());
        assert_eq!(
            small,
            Response::ServiceLog {
                log: "a\nb\n".into(),
                core: String::new()
            }
        );

        // Журнал службы пуст, строки ядра не влезают — ужимается ядро.
        let big_core = "ядро\n".repeat(kvt_core::ipc::MAX_FRAME_LEN / "ядро\n".len() * 2);
        let full_core_len = big_core.len() + "последняя\n".len();
        let response = fit_service_log(String::new(), big_core + "последняя\n");
        assert!(kvt_core::ipc::encode(&response).is_ok());
        let Response::ServiceLog { log, core } = response else {
            panic!("ожидался ServiceLog")
        };
        assert!(log.is_empty(), "журнал службы пуст — он и остаётся пустым");
        assert!(core.ends_with("последняя\n") && core.len() < full_core_len);
    }

    /// Обрезка старой половины текста: до начала строки после середины; строк
    /// после середины нет — текст уходит целиком.
    #[test]
    fn drop_older_half_cuts_from_line_boundary() {
        let mut empty = String::new();
        drop_older_half(&mut empty);
        assert!(empty.is_empty());

        // Ни одного перевода строки после середины — резать не по чему.
        let mut solid = "abcdef".repeat(100);
        drop_older_half(&mut solid);
        assert!(solid.is_empty(), "нет границ строк — уходит всё");

        // Граница — перевод строки сразу после середины.
        let mut text = format!("{}\nx\n{}", "a".repeat(100), "b".repeat(100));
        drop_older_half(&mut text);
        assert_eq!(text, "b".repeat(100), "обрезано до строки после середины");
    }

    /// «Отключить» во время переподключения по ошибке: всё остановлено.
    #[tokio::test]
    async fn cancelled_reconnect_disconnects() {
        let mut st = state();
        st.status = ServiceStatus::Connected {
            core: kvt_core::core_select::CoreKind::Xray,
            kill_switch: false,
        };
        reconnect_or_cancel(&mut st, std::future::ready(())).await;
        assert!(matches!(st.status, ServiceStatus::Disconnected));
    }

    #[tokio::test]
    async fn version_mismatch_is_reported() {
        let mut st = state();
        let resp = handle(
            &mut st,
            Request::Hello {
                protocol_version: PROTOCOL_VERSION + 1,
                lang: kvt_core::i18n::Lang::Ru,
            },
        )
        .await;
        assert!(matches!(resp, Response::Error { .. }));
    }

    #[tokio::test]
    async fn invalid_routing_is_rejected_before_anything_runs() {
        let Entry::Server(server) = parse_uri("trojan://p@vpn.example.com:443").expect("ссылка")
        else {
            panic!("ожидался сервер")
        };
        let mut routing = RoutingPlan::new(Action::Proxy);
        routing.push(Rule {
            layer: Layer::Provider,
            matcher: Matcher::DomainSuffix("x.com".into()),
            action: Action::Zapret,
        });
        let plan = ConnectPlan {
            core: CoreKind::Xray,
            server: *server,
            routing,
            kill_switch: true,
            dns: Default::default(),
            zapret: None,
        };
        let mut st = state();
        let Response::Error { message } =
            handle(&mut st, Request::Connect(Box::new(plan.clone()))).await
        else {
            panic!("ожидалась ошибка")
        };
        assert!(message.contains("zapret"));
        assert_eq!(st.status, ServiceStatus::Disconnected);

        // DNS-адрес не из каталога — тоже отказ до запуска чего-либо.
        let mut plan = plan;
        plan.routing = RoutingPlan::new(Action::Proxy);
        plan.dns.local = "127.0.0.1:5353".into();
        let Response::Error { message } = handle(&mut st, Request::Connect(Box::new(plan))).await
        else {
            panic!("ожидалась ошибка")
        };
        assert!(message.contains("DNS"));
        assert_eq!(st.status, ServiceStatus::Disconnected);
    }

    /// Окну служба не доверяет: сервер, который парсер не пропустил бы, отвергается
    /// до запуска чего-либо.
    #[tokio::test]
    async fn forged_server_is_rejected_before_anything_runs() {
        let Entry::Server(server) = parse_uri("trojan://p@vpn.example.com:443").expect("ссылка")
        else {
            panic!("ожидался сервер")
        };
        let mut server = *server;
        server.address = "vpn.example.com\n\"evil".into();
        let plan = ConnectPlan {
            core: CoreKind::Xray,
            server,
            routing: RoutingPlan::new(Action::Proxy),
            kill_switch: false,
            dns: Default::default(),
            zapret: None,
        };
        let mut st = state();
        let resp = handle(&mut st, Request::Connect(Box::new(plan))).await;
        assert!(matches!(resp, Response::Error { .. }), "{resp:?}");
        assert_eq!(st.status, ServiceStatus::Disconnected);
    }

    /// Сеанс кончился ошибкой без kill switch — журнал сеанса стирается:
    /// статус `Failed { blocked: false }` `access::busy` считает свободным, и
    /// без стирания хосты серверов из журнала (`net::server_ips`) читал бы
    /// любой локальный пользователь. С kill switch журнал живёт: интернет
    /// закрыт, статус «занят», владелец ищет причину — сотрёт «Отключить».
    #[tokio::test]
    async fn failed_without_kill_switch_clears_session_log() {
        let record = || {
            kvt_core::netlog::record(kvt_core::netlog::Event::new(
                kvt_core::netlog::Origin::Service,
                kvt_core::netlog::Purpose::Dns,
                "vpn.example.com",
                kvt_core::netlog::Route::Direct,
                kvt_core::netlog::Outcome::Ok,
            ));
        };
        let mut st = state();
        record();
        st.failed("адаптер не поднялся".into(), false);
        assert!(matches!(
            st.status,
            ServiceStatus::Failed { blocked: false, .. }
        ));
        assert!(
            kvt_core::netlog::snapshot().is_empty(),
            "журнал сеанса должен быть стёрт"
        );

        record();
        st.failed("адаптер не поднялся".into(), true);
        assert!(
            !kvt_core::netlog::snapshot().is_empty(),
            "при kill switch журнал остаётся для владельца"
        );
        kvt_core::netlog::clear();
    }

    /// Гибрид: план zapret внутри `Connect` проверяется так же, как отдельный
    /// режим, — путь в стратегии отвергается до запуска чего-либо.
    #[tokio::test]
    async fn connect_with_bad_zapret_plan_is_rejected() {
        let Entry::Server(server) = parse_uri("trojan://p@vpn.example.com:443").expect("ссылка")
        else {
            panic!("ожидался сервер")
        };
        let plan = ConnectPlan {
            core: CoreKind::Xray,
            server: *server,
            routing: RoutingPlan::new(Action::Proxy),
            kill_switch: false,
            dns: Default::default(),
            zapret: Some(ZapretPlan {
                strategy: r"..\..\evil".into(),
                game_filter: Default::default(),
                tcp_timestamps: false,
                youtube_ws: Default::default(),
                domains: vec![],
                exclude_domains: vec![],
                ipset: false,
                games_only: false,
                probe_port: 0,
                game_hosts: vec![],
            }),
        };
        let mut st = state();
        let Response::Error { message } = handle(&mut st, Request::Connect(Box::new(plan))).await
        else {
            panic!("ожидалась ошибка")
        };
        assert!(message.contains("стратеги"), "{message}");
        assert_eq!(st.status, ServiceStatus::Disconnected);
    }

    /// Форк AmneziaWG — только для серверов AmneziaWG: чужое ядро в плане — отказ.
    #[tokio::test]
    async fn plan_with_wrong_core_is_rejected() {
        let Entry::Server(server) = parse_uri("trojan://p@vpn.example.com:443").expect("ссылка")
        else {
            panic!("ожидался сервер")
        };
        let plan = ConnectPlan {
            core: CoreKind::SingBoxAwg,
            server: *server,
            routing: RoutingPlan::new(Action::Proxy),
            kill_switch: false,
            dns: Default::default(),
            zapret: None,
        };
        let mut st = state();
        let resp = handle(&mut st, Request::Connect(Box::new(plan))).await;
        assert!(matches!(resp, Response::Error { .. }), "{resp:?}");
        assert_eq!(st.status, ServiceStatus::Disconnected);
    }

    #[tokio::test]
    async fn cancelled_start_leaves_service_disconnected() {
        let mut st = state();
        let plan = ZapretPlan {
            strategy: "general".into(),
            game_filter: Default::default(),
            tcp_timestamps: false,
            youtube_ws: Default::default(),
            domains: vec![],
            exclude_domains: vec![],
            ipset: false,
            games_only: false,
            probe_port: 0,
            game_hosts: vec![],
        };
        // «Отключить» уже пришло: запуск не начинается вовсе.
        let resp = handle_or_cancel(&mut st, Request::StartZapret(Box::new(plan)), async {}).await;
        assert_eq!(
            resp,
            Response::Error {
                message: kvt_core::ipc::cancelled().into()
            }
        );
        assert_eq!(st.status, ServiceStatus::Disconnected);
        assert!(st.session.is_none());

        // Без отмены команда отвечает как обычно.
        let resp = handle_or_cancel(&mut st, Request::Status, std::future::pending()).await;
        assert!(matches!(resp, Response::Status { .. }));
    }

    #[tokio::test]
    async fn zapret_strategy_path_is_rejected() {
        let mut st = state();
        for strategy in [r"..\..\evil", "general\"; calc", ""] {
            let plan = ZapretPlan {
                strategy: strategy.into(),
                game_filter: Default::default(),
                tcp_timestamps: false,
                youtube_ws: Default::default(),
                domains: vec![],
                exclude_domains: vec![],
                ipset: false,
                games_only: false,
                probe_port: 0,
                game_hosts: vec![],
            };
            let resp = handle(&mut st, Request::StartZapret(Box::new(plan))).await;
            assert!(matches!(resp, Response::Error { .. }), "{strategy}");
        }
        let plan = ZapretPlan {
            strategy: "general".into(),
            game_filter: Default::default(),
            tcp_timestamps: false,
            youtube_ws: Default::default(),
            domains: vec!["x.com\n--debug=@C:\\evil".into()],
            exclude_domains: vec![],
            ipset: false,
            games_only: false,
            probe_port: 0,
            game_hosts: vec![],
        };
        let Response::Error { message } =
            handle(&mut st, Request::StartZapret(Box::new(plan))).await
        else {
            panic!("ожидалась ошибка")
        };
        assert!(message.contains("домен"));
        assert_eq!(st.status, ServiceStatus::Disconnected);
    }

    /// Свои адреса игр попадают в IP-список winws2: ни перевода строки, ни «все адреса».
    #[tokio::test]
    async fn bad_game_hosts_are_rejected() {
        let mut st = state();
        let plan = |hosts: Vec<String>| ZapretPlan {
            strategy: "general".into(),
            game_filter: Default::default(),
            tcp_timestamps: false,
            youtube_ws: Default::default(),
            domains: vec![],
            exclude_domains: vec![],
            ipset: false,
            games_only: true,
            probe_port: 0,
            game_hosts: hosts,
        };
        for bad in [
            "1.2.3.4\n0.0.0.0/1",
            "0.0.0.0/0",
            "::/0",
            "x.com/../a",
            r"@C:\evil",
        ] {
            let resp = handle(
                &mut st,
                Request::StartZapret(Box::new(plan(vec![bad.into()]))),
            )
            .await;
            let Response::Error { message } = resp else {
                panic!("{bad}: ожидалась ошибка")
            };
            assert!(message.contains("адрес игры"), "{bad}: {message}");
        }
        let many = vec!["1.2.3.4".to_owned(); kvt_core::zapret::MAX_GAME_HOSTS + 1];
        assert!(matches!(
            handle(&mut st, Request::StartZapret(Box::new(plan(many)))).await,
            Response::Error { .. }
        ));
        assert_eq!(st.status, ServiceStatus::Disconnected);
    }

    /// Флот параллельного подбора: порты заданы, различны и в разумном
    /// диапазоне — иначе копии молча не увидели бы ни одной пробы.
    #[test]
    fn bad_probe_fleets_are_rejected_before_spawn() {
        use super::zapret::{invalid_probe, MAX_PROBE_COPIES};

        let plan = |port: u16| ZapretPlan {
            strategy: "general".into(),
            game_filter: Default::default(),
            tcp_timestamps: false,
            youtube_ws: Default::default(),
            domains: vec![],
            exclude_domains: vec![],
            ipset: false,
            games_only: false,
            probe_port: port,
            game_hosts: vec![],
        };
        // Пусто, порт не задан, вне диапазона, повтор — без запуска чего-либо.
        for (plans, word) in [
            (vec![], "список"),
            (vec![plan(0)], "вне диапазона"),
            (vec![plan(80)], "вне диапазона"),
            (vec![plan(40000), plan(40000)], "повторяется"),
        ] {
            let message = invalid_probe(&plans);
            assert!(
                message.as_deref().is_some_and(|m| m.contains(word)),
                "{word}: {message:?}"
            );
        }
        assert!(invalid_probe(&[plan(40000), plan(40001)]).is_none());
        // Слишком много копий — флот ограничен.
        let many: Vec<ZapretPlan> = (0..MAX_PROBE_COPIES + 1)
            .map(|i| plan(40000 + i as u16))
            .collect();
        assert!(invalid_probe(&many).is_some());
    }
}
