//! Прокси для Telegram Desktop (tg-ws-proxy-rs), работает при любом подключении:
//! аргументы запуска, домены Cloudflare для медиа и правила маршрутизации.
//!
//! Telegram Desktop подключается к прокси на `127.0.0.1`, а прокси ведёт тот же
//! зашифрованный трафик через WebSocket к `kwsN.web.telegram.org` — адреса Telegram,
//! закрытые по IP, ему не нужны. Фото и видео идут через домены за Cloudflare.

use crate::routing::{Action, Layer, Matcher, Rule};
use serde::{Deserialize, Serialize};

/// Порт по умолчанию — как у tg-ws-proxy и у всех программ на его основе: ссылка
/// `tg://proxy`, которую человек однажды принял в Telegram, остаётся верной.
pub const PORT: u16 = 1443;

/// Откуда Flowseal раздаёт список доменов Cloudflare (имена зашифрованы сдвигом).
pub const DOMAINS_URL: &str =
    "https://raw.githubusercontent.com/Flowseal/tg-ws-proxy/refs/heads/main/.github/cfproxy-domains.txt";

/// Последний релиз прокси (`tg-ws-proxy-rs`). Версия из поставки KVT закреплена по
/// SHA-256; новее её пользователь ставит кнопкой «Обновить прокси» (см. [`parse_release`]).
pub const RELEASES_API: &str =
    "https://api.github.com/repos/valnesfjord/tg-ws-proxy-rs/releases/latest";

/// Архив релиза с программой для Windows и имя программы в нём.
pub const ASSET: &str = "tg-ws-proxy-x86_64-pc-windows-gnu.zip";
pub const EXE: &str = "tg-ws-proxy.exe";

/// Откуда берётся архив: только релизы valnesfjord/tg-ws-proxy-rs.
pub fn asset_url(tag: &str) -> String {
    format!("https://github.com/valnesfjord/tg-ws-proxy-rs/releases/download/{tag}/{ASSET}")
}

/// Релиз прокси, который можно поставить: версия, ссылка на архив и его SHA-256 от GitHub.
///
/// `digest` GitHub считает сам при загрузке файла: он защищает от порчи по дороге, но не
/// от того, кто выложил релиз, — доверие здесь к сопровождающему tg-ws-proxy-rs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub zip_url: String,
    pub sha256: String,
}

/// Ответ GitHub о релизе прокси не подошёл для обновления.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ReleaseError {
    #[error(
        "{}",
        crate::i18n::tr("ответ GitHub не разобран", "couldn't read the GitHub response")
    )]
    Json,
    #[error(
        "{}",
        crate::i18n::tr(
            "последний релиз не стабильный или с непонятной версией",
            "the latest release isn't stable or has an unrecognized version",
        )
    )]
    Version,
    #[error(
        "{}",
        crate::i18n::tr(
            "в релизе нет архива для Windows",
            "the release has no Windows archive"
        )
    )]
    NoZip,
    #[error(
        "{}",
        crate::i18n::tr(
            "у архива нет SHA-256 от GitHub",
            "the archive has no SHA-256 from GitHub"
        )
    )]
    NoHash,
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

/// Версия стабильного релиза из тега (`v2.7.2` → `2.7.2`); иначе `None`.
fn stable_version(raw: &RawRelease) -> Option<String> {
    let version = raw.tag_name.strip_prefix('v').unwrap_or(&raw.tag_name);
    (!raw.draft && !raw.prerelease && crate::zapret::valid_version(version))
        .then(|| version.to_owned())
}

/// Релиз для обновления по ответу `releases/latest`: стабильный, архив [`ASSET`] ровно по
/// адресу [`asset_url`] этого тега, SHA-256 — из `digest`.
pub fn parse_release(json: &[u8]) -> Result<Release, ReleaseError> {
    let raw: RawRelease = serde_json::from_slice(json).map_err(|_| ReleaseError::Json)?;
    let version = stable_version(&raw).ok_or(ReleaseError::Version)?;
    let expected = asset_url(&raw.tag_name);
    let asset = raw
        .assets
        .into_iter()
        .find(|a| a.name == ASSET && a.browser_download_url == expected)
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
        zip_url: expected,
        sha256,
    })
}

/// Программа сообщила ту версию, что в релизе: `tg-ws-proxy 2.7.2` на `--version`.
pub fn version_output_matches(output: &str, version: &str) -> bool {
    let mut words = output.split_whitespace();
    words
        .next()
        .is_some_and(|name| name.starts_with("tg-ws-proxy"))
        && words.next() == Some(version)
        && words.next().is_none()
}

/// Флаги, без которых KVT не запустит прокси как надо (`127.0.0.1`, свой журнал,
/// прямой путь к DC): все, что передаёт [`args`], и переменная с секретом.
pub fn required_flags() -> Vec<String> {
    args(&["example.co.uk".to_owned()], "x.log")
        .into_iter()
        .filter(|a| a.starts_with("--"))
        .chain(std::iter::once(SECRET_ENV.to_owned()))
        .collect()
}

/// Новая версия понимает всё, что ей передаст KVT: каждый флаг из [`required_flags`]
/// есть в её `--help` отдельным словом. Иначе она не запустится или запустится не так
/// (например, без `--host` — на всех адресах).
pub fn help_supports_args(help: &str) -> bool {
    let words: std::collections::HashSet<&str> = help
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '[' | ']' | '=' | '<'))
        .collect();
    required_flags().iter().all(|f| words.contains(f.as_str()))
}

/// Версия из ответа GitHub (`v2.7.2` → `2.7.2`). Предварительный релиз, черновик и тег не
/// из чисел и точек — `None`: чужой текст до окна не доходит.
pub fn parse_release_version(json: &[u8]) -> Option<String> {
    stable_version(&serde_json::from_slice(json).ok()?)
}

/// Запасной список — тот же, что встроен в tg-ws-proxy-rs 2.7.2 и в оригинал.
pub const FALLBACK_ENCODED: &[&str] = &[
    "virkgj.com",
    "vmmzovy.com",
    "mkuosckvso.com",
    "zaewayzmplad.com",
    "twdmbzcm.com",
];

/// Больше доменов не берём: список чужой, а каждый домен — правило маршрутизации.
const MAX_DOMAINS: usize = 32;

/// Куда прокси открывает прямой WebSocket (`kwsN.web.telegram.org` на этот адрес):
/// DC 2 и 4, как в tg-ws-proxy Flowseal. Остальные DC идут через Cloudflare.
pub const DC_IPS: &[(u8, &str)] = &[(2, "149.154.167.220"), (4, "149.154.167.220")];

/// Номера дата-центров Telegram: прокси ходит на `kws1…kws5` и `kwsN-1` (медиа).
const DCS: std::ops::RangeInclusive<u8> = 1..=5;

/// Расшифровка имени из списка Flowseal: буквы сдвинуты вперёд на число букв в
/// имени, настоящий суффикс `.co.uk` записан как `.com`.
pub fn deobfuscate(encoded: &str) -> Option<String> {
    let prefix = encoded.trim().strip_suffix(".com")?;
    let n = prefix.chars().filter(char::is_ascii_alphabetic).count() as u8 % 26;
    let shift = |c: char, base: u8| char::from((c as u8 - base + 26 - n) % 26 + base);
    let decoded: String = prefix
        .chars()
        .map(|c| match c {
            'a'..='z' => shift(c, b'a'),
            'A'..='Z' => shift(c, b'A'),
            _ => c,
        })
        .collect();
    Some(format!("{}.co.uk", decoded.to_ascii_lowercase()))
}

/// Домены из ответа Flowseal: строки `#` и пустые пропускаются, имена проверяются,
/// повторы убираются. Пустой итог — повод взять запасной список.
pub fn parse_domains(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(domain) = deobfuscate(line) else {
            continue;
        };
        if crate::zapret::valid_domain(&domain) && !out.contains(&domain) {
            out.push(domain);
        }
        if out.len() == MAX_DOMAINS {
            break;
        }
    }
    out
}

pub fn fallback_domains() -> Vec<String> {
    FALLBACK_ENCODED
        .iter()
        .filter_map(|d| deobfuscate(d))
        .collect()
}

/// Имена, к которым прокси подключается напрямую к Telegram.
pub fn telegram_hosts() -> Vec<String> {
    DCS.flat_map(|n| {
        [
            format!("kws{n}.web.telegram.org"),
            format!("kws{n}-1.web.telegram.org"),
        ]
    })
    .collect()
}

/// Переменная окружения, из которой tg-ws-proxy берёт секрет. В аргументах его не
/// передаём: командную строку процесса видят Диспетчер задач, WMI и журналы
/// антивирусов и Sysmon.
pub const SECRET_ENV: &str = "TG_SECRET";

/// Префикс переменных окружения, которыми tg-ws-proxy заменяет флаги (`TG_PORT`,
/// `TG_SOCKS_ENABLED`…). Унаследованные от пользователя не передаются: иначе они
/// поменяли бы настройки прокси — например, открыли бы ещё и SOCKS-порт.
pub const ENV_PREFIX: &str = "TG_";

/// Аргументы tg-ws-proxy (секрет — в [`SECRET_ENV`]). Адрес задан явно: без `--host`
/// прокси, найдя адрес в локальной сети, слушал бы `0.0.0.0` — и им могли бы
/// пользоваться другие устройства.
pub fn args(cf_domains: &[String], log_file: &str) -> Vec<String> {
    let mut args = vec![
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        PORT.to_string(),
        // Переменные окружения с прокси системы к Telegram не относятся.
        "--no-outbound-proxy".into(),
        "--log-file".into(),
        log_file.into(),
        // Прямой путь отвечает за доли секунды; по умолчанию прокси ждёт 10 с на каждый
        // из двух адресов DC, и Telegram успевает сдаться раньше, чем прокси перейдёт на
        // запасной путь (так было при неработающем туннеле в «Сначала VPN»).
        "--ws-connect-timeout".into(),
        "4".into(),
    ];
    // Прямой WebSocket к Telegram — первым, Cloudflare — запасным путём. Без `--dc-ip`
    // прокси при заданных `--cf-domain` вообще не пробует прямой путь и гонит всё,
    // включая фото, видео и голосовые, через общие домены Cloudflare, которые
    // перегружены и рвут соединения. Значения — как по умолчанию у Flowseal.
    for (dc, ip) in DC_IPS {
        args.push("--dc-ip".into());
        args.push(format!("{dc}:{ip}"));
    }
    if !cf_domains.is_empty() {
        args.push("--cf-domain".into());
        args.push(cf_domains.join(","));
    }
    args
}

/// Ссылка, которая открывает в Telegram окно «Подключить прокси». Префикс `dd` —
/// режим со случайным дополнением пакетов, как печатает сам прокси.
pub fn link(secret: &str) -> String {
    format!("tg://proxy?server=127.0.0.1&port={PORT}&secret=dd{secret}")
}

/// Секрет — 32 шестнадцатеричных символа (16 байт).
pub fn valid_secret(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Каким путём прокси ходит к Telegram, пока работает VPN. Сам Telegram Desktop
/// всегда подключён к прокси KVT — меняется только путь прокси, и перенастраивать
/// Telegram при смене режима не нужно.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    /// Сначала через VPN; не отвечает — запасным путём Cloudflare мимо VPN.
    /// Переключает сам прокси, без переподключения VPN.
    VpnFirst,
    /// Всегда мимо VPN, как в режиме «Zapret» (по умолчанию). Смысл «Гибрида» — снять с
    /// сервера то, что работает и без него; Telegram с фото и видео — заметная нагрузка,
    /// а сбой сервера тогда не задевает Telegram, и наоборот.
    #[default]
    Direct,
}

/// Правила для соединений прокси, пока работает VPN. Точными именами, а не по IP:
/// у веб-версии Telegram в браузере те же адреса, и она должна идти как обычно.
/// Слой выше пресета (там Telegram отправлен в VPN), но ниже правил пользователя.
///
/// Прямой WebSocket (`kwsN.web.telegram.org`) — первая ступень прокси, домены
/// Cloudflare — запасная. Поэтому «сначала VPN» — это первая ступень через VPN, а
/// запасная мимо него: перестал отвечать VPN — прокси сам уходит на Cloudflare.
/// `hybrid = false` — режим «VPN»: обе ступени через VPN, мимо него ничего.
pub fn route_rules(cf_domains: &[String], hybrid: bool, route: Route) -> Vec<Rule> {
    let (ws, cf) = match (hybrid, route) {
        (false, _) => (Action::Proxy, Action::Proxy),
        (true, Route::VpnFirst) => (Action::Proxy, Action::Direct),
        (true, Route::Direct) => (Action::Direct, Action::Direct),
    };
    let rule = |matcher, action| Rule {
        layer: Layer::Zapret,
        matcher,
        action,
    };
    telegram_hosts()
        .into_iter()
        .map(|h| rule(Matcher::Domain(h), ws))
        .chain(
            cf_domains
                .iter()
                .map(|d| rule(Matcher::DomainSuffix(d.clone()), cf)),
        )
        .collect()
}

/// Имена, которые winws не должен трогать: стратегия с подделкой пакетов рвёт
/// WebSocket прокси (так было у Zapret-NET), а помогать тут нечему.
pub fn zapret_exclusions(cf_domains: &[String]) -> Vec<String> {
    let mut out = vec!["web.telegram.org".to_owned()];
    out.extend(cf_domains.iter().cloned());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routing::{presets, RoutingPlan};

    #[test]
    fn deobfuscates_like_upstream() {
        // Сдвиг на число букв: «abc» (3 буквы) записано как «def».
        assert_eq!(deobfuscate("def.com").as_deref(), Some("abc.co.uk"));
        assert_eq!(deobfuscate("x-1y.com").as_deref(), Some("v-1w.co.uk"));
        // Пример из тестов tg-ws-proxy-rs.
        assert_eq!(deobfuscate("virkgj.com").as_deref(), Some("pclead.co.uk"));
        assert_eq!(deobfuscate("plain.org"), None);
        let fallback = fallback_domains();
        assert_eq!(fallback.len(), FALLBACK_ENCODED.len());
        assert!(fallback
            .iter()
            .all(|d| d.ends_with(".co.uk") && crate::zapret::valid_domain(d)));
    }

    #[test]
    fn release_version_from_github() {
        let v = |json: &str| parse_release_version(json.as_bytes());
        assert_eq!(v(r#"{"tag_name":"v2.7.2"}"#).as_deref(), Some("2.7.2"));
        assert_eq!(
            v(r#"{"tag_name":"2.8.0","assets":[]}"#).as_deref(),
            Some("2.8.0")
        );
        // Черновик, предварительный релиз и чужой текст до окна не доходят.
        assert_eq!(v(r#"{"tag_name":"v2.8.0","prerelease":true}"#), None);
        assert_eq!(v(r#"{"tag_name":"v2.8.0","draft":true}"#), None);
        assert_eq!(v(r#"{"tag_name":"v2.8.0-rc1"}"#), None);
        assert_eq!(v(r#"{"tag_name":"../x"}"#), None);
        assert_eq!(v(r#"{"tag_name":"v2.7.2 <b>"}"#), None);
        assert_eq!(v(r#"{"tag_name":""}"#), None);
        assert_eq!(v(r#"{"name":"no tag"}"#), None);
        assert_eq!(v("[]"), None);
        assert_eq!(v("<html>"), None);
    }

    fn release_json(tag: &str, name: &str, url: &str, digest: &str, extra: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}"{extra},"assets":[{{"name":"other.zip","browser_download_url":"https://github.com/valnesfjord/tg-ws-proxy-rs/releases/download/{tag}/other.zip","digest":"sha256:{h}"}},{{"name":"{name}","browser_download_url":"{url}","digest":"{digest}"}}]}}"#,
            h = "0".repeat(64)
        )
    }

    #[test]
    fn release_for_update() {
        let hash = "AB".repeat(32);
        let ok = release_json(
            "v2.8.0",
            ASSET,
            &asset_url("v2.8.0"),
            &format!("sha256:{hash}"),
            "",
        );
        let r = parse_release(ok.as_bytes()).unwrap();
        assert_eq!(r.version, "2.8.0");
        assert_eq!(
            r.zip_url,
            "https://github.com/valnesfjord/tg-ws-proxy-rs/releases/download/v2.8.0/tg-ws-proxy-x86_64-pc-windows-gnu.zip"
        );
        assert_eq!(r.sha256, "ab".repeat(32));
        // Тег без `v` — ссылка по тому же тегу.
        let bare = release_json(
            "2.8.0",
            ASSET,
            &asset_url("2.8.0"),
            &format!("sha256:{hash}"),
            "",
        );
        assert_eq!(parse_release(bare.as_bytes()).unwrap().version, "2.8.0");
    }

    #[test]
    fn bad_releases_are_rejected() {
        let hash = format!("sha256:{}", "a".repeat(64));
        let p = |tag: &str, name: &str, url: &str, digest: &str, extra: &str| {
            parse_release(release_json(tag, name, url, digest, extra).as_bytes())
        };
        let url = asset_url("v2.8.0");
        // Чужой репозиторий, другой тег в ссылке, другой файл, http.
        for bad in [
            "https://github.com/evil/tg-ws-proxy-rs/releases/download/v2.8.0/tg-ws-proxy-x86_64-pc-windows-gnu.zip",
            &asset_url("v2.7.0"),
            "https://github.com/valnesfjord/tg-ws-proxy-rs/releases/download/v2.8.0/../../x.zip",
            "http://github.com/valnesfjord/tg-ws-proxy-rs/releases/download/v2.8.0/tg-ws-proxy-x86_64-pc-windows-gnu.zip",
        ] {
            assert_eq!(p("v2.8.0", ASSET, bad, &hash, ""), Err(ReleaseError::NoZip));
        }
        assert_eq!(
            p(
                "v2.8.0",
                "tg-ws-proxy-x86_64-unknown-linux-musl.zip",
                &url,
                &hash,
                ""
            ),
            Err(ReleaseError::NoZip)
        );
        // Хэша нет, он не SHA-256 или не той длины.
        for digest in [
            "",
            "sha512:00",
            &format!("sha256:{}", "a".repeat(63)),
            &format!("sha256:{}", "z".repeat(64)),
        ] {
            assert_eq!(
                p("v2.8.0", ASSET, &url, digest, ""),
                Err(ReleaseError::NoHash)
            );
        }
        // Предварительный релиз, черновик, тег не из чисел.
        assert_eq!(
            p("v2.8.0", ASSET, &url, &hash, r#","prerelease":true"#),
            Err(ReleaseError::Version)
        );
        assert_eq!(
            p("v2.8.0", ASSET, &url, &hash, r#","draft":true"#),
            Err(ReleaseError::Version)
        );
        assert_eq!(
            p("v2.8.0-rc1", ASSET, &asset_url("v2.8.0-rc1"), &hash, ""),
            Err(ReleaseError::Version)
        );
        assert_eq!(parse_release(b"<html>"), Err(ReleaseError::Json));
        assert_eq!(parse_release(b"[]"), Err(ReleaseError::Json));
    }

    #[test]
    fn new_binary_is_checked_before_use() {
        assert!(version_output_matches("tg-ws-proxy 2.8.0\n", "2.8.0"));
        assert!(version_output_matches("tg-ws-proxy-rs 2.8.0", "2.8.0"));
        assert!(!version_output_matches("tg-ws-proxy 2.7.2", "2.8.0"));
        assert!(!version_output_matches("evil 2.8.0", "2.8.0"));
        assert!(!version_output_matches("tg-ws-proxy 2.8.0 extra", "2.8.0"));
        assert!(!version_output_matches("", "2.8.0"));

        // Справка 2.7.2 (сокращённо): все флаги KVT и TG_SECRET на месте.
        let help = "Options:\n      --port <PORT>\n          [env: TG_PORT=]\n      --host <HOST>\n      --secret <SECRETS>\n          [env: TG_SECRET=]\n      --dc-ip <DC:IP>\n      --log-file <PATH>\n      --cf-domain <DOMAIN>\n      --ws-connect-timeout <WS_CONNECT_TIMEOUT>\n      --no-outbound-proxy\n";
        assert!(help_supports_args(help));
        // Пропал `--host` — прокси слушал бы все адреса: не ставим.
        assert!(!help_supports_args(&help.replace("--host <HOST>", "")));
        // `--host` только как часть другого флага не считается.
        assert!(!help_supports_args(
            &help.replace("--host <HOST>", "--hosts <HOST>")
        ));
        assert!(!help_supports_args(&help.replace("TG_SECRET", "TG_KEY")));
        assert!(required_flags().contains(&"--host".to_owned()));
    }

    #[test]
    fn list_is_cleaned() {
        let text = "# comment\n\ndef.com\ndef.com\nbad name.com\nnot-a-list\n";
        assert_eq!(parse_domains(text), ["abc.co.uk"]);
        let many: String = (0..100).map(|i| format!("d{i}.com\n")).collect();
        assert_eq!(parse_domains(&many).len(), MAX_DOMAINS);
    }

    #[test]
    fn listens_only_on_loopback() {
        let a = args(&["abc.co.uk".into()], "p.log");
        let host = a.iter().position(|x| x == "--host").unwrap();
        assert_eq!(a[host + 1], "127.0.0.1");
        // Секрет — только в окружении, не в командной строке.
        assert!(!a.iter().any(|x| x == "--secret"));
        assert!(a.windows(2).any(|w| w == ["--cf-domain", "abc.co.uk"]));
        // Прямой путь к Telegram задан всегда, иначе медиа уходят только в Cloudflare.
        assert!(a.windows(2).any(|w| w == ["--dc-ip", "2:149.154.167.220"]));
        assert!(a.windows(2).any(|w| w == ["--dc-ip", "4:149.154.167.220"]));
        assert!(!args(&[], "p.log").contains(&"--cf-domain".to_owned()));
    }

    #[test]
    fn secret_and_link() {
        let s = "00112233445566778899aabbccddeeff";
        assert!(valid_secret(s));
        assert!(!valid_secret("00112233"));
        assert!(!valid_secret("zz112233445566778899aabbccddeeff"));
        assert_eq!(
            link(s),
            "tg://proxy?server=127.0.0.1&port=1443&secret=dd00112233445566778899aabbccddeeff"
        );
    }

    /// В гибриде прокси идёт мимо туннеля, а Telegram в браузере — нет.
    #[test]
    fn hybrid_sends_proxy_direct_but_keeps_web_telegram_in_vpn() {
        let mut plan = RoutingPlan::new(Action::Direct);
        plan.push(Rule {
            layer: Layer::Preset,
            matcher: Matcher::DomainSuffix("telegram.org".into()),
            action: Action::Proxy,
        });
        plan.extend(presets::zapret_youtube_discord());
        plan.extend(route_rules(&["abc.co.uk".into()], true, Route::Direct));
        plan.validate().unwrap();
        assert_eq!(plan.resolve_domain("kws2.web.telegram.org"), Action::Direct);
        assert_eq!(
            plan.resolve_domain("kws4-1.web.telegram.org"),
            Action::Direct
        );
        assert_eq!(plan.resolve_domain("kws2.abc.co.uk"), Action::Direct);
        assert_eq!(plan.resolve_domain("web.telegram.org"), Action::Proxy);
        assert_eq!(plan.resolve_domain("telegram.org"), Action::Proxy);
        assert!(!plan
            .zapret_hostlist()
            .iter()
            .any(|d| d.contains("telegram")));
    }

    /// «Сначала VPN»: прямая ступень прокси — в VPN, запасная (Cloudflare) — мимо.
    /// Режим «VPN»: обе в VPN.
    #[test]
    fn vpn_first_and_vpn_mode() {
        let cf = ["abc.co.uk".to_owned()];
        let plan = |hybrid, route| {
            let mut p = RoutingPlan::new(Action::Direct);
            p.extend(route_rules(&cf, hybrid, route));
            p.validate().unwrap();
            p
        };
        let first = plan(true, Route::VpnFirst);
        assert_eq!(first.resolve_domain("kws2.web.telegram.org"), Action::Proxy);
        assert_eq!(first.resolve_domain("kws2.abc.co.uk"), Action::Direct);
        let vpn = plan(false, Route::Direct);
        assert_eq!(vpn.resolve_domain("kws2.web.telegram.org"), Action::Proxy);
        assert_eq!(vpn.resolve_domain("kws2.abc.co.uk"), Action::Proxy);
    }
}
