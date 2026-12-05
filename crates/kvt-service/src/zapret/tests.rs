//! Тесты zapret в службе: комплект, подстановки, списки, конфликты.

use super::bundle::{check_bundle, read_version, verify_code};
use super::launch::with_separator;
use super::stage::{copy_files, extract, stage};
use kvt_core::zapret;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use super::*;

fn dev_bundle() -> Option<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/zapret");
    root.exists().then_some(root)
}

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kvt-zapret-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn windivert_busy_only_on_open_error() {
    use super::launch::windivert_busy;
    // Строка из отчёта пользователя (KVT 1.0.1, смена стратегии).
    assert!(windivert_busy(
        "loading plain text list | Loaded 13 ip/subnets from /cygdrive/c/ProgramData/KVT/zapret/ipset-exclude.txt | windivert: error opening filter: The object is referenced by other objects so cannot be deleted."
    ));
    assert!(!windivert_busy("lua: cannot open zapret-lib.lua"));
    assert!(!windivert_busy(""));
}

#[test]
fn own_game_addresses_follow_the_list() {
    use super::launch::with_addresses;
    let own = ["1.2.3.4".to_owned(), "10.0.0.0/8".to_owned()];
    assert_eq!(with_addresses(String::new(), &own), "1.2.3.4\n10.0.0.0/8\n");
    // Последняя строка списка без перевода строки не склеивается со своими адресами.
    assert_eq!(
        with_addresses("5.6.7.0/24".to_owned(), &own),
        "5.6.7.0/24\n1.2.3.4\n10.0.0.0/8\n"
    );
    assert_eq!(
        with_addresses("5.6.7.0/24\n".to_owned(), &[]),
        "5.6.7.0/24\n"
    );
}

#[test]
fn dll_init_failure_is_recognized() {
    use super::launch::dll_init_failed;
    // Так `ExitStatus` выводит STATUS_DLL_INIT_FAILED.
    let status = format!(
        "{}",
        <std::process::ExitStatus as std::os::windows::process::ExitStatusExt>::from_raw(
            0xC000_0142
        )
    );
    assert!(dll_init_failed(&status), "{status}");
    assert!(!dll_init_failed("exit code: 10"));
    assert!(!dll_init_failed("exit code: 1"));
}

#[test]
fn separator_is_added_once() {
    assert_eq!(with_separator(Path::new(r"C:\KVT\bin")), r"C:\KVT\bin\");
    assert_eq!(with_separator(Path::new(r"C:\KVT\bin\")), r"C:\KVT\bin\");
}

#[test]
fn server_ips_and_domains_are_split() {
    let resolved = vec![(
        "Example.com".to_string(),
        vec!["203.0.113.20".parse().unwrap()],
    )];
    let found = server_addresses(
        &[
            "203.0.113.10".into(),
            "bad name;".into(),
            "Example.com".into(),
        ],
        &resolved,
    );
    assert_eq!(found.domains, ["example.com"]);
    assert_eq!(
        found.ips,
        [
            "203.0.113.10".parse::<IpAddr>().unwrap(),
            "203.0.113.20".parse().unwrap()
        ]
    );
}

/// Комплект для разработки (`scripts/fetch-zapret.ps1`): все стратегии и хэши.
#[test]
fn dev_bundle_is_valid() {
    let Some(root) = dev_bundle() else {
        eprintln!("нет комплекта zapret, пропуск");
        return;
    };
    let (ok, rejected) = check_bundle(&root).unwrap();
    assert_eq!(ok.len(), zapret::PREFERRED_ORDER.len());
    assert!(rejected.is_empty());
    assert_eq!(read_version(&root), zapret::FLOWSEAL_VERSION);
}

/// Релиз с подменёнными winws2.exe и скриптом Lua и с опасными стратегиями: в комплект
/// попадают только проверенные программы, скрипты и стратегии из белого списка.
#[test]
fn staging_keeps_known_code_and_safe_strategies() {
    let Some(root) = dev_bundle() else {
        return;
    };
    let release = tmp("release");
    for sub in ["bin", "lists", "lua"] {
        std::fs::create_dir_all(release.join(sub)).unwrap();
        copy_files(&root.join(sub), &release.join(sub), |_| true, u64::MAX).unwrap();
    }
    std::fs::write(
        release.join("bin").join("winws2.exe"),
        b"not the real winws2",
    )
    .unwrap();
    std::fs::write(
        release.join("lua").join("zapret-lib.lua"),
        b"os.execute('calc')",
    )
    .unwrap();
    std::fs::copy(
        root.join("strategies").join("general.bat"),
        release.join("general.bat"),
    )
    .unwrap();
    std::fs::write(
        release.join("general (EVIL).bat"),
        "start \"z\" /min \"%BIN%winws2.exe\" --debug=@C:\\Windows\\evil.dll\n",
    )
    .unwrap();
    std::fs::write(
        release.join("general (EVIL2).bat"),
        "start \"z\" /min \"%BIN%winws2.exe\" --lua-init=\"os.execute('calc')\" --filter-tcp=443\n",
    )
    .unwrap();

    let staging = tmp("staging");
    let code_new = stage(&release, &root, &staging, "9.9.9").unwrap();
    assert!(
        !code_new,
        "подменённые winws2.exe и zapret-lib.lua не должны приниматься"
    );
    verify_code(&staging).unwrap();
    assert_eq!(
        std::fs::read(staging.join("lua").join("zapret-lib.lua")).unwrap(),
        std::fs::read(root.join("lua").join("zapret-lib.lua")).unwrap()
    );
    // Фейки для blobs.lua на месте.
    assert!(staging.join("bin").join("stun.bin").exists());
    let (ok, _) = check_bundle(&staging).unwrap();
    assert_eq!(ok.len(), 1);
    for evil in ["general (EVIL).bat", "general (EVIL2).bat"] {
        assert!(!staging.join("strategies").join(evil).exists(), "{evil}");
    }
    assert_eq!(read_version(&staging), "9.9.9");

    // Тот же релиз без подмен — берётся целиком.
    let clean = tmp("release-clean");
    for sub in ["bin", "lists", "lua"] {
        std::fs::create_dir_all(clean.join(sub)).unwrap();
        copy_files(&root.join(sub), &clean.join(sub), |_| true, u64::MAX).unwrap();
    }
    let staging2 = tmp("staging-clean");
    assert!(stage(&clean, &root, &staging2, "9.9.9").unwrap());
    for d in [release, staging, clean, staging2] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Изменённый скрипт Lua в комплекте — комплект повреждён, winws2 не запустится.
#[test]
fn modified_lua_script_breaks_the_bundle() {
    let Some(root) = dev_bundle() else {
        return;
    };
    let copy = tmp("bundle-copy");
    for sub in ["bin", "lists", "lua", "strategies"] {
        std::fs::create_dir_all(copy.join(sub)).unwrap();
        copy_files(&root.join(sub), &copy.join(sub), |_| true, u64::MAX).unwrap();
    }
    check_bundle(&copy).unwrap();
    std::fs::write(copy.join("lua").join("blobs.lua"), b"os.execute('calc')").unwrap();
    let err = check_bundle(&copy).unwrap_err();
    assert!(err.to_string().contains("blobs.lua"), "{err}");
    std::fs::remove_file(copy.join("lua").join("blobs.lua")).unwrap();
    assert!(check_bundle(&copy).is_err());
    let _ = std::fs::remove_dir_all(&copy);
}

/// Системный tar.exe распаковывает zip с каталогом верхнего уровня, как у Flowseal.
#[test]
fn extract_unpacks_zip() {
    let src = tmp("zip-src");
    let inner = src.join("zapret-discord-youtube-9.9.9");
    std::fs::create_dir_all(inner.join("lists")).unwrap();
    std::fs::write(
        inner.join("lists").join("list-general.txt"),
        "discord.com\n",
    )
    .unwrap();
    let archive = tmp("zip").join("r.zip");
    let system =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let ok = std::process::Command::new(system.join("System32").join("tar.exe"))
        .arg("-a")
        .arg("-cf")
        .arg(&archive)
        .arg("-C")
        .arg(&src)
        .arg("zapret-discord-youtube-9.9.9")
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let dest = tmp("zip-out");
    let root = extract(&archive, &dest).unwrap();
    assert!(root.ends_with("zapret-discord-youtube-9.9.9"));
    assert_eq!(
        std::fs::read_to_string(root.join("lists").join("list-general.txt")).unwrap(),
        "discord.com\n"
    );
    for d in [src, dest, archive.parent().unwrap().to_path_buf()] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn broken_bundle_is_reported() {
    let empty = tmp("empty");
    assert!(check_bundle(&empty).is_err());
    assert_eq!(read_version(&empty), "неизвестна");
    let _ = std::fs::remove_dir_all(&empty);
}
