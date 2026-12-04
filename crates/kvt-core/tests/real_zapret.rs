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
