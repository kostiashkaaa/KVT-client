//! Манифест закреплённых компонентов (ядра, Wintun) и проверка их состояния.
//!
//! Манифест вшит в сборку (`presets/components.json`) и повторяет то, что кладёт
//! установщик KVT: версии, ссылки на архивы и SHA-256 закреплены вместе с выпуском.
//! «Восстановить» на вкладке «Компоненты» докачивает только до этих версий —
//! свежих с апстрима KVT не ставит («Чего не делаем» в ARCHITECTURE.md). Сеть,
//! распаковку и установку делает служба (`kvt-service::components`); здесь —
//! данные и сверка файлов с манифестом.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::LazyLock;

/// Вшитый манифест. Данные свои, не из сети: разбор один раз, тест ловит ошибки
/// ручной правки (`manifest_is_well_formed`).
static MANIFEST: LazyLock<Vec<Component>> = LazyLock::new(|| {
    let parsed: ManifestFile =
        serde_json::from_str(include_str!("../../../presets/components.json"))
            .expect("presets/components.json не разобрался");
    parsed.components
});

#[derive(Debug, Deserialize)]
struct ManifestFile {
    components: Vec<Component>,
}

/// Компонент из манифеста: ядро или Wintun.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Component {
    /// Идентификатор, как в `cores\versions.json` (xray, sing-box, wintun).
    pub id: String,
    /// Версия этой сборки KVT.
    pub version: String,
    /// Архив релиза, из которого берутся файлы. Только https.
    pub zip_url: String,
    /// SHA-256 архива.
    pub zip_sha256: String,
    /// Файлы компонента: где лежат в архиве и куда ставятся относительно
    /// каталога ядер.
    pub files: Vec<ComponentFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ComponentFile {
    /// Путь внутри архива.
    pub src: String,
    /// Путь относительно каталога ядер (`licenses\…` для текстов лицензий).
    pub dest: String,
    /// SHA-256 содержимого файла.
    pub sha256: String,
}

/// Что с одним файлом компонента.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    /// Есть и совпадает с манифестом.
    Ok,
    /// Файла нет.
    Missing,
    /// Есть, но содержимое не совпадает с манифестом (версия чужая или битая).
    Altered,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileStatus {
    /// Куда файл должен лечиться (`dest` манифеста).
    pub name: String,
    pub state: FileState,
}

pub fn manifest() -> &'static [Component] {
    &MANIFEST
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Состояние файлов компонента в каталоге ядер `dir`.
pub fn status(dir: &Path, component: &Component) -> Vec<FileStatus> {
    component
        .files
        .iter()
        .map(|f| FileStatus {
            name: f.dest.clone(),
            state: file_state(&dir.join(&f.dest), &f.sha256),
        })
        .collect()
}

fn file_state(path: &Path, expected: &str) -> FileState {
    match std::fs::read(path) {
        Ok(bytes) if sha256_hex(&bytes) == expected => FileState::Ok,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => FileState::Missing,
        // Прочитать не вышло (права, занят) — как отсутствующий: восстановить.
        Err(_) => FileState::Missing,
        Ok(_) => FileState::Altered,
    }
}

/// Худшее состояние по файлам — каким показывать компонент целиком.
pub fn worst(files: &[FileStatus]) -> FileState {
    if files.iter().any(|f| f.state == FileState::Missing) {
        FileState::Missing
    } else if files.iter().any(|f| f.state == FileState::Altered) {
        FileState::Altered
    } else {
        FileState::Ok
    }
}

/// Относительный путь без фокусов: без диска, без «..», не пустой. Манифест —
/// данные сборки, но пути из него попадают в `join` — проверка лишней не бывает.
pub fn safe_rel_path(p: &str) -> bool {
    !p.is_empty()
        && !p.contains("..")
        && !p.contains(':')
        && !p.starts_with(['/', '\\'])
        && !p.ends_with('\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Своё имя на тест: каталоги чистятся в конце, а тесты идут параллельно.
    fn dir(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("kvt-components-{name}-{}", std::process::id()))
    }

    #[test]
    fn manifest_is_well_formed() {
        let all = manifest();
        assert_eq!(
            all.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["xray", "sing-box", "sing-box-awg", "wintun"],
            "порядок и состав — на нём строится вкладка «Компоненты»"
        );
        for c in all {
            assert!(c.zip_url.starts_with("https://"), "{}: только https", c.id);
            assert!(!c.version.is_empty(), "{}", c.id);
            assert_eq!(c.zip_sha256.len(), 64, "{}", c.id);
            assert!(!c.files.is_empty(), "{}: без файлов нечего проверять", c.id);
            for f in &c.files {
                assert!(safe_rel_path(&f.src), "{}: src {}", c.id, f.src);
                assert!(safe_rel_path(&f.dest), "{}: dest {}", c.id, f.dest);
                assert_eq!(f.sha256.len(), 64, "{}: {}", c.id, f.dest);
                assert!(
                    f.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
                    "{}: {}",
                    c.id,
                    f.dest
                );
            }
        }
    }

    #[test]
    fn status_sees_whole_missing_and_altered() {
        let c = Component {
            id: "test".into(),
            version: "1".into(),
            zip_url: String::new(),
            zip_sha256: String::new(),
            files: vec![ComponentFile {
                src: "a.exe".into(),
                dest: "a.exe".into(),
                sha256: sha256_hex(b"good"),
            }],
        };
        let dir = dir("whole");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        assert_eq!(
            status(&dir, &c),
            vec![FileStatus {
                name: "a.exe".into(),
                state: FileState::Missing
            }]
        );
        assert_eq!(worst(&status(&dir, &c)), FileState::Missing);

        std::fs::write(dir.join("a.exe"), b"good").unwrap();
        assert_eq!(worst(&status(&dir, &c)), FileState::Ok);

        std::fs::write(dir.join("a.exe"), b"bad").unwrap();
        assert_eq!(worst(&status(&dir, &c)), FileState::Altered);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Подкаталог `dest` (лицензии) создаётся не всегда — статус такое честно
    /// зовёт отсутствующим, а не падает.
    #[test]
    fn missing_subdirectory_is_missing_not_error() {
        let c = Component {
            id: "test".into(),
            version: "1".into(),
            zip_url: String::new(),
            zip_sha256: String::new(),
            files: vec![ComponentFile {
                src: "L".into(),
                dest: "licenses/L.txt".into(),
                sha256: sha256_hex(b"x"),
            }],
        };
        let dir = dir("subdir").join("nested");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(worst(&status(&dir, &c)), FileState::Missing);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_paths_reject_tricks() {
        assert!(safe_rel_path("xray.exe"));
        assert!(safe_rel_path("licenses/Wintun-LICENSE.txt"));
        assert!(!safe_rel_path(""));
        assert!(!safe_rel_path("..\\..\\x.exe"));
        assert!(!safe_rel_path("C:\\x.exe"));
        assert!(!safe_rel_path("\\x.exe"));
    }

    /// Манифест сверяется с файлами, которые реально лежат в `target\debug\cores`:
    /// рассинхрон со `scripts/fetch-cores.ps1` здесь ловится сразу. Без скачанных
    /// ядер тест молча пропускается (см. CLAUDE.md про зелёный прогон).
    #[test]
    fn manifest_matches_downloaded_cores() {
        let cores =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/cores");
        if !cores.join("versions.json").exists() {
            eprintln!("нет {}, пропуск", cores.display());
            return;
        }
        for c in manifest() {
            for f in &c.files {
                let path = cores.join(&f.dest);
                let Ok(bytes) = std::fs::read(&path) else {
                    eprintln!("нет {}, пропуск", path.display());
                    continue;
                };
                assert_eq!(
                    sha256_hex(&bytes),
                    f.sha256,
                    "{}: {} не совпадает с манифестом — прогоните scripts\\fetch-cores.ps1",
                    c.id,
                    f.dest
                );
            }
        }
    }
}
