//! Сервер named pipe службы.
//!
//! - права на pipe: только SYSTEM, администраторы и интерактивные пользователи;
//! - только локальные клиенты;
//! - клиент должен быть `kvt.exe` из каталога службы (Program Files в установке,
//!   target\debug при разработке) — чужая программа управлять VPN не сможет;
//! - пока VPN работает, управлять им может только включивший его пользователь
//!   Windows или администратор (`access.rs`);
//! - у установленной службы SHA-256 клиента сверяется с манифестом установки; нет
//!   манифеста — отказ, а окну ответ «переустановите KVT» вместо оборванной связи;
//! - кадры с ограничением длины, неизвестные команды отвергаются.
//!
//! TODO(этап 6): дополнительно проверять Authenticode-подпись клиента, когда будет
//! сертификат.

use crate::access::{self, Owner};
use crate::handler::{self, State};
use crate::supervisor::Shared;
use crate::win;
use kvt_core::ipc::{self, Request, Response, ServiceStatus, PIPE_NAME, PROTOCOL_VERSION};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::{watch, Mutex};

pub async fn serve(
    mut state: State,
    restored_owner: Option<String>,
    mut shutdown: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let shared = state.shared();
    let snapshot = initial_snapshot(&mut state);
    let state = Arc::new(Mutex::new(state));
    let allowed_dir = std::env::current_exe()?
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    // Манифест сверяется только у установленной службы: при разработке рядом может
    // стоять установленный KVT со своим манифестом, а kvt.exe из сборки — другой.
    let manifest =
        crate::manifest::installed(&allowed_dir).then(crate::manifest::Verifier::default);
    if manifest.as_ref().is_some_and(|m| !m.usable()) {
        tracing::error!(
            "манифест установки не найден или повреждён — окно KVT не будет принято, \
             пока KVT не переустановят"
        );
    }
    let cancel: Cancel = Arc::new(watch::channel(0).0);
    let reconnecting = Arc::new(AtomicBool::new(false));
    // SID из отметки kill switch (сбой службы): пока интернет закрыт, управлять им
    // может включивший, а не любой локальный пользователь.
    let owner = Arc::new(Owner::restored(restored_owner));
    // Адреса, открытые тестовому ядру, закрываются по времени и без команды
    // «Статус»: окно могло закрыться, не сказав `ProbeClose` (сбой, диспетчер задач).
    {
        let state = Arc::clone(&state);
        let mut stop = shutdown.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_secs(30)) => {
                        if let Ok(mut guard) = state.try_lock() {
                            guard.expire_probe();
                        }
                    }
                    _ = stop.changed() => break,
                }
            }
        });
    }
    // Первый экземпляр: имя уже занято — значит, работает другая служба KVT.
    let mut server = win::create_pipe(PIPE_NAME, true).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            anyhow::anyhow!(
                "pipe службы уже занят другим процессом — запущена ещё одна служба KVT \
                 (например, kvt-service --console из сборки)"
            )
        } else {
            e.into()
        }
    })?;
    tracing::info!(pipe = PIPE_NAME, "служба слушает");

    loop {
        let connected = tokio::select! {
            res = server.connect() => res,
            _ = shutdown.changed() => break,
        };
        if let Err(e) = connected {
            // Клиент закрылся, не дождавшись приёма (ERROR_NO_DATA и т. п.). Выход из
            // цикла остановил бы службу вместе с ядром и kill switch — а вызвать это
            // может любая программа пользователя. Пересоздаём экземпляр и ждём дальше.
            tracing::warn!(error = %e, "сбой приёма клиента pipe");
            drop(server);
            server = recreate_pipe(&mut shutdown).await?;
            continue;
        }
        let client = server;
        server = recreate_pipe(&mut shutdown).await?;

        match win::pipe_client(&client) {
            Ok((image, _))
                if is_trusted_client(&image, &allowed_dir)
                    && manifest.as_ref().is_some_and(|m| !m.check(&image)) =>
            {
                tracing::warn!(image = %image.display(), "клиент не совпал с манифестом установки");
                tokio::spawn(refuse(client));
            }
            Ok((image, user)) if is_trusted_client(&image, &allowed_dir) => {
                tracing::debug!(image = %image.display(), "клиент принят");
                let ctx = Context {
                    state: Arc::clone(&state),
                    shared: shared.clone(),
                    snapshot: Arc::clone(&snapshot),
                    cancel: Arc::clone(&cancel),
                    reconnecting: Arc::clone(&reconnecting),
                    owner: Arc::clone(&owner),
                    user,
                };
                tokio::spawn(async move {
                    if let Err(e) = handle_client(client, ctx).await {
                        tracing::warn!(error = %e, "клиент отключён с ошибкой");
                    }
                });
            }
            Ok((image, _)) => tracing::warn!(image = %image.display(), "отклонён чужой клиент"),
            Err(e) => tracing::warn!(error = %e, "не удалось определить клиента"),
        }
    }
    // Остановка службы прерывает запуск и переподключение, как «Отключить»: иначе она
    // ждала бы, пока подключение докачает списки (минуты), а установщик тем временем
    // менял бы файлы работающей службы.
    cancel.send_modify(|n| *n = n.wrapping_add(1));
    match tokio::time::timeout(STOP_WAIT, state.lock()).await {
        Ok(mut guard) => guard.shutdown().await,
        // Команду без отмены (переустановка zapret качает архив) не ждём: процесс
        // завершится, ядро и winws закроются вместе с job, фильтры WFP — вместе с
        // сессией. Отметку kill switch стираем: её восстановление — только после сбоя.
        Err(_) => {
            tracing::warn!(
                "команда не завершилась за {STOP_WAIT:?} — служба останавливается без неё"
            );
            shared.forget_kill_switch();
        }
    }
    Ok(())
}

/// Отказ окну из каталога службы, которое не совпало с манифестом (обновление
/// прервалось, манифест пропал): на приветствие — ошибка, по которой окно просит
/// переустановить KVT, а не оборванная связь («повторите, перезагрузите компьютер»).
async fn refuse(mut pipe: NamedPipeServer) {
    let reply = async {
        let mut header = [0u8; 4];
        pipe.read_exact(&mut header).await?;
        let mut body = vec![0u8; ipc::frame_len(header)?];
        pipe.read_exact(&mut body).await?;
        let frame = ipc::encode(&Response::Error {
            message: kvt_core::i18n::tr(
                "Служба KVT не узнала это окно: файлы установки не совпадают. Переустановите KVT.",
                "The KVT service didn't recognize this window: the installed files don't match. Reinstall KVT.",
            )
            .into(),
        })?;
        pipe.write_all(&frame).await?;
        // Закрыть канал раньше, чем окно прочтёт ответ, — ответ может пропасть.
        let mut rest = [0u8; 1];
        let _ = pipe.read(&mut rest).await;
        anyhow::Ok(())
    };
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), reply).await;
}

/// Сколько остановка службы ждёт текущую команду (после отмены запуска).
const STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Новый экземпляр pipe. Временный сбой (нехватка ресурсов) не должен
/// останавливать службу: несколько попыток с паузой.
async fn recreate_pipe(shutdown: &mut watch::Receiver<bool>) -> anyhow::Result<NamedPipeServer> {
    let mut attempt = 0;
    loop {
        match win::create_pipe(PIPE_NAME, false) {
            Ok(server) => return Ok(server),
            Err(e) if attempt < 20 && !*shutdown.borrow() => {
                attempt += 1;
                tracing::warn!(error = %e, attempt, "не удалось создать экземпляр pipe");
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            Err(e) => return Err(e.into()),
        }
    }
}

fn is_trusted_client(image: &Path, allowed_dir: &Path) -> bool {
    let same_dir = image.parent().map(normalize) == Some(normalize(allowed_dir));
    let is_app = image
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("kvt.exe"));
    same_dir && is_app
}

/// Обслуживается ли команда: до принятого «Hello» — только само приветствие
/// (версия протокола сверяется в нём, иное окно получит понятный отказ, а не
/// поломанное общение).
fn served(request: &Request, greeted: bool) -> bool {
    greeted || matches!(request, Request::Hello { .. })
}

fn normalize(p: &Path) -> PathBuf {
    PathBuf::from(p.to_string_lossy().to_lowercase())
}

/// Последний известный статус. Отдаётся на Status, пока другая команда держит
/// состояние (подключение качает списки, обновление zapret — архив): иначе окно,
/// трей и автопереключение висели бы до её конца, а «Подключение…» не было бы видно.
type Snapshot = Arc<std::sync::Mutex<Response>>;

/// Стартовый снимок совпадает с реальным состоянием (включая kill switch,
/// восстановленный после сбоя): до первого запроса `Status` чужой пользователь не
/// сможет снять защиту по устаревшему `Disconnected`.
fn initial_snapshot(state: &mut State) -> Snapshot {
    Arc::new(std::sync::Mutex::new(state.status_response()))
}

fn snapshot_status(snapshot: &Snapshot) -> ServiceStatus {
    match snapshot.lock().as_deref() {
        Ok(Response::Status { status, .. }) => status.clone(),
        _ => ServiceStatus::Connecting,
    }
}

fn set_snapshot(snapshot: &Snapshot, response: Response) {
    if let Ok(mut s) = snapshot.lock() {
        *s = response;
    }
}

fn set_connecting(snapshot: &Snapshot) {
    set_snapshot(
        snapshot,
        Response::Status {
            status: ServiceStatus::Connecting,
            session: None,
        },
    );
}

/// Проверяет права и для запуска (`Connect`/`StartZapret`) сразу переводит снимок в
/// `Connecting` под той же блокировкой `Owner`, чтобы конкурентный клиент не проскочил.
fn admit_client(owner: &Owner, snapshot: &Snapshot, user: &win::User, request: &Request) -> bool {
    let starts = matches!(request, Request::Connect(_) | Request::StartZapret(_));
    owner.admit_with(
        user,
        || snapshot_status(snapshot),
        request,
        || {
            if starts {
                set_connecting(snapshot);
            }
        },
    )
}

/// Счётчик команд «Отключить»: запуск следит, не выросло ли число с его прихода.
type Cancel = Arc<watch::Sender<u64>>;

/// Всё, что делят между собой клиенты pipe, и пользователь Windows этого клиента.
#[derive(Clone)]
struct Context {
    state: Arc<Mutex<State>>,
    /// Для команд без блокировки состояния (`handler::stateless`).
    shared: Shared,
    snapshot: Snapshot,
    cancel: Cancel,
    /// Переподключение по ошибке ядра уже запущено (`spawn_reconnect`).
    reconnecting: Arc<AtomicBool>,
    owner: Arc<Owner>,
    user: win::User,
}

impl Context {
    /// Будущее, которое завершится, когда придёт «Отключить» после этого момента.
    fn cancelled(&self) -> impl std::future::Future<Output = ()> {
        let issued = *self.cancel.borrow();
        let mut cancelled = self.cancel.subscribe();
        async move {
            // Ошибка — отправитель закрыт, служба останавливается.
            let _ = cancelled.wait_for(|n| *n != issued).await;
        }
    }

    /// VPN работает по последнему известному статусу.
    fn vpn_running(&self) -> bool {
        self.snapshot.lock().is_ok_and(|s| {
            matches!(
                *s,
                Response::Status {
                    status: ServiceStatus::Connected { .. },
                    ..
                }
            )
        })
    }
}

async fn handle_client(mut pipe: NamedPipeServer, ctx: Context) -> anyhow::Result<()> {
    // Версия протокола сверяется только в «Hello»: до принятого приветствия
    // прочие команды не обслуживаются — окно и служба могли разойтись версиями.
    let mut greeted = false;
    loop {
        let mut header = [0u8; 4];
        if pipe.read_exact(&mut header).await.is_err() {
            return Ok(()); // клиент закрыл соединение
        }
        let len = ipc::frame_len(header)?;
        let mut body = vec![0u8; len];
        pipe.read_exact(&mut body).await?;

        let response = match ipc::decode::<Request>(&body) {
            Ok(request) if !served(&request, greeted) => {
                tracing::warn!(
                    "команда до приветствия отклонена: версии окна и службы могли разойтись"
                );
                handler::version_error()
            }
            Ok(request) if !admit_client(&ctx.owner, &ctx.snapshot, &ctx.user, &request) => {
                tracing::warn!("команда другого пользователя Windows отклонена: VPN включил не он");
                access::refusal()
            }
            Ok(request) => {
                // Отметиться может только принятое приветствие: несовпавшая версия
                // должна продолжать получать отказ.
                if matches!(
                    &request,
                    Request::Hello {
                        protocol_version: PROTOCOL_VERSION,
                        ..
                    }
                ) {
                    greeted = true;
                }
                match handler::stateless(&ctx.shared, request).await {
                    Ok(response) => response,
                    Err(Request::Status) => status(&ctx).await,
                    Err(Request::ZapretUpdate) => zapret_update(&ctx).await,
                    Err(Request::ComponentsRepair) => components_repair(&ctx).await,
                    Err(request) => locked(&ctx, request).await,
                }
            }
            Err(_) => Response::Error {
                message: kvt_core::i18n::tr("неизвестная команда", "unknown command").into(),
            },
        };
        // Ответ больше кадра — понятная ошибка, а не оборванное соединение.
        let frame = match ipc::encode(&response) {
            Ok(frame) => frame,
            Err(e) => {
                tracing::warn!(error = %e, "ответ не помещается в кадр");
                ipc::encode(&Response::Error {
                    message: kvt_core::i18n::tr(
                        "Ответ службы слишком большой. Сохраните диагностику и сообщите о проблеме.",
                        "The service's answer is too large. Save diagnostics and report the problem.",
                    )
                    .into(),
                })?
            }
        };
        pipe.write_all(&frame).await?;
    }
}

/// Статус не ждёт блокировку: пока её держит другая команда, отдаётся снимок.
/// Переподключение по ошибке ядра — отдельной задачей (`spawn_reconnect`), чтобы
/// ни статус, ни «Отключить» не ждали его десятки секунд.
async fn status(ctx: &Context) -> Response {
    let Ok(mut guard) = ctx.state.try_lock() else {
        return ctx
            .snapshot
            .lock()
            .map(|s| s.clone())
            .unwrap_or(Response::Status {
                status: ServiceStatus::Connecting,
                session: None,
            });
    };
    let response = handler::handle(&mut guard, Request::Status).await;
    set_snapshot(&ctx.snapshot, response.clone());
    if guard.reconnect_pending() {
        spawn_reconnect(ctx);
    }
    response
}

/// Отмена считается от этого момента: «Отключить», пришедшее раньше, уже остановило
/// ядро и стёрло правило ошибок, и переподключаться будет нечего.
fn spawn_reconnect(ctx: &Context) {
    if ctx.reconnecting.swap(true, Ordering::AcqRel) {
        return;
    }
    let cancelled = ctx.cancelled();
    let ctx = ctx.clone();
    tokio::spawn(async move {
        let mut guard = ctx.state.lock().await;
        set_connecting(&ctx.snapshot);
        handler::reconnect_or_cancel(&mut guard, cancelled).await;
        set_snapshot(&ctx.snapshot, guard.status_response());
        ctx.reconnecting.store(false, Ordering::Release);
    });
}

/// «Обновить zapret»: архив качается минутами — до блокировки, иначе всё это
/// время не работали бы «Отключить» и «Подключить». Блокировка — только на установку.
async fn zapret_update(ctx: &Context) -> Response {
    match handler::fetch_zapret_update(&ctx.shared, ctx.vpn_running()).await {
        Ok(prepared) => {
            let mut guard = ctx.state.lock().await;
            // За время загрузки архива другой пользователь мог подключить VPN: чужое
            // подключение не останавливаем.
            if !ctx
                .owner
                .allows(&ctx.user, guard.status(), &Request::ZapretUpdate)
            {
                tracing::warn!("обновление zapret отклонено: за время загрузки служба занята другим пользователем");
                return access::refusal();
            }
            let response = handler::install_zapret(&mut guard, Some(prepared)).await;
            set_snapshot(&ctx.snapshot, guard.status_response());
            response
        }
        Err(response) => response,
    }
}

/// «Восстановить» на вкладке «Компоненты»: архивы качаются минутами — до
/// блокировки, как у обновления zapret. Установка — под блокировкой: подключение,
/// начатое за время загрузки, успеет закончиться, и его файлы не тронутся.
async fn components_repair(ctx: &Context) -> Response {
    if !crate::components::begin_repair() {
        return Response::Error {
            message: crate::components::ComponentsError::AlreadyRunning.to_string(),
        };
    }
    let response = match components_repair_inner(ctx).await {
        Ok(response) => response,
        Err(message) => Response::Error { message },
    };
    crate::components::end_repair();
    response
}

async fn components_repair_inner(ctx: &Context) -> Result<Response, String> {
    // Работающий VPN не мешает: чинить можно и через туннель — при неудаче
    // напрямую служба качает через него.
    let paths = ctx.shared.paths().clone();
    let tunnel = ctx.vpn_running();
    let fetched = crate::components::fetch_repair(&paths, tunnel)
        .await
        .map_err(|e| e.to_string())?;
    let prepared = match fetched {
        // Чинить нечего — состояние не трогаем.
        Err(report) => return Ok(Response::ComponentsRepaired(Box::new(report))),
        Ok(prepared) => prepared,
    };
    let guard = ctx.state.lock().await;
    // За время загрузки другой пользователь мог подключить VPN: его ядро не
    // подменяем — файлы занятого ядра пропустит установка.
    if !ctx
        .owner
        .allows(&ctx.user, guard.status(), &Request::ComponentsRepair)
    {
        tracing::warn!("восстановление компонентов отклонено: служба занята другим пользователем");
        return Ok(access::refusal());
    }
    let running = guard.running_core();
    let report = crate::components::install_repair(&paths, running, prepared).await;
    tracing::info!(
        repaired = ?report.repaired,
        busy = ?report.busy,
        "компоненты восстановлены"
    );
    Ok(Response::ComponentsRepaired(Box::new(report)))
}

/// Команды, которым нужно состояние: запуск, остановка, переустановка zapret.
async fn locked(ctx: &Context, request: Request) -> Response {
    let starts = matches!(request, Request::Connect(_) | Request::StartZapret(_));
    // «Отключить» прерывает запуск и переподключение, начатые до него, — ещё до
    // блокировки, которую они держат. Запуск, пришедший позже, не отменяется.
    if matches!(request, Request::Disconnect) {
        ctx.cancel.send_modify(|n| *n = n.wrapping_add(1));
    }
    let cancelled = ctx.cancelled();
    let mut guard = ctx.state.lock().await;
    if !ctx.owner.allows(&ctx.user, guard.status(), &request) {
        if starts {
            set_snapshot(&ctx.snapshot, guard.status_response());
        }
        tracing::warn!("команда под блокировкой отклонена: владелец сеанса сменился");
        return access::refusal();
    }
    if starts {
        // SID включившего — до запуска: отметка kill switch создаётся уже с ним
        // (`mark_kill_switch`), без окна, где отметка стоит, а хозяина в ней нет.
        guard.set_start_owner(&ctx.user.sid);
    }
    let response = if starts {
        handler::handle_or_cancel(&mut guard, request, cancelled).await
    } else {
        handler::handle(&mut guard, request).await
    };
    if starts {
        // Страховка: SID включившего уже записан в отметку при её создании
        // (`set_start_owner` → `mark_kill_switch`); повторная запись тем же SID
        // закрывает отметку, доставшуюся от прежнего включения.
        ctx.shared.mark_kill_switch_owner(&ctx.user.sid);
    }
    set_snapshot(&ctx.snapshot, guard.status_response());
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_kvt_from_service_dir_is_trusted() {
        let dir = Path::new(r"C:\Program Files\KVT");
        assert!(is_trusted_client(
            Path::new(r"C:\Program Files\KVT\kvt.exe"),
            dir
        ));
        assert!(is_trusted_client(
            Path::new(r"c:\program files\kvt\KVT.EXE"),
            dir
        ));
        assert!(!is_trusted_client(
            Path::new(r"C:\Users\x\Downloads\kvt.exe"),
            dir
        ));
        assert!(!is_trusted_client(
            Path::new(r"C:\Program Files\KVT\evil.exe"),
            dir
        ));
    }

    /// Версия протокола сверяется только в «Hello»: до принятого приветствия
    /// прочие команды не обслуживаются, после — обслуживаются любые.
    #[test]
    fn commands_before_hello_are_refused() {
        let hello = Request::Hello {
            protocol_version: 0,
            lang: kvt_core::i18n::Lang::default(),
        };
        assert!(served(&hello, false), "Hello должен приниматься первым");
        assert!(!served(&Request::NetLog, false), "команда до Hello — отказ");
        assert!(served(&Request::NetLog, true), "после Hello — обслуживание");
    }

    fn user(sid: &str, admin: bool) -> win::User {
        win::User {
            sid: sid.into(),
            admin,
        }
    }

    fn start_zapret() -> Request {
        Request::StartZapret(Box::new(
            serde_json::from_str(r#"{"strategy":"general"}"#).unwrap(),
        ))
    }

    /// После сбоя службы с активным kill switch стартовый снимок сразу `Failed { blocked: true }`:
    /// до первого опроса `Status` другой локальный пользователь не снимет защиту.
    #[test]
    fn restored_kill_switch_blocks_other_users_before_first_status() {
        let tmp = std::env::temp_dir().join("kvt-pipe-test");
        let sup = crate::supervisor::Supervisor::new(crate::supervisor::Paths {
            cores: tmp.clone(),
            rules: tmp.clone(),
            run: tmp.clone(),
            zapret: tmp.clone(),
            zapret_lists: tmp.clone(),
            zapret_update: tmp,
        });
        let mut st = State::new(sup).with_status(ServiceStatus::Failed {
            reason: String::new(),
            blocked: true,
        });
        let snapshot = initial_snapshot(&mut st);
        let owner = Owner::restored(Some("S-1-5-21-1".into()));
        let (alice, bob, admin) = (
            user("S-1-5-21-1", false),
            user("S-1-5-21-2", false),
            user("S-1-5-21-3", true),
        );

        assert!(!admit_client(&owner, &snapshot, &bob, &Request::Disconnect));
        assert!(!admit_client(&owner, &snapshot, &bob, &Request::NetLog));
        assert!(!admit_client(&owner, &snapshot, &bob, &start_zapret()));
        assert!(admit_client(
            &owner,
            &snapshot,
            &alice,
            &Request::Disconnect
        ));
        assert!(admit_client(
            &owner,
            &snapshot,
            &admin,
            &Request::Disconnect
        ));
    }

    /// Допуск запуска сразу переводит снимок в `Connecting` под той же блокировкой `Owner`,
    /// поэтому конкурентный запрос другого пользователя не проходит до взятия `state.lock()`.
    #[test]
    fn admit_client_sets_connecting_atomically() {
        let snapshot = Arc::new(std::sync::Mutex::new(Response::Status {
            status: ServiceStatus::Disconnected,
            session: None,
        }));
        let owner = Owner::default();
        let (alice, bob) = (user("S-1-5-21-1", false), user("S-1-5-21-2", false));

        assert!(admit_client(&owner, &snapshot, &alice, &start_zapret()));
        assert_eq!(snapshot_status(&snapshot), ServiceStatus::Connecting);
        assert!(!admit_client(&owner, &snapshot, &bob, &start_zapret()));
        assert!(!admit_client(&owner, &snapshot, &bob, &Request::Disconnect));

        // И повторная проверка `allows` под блокировкой состояния после начала VPN другим
        // пользователем отсекает запоздавший `ZapretUpdate`.
        assert!(!owner.allows(
            &bob,
            &ServiceStatus::Zapret {
                strategy: "general".into(),
            },
            &Request::ZapretUpdate
        ));
    }
}
