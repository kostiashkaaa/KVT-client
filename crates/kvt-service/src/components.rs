//! Вкладка «Компоненты»: состояние ядер и Wintun против манифеста сборки
//! (`kvt_core::components`) и восстановление отсутствующих или изменённых
//! файлов по кнопке «Восстановить».
//!
//! Восстановление — не обновление: версии, ссылки и SHA-256 закреплены в
//! `presets/components.json` вместе с выпуском KVT и совпадают с поставкой
//! («Чего не делаем» в ARCHITECTURE.md). Архив качается только с закреплённого
//! URL со сверкой SHA-256 и распаковывается системным `tar.exe` из `System32`;
//! каждый файл сначала пишется во временный и переименовывается на место, чтобы
//! ядро не увидело половину файла. Работающее ядро не подменяется: его exe и
//! `wintun.dll` пропускаются («отключите VPN и повторите»), остальное можно
//! чинить при работающем VPN — при неудаче напрямую служба качает через туннель.

use crate::dirs::{secure_dir, Paths};
use crate::net::NetClient;
use kvt_core::core_select::CoreKind;
use kvt_core::i18n::tr;
use kvt_core::ipc::{ComponentStatus, ComponentsRepairReport, ComponentsReport, ListsCheck};
use kvt_core::rulesync::{sha256_hex, Http};
use kvt_core::trf;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

/// Архивы ядра — до ~30 МБ; больше 128 МБ — не наши.
const MAX_ZIP: usize = 128 * 1024 * 1024;
/// Идёт «Восстановить» (для статуса и от второго запуска).
static REPAIRING: AtomicBool = AtomicBool::new(false);

/// Ошибка восстановления — строкой уходит окну.
#[derive(Debug, thiserror::Error)]
pub enum ComponentsError {
    #[error(
        "{}",
        tr(
            "восстановление уже идёт — дождитесь конца",
            "a restore is already running — wait for it to finish"
        )
    )]
    AlreadyRunning,
    #[error("{}", trf!("не удалось скачать архив «{}»: {}", "couldn't download the “{}” archive: {}", .0, .1))]
    Download(String, String),
    #[error("{}", trf!("архив «{}» не совпал с закреплённым SHA-256", "the “{}” archive doesn't match the pinned SHA-256", .0))]
    Hash(String),
    #[error("{}", trf!("сеть службы не готова: {}", "the service network isn't ready: {}", .0))]
    Net(String),
    #[error(
        "{}",
        tr(
            "работа прервалась — повторите",
            "the work was interrupted — try again"
        )
    )]
    Interrupted,
}

/// Начать «Восстановить»: `false` — оно уже идёт.
pub fn begin_repair() -> bool {
    !REPAIRING.swap(true, Ordering::SeqCst)
}

pub fn end_repair() {
    REPAIRING.store(false, Ordering::SeqCst);
}

/// Отчёт для вкладки «Компоненты»: ядра и Wintun по манифесту, свежесть списков.
/// Хэши — до ~130 МБ чтения: вызывать из `spawn_blocking`.
pub fn report(paths: &Paths) -> ComponentsReport {
    let components = kvt_core::components::manifest()
        .iter()
        .map(|c| ComponentStatus {
            id: c.id.clone(),
            version: c.version.clone(),
            files: kvt_core::components::status(&paths.cores, c),
        })
        .collect();
    let lists = kvt_core::rulesync::last_checked(&paths.rules)
        .into_iter()
        .map(|(origin, checked)| ListsCheck { origin, checked })
        .collect();
    ComponentsReport {
        components,
        lists,
        repairing: REPAIRING.load(Ordering::SeqCst),
    }
}

/// Скачанные архивы компонентов, которые чиним.
pub struct Prepared(Vec<(kvt_core::components::Component, Vec<u8>)>);

/// Шаг 1 «Восстановить» — без блокировки состояния: понять, что чинить, и
/// скачать архивы (минуты). `Ok(Err(отчёт))` — чинить нечего.
pub async fn fetch_repair(
    paths: &Paths,
    tunnel: bool,
) -> Result<Result<Prepared, ComponentsRepairReport>, ComponentsError> {
    let cores = paths.cores.clone();
    let broken = tokio::task::spawn_blocking(move || {
        kvt_core::components::manifest()
            .iter()
            .filter(|c| {
                kvt_core::components::status(&cores, c)
                    .iter()
                    .any(|s| s.state != kvt_core::components::FileState::Ok)
            })
            .cloned()
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|_| ComponentsError::Interrupted)?;
    if broken.is_empty() {
        return Ok(Err(nothing_to_restore()));
    }
    let http = NetClient::new(kvt_core::netlog::Purpose::Update)
        .map_err(|e| ComponentsError::Net(e.to_string()))?;
    let http = if tunnel {
        http.with_tunnel_fallback()
    } else {
        http
    };
    let mut prepared = Vec::with_capacity(broken.len());
    for c in broken {
        let bytes = http
            .get(&c.zip_url, MAX_ZIP)
            .await
            .map_err(|e| ComponentsError::Download(c.id.clone(), e.to_string()))?;
        if sha256_hex(&bytes) != c.zip_sha256 {
            return Err(ComponentsError::Hash(c.id));
        }
        prepared.push((c, bytes));
    }
    Ok(Ok(Prepared(prepared)))
}

fn nothing_to_restore() -> ComponentsRepairReport {
    ComponentsRepairReport {
        repaired: Vec::new(),
        busy: Vec::new(),
        steps: vec![tr(
            "Всё цело — восстанавливать нечего",
            "Everything is intact — nothing to restore",
        )
        .into()],
    }
}

/// Шаг 2 «Восстановить»: распаковать проверенные архивы и положить файлы на
/// место. `running` — ядро, которое работает сейчас: его файлы пропускаются.
/// Неудачи — в шаги отчёта, а не в ошибку: часть файлов могла встать на место.
pub async fn install_repair(
    paths: &Paths,
    running: Option<CoreKind>,
    prepared: Prepared,
) -> ComponentsRepairReport {
    let cores = paths.cores.clone();
    let work = crate::dirs::data_dir().join("components-work");
    let busy = busy_files(running);
    let outcome = tokio::task::spawn_blocking(move || {
        // Сначала ProgramData\KVT: удаления от SYSTEM не должны уйти по ссылке.
        let setup = (|| {
            let _ = std::fs::remove_dir_all(&work);
            secure_dir(&work).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&work).map_err(|e| e.to_string())
        })();
        match setup {
            Err(e) => Outcome::failed(e),
            Ok(()) => {
                let outcome = install_files(&cores, &work, &prepared, &busy);
                let _ = std::fs::remove_dir_all(&work);
                outcome
            }
        }
    })
    .await;
    match outcome {
        Ok(outcome) => outcome.into_report(),
        Err(_) => ComponentsRepairReport {
            repaired: Vec::new(),
            busy: Vec::new(),
            steps: vec![ComponentsError::Interrupted.to_string()],
        },
    }
}

/// Итог установки до сборки отчёта.
struct Outcome {
    repaired: Vec<String>,
    busy: Vec<String>,
    steps: Vec<String>,
}

impl Outcome {
    fn failed(message: String) -> Self {
        Self {
            repaired: Vec::new(),
            busy: Vec::new(),
            steps: vec![trf!(
                "не удалось подготовить рабочий каталог: {}",
                "couldn't prepare the work folder: {}",
                message
            )],
        }
    }

    fn into_report(self) -> ComponentsRepairReport {
        ComponentsRepairReport {
            repaired: self.repaired,
            busy: self.busy,
            steps: self.steps,
        }
    }
}

/// Файлы, занятые работающим ядром: его exe и `wintun.dll` (поднян TUN-ом).
fn busy_files(running: Option<CoreKind>) -> Vec<String> {
    running.map_or_else(Vec::new, |core| {
        vec![exe_name(core).to_owned(), "wintun.dll".to_owned()]
    })
}

fn exe_name(core: CoreKind) -> &'static str {
    match core {
        CoreKind::Xray => "xray.exe",
        CoreKind::SingBox => "sing-box.exe",
        CoreKind::SingBoxAwg => "sing-box-awg.exe",
    }
}

/// Распаковка и установка. `work` — пустой каталог службы в `ProgramData`;
/// файлы из архива сначала сверяются с манифестом и пишутся во временный, потом
/// переименовываются на место.
fn install_files(cores: &Path, work: &Path, prepared: &Prepared, busy: &[String]) -> Outcome {
    let mut outcome = Outcome {
        repaired: Vec::new(),
        busy: Vec::new(),
        steps: Vec::new(),
    };
    for (i, (component, zip)) in prepared.0.iter().enumerate() {
        // Состояние могло измениться, пока качался архив: смотрим заново.
        let files = kvt_core::components::status(cores, component);
        let broken: Vec<&kvt_core::components::ComponentFile> = component
            .files
            .iter()
            .zip(&files)
            .filter(|(_, s)| s.state != kvt_core::components::FileState::Ok)
            .map(|(f, _)| f)
            .collect();
        if broken.is_empty() {
            continue;
        }
        let unpacked = work.join(format!("x{i}"));
        let archive = work.join(format!("z{i}.zip"));
        let id = &component.id;
        // Архив уже сверен с манифестом по SHA-256 — на диск он лёг бы целиком,
        // поэтому пишем его и распаковываем системным tar.
        let step = std::fs::write(&archive, zip)
            .map_err(|e| {
                trf!(
                    "архив не записался: {}",
                    "couldn't write the archive: {}",
                    e.to_string()
                )
            })
            .and_then(|_| unpack(&archive, &unpacked));
        if let Err(step) = step {
            outcome.steps.push(trf!("«{}»: {}", "“{}”: {}", id, step));
            continue;
        }
        let mut all_ok = true;
        let mut any_busy = false;
        for f in broken {
            if busy.iter().any(|b| b.eq_ignore_ascii_case(&f.dest)) {
                any_busy = true;
                all_ok = false;
                outcome.steps.push(trf!(
                    "«{}»: файл «{}» занят работающим ядром — отключите VPN и повторите",
                    "“{}”: the file “{}” is in use by the running core — disconnect the VPN and try again",
                    id,
                    f.dest
                ));
                continue;
            }
            if let Err(step) = place(cores, &unpacked, f) {
                all_ok = false;
                outcome.steps.push(trf!("«{}»: {}", "“{}”: {}", id, step));
            }
        }
        if all_ok && !any_busy {
            outcome.repaired.push(component.id.clone());
            outcome.steps.push(trf!(
                "«{}» {}: восстановлен",
                "“{}” {}: restored",
                component.id,
                component.version
            ));
        } else if any_busy {
            outcome.busy.push(component.id.clone());
        }
    }
    if outcome.steps.is_empty() {
        outcome.steps.push(
            tr(
                "Всё цело — восстанавливать нечего",
                "Everything is intact — nothing to restore",
            )
            .into(),
        );
    } else if !outcome.repaired.is_empty() {
        rewrite_versions(cores, &mut outcome.steps);
    }
    outcome
}

/// Один файл: сверить с манифестом и записать на место через временный.
fn place(
    cores: &Path,
    unpacked: &Path,
    f: &kvt_core::components::ComponentFile,
) -> Result<(), String> {
    if !kvt_core::components::safe_rel_path(&f.src) || !kvt_core::components::safe_rel_path(&f.dest)
    {
        return Err(trf!(
            "файл «{}»: недопустимый путь в манифесте",
            "the file “{}”: invalid path in the manifest",
            f.dest
        ));
    }
    let bytes = std::fs::read(unpacked.join(&f.src)).map_err(|_| {
        trf!(
            "файл «{}» не нашёлся в архиве",
            "the file “{}” wasn't found in the archive",
            f.dest
        )
    })?;
    if sha256_hex(&bytes) != f.sha256 {
        return Err(trf!(
            "файл «{}» не совпал с манифестом",
            "the file “{}” doesn't match the manifest",
            f.dest
        ));
    }
    let dest = cores.join(&f.dest);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| trf!("«{}»: {}", "“{}”: {}", f.dest, e.to_string()))?;
    }
    let tmp = cores.join(format!("{}.kvt-new", f.dest));
    if let Err(e) = std::fs::write(&tmp, &bytes) {
        return Err(trf!("«{}»: {}", "“{}”: {}", f.dest, e.to_string()));
    }
    // std::fs::rename на Windows заменяет существующий файл (MoveFileEx).
    if let Err(e) = std::fs::rename(&tmp, &dest) {
        let _ = std::fs::remove_file(&tmp);
        return Err(trf!("«{}»: {}", "“{}”: {}", f.dest, e.to_string()));
    }
    Ok(())
}

/// `versions.json` для «О программе»: версия — у компонентов, чьи файлы целы.
fn rewrite_versions(cores: &Path, steps: &mut Vec<String>) {
    let mut map: std::collections::BTreeMap<String, String> =
        std::fs::read(cores.join("versions.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
    for c in kvt_core::components::manifest() {
        if kvt_core::components::worst(&kvt_core::components::status(cores, c))
            == kvt_core::components::FileState::Ok
        {
            map.insert(c.id.clone(), c.version.clone());
        }
    }
    if let Err(e) = serde_json::to_vec_pretty(&map)
        .map_err(|e| e.to_string())
        .and_then(|text| {
            std::fs::write(cores.join("versions.json"), text).map_err(|e| e.to_string())
        })
    {
        steps.push(trf!(
            "versions.json не переписался: {}",
            "couldn't rewrite versions.json: {}",
            e
        ));
    }
}

/// Системный tar.exe (bsdtar) распаковывает zip и не выходит за каталог
/// назначения. Возвращает шаг ошибки для отчёта, а не панику.
fn unpack(zip: &Path, dest: &Path) -> Result<(), String> {
    let system =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    std::fs::create_dir_all(dest).map_err(|e| {
        trf!(
            "архив не распаковался: {}",
            "couldn't unpack the archive: {}",
            e.to_string()
        )
    })?;
    let status = std::process::Command::new(system.join("System32").join("tar.exe"))
        .arg("-xf")
        .arg(zip)
        .arg("-C")
        .arg(dest)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(crate::zapret::CREATE_NO_WINDOW)
        .status()
        .map_err(|e| {
            trf!(
                "архив не распаковался: {}",
                "couldn't unpack the archive: {}",
                e.to_string()
            )
        })?;
    if !status.success() {
        return Err(tr("архив не распаковался", "couldn't unpack the archive").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kvt_core::components::{Component, ComponentFile};

    fn component(files: Vec<ComponentFile>) -> Component {
        Component {
            id: "test".into(),
            version: "1.0".into(),
            zip_url: String::new(),
            zip_sha256: String::new(),
            files,
        }
    }

    fn file(src: &str, dest: &str, content: &[u8]) -> ComponentFile {
        ComponentFile {
            src: src.into(),
            dest: dest.into(),
            sha256: sha256_hex(content),
        }
    }

    /// Настоящий zip — системным tar.exe, как распаковка в `unpack`. Каталог
    /// уникален на вызов: тесты идут параллельно.
    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        static CALLS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("kvt-comp-zip-{}-{call}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (name, content) in entries {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, content).unwrap();
        }
        let zip = dir.join("a.zip");
        let system = r"C:\Windows\System32\tar.exe";
        let status = std::process::Command::new(system)
            .arg("-a")
            .arg("-cf")
            .arg(&zip)
            .arg("-C")
            .arg(&dir)
            .args(entries.iter().map(|(name, _)| *name))
            .status()
            .unwrap();
        assert!(status.success());
        let bytes = std::fs::read(&zip).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        bytes
    }

    fn scratch(name: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("kvt-comp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (cores, work) = (root.join("cores"), root.join("work"));
        std::fs::create_dir_all(&cores).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        (cores, work)
    }

    #[test]
    fn busy_files_follow_the_running_core() {
        assert!(busy_files(None).is_empty());
        for (core, exe) in [
            (CoreKind::Xray, "xray.exe"),
            (CoreKind::SingBox, "sing-box.exe"),
            (CoreKind::SingBoxAwg, "sing-box-awg.exe"),
        ] {
            assert_eq!(
                busy_files(Some(core)),
                vec![exe.to_owned(), "wintun.dll".into()]
            );
        }
    }

    #[test]
    fn missing_files_are_restored() {
        let (cores, work) = scratch("restore");
        let c = component(vec![
            file("dir/x.exe", "x.exe", b"good"),
            file("dir/L", "licenses/L.txt", b"lic"),
        ]);
        let zip = zip_of(&[("dir/x.exe", b"good"), ("dir/L", b"lic")]);
        let prepared = Prepared(vec![(c, zip)]);

        let outcome = install_files(&cores, &work, &prepared, &[]);
        assert_eq!(outcome.repaired, vec!["test".to_owned()]);
        assert!(outcome.busy.is_empty());
        assert_eq!(std::fs::read(cores.join("x.exe")).unwrap(), b"good");
        assert_eq!(std::fs::read(cores.join("licenses/L.txt")).unwrap(), b"lic");
        // versions.json переписался: версии — у целых компонентов из манифеста
        // сборки (тестовый сюда не входит, он в другом тесте).
        let versions: std::collections::BTreeMap<String, String> =
            serde_json::from_slice(&std::fs::read(cores.join("versions.json")).unwrap()).unwrap();
        assert_eq!(versions.get("test"), None);
        let _ = std::fs::remove_dir_all(cores.parent().unwrap());
    }

    #[test]
    fn intact_files_are_not_touched() {
        let (cores, work) = scratch("intact");
        let c = component(vec![file("dir/x.exe", "x.exe", b"good")]);
        std::fs::write(cores.join("x.exe"), b"good").unwrap();
        let zip = zip_of(&[("dir/x.exe", b"good")]);
        let prepared = Prepared(vec![(c, zip)]);

        let outcome = install_files(&cores, &work, &prepared, &[]);
        assert_eq!(outcome.repaired, Vec::<String>::new());
        assert_eq!(outcome.steps.len(), 1, "всё цело — одним шагом");
        let _ = std::fs::remove_dir_all(cores.parent().unwrap());
    }

    #[test]
    fn busy_files_are_skipped() {
        let (cores, work) = scratch("busy");
        let c = component(vec![file("dir/x.exe", "x.exe", b"good")]);
        let zip = zip_of(&[("dir/x.exe", b"good")]);
        let prepared = Prepared(vec![(c, zip)]);

        let outcome = install_files(&cores, &work, &prepared, &["x.exe".to_owned()]);
        assert!(outcome.repaired.is_empty());
        assert_eq!(outcome.busy, vec!["test".to_owned()]);
        assert!(!cores.join("x.exe").exists(), "занятый файл не подменяется");
        let _ = std::fs::remove_dir_all(cores.parent().unwrap());
    }

    #[test]
    fn wrong_content_is_refused() {
        let (cores, work) = scratch("wrong");
        let c = component(vec![file("dir/x.exe", "x.exe", b"good")]);
        // В архиве не то, что обещает манифест: даже при верном архиве файл
        // сверяется ещё раз.
        let zip = zip_of(&[("dir/x.exe", b"evil")]);
        let prepared = Prepared(vec![(c, zip)]);

        let outcome = install_files(&cores, &work, &prepared, &[]);
        assert!(outcome.repaired.is_empty());
        assert!(!cores.join("x.exe").exists(), "чужой файл не ставится");
        let _ = std::fs::remove_dir_all(cores.parent().unwrap());
    }

    #[test]
    fn missing_entry_in_archive_is_reported() {
        let (cores, work) = scratch("noentry");
        let c = component(vec![file("dir/x.exe", "x.exe", b"good")]);
        let zip = zip_of(&[("dir/other.txt", b"x")]);
        let prepared = Prepared(vec![(c, zip)]);

        let outcome = install_files(&cores, &work, &prepared, &[]);
        assert!(outcome.repaired.is_empty());
        assert_eq!(outcome.steps.len(), 1, "одна причина, не шаг на файл");
        assert!(!cores.join("x.exe").exists());
        let _ = std::fs::remove_dir_all(cores.parent().unwrap());
    }

    #[test]
    fn versions_keep_entries_of_other_components() {
        let (cores, work) = scratch("versions");
        let c = component(vec![file("dir/x.exe", "x.exe", b"good")]);
        std::fs::write(
            cores.join("versions.json"),
            br#"{"sing-box":"1.14.4","old":"9.9"}"#,
        )
        .unwrap();
        let zip = zip_of(&[("dir/x.exe", b"good")]);
        let prepared = Prepared(vec![(c, zip)]);

        install_files(&cores, &work, &prepared, &[]);
        let versions: std::collections::BTreeMap<String, String> =
            serde_json::from_slice(&std::fs::read(cores.join("versions.json")).unwrap()).unwrap();
        // Чужие записи сохраняются; тестового компонента в манифесте нет.
        assert_eq!(versions.get("old").map(String::as_str), Some("9.9"));
        assert_eq!(versions.get("test"), None);
        let _ = std::fs::remove_dir_all(cores.parent().unwrap());
    }

    /// Неудачная установка оставляет `x.exe.kvt-new` — временные файлы не
    /// считаются частью компонента и на статус не влияют.
    #[test]
    fn leftover_temp_files_do_not_confuse_status() {
        let (cores, _work) = scratch("leftover");
        let c = component(vec![file("dir/x.exe", "x.exe", b"good")]);
        std::fs::write(cores.join("x.exe"), b"good").unwrap();
        std::fs::write(cores.join("x.exe.kvt-new"), b"half").unwrap();
        let files = kvt_core::components::status(&cores, &c);
        assert_eq!(
            kvt_core::components::worst(&files),
            kvt_core::components::FileState::Ok
        );
        let _ = std::fs::remove_dir_all(cores.parent().unwrap());
    }

    /// Настоящие архивы из манифеста скачиваются и совпадают с закреплёнными
    /// SHA-256 — гарантия, что «Восстановить» сработает, когда понадобится.
    /// С сетью, поэтому запускать вручную:
    /// `cargo test -p kvt-service real_archives -- --ignored`.
    #[test]
    #[ignore = "качает ~55 МБ с GitHub и wintun.net"]
    fn real_archives_match_the_manifest() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let http = NetClient::new(kvt_core::netlog::Purpose::Update).unwrap();
            for c in kvt_core::components::manifest() {
                let bytes = http.get(&c.zip_url, MAX_ZIP).await.unwrap();
                assert_eq!(
                    sha256_hex(&bytes),
                    c.zip_sha256,
                    "{}: архив не совпал — источник релиза изменился?",
                    c.id
                );
                eprintln!("архив «{}» цел", c.id);
            }
        });
    }
}
