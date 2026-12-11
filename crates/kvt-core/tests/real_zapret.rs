//! Все стратегии настоящего релиза Flowseal проходят белый список флагов, и разбор не
//! теряет профили. Комплект скачивает `scripts/fetch-zapret.ps1`; без него тест
//! пропускается.

#![allow(clippy::unwrap_used)]

use kvt_core::zapret::{self, parse_bat, render, GameFilter, RenderContext, YoutubeWs};
use std::path::PathBuf;

/// Профиль вместе с тем, что он берёт из шаблонов `i` и `h` Flowseal.
fn with_templates(profile: &[String], i: &[String], h: &[String]) -> Vec<String> {
    let mut all = profile.to_vec();
    if profile.iter().any(|a| a == "--import=h") {
        all.extend_from_slice(h);
        all.extend_from_slice(i);
    } else if profile.iter().any(|a| a == "--import=i") {
        all.extend_from_slice(i);
    }
    all
}

#[test]
fn every_flowseal_strategy_is_accepted() {
    let dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/zapret/strategies");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("нет комплекта zapret ({}), пропуск", dir.display());
        return;
    };
    let mut parsed = Vec::new();
    for entry in entries {
        let path = entry.unwrap().path();
        let id = path.file_stem().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        let s = parse_bat(&id, &text).unwrap_or_else(|e| panic!("{id}: {e}"));

        // Разбор не обрезал команду: столько профилей, сколько `--new` в файле, и в
        // каждом рабочем — фильтр и действие.
        let news_in_file = text
            .lines()
            .filter(|l| l.trim_start().starts_with("--new"))
            .count();
        let news = s.args.iter().filter(|a| *a == "--new").count();
        assert_eq!(news, news_in_file, "{id}");
        // Два шаблона и хотя бы пять профилей (у самой короткой, ALT5, — пять).
        assert!(news >= 6, "{id}: {news}");
        for p in s.args.split(|a| a == "--new") {
            if p.iter().any(|a| a.starts_with("--template")) {
                continue;
            }
            assert!(p.iter().any(|a| a.starts_with("--filter-")), "{id}: {p:?}");
            assert!(
                p.iter().any(|a| a.starts_with("--lua-desync=")),
                "{id}: {p:?}"
            );
        }
        assert!(s.args.contains(&"%YoutubeWSProfile%".to_owned()), "{id}");

        for ws in [YoutubeWs::Off, YoutubeWs::Disorder, YoutubeWs::Fake] {
            let args = render(
                &s,
                &RenderContext {
                    lua: r"C:\KVT\zapret\lua\",
                    lists: r"C:\ProgramData\KVT\zapret\",
                    game: GameFilter::Off,
                    youtube_ws: ws,
                    interface: None,
                    games_only: false,
                    probe_port: None,
                },
            );
            assert!(args.iter().all(|a| !a.contains('%')), "{id}: {args:?}");
            // KVT добавляет свои исключения, но не меняет, к какому трафику применяется
            // профиль: хостлист только там, где профиль и так выбирается по имени хоста
            // (иначе голос Discord и игровой фильтр перестали бы работать).
            let rendered: Vec<&[String]> = args.split(|a| a == "--new").collect();
            let template = |name: &str| {
                rendered
                    .iter()
                    .find(|p| p.iter().any(|a| *a == format!("--template={name}")))
                    .map(|p| p.to_vec())
                    .unwrap_or_default()
            };
            let (i, h) = (template("i"), template("h"));
            for r in &rendered {
                if !r.iter().any(|a| a.starts_with("--filter-")) {
                    continue;
                }
                let user_ipset = with_templates(r, &i, &h)
                    .iter()
                    .filter(|a| a.ends_with(r"\ipset-exclude-user.txt"))
                    .count();
                assert_eq!(user_ipset, 1, "{id} {ws:?}: {r:?}");
            }
            if ws == YoutubeWs::Off {
                let original: Vec<&[String]> = s.args.split(|a| a == "--new").collect();
                assert_eq!(original.len(), rendered.len(), "{id}");
                let hostlist = |p: &[String]| {
                    with_templates(p, &i, &h)
                        .iter()
                        .any(|a| a.starts_with("--hostlist"))
                };
                for (o, r) in original.iter().zip(&rendered) {
                    assert_eq!(hostlist(o), hostlist(r), "{id}: {r:?}");
                }
            }
        }
        parsed.push(s);
    }
    assert_eq!(parsed.len(), zapret::PREFERRED_ORDER.len());
    for s in &parsed {
        assert!(
            zapret::PREFERRED_ORDER.contains(&s.id.as_str()),
            "{} нет в PREFERRED_ORDER",
            s.id
        );
    }
    zapret::sort(&mut parsed);
    assert_eq!(parsed[0].id, "general");
    assert_eq!(parsed.last().unwrap().id, "general (ALT5)");
    assert!(!parsed.last().unwrap().recommended);
}

/// Каталог с копией списков комплекта и своими `*-user.txt`, как его готовит служба.
fn lists_dir(bundle: &std::path::Path) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kvt-dry-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(bundle.join("lists")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "txt") {
            std::fs::copy(&path, dir.join(path.file_name().unwrap())).unwrap();
        }
    }
    let lists = zapret::user_lists(
        &["youtube.com".to_owned(), "discord.gg".to_owned()],
        &["example.org".to_owned()],
        &["vpn.example.net".to_owned()],
        &[
            "198.51.100.7".parse().unwrap(),
            "2001:db8::7".parse().unwrap(),
        ],
    )
    .unwrap();
    std::fs::write(dir.join("list-general-user.txt"), lists.general).unwrap();
    std::fs::write(dir.join("list-exclude-user.txt"), lists.exclude).unwrap();
    std::fs::write(dir.join("ipset-exclude-user.txt"), lists.ipset_exclude).unwrap();
    dir
}

fn with_separator(p: &std::path::Path) -> String {
    format!("{}\\", p.display())
}

/// winws2 сам проверяет готовые аргументы (`--dry-run`: разбор, списки, фильтр
/// WinDivert; без прав администратора и без перехвата). Ловит то, что пропускает белый
/// список: опечатку в подстановке, путь, который winws2 не открыл, режим YouTube WS
/// или игровой фильтр, с которым не собирается фильтр.
#[test]
fn every_strategy_passes_winws2_dry_run() {
    let bundle = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/zapret");
    let exe = bundle.join("bin").join("winws2.exe");
    if !exe.exists() {
        eprintln!("нет комплекта zapret ({}), пропуск", bundle.display());
        return;
    }
    let lists = lists_dir(&bundle);
    let lua = with_separator(&bundle.join("lua"));
    let lists_arg = with_separator(&lists);
    let mut checked = 0;
    for entry in std::fs::read_dir(bundle.join("strategies")).unwrap() {
        let path = entry.unwrap().path();
        let id = path.file_stem().unwrap().to_string_lossy().into_owned();
        let s = parse_bat(&id, &std::fs::read_to_string(&path).unwrap()).unwrap();
        // Каждая стратегия — в режиме по умолчанию; режимы и фильтры — на основной.
        // И каждая — «только для игр» (так её запускает подбор для игр).
        let mut variants = vec![
            (YoutubeWs::default(), GameFilter::Off, None, false),
            (YoutubeWs::default(), GameFilter::All, None, true),
        ];
        if id == "general" {
            for ws in [YoutubeWs::Off, YoutubeWs::Fake, YoutubeWs::Disorder2] {
                variants.push((ws, GameFilter::Off, None, false));
            }
            for game in [GameFilter::Tcp, GameFilter::Udp, GameFilter::All] {
                variants.push((YoutubeWs::default(), game, None, false));
            }
            variants.push((YoutubeWs::default(), GameFilter::All, Some(1), false));
        }
        for (ws, game, interface, games_only) in variants {
            let args = render(
                &s,
                &RenderContext {
                    lua: &lua,
                    lists: &lists_arg,
                    game,
                    youtube_ws: ws,
                    interface,
                    games_only,
                    probe_port: None,
                },
            );
            if games_only {
                // Остались только профили по IP-списку — и хотя бы один игровой.
                for p in args.split(|a| a == "--new").skip(1) {
                    if p.iter().any(|a| a.starts_with("--template=")) {
                        continue;
                    }
                    assert!(p.iter().any(|a| a.starts_with("--ipset=")), "{id}: {p:?}");
                }
                assert!(args.iter().any(|a| a == "--filter-udp=1024-65535"), "{id}");
            }
            // В манифесте winws2 — requireAdministrator; для `--dry-run` права не нужны.
            let run = || {
                std::process::Command::new(&exe)
                    .env("__COMPAT_LAYER", "RunAsInvoker")
                    .arg("--dry-run")
                    .args(&args)
                    .current_dir(bundle.join("bin"))
                    .output()
                    .unwrap()
            };
            // cygwin1.dll изредка не инициализируется (0xC0000142, примерно раз на
            // несколько сотен запусков) — служба в этом случае тоже запускает заново.
            let mut out = run();
            for _ in 0..3 {
                if out.status.code() != Some(0xC000_0142_u32 as i32) {
                    break;
                }
                out = run();
            }
            assert!(
                out.status.success(),
                "{id} {ws:?} {game:?} {interface:?} ({}): {}\n{}",
                out.status,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            checked += 1;
        }
    }
    assert!(checked > zapret::PREFERRED_ORDER.len());
    let _ = std::fs::remove_dir_all(&lists);
}

/// Скрипты Lua комплекта — те, что знает KVT.
#[test]
fn bundle_lua_scripts_are_known() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/zapret/lua");
    if !dir.exists() {
        eprintln!("нет комплекта zapret ({}), пропуск", dir.display());
        return;
    }
    for name in zapret::lua_scripts() {
        let bytes = std::fs::read(dir.join(name)).unwrap();
        let hash = kvt_core::rulesync::sha256_hex(&bytes);
        assert!(zapret::lua_known(name, &hash), "{name}: {hash}");
    }
}
