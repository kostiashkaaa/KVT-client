//! Релизы Flowseal: версия комплекта, адрес и хэш архива, известные хэши программ, разбор
//! ответа GitHub. Сами файлы скачивает и проверяет служба.

use serde::{Deserialize, Serialize};

/// Версия релиза Flowseal, с которым собран KVT (`scripts/fetch-zapret.ps1`).
pub const FLOWSEAL_VERSION: &str = "2.0.0";

/// Архив релиза, с которым собран KVT: им «Переустановить» восстанавливает комплект.
pub const ARCHIVE_SHA256: &str = "d684dd566ff286a4c4fc5615e06455058859f01e98142e2853468a9509ac3d70";
/// Линия Flowseal, которую KVT умеет запускать: 2.x работает на `winws2` и Lua (zapret2).
/// Линия 1.x была на `winws` (zapret 1) — её стратегии белый список больше не примет.
/// Следующую линию (3.x) KVT тоже не ставит сам, поэтому `releases/latest` не годится:
/// берётся список релизов, а в нём — лучший стабильный 2.x.
pub const ENGINE_MAJOR: u64 = 2;

/// Последние релизы одним запросом (в списке и предварительные: по ним видно, что вышла
/// следующая линия). Двадцати хватает с запасом: стабильный 2.x должен быть среди них.
pub const RELEASES_API: &str =
    "https://api.github.com/repos/Flowseal/zapret-discord-youtube/releases?per_page=20";
const DOWNLOAD_PREFIX: &str =
    "https://github.com/Flowseal/zapret-discord-youtube/releases/download/";

pub fn archive_url(version: &str) -> String {
    format!("{DOWNLOAD_PREFIX}{version}/zapret-discord-youtube-{version}.zip")
}

/// Исполняемые файлы комплекта (`bin`): они работают от SYSTEM.
pub const BINARIES: &[&str] = &[
    "winws2.exe",
    "WinDivert.dll",
    "WinDivert64.sys",
    "cygwin1.dll",
];

/// Проверенные SHA-256 исполняемых файлов. Служба сверяет их перед каждым запуском,
/// а обновление Flowseal принимает новые файлы, только если их хэш есть здесь:
/// новые исполняемые файлы приходят с обновлением KVT, а не из интернета.
///
/// Flowseal 2.0.0 несёт файлы официального релиза bol-van/zapret2 v1.0.7
/// (`binaries/windows-x86_64`, хэши совпадают с его `sha256sum.txt`).
pub const BINARY_HASHES: &[(&str, &str)] = &[
    (
        "winws2.exe",
        "9f25492575ff7c3f9e0d6211daac85704c309a0ca695423f0276d9ebde3156aa",
    ),
    (
        "WinDivert.dll",
        "16abd6a029e65557c6a309bea7b13bf81fff4e193567582e1cddbf6719f323e0",
    ),
    (
        "WinDivert64.sys",
        "8da085332782708d8767bcace5327a6ec7283c17cfb85e40b03cd2323a90ddc2",
    ),
    (
        "cygwin1.dll",
        "103104a52e5293ce418944725df19e2bf81ad9269b9a120d71d39028e821499b",
    ),
];

/// Скрипты Lua комплекта (`lua`). Это код: winws2 выполняет его от SYSTEM со
/// стандартными библиотеками Lua (файлы, процессы), поэтому скрипты проверяются так же,
/// как программы, — по SHA-256 перед каждым запуском и при обновлении.
///
/// `zapret-lib.lua` и `zapret-antidpi.lua` — из zapret2 v1.0.7 (тот же текст, переводы
/// строк CRLF), остальные — Flowseal: загрузка фейков из `bin`, `quic_upgrade` и YouTube WS.
pub const LUA_HASHES: &[(&str, &str)] = &[
    (
        "zapret-lib.lua",
        "030c92f6b42d98348c4f7d2ffa1a27af6743baa0bb38fa45cc0a08d6b02ea150",
    ),
    (
        "zapret-antidpi.lua",
        "e4e07321921e8f28d2e93844d51674eddff19901d04f8f659ae06d589edd7ce7",
    ),
    (
        "blobs.lua",
        "7442f8f32d4d72ef6b24b754f02c9dbba2e40b0c609865350178a21ac984b18e",
    ),
    (
        "quic-upgrade.lua",
        "3442b4a6a2cf17231750ea679a46f3f555a664f53b8fbf7d1b4cfb9b6d23c6b1",
    ),
    (
        "wssize-compensate.lua",
        "c35f447284eca0c3f17ac8520e004ef88230a74be3863e5dd6ece2d9a8e7b02a",
    ),
    (
        "wssize-retry.lua",
        "e4b9c19ce54f1ff5a6e8cd775147fc6e43d8bfeb6f1865210ee67a264a67608e",
    ),
];

fn known(table: &[(&str, &str)], name: &str, sha256: &str) -> bool {
    table
        .iter()
        .any(|(n, h)| n.eq_ignore_ascii_case(name) && h.eq_ignore_ascii_case(sha256))
}

pub fn binary_known(name: &str, sha256: &str) -> bool {
    known(BINARY_HASHES, name, sha256)
}

/// Скрипт Lua с таким именем и хэшем KVT знает ([`LUA_HASHES`]).
pub fn lua_known(name: &str, sha256: &str) -> bool {
    known(LUA_HASHES, name, sha256)
}

/// Имена скриптов Lua комплекта.
pub fn lua_scripts() -> impl Iterator<Item = &'static str> {
    LUA_HASHES.iter().map(|(n, _)| *n)
}

/// Версия Flowseal: только цифры и точки (`2.0.0`).
pub fn valid_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 20
        && v.split('.')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// `a` новее `b` (по числам: 2.0.10 новее 2.0.9).
pub fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> { v.split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    parts(a) > parts(b)
}

/// Последний релиз Flowseal нашей линии ([`ENGINE_MAJOR`]) по ответу API GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub version: String,
    pub zip_url: String,
    pub sha256: String,
    /// Версия следующей линии (`3.0.0-rc`), если Flowseal её уже выпустил — в том числе
    /// предварительную. KVT её не ставит: окно только сообщает, что она есть.
    #[serde(default)]
    pub newer_line: Option<String>,
}

/// Ответ GitHub о релизе Flowseal не подошёл.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ReleaseError {
    #[error("{}", crate::trf!("ответ GitHub: {}", "GitHub response: {}", .0))]
    Json(String),
    #[error("{}", crate::trf!("непонятная версия «{}»", "unrecognized version “{}”", .0))]
    Version(String),
    #[error(
        "{}",
        crate::i18n::tr("в релизе нет архива zip", "the release has no zip archive")
    )]
    NoZip,
    #[error(
        "{}",
        crate::i18n::tr(
            "у архива нет SHA-256 от GitHub",
            "the archive has no SHA-256 from GitHub",
        )
    )]
    NoHash,
    #[error("{}", crate::trf!(
        "среди последних релизов нет стабильной версии {}.x",
        "there is no stable {}.x version among the latest releases",
        ENGINE_MAJOR
    ))]
    NoCompatible,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

impl RawRelease {
    fn version(&self) -> &str {
        self.tag_name.trim_start_matches('v')
    }
}

/// Номер линии по началу версии: `3.0.0-rc2` → 3. Не число (или не влезает в `u64`) —
/// `None`.
fn major(version: &str) -> Option<u64> {
    let digits: String = version.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Версию из чужого ответа показываем в окне — только буквы, цифры и `.-+`.
fn displayable(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 32
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
}

/// Разбор одного релиза (объект ответа GitHub). Ссылка — только на релизы Flowseal, хэш
/// — из `digest` (GitHub считает его сам при загрузке файла).
pub fn parse_release(json: &[u8]) -> Result<Release, ReleaseError> {
    let raw: RawRelease =
        serde_json::from_slice(json).map_err(|e| ReleaseError::Json(e.to_string()))?;
    release_from(raw)
}

/// Разбор списка релизов (`/releases`): лучший стабильный релиз линии [`ENGINE_MAJOR`], а
/// выпущенная следующая линия — в `newer_line`. Черновики и предварительные релизы нашей
/// линии пропускаются, порядок в ответе не важен: версии сравниваются по числам.
pub fn parse_releases(json: &[u8]) -> Result<Release, ReleaseError> {
    let raws: Vec<RawRelease> =
        serde_json::from_slice(json).map_err(|e| ReleaseError::Json(e.to_string()))?;
    let mut ours: Option<RawRelease> = None;
    let mut newer_line: Option<String> = None;
    for raw in raws {
        if raw.draft {
            continue;
        }
        let version = raw.version();
        match major(version) {
            // В ответе новые релизы идут первыми, поэтому берём первую найденную линию.
            Some(m) if m > ENGINE_MAJOR && newer_line.is_none() && displayable(version) => {
                newer_line = Some(version.to_owned());
            }
            Some(ENGINE_MAJOR)
                if !raw.prerelease
                    && valid_version(version)
                    && ours
                        .as_ref()
                        .is_none_or(|best| newer(version, best.version())) =>
            {
                ours = Some(raw);
            }
            _ => {}
        }
    }
    let mut release = release_from(ours.ok_or(ReleaseError::NoCompatible)?)?;
    release.newer_line = newer_line;
    Ok(release)
}

fn release_from(raw: RawRelease) -> Result<Release, ReleaseError> {
    let version = raw.version().to_owned();
    if !valid_version(&version) {
        return Err(ReleaseError::Version(raw.tag_name));
    }
    let expected = archive_url(&version);
    let asset = raw
        .assets
        .into_iter()
        .find(|a| a.name.ends_with(".zip") && a.browser_download_url == expected)
        .ok_or(ReleaseError::NoZip)?;
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(ReleaseError::NoHash)?
        .to_ascii_lowercase();
    Ok(Release {
        version,
        zip_url: asset.browser_download_url,
        sha256,
        newer_line: None,
    })
}
