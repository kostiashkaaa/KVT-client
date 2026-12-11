//! Тесты zapret: разбор стратегий, подстановки, списки, релизы.

use super::*;

/// Сокращённый `general (ALT9).bat` из релиза 2.0.0 — с тем же синтаксисом: пустые строки
/// после `^`, шаблоны, маркеры YouTube WS.
const GENERAL: &str = r#"@echo off
chcp 65001 > nul
cd /d "%~dp0"
call service.bat status_zapret
call service.bat load_youtube_ws
set "BIN=%~dp0bin\"
set "LISTS=%~dp0lists\"
set "LUA=%~dp0lua\"
cd /d %BIN%

start "zapret: %~n0" /min "%BIN%winws2.exe" --wf-tcp-out=80,443,2053,%GameFilterTCP% --wf-udp-out=443,19294-19344,%GameFilterUDP% %YoutubeWSOptions% ^

--blob=zero4:0x00000000 ^

--lua-init=@"%LUA%blobs.lua" ^
--lua-init=@"%LUA%zapret-lib.lua" ^
--lua-init=@"%LUA%zapret-antidpi.lua" ^

--template=i ^
--ipset-exclude="%LISTS%ipset-exclude.txt" --ipset-exclude="%LISTS%ipset-exclude-user.txt" ^
--new ^

--template=h ^
--hostlist-exclude="%LISTS%list-exclude.txt" --hostlist-exclude="%LISTS%list-exclude-user.txt" ^
--import=i ^
--new ^

%YoutubeWSProfile% ^
--name="Domain Quic" ^
--filter-udp=443 ^
--hostlist="%LISTS%list-general.txt"         --hostlist="%LISTS%list-general-user.txt" ^
--import=h ^
--payload=quic_initial ^
--lua-desync=fake:blob=quic_google2:repeats=4:ip_id=zero ^
--new ^

--name="Discord Voice" ^
--filter-udp=19294-19344,50000-50100 ^
--filter-l7=discord,stun ^
--payload=discord_ip_discovery,stun ^
--lua-desync=fake:blob=ACTIVE_DISCORD:repeats=6 ^
--new ^

--name="Youtube" ^
--filter-tcp=443 ^
--hostlist="%LISTS%list-google.txt" ^
--payload=tls_client_hello ^
--lua-desync=hostfakesplit:host=www.google.com:tcp_ts=-600000:ip_id=zero:repeats=4 ^
--new ^

--name="IP TLS" ^
--filter-tcp=80,443,8443 ^
--ipset="%LISTS%ipset-all.txt" ^
--import=h ^
--payload=tls_client_hello,http_req ^
--lua-desync=multisplit:pos=1:seqovl=568:seqovl_pattern=tls_4pda ^
--new ^

--name="GameFilter UDP" ^
--filter-udp=%GameFilterUDP% ^
--ipset="%LISTS%ipset-all.txt" ^
--import=i ^
--out-range=-n2 ^
--payload=all ^
--lua-desync=fake:blob=ACTIVE_GAME:repeats=12:payload=all
"#;

fn ctx(ws: YoutubeWs, game: GameFilter, interface: Option<u32>) -> RenderContext<'static> {
    RenderContext {
        lua: r"C:\Program Files\KVT\zapret\lua\",
        lists: r"l\",
        game,
        youtube_ws: ws,
        interface,
        games_only: false,
        probe_port: None,
    }
}

/// «Только для игр»: из шаблона `GENERAL` остаются общие параметры, шаблоны и профили
/// по IP-списку; профили по доменам, голос Discord и YouTube WS уходят.
#[test]
fn games_only_keeps_ip_profiles() {
    let s = parse_bat("general", GENERAL).unwrap();
    let args = render(
        &s,
        &RenderContext {
            games_only: true,
            ..ctx(YoutubeWs::Disorder, GameFilter::All, None)
        },
    );
    let names: Vec<&str> = args
        .iter()
        .filter_map(|a| a.strip_prefix("--name="))
        .collect();
    assert_eq!(names, ["IP TLS", "GameFilter UDP"]);
    assert!(
        args.iter().all(|a| !a.starts_with("--hostlist=")),
        "{args:?}"
    );
    assert!(args.iter().all(|a| !a.contains("wssize")), "{args:?}");
    assert!(args[0].starts_with("--wf-tcp-out="));
    assert!(args.contains(&"--filter-udp=1024-65535".to_owned()));
    // Шаблоны на месте: профили их импортируют.
    assert!(args.contains(&"--template=i".to_owned()));
    assert!(args.contains(&"--template=h".to_owned()));
    // Между профилями — ровно один `--new`, ни одного в начале или в конце.
    let profiles: Vec<&[String]> = args.split(|a| a == "--new").collect();
    assert_eq!(profiles.len(), 4, "{args:?}");
    assert!(profiles.iter().all(|p| !p.is_empty()), "{args:?}");
    // Свои исключения KVT — и в оставшихся профилях.
    assert!(args.contains(&r"--ipset-exclude=l\ipset-exclude-user.txt".to_owned()));
}

#[test]
fn game_hosts_are_addresses_or_domains() {
    for ok in [
        "1.2.3.4",
        "10.0.0.0/8",
        "2001:db8::/32",
        "eu.game.example.com",
        "play-1.example.net",
    ] {
        assert!(valid_game_host(ok), "{ok}");
    }
    for bad in [
        "0.0.0.0/0",
        "::/0",
        "1.2.3.4/33",
        "",
        "a b.com",
        "http://x.com",
        "x.com/path",
        "-",
        "1.2.3.4/",
        r"C:\x",
    ] {
        assert!(!valid_game_host(bad), "{bad}");
    }
}

#[test]
fn parses_flowseal_bat() {
    let s = parse_bat("general", GENERAL).unwrap();
    assert_eq!(s.title, "Основная");
    assert!(s.recommended);
    assert!(s.needs_timestamps);
    assert_eq!(s.args[0], "--wf-tcp-out=80,443,2053,%GameFilterTCP%");
    assert_eq!(s.args[2], "%YoutubeWSOptions%");
    assert!(s
        .args
        .contains(&"--hostlist=%LISTS%list-general.txt".to_string()));
    assert!(s.args.contains(&"--lua-init=@%LUA%blobs.lua".to_string()));
    assert!(s.args.contains(&"--name=Domain Quic".to_string()));
    // Пустые строки между профилями не обрывают команду: все профили на месте.
    assert_eq!(s.args.iter().filter(|a| *a == "--new").count(), 6);
    assert_eq!(
        s.args.last().unwrap(),
        "--lua-desync=fake:blob=ACTIVE_GAME:repeats=12:payload=all"
    );
}

#[test]
fn timestamps_only_when_a_strategy_fakes_them() {
    let wrap = |args: &str| format!("start \"z\" /min \"%BIN%winws2.exe\" {args}\n");
    let plain = parse_bat("x", &wrap("--filter-tcp=443 --lua-desync=multisplit:pos=1")).unwrap();
    assert!(!plain.needs_timestamps);
    let up = parse_bat(
        "x",
        &wrap("--filter-tcp=443 --lua-desync=fake:blob=tls_google:tcp_seq=2:tcp_ts_up"),
    )
    .unwrap();
    assert!(up.needs_timestamps);
}

#[test]
fn render_substitutes_only_our_directories() {
    let s = parse_bat("general (ALT4)", GENERAL).unwrap();
    assert_eq!(s.title, "ALT4");
    let args = render(&s, &ctx(YoutubeWs::Off, GameFilter::Off, Some(7)));
    assert_eq!(args[0], "--wf-iface=7");
    assert_eq!(args[1], "--wf-tcp-out=80,443,2053,12");
    assert!(args.contains(&r"--hostlist=l\list-general.txt".to_string()));
    assert!(args.contains(&r"--lua-init=@C:\Program Files\KVT\zapret\lua\blobs.lua".to_string()));
    assert!(args.iter().all(|a| !a.contains('%')), "{args:?}");
    let all = render(&s, &ctx(YoutubeWs::Off, GameFilter::All, None));
    assert!(all[0].ends_with("1024-65535"));
}

/// Режим подбора: у копии не остаётся ни одного фильтра winws2, кроме её
/// порта — копии флота не пересекаются и не трогают обычный трафик.
#[test]
fn render_probe_port_replaces_winws_filters() {
    let s = parse_bat("general (ALT4)", GENERAL).unwrap();
    let args = render(
        &s,
        &RenderContext {
            probe_port: Some(40001),
            ..ctx(YoutubeWs::Off, GameFilter::All, Some(7))
        },
    );
    assert!(args.contains(&"--wf-tcp-out=40001".to_owned()), "{args:?}");
    assert!(
        args.iter().filter(|a| a.starts_with("--wf-")).count() == 1,
        "только фильтр порта: {args:?}"
    );
    assert!(
        args.iter().all(|a| !a.starts_with("--wf-iface")),
        "интерфейс флоту не нужен (VPN выключен): {args:?}"
    );
    // Стратегия не меняется: профили, Lua и свои исключения остаются как были.
    assert!(args.contains(&r"--hostlist=l\list-general.txt".to_string()));
    assert!(args.contains(&r"--lua-init=@C:\Program Files\KVT\zapret\lua\blobs.lua".to_string()));
    assert!(args.iter().all(|a| !a.contains('%')), "{args:?}");
}

#[test]
fn youtube_ws_adds_options_and_a_profile() {
    let s = parse_bat("general", GENERAL).unwrap();
    let off = render(&s, &ctx(YoutubeWs::Off, GameFilter::Off, None));
    let on = render(&s, &ctx(YoutubeWs::Disorder, GameFilter::Off, None));
    let news = |a: &[String]| a.iter().filter(|x| *x == "--new").count();
    assert_eq!(news(&on), news(&off) + 1);
    assert!(!off.iter().any(|a| a.contains("wssize")));
    // Общие параметры — до первого профиля, рядом с `--wf-*`.
    assert_eq!(on[2], "--wf-tcp-empty=1");
    assert!(
        on.contains(&r"--lua-init=@C:\Program Files\KVT\zapret\lua\wssize-retry.lua".to_string())
    );
    let ws: Vec<&[String]> = on.split(|a| a == "--new").collect();
    let profile = ws
        .iter()
        .find(|p| p.contains(&"--name=GooglevideoWS".to_string()))
        .unwrap();
    assert!(profile.contains(&"--lua-desync=multidisorder:pos=1,midsld-1:ip_id=zero".to_string()));
    // У профиля YouTube WS тоже наши исключения.
    assert!(profile.contains(&r"--ipset-exclude=l\ipset-exclude-user.txt".to_string()));
    assert!(profile.contains(&r"--hostlist-exclude=l\list-exclude-user.txt".to_string()));
    let fake = render(&s, &ctx(YoutubeWs::Fake, GameFilter::Off, None));
    assert!(fake.contains(&"--blob=gz:0x00000000".to_string()));
}

/// Тексты режимов YouTube WS проходят тот же белый список, что и стратегии.
#[test]
fn youtube_ws_modes_pass_the_allowlist() {
    for ws in [YoutubeWs::Fake, YoutubeWs::Disorder, YoutubeWs::Disorder2] {
        for a in ws.options().iter().chain(&ws.profile()) {
            bat::check_arg(a).unwrap_or_else(|e| panic!("{ws:?}: {a}: {e}"));
        }
    }
    assert!(YoutubeWs::Off.options().is_empty() && YoutubeWs::Off.profile().is_empty());
    assert_eq!(YoutubeWs::default(), YoutubeWs::Disorder);
}

/// Исключения KVT — в каждом рабочем профиле, сами или через шаблон, без дублей.
#[test]
fn our_exclusions_reach_every_profile() {
    let s = parse_bat("general (ALT4)", GENERAL).unwrap();
    let args = render(&s, &ctx(YoutubeWs::Disorder, GameFilter::Off, Some(7)));
    let profiles: Vec<&[String]> = args.split(|a| a == "--new").collect();
    let template = |name: &str| {
        *profiles
            .iter()
            .find(|p| p.contains(&format!("--template={name}")))
            .unwrap()
    };
    let (i, h) = (template("i"), template("h"));
    let count = |p: &[String], what: &str| p.iter().filter(|a| *a == what).count();
    let ipset = r"--ipset-exclude=l\ipset-exclude-user.txt";
    let hostlist = r"--hostlist-exclude=l\list-exclude-user.txt";
    for p in &profiles {
        if !p.iter().any(|a| a.starts_with("--filter-")) {
            continue;
        }
        let mut all: Vec<String> = p.to_vec();
        if p.contains(&"--import=h".to_string()) {
            all.extend(h.iter().cloned());
            all.extend(i.iter().cloned());
        } else if p.contains(&"--import=i".to_string()) {
            all.extend(i.iter().cloned());
        }
        let by_name = all.iter().any(|a| a.starts_with("--hostlist"));
        assert_eq!(count(&all, ipset), 1, "{p:?}");
        // Профили без имени хоста (голос Discord, игровой фильтр по IP) не должны
        // получить хостлист — иначе winws2 перестанет их выбирать.
        assert_eq!(count(&all, hostlist), usize::from(by_name), "{p:?}");
    }
    let voice = profiles
        .iter()
        .find(|p| p.contains(&"--name=Discord Voice".to_string()))
        .unwrap();
    assert!(voice.contains(&ipset.to_string()));
    assert!(!voice.iter().any(|a| a.starts_with("--hostlist")));
    // Общие параметры остаются в начале, до первого профиля.
    assert!(args[0].starts_with("--wf-iface") && args[1].starts_with("--wf-tcp-out"));
}

#[test]
fn dangerous_flags_and_paths_are_rejected() {
    let wrap = |args: &str| format!("start \"z\" /min \"%BIN%winws2.exe\" {args}\n");
    for bad in [
        "--debug=@C:\\Windows\\System32\\evil.dll",
        "--hostlist=C:\\Users\\x\\list.txt",
        "--hostlist=%LISTS%..\\..\\secret.txt",
        "--hostlist=%LUA%blobs.lua",
        "--filter-tcp=443 --user=nobody",
        "--wf-tcp-out=80|calc",
        "--wf-raw=true",
        "--wf-save=C:\\x.txt",
        "--hostlist-auto=%LISTS%auto.txt",
        "--payload=%COMSPEC%",
        "--filter-tcp=443 --new --name=\"x\"y\"",
        "--name=a&calc",
        // Lua: код строкой, чужие файлы, `luaexec`, неизвестные функции и параметры.
        "--lua-init=os.execute('calc')",
        "--lua-init=zero256=string.rep(string.char(0),256);os.execute('calc')",
        "--lua-init=@C:\\evil.lua",
        "--lua-init=@%LUA%..\\..\\evil.lua",
        "--lua-init=@%LUA%evil.lua",
        "--lua-init=@%LISTS%list-general.txt",
        "--lua-desync=luaexec:code=os.execute('calc')",
        "--lua-desync=fake:code=x",
        "--lua-desync=os.execute",
        "--lua-desync=fake:blob=x(1)",
        "--lua-desync=fake:blob=a;b",
        "--blob=x:@C:\\Windows\\win.ini",
        "--blob=x:@%LISTS%ipset-all.txt",
        "--blob=x:0xZZ",
        "--blob=x:0x0",
        "--blob=x(1):0x00",
    ] {
        assert!(parse_bat("x", &wrap(bad)).is_err(), "{bad}");
    }
    let huge = format!("--blob=x:0x{}", "00".repeat(1024));
    assert!(parse_bat("x", &wrap(&huge)).is_err());
    assert_eq!(parse_bat("x", "echo hi"), Err(ZapretError::NoWinws));
    // Стратегия 1.x (winws.exe) — не наша линия.
    assert_eq!(
        parse_bat("x", "start \"z\" /min \"%BIN%winws.exe\" --new\n"),
        Err(ZapretError::NoWinws)
    );
    assert!(parse_bat("..\\evil", &wrap("--new")).is_err());
}

/// Код строкой из `general (EXP)` принимается только целиком.
#[test]
fn known_lua_literal_is_accepted() {
    let wrap = |args: &str| format!("start \"z\" /min \"%BIN%winws2.exe\" {args}\n");
    let exp = wrap("--lua-init=\"zero256=string.rep(string.char(0),256)\" --filter-tcp=443 --lua-desync=fake:blob=zero256:payload=all");
    assert!(parse_bat("general (EXP)", &exp).is_ok());
    for script in lua_scripts() {
        assert!(parse_bat("x", &wrap(&format!("--lua-init=@\"%LUA%{script}\""))).is_ok());
    }
}

#[test]
fn not_recommended_mark() {
    let text = format!(":: NOT RECOMMENDED\n{GENERAL}");
    assert!(!parse_bat("general (ALT5)", &text).unwrap().recommended);
}

#[test]
fn sorting_follows_flowseal_menu() {
    let mk = |id: &str, recommended: bool| Strategy {
        id: id.into(),
        title: title(id),
        recommended,
        needs_timestamps: false,
        args: vec![],
    };
    let mut list = vec![
        mk("general (ALT5)", false),
        mk("general (SIMPLE FAKE)", true),
        mk("general (ALT10)", true),
        mk("general", true),
        mk("general (ALT2)", true),
    ];
    sort(&mut list);
    let ids: Vec<&str> = list.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "general",
            "general (ALT2)",
            "general (ALT10)",
            "general (SIMPLE FAKE)",
            "general (ALT5)"
        ]
    );
}

#[test]
fn user_lists_keep_vpn_servers_out() {
    let lists = user_lists(
        &["youtube.com".into()],
        &["bank.ru".into()],
        &["vpn.example.com".into()],
        &[
            "203.0.113.10".parse().unwrap(),
            "2001:db8::1".parse().unwrap(),
        ],
    )
    .unwrap();
    assert_eq!(lists.general, "youtube.com\n");
    assert_eq!(lists.exclude, "bank.ru\nvpn.example.com\n");
    assert_eq!(lists.ipset_exclude, "203.0.113.10/32\n2001:db8::1/128\n");
    let empty = user_lists(&[], &[], &[], &[]).unwrap();
    assert_eq!(empty.general, "domain.example.abc\n");
    assert_eq!(empty.ipset_exclude, "203.0.113.113/32\n");
    assert!(user_lists(&["evil.com\n--debug".into()], &[], &[], &[]).is_err());
    assert!(user_lists(&[], &["a b".into()], &[], &[]).is_err());
}

#[test]
fn versions() {
    assert!(newer("2.0.0", "1.10.4"));
    assert!(newer("2.0.10", "2.0.9"));
    assert!(!newer("2.0.0", "2.0.0"));
    assert!(!newer("2.0", "2.0.0"));
    assert!(valid_version("2.0.0"));
    assert!(!valid_version("2.0.0; rm"));
    assert!(!valid_version("../1"));
}

#[test]
fn known_binaries_only() {
    assert!(binary_known(
        "winws2.exe",
        "9F25492575FF7C3F9E0D6211DAAC85704C309A0CA695423F0276D9EBDE3156AA"
    ));
    assert!(!binary_known("winws2.exe", &"0".repeat(64)));
    // winws.exe из 1.x больше не программа комплекта.
    assert!(!binary_known(
        "winws.exe",
        "affb4f69d2ea302a7abccd5325d81826e140ddae014f1e070bc4a6c0dd555188"
    ));
    assert!(!binary_known("cygwin1.dll", BINARY_HASHES[0].1));
    assert_eq!(BINARIES.len(), BINARY_HASHES.len());
    for name in BINARIES {
        assert!(BINARY_HASHES.iter().any(|(n, _)| n == name), "{name}");
    }
}

#[test]
fn known_lua_scripts_only() {
    assert!(lua_known(
        "zapret-lib.lua",
        "030c92f6b42d98348c4f7d2ffa1a27af6743baa0bb38fa45cc0a08d6b02ea150"
    ));
    assert!(!lua_known("zapret-lib.lua", LUA_HASHES[1].1));
    assert!(!lua_known("evil.lua", LUA_HASHES[0].1));
    // Скрипты из `--lua-init` стратегий и YouTube WS — все в списке.
    for name in [
        "blobs.lua",
        "zapret-antidpi.lua",
        "quic-upgrade.lua",
        "wssize-retry.lua",
    ] {
        assert!(lua_scripts().any(|s| s == name), "{name}");
    }
}

const ZIP_HASH: &str = "D684DD566FF286A4C4FC5615E06455058859F01E98142E2853468A9509AC3D70";

#[test]
fn release_from_github_api() {
    let json = format!(
        r#"{{"tag_name":"2.0.1","assets":[
            {{"name":"zapret-discord-youtube-2.0.1.rar","browser_download_url":"https://github.com/Flowseal/zapret-discord-youtube/releases/download/2.0.1/zapret-discord-youtube-2.0.1.rar","digest":"sha256:aa"}},
            {{"name":"zapret-discord-youtube-2.0.1.zip","browser_download_url":"https://github.com/Flowseal/zapret-discord-youtube/releases/download/2.0.1/zapret-discord-youtube-2.0.1.zip","digest":"sha256:{ZIP_HASH}"}}]}}"#
    );
    let r = parse_release(json.as_bytes()).unwrap();
    assert_eq!(r.version, "2.0.1");
    assert_eq!(r.sha256, ARCHIVE_SHA256);
    assert!(r.zip_url.ends_with("2.0.1.zip"));
}

#[test]
fn release_from_elsewhere_is_rejected() {
    let foreign = format!(
        r#"{{"tag_name":"2.0.1","assets":[{{"name":"z.zip","browser_download_url":"https://evil.example/z.zip","digest":"sha256:{ARCHIVE_SHA256}"}}]}}"#
    );
    assert!(parse_release(foreign.as_bytes()).is_err());
    let no_digest = br#"{"tag_name":"2.0.1","assets":[{"name":"zapret-discord-youtube-2.0.1.zip","browser_download_url":"https://github.com/Flowseal/zapret-discord-youtube/releases/download/2.0.1/zapret-discord-youtube-2.0.1.zip"}]}"#;
    assert!(parse_release(no_digest).is_err());
    let bad_tag = br#"{"tag_name":"../x","assets":[]}"#;
    assert!(parse_release(bad_tag).is_err());
}

/// Элемент списка релизов с настоящим адресом архива и хэшем.
fn entry(tag: &str, prerelease: bool, draft: bool) -> String {
    let url = archive_url(tag);
    format!(
        r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":{prerelease},"assets":[{{"name":"zapret-discord-youtube-{tag}.zip","browser_download_url":"{url}","digest":"sha256:{ARCHIVE_SHA256}"}}]}}"#
    )
}

fn list(entries: &[String]) -> Vec<u8> {
    format!("[{}]", entries.join(",")).into_bytes()
}

/// Так выглядел ответ 04.12.2026: стабильный 2.0.0 над своими rc и линией 1.x.
#[test]
fn releases_pick_the_stable_2x() {
    let json = list(&[
        entry("2.0.0", false, false),
        entry("2.0.0-rc3", true, false),
        entry("2.0.0-rc2", true, false),
        entry("1.10.4", false, false),
    ]);
    let r = parse_releases(&json).unwrap();
    assert_eq!(r.version, "2.0.0");
    assert_eq!(r.newer_line, None);
    assert_eq!(r.sha256, ARCHIVE_SHA256);
    assert!(r
        .zip_url
        .ends_with("/2.0.0/zapret-discord-youtube-2.0.0.zip"));
}

/// Следующая линия (3.x) — только сообщение, «Обновить» её не предлагает.
#[test]
fn next_line_is_never_offered() {
    let json = list(&[
        entry("3.0.0-rc", true, false),
        entry("2.0.1", false, false),
        entry("2.0.0", false, false),
    ]);
    let r = parse_releases(&json).unwrap();
    assert_eq!(r.version, "2.0.1");
    assert_eq!(r.newer_line.as_deref(), Some("3.0.0-rc"));
    let stable = list(&[entry("3.0.0", false, false), entry("2.0.0", false, false)]);
    assert_eq!(parse_releases(&stable).unwrap().version, "2.0.0");
    // `v` в теге не мешает.
    let r = parse_releases(&list(&[
        entry("v3.1.0", false, false),
        entry("2.0.0", false, false),
    ]))
    .unwrap();
    assert_eq!(r.newer_line.as_deref(), Some("3.1.0"));
}

#[test]
fn releases_are_compared_by_number_not_by_order() {
    let json = list(&[
        entry("2.0.9", false, false),
        entry("2.0.0", false, false),
        entry("2.0.10", false, false),
        entry("2.0.8", false, false),
    ]);
    let r = parse_releases(&json).unwrap();
    assert_eq!(r.version, "2.0.10");
    assert_eq!(r.newer_line, None);
}

#[test]
fn drafts_and_prereleases_of_our_line_are_skipped() {
    let json = list(&[
        entry("2.1.0", false, true),
        entry("2.0.1", true, false),
        entry("2.0.0", false, false),
    ]);
    assert_eq!(parse_releases(&json).unwrap().version, "2.0.0");
    // Тег с буквой (`2.0.0d`) стабильным релизом не считается.
    let letters = list(&[entry("2.0.0d", false, false), entry("2.0.0", false, false)]);
    assert_eq!(parse_releases(&letters).unwrap().version, "2.0.0");
}

#[test]
fn no_compatible_release_is_an_error() {
    // Только прежняя линия и rc нашей — ставить нечего.
    let old = list(&[
        entry("2.0.0-rc3", true, false),
        entry("1.10.4", false, false),
    ]);
    assert_eq!(parse_releases(&old), Err(ReleaseError::NoCompatible));
    assert_eq!(parse_releases(b"[]"), Err(ReleaseError::NoCompatible));
}

#[test]
fn bad_release_list_is_rejected() {
    // Не список, а одиночный объект или мусор.
    assert!(matches!(
        parse_releases(entry("2.0.0", false, false).as_bytes()),
        Err(ReleaseError::Json(_))
    ));
    assert!(matches!(
        parse_releases(b"<html>"),
        Err(ReleaseError::Json(_))
    ));
    assert!(matches!(
        parse_releases(b"null"),
        Err(ReleaseError::Json(_))
    ));
    // Выбранный релиз без хэша или с чужой ссылкой — ошибка, а не молчаливый откат на старый.
    let no_hash = r#"{"tag_name":"2.0.1","assets":[{"name":"zapret-discord-youtube-2.0.1.zip","browser_download_url":"https://github.com/Flowseal/zapret-discord-youtube/releases/download/2.0.1/zapret-discord-youtube-2.0.1.zip"}]}"#;
    let json = list(&[no_hash.to_owned(), entry("2.0.0", false, false)]);
    assert_eq!(parse_releases(&json), Err(ReleaseError::NoHash));
    let foreign = format!(
        r#"{{"tag_name":"2.0.1","assets":[{{"name":"z.zip","browser_download_url":"https://evil.example/z.zip","digest":"sha256:{ARCHIVE_SHA256}"}}]}}"#
    );
    let json = list(&[foreign, entry("2.0.0", false, false)]);
    assert_eq!(parse_releases(&json), Err(ReleaseError::NoZip));
}

/// Версия следующей линии идёт в окно — чужой текст туда не попадает.
#[test]
fn next_line_tag_is_sanitized() {
    let json = |tag: &str| {
        list(&[
            format!(r#"{{"tag_name":"{tag}","prerelease":true,"assets":[]}}"#),
            entry("2.0.0", false, false),
        ])
    };
    assert_eq!(
        parse_releases(&json("3.0.0-rc2"))
            .unwrap()
            .newer_line
            .as_deref(),
        Some("3.0.0-rc2")
    );
    let long = format!("3.{}", "0".repeat(40));
    for bad in ["3.0.0 <b>x</b>", "3.0.0\\n--debug", long.as_str()] {
        assert_eq!(
            parse_releases(&json(bad)).unwrap().newer_line,
            None,
            "{bad}"
        );
    }
    // Тег без номера линии (`nightly`, `99999999999999999999`) — не линия.
    for odd in ["nightly", "99999999999999999999.0"] {
        assert_eq!(
            parse_releases(&json(odd)).unwrap().newer_line,
            None,
            "{odd}"
        );
    }
}

#[test]
fn domains() {
    assert!(valid_domain("rr1---sn-abc.googlevideo.com"));
    assert!(!valid_domain("a..b"));
    assert!(!valid_domain("x.com/path"));
    assert!(!valid_domain(""));
}
