//! Обновление прокси без выпуска KVT: кнопка «Обновить прокси» ставит последний
//! стабильный релиз valnesfjord/tg-ws-proxy-rs рядом с версией из поставки.
//!
//! Версия из поставки (`tgproxy\` рядом с kvt.exe) закреплена по SHA-256 в коде. Новую
//! заранее закрепить нельзя, поэтому доверие к ней другое — к релизу на GitHub:
//! - ссылка только на релиз этого репозитория, архив сверяется с `digest` из API GitHub
//!   (защита от порчи по дороге, но не от того, кто выложил релиз);
//! - до переключения новая программа должна назвать свою версию и понимать все флаги,
//!   которые передаёт ей KVT (иначе, например, без `--host` она слушала бы все адреса);
//! - работает с правами пользователя в Job Object, как и версия из поставки, и ставится
//!   только по кнопке, не сама;
//! - завершилась сразу после запуска — KVT возвращается к версии из поставки.
//!
//! Файлы — в `%LOCALAPPDATA%\dev.kvt.client\tgproxy\<версия>\`, выбранная версия и SHA-256
//! программы — в `active.json` рядом. Хэш в той же папке пользователя защищает только от
//! порчи файла, не от программ этого же пользователя. Пришёл KVT с той же или более
//! новой версией в поставке — скачанная больше не нужна и удаляется.

use super::error::TgProxyError;
use super::job::Job;
use super::{command, exe_path, net, verify, VERSION};
use crate::AppState;
use kvt_core::tgproxy::{self, EXE};
use kvt_core::zapret::{newer, valid_version};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager};
use windows_sys::Win32::Foundation::HANDLE;

const DIR: &str = "tgproxy";
const ACTIVE: &str = "active.json";
/// Архив релиза — около 2 МБ; больше 32 МБ — не он.
const MAX_ZIP: usize = 32 * 1024 * 1024;
/// Сама программа — около 5 МБ.
const MAX_EXE: u64 = 64 * 1024 * 1024;
/// Сколько ждать ответа на `--version` и `--help`.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);

static UPDATING: AtomicBool = AtomicBool::new(false);
/// Скачанная версия, которая завершилась сразу после запуска (до следующего обновления).
static REJECTED: Mutex<Option<String>> = Mutex::new(None);

#[derive(Serialize, Deserialize)]
struct Active {
    version: String,
    sha256: String,
}

/// Какая программа прокси запускается.
pub(super) struct Selected {
    pub path: PathBuf,
    pub version: String,
    /// Скачанная кнопкой «Обновить прокси», а не из поставки.
    pub updated: bool,
}

fn root(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_local_data_dir().ok().map(|d| d.join(DIR))
}

pub(super) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn read_active(root: &Path) -> Option<Active> {
    let active: Active = serde_json::from_slice(&std::fs::read(root.join(ACTIVE)).ok()?).ok()?;
    let hash_ok = active.sha256.len() == 64 && active.sha256.bytes().all(|b| b.is_ascii_hexdigit());
    (valid_version(&active.version) && hash_ok).then_some(active)
}

/// Скачанная версия, если она новее версии из поставки и цела. `clean` — убрать то, что
/// больше не нужно: скачанное, если KVT пришёл с той же или более новой версией, и
/// прежние скачанные версии. Пока идёт обновление, не убирает ничего: новая версия уже
/// лежит в своей папке, а `active.json` на неё ещё не указывает.
fn downloaded(app: &AppHandle, clean: bool) -> Option<Selected> {
    let clean = clean && !UPDATING.load(Ordering::SeqCst);
    let root = root(app)?;
    let active = read_active(&root)?;
    if !newer(&active.version, VERSION) {
        if !clean {
            return None;
        }
        tracing::info!(
            version = %active.version,
            "в поставке KVT прокси не старее скачанного — скачанный удалён"
        );
        let _ = std::fs::remove_dir_all(&root);
        return None;
    }
    let path = root.join(&active.version).join(EXE);
    let intact = std::fs::read(&path).is_ok_and(|b| sha256_hex(&b) == active.sha256);
    if !intact {
        tracing::warn!(
            version = %active.version,
            "скачанный прокси пропал или изменён — запуск версии из поставки"
        );
        return None;
    }
    // Прежние скачанные версии: прокси с ними уже не работает.
    if let Some(entries) = clean.then(|| std::fs::read_dir(&root).ok()).flatten() {
        for e in entries.flatten() {
            if e.path().is_dir() && e.file_name() != active.version.as_str() {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    Some(Selected {
        path,
        version: active.version,
        updated: true,
    })
}

/// Программа для запуска: скачанная, если она новее и цела, иначе из поставки (со
/// сверкой закреплённого хэша).
pub(super) fn select(app: &AppHandle) -> Result<Selected, TgProxyError> {
    if let Some(s) = downloaded(app, true) {
        return Ok(s);
    }
    let exe = exe_path().ok_or(TgProxyError::NoAppFolder)?;
    verify(&exe)?;
    Ok(Selected {
        path: exe,
        version: VERSION.to_owned(),
        updated: false,
    })
}

/// Версия, которая будет запущена, и скачана ли она (для окна, без сверки поставки).
pub(super) fn current(app: &AppHandle) -> (String, bool) {
    downloaded(app, false).map_or_else(|| (VERSION.to_owned(), false), |s| (s.version, true))
}

/// Цела ли программа, которая запустится (для вкладки «Компоненты»): той же
/// выборкой, что при запуске, со сверкой хэша.
pub(super) fn intact(app: &AppHandle) -> bool {
    select(app).is_ok()
}

pub(super) fn rejected() -> Option<String> {
    REJECTED.lock().ok().and_then(|r| r.clone())
}

/// Скачанная версия завершилась сразу после запуска: дальше — версия из поставки.
pub(super) fn reject(app: &AppHandle, version: &str) {
    tracing::warn!(%version, "скачанный прокси завершился сразу после запуска — возврат к версии из поставки");
    if let Some(root) = root(app) {
        let _ = std::fs::remove_file(root.join(ACTIVE));
    }
    if let Ok(mut r) = REJECTED.lock() {
        *r = Some(version.to_owned());
    }
}

/// «Вернуть версию из KVT»: скачанные версии удаляются. Прокси должен быть остановлен.
pub(super) fn remove(app: &AppHandle) -> Result<(), TgProxyError> {
    let Some(root) = root(app) else {
        return Ok(());
    };
    match std::fs::remove_dir_all(&root) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(TgProxyError::io(e)),
    }
}

/// Итог «Обновить прокси».
pub(super) enum Installed {
    /// Поставлена эта версия.
    New(String),
    /// Новее работающей версии нет.
    Latest(String),
}

/// Скачивает последний релиз, проверяет и делает его версией для запуска. Работающий
/// прокси не трогает — перезапускает вызывающий.
pub(super) async fn install(app: &AppHandle, state: &AppState) -> Result<Installed, TgProxyError> {
    if UPDATING.swap(true, Ordering::SeqCst) {
        return Err(TgProxyError::Updating);
    }
    let result = install_inner(app, state).await;
    UPDATING.store(false, Ordering::SeqCst);
    result
}

async fn install_inner(app: &AppHandle, state: &AppState) -> Result<Installed, TgProxyError> {
    let release = tgproxy::parse_release(&net::release(state).await?)?;
    let (current, _) = current(app);
    if !newer(&release.version, &current) {
        return Ok(Installed::Latest(current));
    }
    let zip = net::download(
        &state.governor,
        &release.zip_url,
        MAX_ZIP,
        kvt_core::i18n::tr("архив прокси Telegram", "Telegram proxy archive"),
    )
    .await?;
    if sha256_hex(&zip) != release.sha256 {
        return Err(TgProxyError::HashMismatch);
    }
    let exe = extract_exe(&zip, MAX_EXE)?;
    let root = root(app).ok_or(TgProxyError::NoDataFolder)?;
    let dir = root.join(&release.version);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(TgProxyError::io)?;
    let path = dir.join(EXE);
    std::fs::write(&path, &exe).map_err(TgProxyError::io)?;
    if let Err(e) = check_binary(&path, &release.version).await {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    let active = serde_json::to_vec(&Active {
        version: release.version.clone(),
        sha256: sha256_hex(&exe),
    })
    .map_err(TgProxyError::io)?;
    crate::atomic::write(&root.join(ACTIVE), &root.join("active.json.tmp"), &active)
        .map_err(TgProxyError::io)?;
    if let Ok(mut r) = REJECTED.lock() {
        *r = None;
    }
    tracing::info!(version = %release.version, "прокси Telegram обновлён");
    Ok(Installed::New(release.version))
}

/// Единственный `tg-ws-proxy.exe` из архива: в любой папке архива, но пишется всегда в
/// свой путь — имя и путь из архива никуда не идут. Больше `max` байт, не программа
/// Windows (`MZ`), ноль или два таких файла — архив не тот.
fn extract_exe(zip: &[u8], max: u64) -> Result<Vec<u8>, TgProxyError> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|_| TgProxyError::BadArchive)?;
    let mut found = None;
    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|_| TgProxyError::BadArchive)?;
        // Имя не в UTF-8 — не наш файл.
        let Ok(name) = file.name() else {
            continue;
        };
        let base = name.rsplit(['/', '\\']).next().unwrap_or(&name);
        if !file.is_file() || !base.eq_ignore_ascii_case(EXE) {
            continue;
        }
        if found.replace(i).is_some() {
            return Err(TgProxyError::BadArchive);
        }
    }
    let file = archive
        .by_index(found.ok_or(TgProxyError::BadArchive)?)
        .map_err(|_| TgProxyError::BadArchive)?;
    if file.size() > max {
        return Err(TgProxyError::BadArchive);
    }
    let mut out = Vec::new();
    // Размер из заголовка мог солгать: читаем не больше `max + 1`.
    file.take(max + 1)
        .read_to_end(&mut out)
        .map_err(|_| TgProxyError::BadArchive)?;
    if out.len() as u64 > max || !out.starts_with(b"MZ") {
        return Err(TgProxyError::BadArchive);
    }
    Ok(out)
}

/// Новая программа называет ту версию, что в релизе, и понимает все флаги KVT.
async fn check_binary(exe: &Path, version: &str) -> Result<(), TgProxyError> {
    let out = run_for_output(exe, "--version").await?;
    if !tgproxy::version_output_matches(&out, version) {
        return Err(TgProxyError::Incompatible("--version"));
    }
    let help = run_for_output(exe, "--help").await?;
    if !tgproxy::help_supports_args(&help) {
        return Err(TgProxyError::Incompatible("--help"));
    }
    Ok(())
}

/// Запуск с одним флагом и чтение вывода: без окна, в Job Object, не дольше 10 секунд.
async fn run_for_output(exe: &Path, flag: &str) -> Result<String, TgProxyError> {
    let child = command(exe)
        .arg(flag)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| TgProxyError::Start(e.to_string()))?;
    let job = Job::kill_on_close().map_err(TgProxyError::io)?;
    if let Some(handle) = child.raw_handle() {
        job.assign(handle as HANDLE).map_err(TgProxyError::io)?;
    }
    let output = tokio::time::timeout(CHECK_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| TgProxyError::Incompatible(flag_name(flag)))?
        .map_err(TgProxyError::io)?;
    if !output.status.success() {
        return Err(TgProxyError::Incompatible(flag_name(flag)));
    }
    // Справка — до 64 КБ; больше не читаем.
    let text = &output.stdout[..output.stdout.len().min(64 * 1024)];
    Ok(String::from_utf8_lossy(text).into_owned())
}

fn flag_name(flag: &str) -> &'static str {
    if flag == "--version" {
        "--version"
    } else {
        "--help"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, data) in entries {
                zip.start_file(*name, options).unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn takes_the_only_proxy_exe_from_the_archive() {
        let exe: &[u8] = b"MZ\x90\x00proxy";
        let ok = |entries: &[(&str, &[u8])]| extract_exe(&zip_of(entries), 1024);
        assert_eq!(ok(&[("tg-ws-proxy.exe", exe)]).unwrap(), exe);
        assert_eq!(
            ok(&[("README.md", b"x"), ("bin/tg-ws-proxy.exe", exe)]).unwrap(),
            exe
        );
        // Путь из архива не используется: «../» в имени не выводит файл за папку.
        assert_eq!(ok(&[("../../tg-ws-proxy.exe", exe)]).unwrap(), exe);
    }

    #[test]
    fn bad_archives_are_rejected() {
        let exe: &[u8] = b"MZ\x90\x00proxy";
        let bad = |entries: &[(&str, &[u8])]| {
            matches!(
                extract_exe(&zip_of(entries), 1024),
                Err(TgProxyError::BadArchive)
            )
        };
        assert!(bad(&[("README.md", b"x")]));
        assert!(bad(&[("tg-ws-proxy.exe", exe), ("x/tg-ws-proxy.exe", exe)]));
        assert!(bad(&[("tg-ws-proxy.exe", b"#!/bin/sh\nrm -rf /")]));
        assert!(bad(&[("tg-ws-proxy.exe", b"")]));
        let mut big = b"MZ".to_vec();
        big.resize(2048, 0);
        assert!(bad(&[("tg-ws-proxy.exe", &big)]));
        assert!(matches!(
            extract_exe(b"not a zip", 1024),
            Err(TgProxyError::BadArchive)
        ));
    }

    /// Настоящий последний релиз: ответ GitHub, перенаправление за архивом, SHA-256,
    /// распаковка и проверка программы. С сетью, поэтому запускается вручную:
    /// `cargo test -p kvt-app real_release -- --ignored`.
    #[test]
    #[ignore]
    fn real_release_passes_every_step() {
        use kvt_core::governor::{NetGovernor, NetPolicy};
        tauri::async_runtime::block_on(async {
            let g = Mutex::new(NetGovernor::new(NetPolicy::default()));
            let body = net::get(
                &g,
                tgproxy::RELEASES_API,
                kvt_core::netlog::Purpose::Update,
                256 * 1024,
                "test",
            )
            .await
            .unwrap();
            let release = tgproxy::parse_release(&body).unwrap();
            let zip = net::download(&g, &release.zip_url, MAX_ZIP, "test")
                .await
                .unwrap();
            assert_eq!(sha256_hex(&zip), release.sha256);
            let exe = extract_exe(&zip, MAX_EXE).unwrap();
            let dir = std::env::temp_dir().join(format!("kvt-tgproxy-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(EXE);
            std::fs::write(&path, &exe).unwrap();
            let checked = check_binary(&path, &release.version).await;
            let _ = std::fs::remove_dir_all(&dir);
            checked.unwrap();
            eprintln!("релиз {} прошёл все шаги", release.version);
        });
    }

    /// Программа из поставки проходит ту же проверку, что и новая версия. Без
    /// `scripts\fetch-tgproxy.ps1` тест пропускается.
    #[test]
    fn bundled_binary_passes_the_update_check() {
        let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/debug/tgproxy")
            .join(EXE);
        if !exe.exists() {
            eprintln!("нет {}, пропуск", exe.display());
            return;
        }
        if std::fs::read(&exe).map(|b| sha256_hex(&b)).ok().as_deref()
            != Some(super::super::EXE_SHA256)
        {
            eprintln!("{} не той версии, пропуск", exe.display());
            return;
        }
        tauri::async_runtime::block_on(async {
            check_binary(&exe, VERSION).await.unwrap();
            assert!(matches!(
                check_binary(&exe, "9.9.9").await,
                Err(TgProxyError::Incompatible("--version"))
            ));
        });
    }
}
