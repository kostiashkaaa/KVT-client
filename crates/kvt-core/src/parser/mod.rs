//! Разбор ссылок и тел подписок. Вход недоверенный: никаких паник, лимиты на
//! размер, ошибки не содержат секретов из исходной строки.

mod amnezia;
mod anytls;
mod body;
mod check;
mod http;
mod hysteria2;
mod shadowsocks;
mod sing_box_json;
mod socks;
mod stream;
mod trojan;
mod tuic;
mod vless;
mod vmess;
mod wireguard;
mod xhttp_extra;
mod xray_json;

pub use body::{
    normalize_pasted, parse_subscription_body, remove_server, replace_server, with_name,
    MAX_NAME_CHARS,
};
pub use check::check_server;
pub use http::is_proxy_link as is_http_proxy_link;
pub use wireguard::looks_like_conf as is_wireguard_conf;

use crate::model::Server;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use percent_encoding::percent_decode_str;
use std::collections::HashMap;
use thiserror::Error;
use url::Url;

/// Больше строк в подписке не разбираем — защита от «бомб».
pub const MAX_SUBSCRIPTION_LINES: usize = 10_000;
/// Максимальная длина одной ссылки.
pub const MAX_URI_LEN: usize = 8 * 1024;
/// Разделитель вставок в группе «Добавлено вручную» (ASCII Record Separator, в
/// подписках не встречается). Каждая вставка разбирается сама по себе: base64,
/// конфиги Xray в JSON и ссылки нельзя склеить в один текст — после склейки base64
/// перестаёт декодироваться, а JSON — разбираться.
pub const CHUNK_SEPARATOR: char = '\u{1e}';

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ParseError {
    #[error("{}", crate::trf!("неизвестная схема ссылки «{}»", "unknown link scheme “{}”", .0))]
    UnknownScheme(String),
    #[error("{}", crate::i18n::tr("ссылка повреждена", "broken link"))]
    InvalidUrl,
    #[error("{}", crate::i18n::tr("ссылка слишком длинная", "link is too long"))]
    TooLong,
    #[error("{}", crate::trf!("не хватает поля «{}»", "missing field “{}”", .0))]
    MissingField(&'static str),
    #[error("{}", crate::trf!("некорректное поле «{}»: {}", "invalid field “{}”: {}", .field, .reason))]
    InvalidField {
        field: &'static str,
        reason: &'static str,
    },
    #[error("{}", crate::trf!("не поддерживается: {}", "not supported: {}", .0))]
    Unsupported(&'static str),
    #[error(
        "{}",
        crate::i18n::tr(
            "слишком много подключений — разобрана только часть",
            "too many connections — only part was parsed"
        )
    )]
    TooMany,
}

/// Результат разбора одной строки подписки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Server(Box<Server>),
    /// Служебная «запись» провайдера вроде «Осталось 10 ГБ» с адресом 0.0.0.0.
    /// Показывается как сообщение, а не как сервер.
    Info(String),
}

#[derive(Debug, Default)]
pub struct SubscriptionContent {
    pub servers: Vec<Server>,
    pub info: Vec<String>,
    /// Номер строки (с 1) и ошибка. Саму строку не храним — в ней секреты.
    pub errors: Vec<(usize, ParseError)>,
    /// Сколько точных дубликатов (адрес, порт, протокол, учётные данные) выброшено.
    pub duplicates: usize,
}

/// Разбирает одну ссылку `scheme://...`.
pub fn parse_uri(input: &str) -> Result<Entry, ParseError> {
    let input = input.trim();
    let scheme = input
        .split_once("://")
        .map(|(s, _)| s.to_ascii_lowercase())
        .ok_or(ParseError::InvalidUrl)?;
    // `kvt-wg://`, `wireguard://` несут целый `.conf` в base64, `vpn://` —
    // сжатый JSON Amnezia: им положены большие пределы, чем обычной ссылке.
    let limit = match scheme.as_str() {
        wireguard::SCHEME | wireguard::PUBLIC_SCHEME => wireguard::MAX_LINK_LEN,
        amnezia::SCHEME => amnezia::MAX_LINK_LEN,
        _ => MAX_URI_LEN,
    };
    if input.len() > limit {
        return Err(ParseError::TooLong);
    }

    let server = match scheme.as_str() {
        "vless" => vless::parse(input)?,
        "trojan" => trojan::parse(input)?,
        "ss" => shadowsocks::parse(input)?,
        "hysteria2" | "hy2" => hysteria2::parse(input)?,
        "vmess" => vmess::parse(input)?,
        "tuic" => tuic::parse(input)?,
        "anytls" => anytls::parse(input)?,
        "socks" | "socks5" | "socks5h" | "socks4" | "socks4a" => socks::parse(input)?,
        // Только ссылки вида прокси (логин и пустой путь); сайт или подписка — ошибка
        // «неизвестная схема», как раньше.
        "http" | "https" => http::parse(input)?,
        wireguard::SCHEME => wireguard::parse_link(input, wireguard::SCHEME)?,
        wireguard::PUBLIC_SCHEME => wireguard::parse_link(input, wireguard::PUBLIC_SCHEME)?,
        // Экспорт приложения Amnezia: сжатый JSON с контейнерами.
        amnezia::SCHEME => amnezia::parse_link(input)?,
        other => {
            let shown: String = other.chars().take(16).collect();
            return Err(ParseError::UnknownScheme(shown));
        }
    };

    Ok(server_entry(server))
}

/// Служебная запись провайдера или сервер.
pub(super) fn server_entry(server: Server) -> Entry {
    if body::is_info_entry(&server) {
        return Entry::Info(server.name);
    }
    Entry::Server(Box::new(server))
}

/// base64 в любом из четырёх распространённых вариантов, пробелы и переводы строк игнорируются.
pub(crate) fn decode_base64_lenient(input: &str) -> Option<Vec<u8>> {
    let compact: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return None;
    }
    [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
        .iter()
        .find_map(|engine| engine.decode(&compact).ok())
}

pub(crate) fn decode_component(s: &str) -> String {
    percent_decode_str(s).decode_utf8_lossy().into_owned()
}

/// `extra` XHTTP после белого списка (`None` — ничего не осталось или он испорчен).
/// Компилятор берёт его отсюда, а не как есть: модель могла прийти не из парсера.
pub(crate) fn sanitized_extra(extra: &str) -> Option<String> {
    xhttp_extra::sanitize(extra).ok().flatten()
}

pub(crate) fn parse_url(input: &str) -> Result<Url, ParseError> {
    Url::parse(input).map_err(|_| ParseError::InvalidUrl)
}

/// Хост без квадратных скобок IPv6.
pub(crate) fn host_of(url: &Url) -> Result<String, ParseError> {
    let host = url
        .host_str()
        .ok_or(ParseError::MissingField(crate::i18n::tr(
            "адрес",
            "address",
        )))?;
    let host = host.trim_matches(['[', ']']);
    if host.is_empty() {
        return Err(ParseError::MissingField(crate::i18n::tr(
            "адрес",
            "address",
        )));
    }
    Ok(host.to_owned())
}

pub(crate) fn port_of(url: &Url) -> Result<u16, ParseError> {
    match url.port() {
        Some(0) => Err(ParseError::InvalidField {
            field: crate::i18n::tr("порт", "port"),
            reason: crate::i18n::tr("равен нулю", "is zero"),
        }),
        Some(p) => Ok(p),
        None => Err(ParseError::MissingField(crate::i18n::tr("порт", "port"))),
    }
}

pub(crate) fn name_of(url: &Url, fallback: &str) -> String {
    url.fragment()
        .map(decode_component)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.to_owned())
}

/// Параметры запроса: ключи без учёта регистра, при повторе берётся первое значение.
pub(crate) fn query_of(url: &Url) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for (k, v) in url.query_pairs() {
        map.entry(k.to_ascii_lowercase())
            .or_insert_with(|| v.into_owned());
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    const VLESS_REALITY: &str = "vless://b831381d-6324-4d53-ad4f-8cda48b30811@203.0.113.10:443?type=tcp&security=reality&sni=www.microsoft.com&fp=firefox&pbk=Z84J2IelR9ch3k8VtlVhhs5ycBUlXA7wHBWcBrjqnAw&sid=6ba85179e30d4fc2&flow=xtls-rprx-vision#%D0%9D%D0%B8%D0%B4%D0%B5%D1%80%D0%BB%D0%B0%D0%BD%D0%B4%D1%8B";

    fn parsed(uri: &str) -> Server {
        match parse_uri(uri).unwrap() {
            Entry::Server(s) => *s,
            Entry::Info(_) => panic!("ожидался сервер: {uri}"),
        }
    }

    const XHTTP: &str = "vless://b831381d-6324-4d53-ad4f-8cda48b30811@up.example.com:443?type=xhttp&security=tls&path=%2Fx&extra=%7B%22xPaddingBytes%22%3A%22100-1000%22%7D&fragment=tlshello,100-200,10-20#x";

    #[test]
    fn parsed_servers_pass_the_service_check() {
        for uri in [
            VLESS_REALITY,
            XHTTP,
            "trojan://pass@example.com:443?type=ws&path=%2Fws&host=example.com&sni=example.com#T",
            "ss://2022-blake3-aes-128-gcm:MTIzNDU2Nzg5MDEyMzQ1Ng%3D%3D@198.51.100.7:8388#ss",
            "hy2://secret@hy.example.com:8443?obfs=salamander&obfs-password=x&sni=hy.example.com#hy2",
            "hy2://secret@hy.example.com:443,20000-30000?sni=hy.example.com#hop",
            "vmess://eyJ2IjoiMiIsInBzIjoidm1lc3MiLCJhZGQiOiJ2bS5leGFtcGxlLmNvbSIsInBvcnQiOiI0NDMiLCJpZCI6ImI4MzEzODFkLTYzMjQtNGQ1My1hZDRmLThjZGE0OGIzMDgxMSIsImFpZCI6IjAiLCJzY3kiOiJhdXRvIiwibmV0Ijoid3MiLCJwYXRoIjoiL3ZtIiwiaG9zdCI6InZtLmV4YW1wbGUuY29tIiwidGxzIjoidGxzIiwic25pIjoidm0uZXhhbXBsZS5jb20ifQ==",
            "tuic://b831381d-6324-4d53-ad4f-8cda48b30811:pass@tu.example.com:443?congestion_control=bbr&udp_relay_mode=native&sni=tu.example.com#tuic",
            "vless://b831381d-6324-4d53-ad4f-8cda48b30811@[2001:db8::1]:443?security=tls&sni=v6.example.com#v6",
        ] {
            let s = parsed(uri);
            assert_eq!(check_server(&s), Ok(()), "{uri}");
        }
    }

    /// Служба получает модель по IPC, минуя парсер: всё, что парсер не пропустил бы,
    /// отвергается — в первую очередь `extra` с путями к файлам для ядра от SYSTEM.
    #[test]
    fn forged_server_is_rejected() {
        use crate::model::Transport;
        let base = parsed(XHTTP);
        let with_extra = |extra: &str| {
            let mut s = base.clone();
            if let Transport::Xhttp { extra: e, .. } = &mut s.transport {
                *e = Some(extra.to_owned());
            }
            s
        };
        // Путь к файлу в `downloadSettings` пропадает при повторном белом списке,
        // поэтому ядро его не увидит; а непарсящийся `extra` — ошибка.
        let evil = r#"{"downloadSettings":{"address":"dl.example.com","port":443,"security":"tls","tlsSettings":{"masterKeyLog":"C:\\Windows\\x.dll"}}}"#;
        let s = with_extra(evil);
        assert_eq!(check_server(&s), Ok(()));
        let clean = sanitized_extra(evil).unwrap();
        assert!(!clean.contains("masterKeyLog"), "{clean}");
        assert!(check_server(&with_extra("not json")).is_err());
        assert!(check_server(&with_extra(r#"{"downloadSettings":{"port":1}}"#)).is_err());

        let mut s = base.clone();
        s.address = "evil host/../x".into();
        assert!(check_server(&s).is_err());
        let mut s = base.clone();
        s.address = String::new();
        assert!(check_server(&s).is_err());
        let mut s = base.clone();
        if let Transport::Xhttp { path, .. } = &mut s.transport {
            *path = "/x\n--evil".into();
        }
        assert!(check_server(&s).is_err());
        let mut s = base.clone();
        s.fragment.as_mut().unwrap().delay = "999999".into();
        assert!(check_server(&s).is_err());
        let mut s = base.clone();
        s.mux = Some(0);
        assert!(check_server(&s).is_err());

        let mut s = parsed("hy2://secret@hy.example.com:443,20000-30000?sni=hy.example.com#hop");
        if let crate::model::Protocol::Hysteria2 { ports, .. } = &mut s.protocol {
            *ports = Some("1-2,evil".into());
        }
        assert!(check_server(&s).is_err());
    }

    #[test]
    fn errors_in_english() {
        use crate::i18n::{with, Lang};
        let e = with(Lang::En, || parse_uri("foo://x").unwrap_err().to_string());
        assert_eq!(e, "unknown link scheme “foo”");
        let e = with(Lang::Ru, || parse_uri("foo://x").unwrap_err().to_string());
        assert_eq!(e, "неизвестная схема ссылки «foo»");
    }

    #[test]
    fn plain_and_base64_bodies_give_same_result() {
        let body = format!("{VLESS_REALITY}\ntrojan://pass@example.com:443?sni=example.com#T");
        let b64 = STANDARD.encode(&body);
        let a = parse_subscription_body(&body);
        let b = parse_subscription_body(&b64);
        assert_eq!(a.servers, b.servers);
        assert_eq!(a.servers.len(), 2);
        assert!(a.errors.is_empty());
    }

    /// Обрывок `.conf` без `[Interface]` раньше терялся среди строк без ссылок
    /// молча — теперь у него есть причина.
    #[test]
    fn partial_conf_gets_a_reason_not_silence() {
        let body =
            "[Peer]\nPublicKey = abc\nEndpoint = 203.0.113.5:51820\nAllowedIPs = 0.0.0.0/0\n";
        let out = parse_subscription_body(body);
        assert!(out.servers.is_empty());
        let (_, err) = out.errors.first().expect("ожидалась причина");
        match err {
            ParseError::Unsupported(reason) => {
                assert!(reason.contains("[Interface]"), "{reason}");
                let en = crate::i18n::with(crate::i18n::Lang::En, || err.to_string());
                assert!(en.contains("[Interface]"), "{en}");
            }
            other => panic!("ожидалась понятная причина: {other:?}"),
        }
    }

    /// Ручная группа: base64 и ссылки вставлены в разное время — видны все серверы.
    #[test]
    fn base64_and_links_pasted_separately() {
        let link = "trojan://pass@example.com:443?sni=example.com#T";
        let b64 = STANDARD.encode(VLESS_REALITY);
        for body in [
            format!("{b64}\n{CHUNK_SEPARATOR}\n{link}"),
            format!("{link}\n{CHUNK_SEPARATOR}\n{b64}"),
        ] {
            let c = parse_subscription_body(&body);
            assert_eq!(c.servers.len(), 2, "{body}");
            assert!(c.errors.is_empty());
        }
        // Одинаковый сервер в двух вставках — один.
        let twice = format!("{VLESS_REALITY}\n{CHUNK_SEPARATOR}\n{b64}");
        assert_eq!(parse_subscription_body(&twice).servers.len(), 1);
    }

    /// JSON-конфиги не обходят предел строк подписки: суммарно не больше
    /// `MAX_SUBSCRIPTION_LINES`, лишнее режется с ошибкой (С-10 аудита).
    #[test]
    fn json_outbounds_are_capped_like_lines() {
        let outbound = |n: usize| {
            format!(
                r#"{{"type":"trojan","tag":"t{n}","server":"198.51.100.2","server_port":443,"password":"p{n}"}}"#
            )
        };
        let config = |from: usize, to: usize| {
            let list: Vec<String> = (from..to).map(outbound).collect();
            format!("{{\"outbounds\":[{}]}}", list.join(","))
        };
        let body = format!(
            "{}{CHUNK_SEPARATOR}{}",
            config(0, 6000),
            config(6000, 12_000)
        );
        let c = parse_subscription_body(&body);
        assert_eq!(c.servers.len(), MAX_SUBSCRIPTION_LINES);
        assert!(
            c.errors.iter().any(|(_, e)| *e == ParseError::TooMany),
            "{:?}",
            c.errors
        );
    }

    /// Список ссылок режется по тому же пределу строк, что и JSON, — с ошибкой
    /// «разобрана только часть», а не молча (С-10 аудита).
    #[test]
    fn link_lists_are_capped_like_lines() {
        let line = |i: usize| format!("trojan://p@h{i}.example.com:443#s{i}");
        let body = (0..MAX_SUBSCRIPTION_LINES + 10)
            .map(line)
            .collect::<Vec<_>>()
            .join("\n");
        let c = parse_subscription_body(&body);
        assert_eq!(c.servers.len(), MAX_SUBSCRIPTION_LINES);
        assert!(
            c.errors.iter().any(|(_, e)| *e == ParseError::TooMany),
            "{:?}",
            c.errors
        );
    }

    /// Подписка из тысяч `.conf` WireGuard не обходит предел строк: режется с той же
    /// ошибкой, что и список ссылок.
    #[test]
    fn wireguard_confs_are_capped_like_lines() {
        const KEY: &str = "YEocP0XnRPOZ8pZDsCbSDY5vlNwFJCKjR8+Tl5n0DGM=";
        const PEER: &str = "sRHdS8ss5pR0yWRe7LFSc2iMv5fHgVuOHEv7Hvaw9Qo=";
        let conf = |i: usize| {
            format!(
                "[Interface]\nPrivateKey = {KEY}\nAddress = 10.8.0.2/32\n[Peer]\nPublicKey = {PEER}\nEndpoint = 203.0.113.1:{}\nAllowedIPs = 0.0.0.0/0\n",
                10_000 + i
            )
        };
        let body = (0..MAX_SUBSCRIPTION_LINES + 10)
            .map(conf)
            .collect::<Vec<_>>()
            .join("\n");
        let c = parse_subscription_body(&body);
        assert_eq!(c.servers.len(), MAX_SUBSCRIPTION_LINES);
        assert!(
            c.errors.iter().any(|(_, e)| *e == ParseError::TooMany),
            "{:?}",
            c.errors
        );
        // Куски после лимита не разбираются вовсе — адресов сверх предела нет.
        assert!(c
            .servers
            .iter()
            .all(|s| s.port < 10_000 + MAX_SUBSCRIPTION_LINES as u16));
    }

    #[test]
    fn rename_keeps_everything_but_the_name() {
        let renamed = with_name(VLESS_REALITY, "🇳🇱 Дом #2").unwrap();
        let Entry::Server(old) = parse_uri(VLESS_REALITY).unwrap() else {
            panic!()
        };
        let Entry::Server(new) = parse_uri(&renamed).unwrap() else {
            panic!()
        };
        assert_eq!(new.name, "🇳🇱 Дом #2");
        let mut same = *new.clone();
        same.name = old.name.clone();
        assert_eq!(same, *old);

        let ss = "ss://YWVzLTI1Ni1nY206cGFzcw@198.51.100.7:8388#Old";
        let Entry::Server(s) = parse_uri(&with_name(ss, "Новый").unwrap()).unwrap() else {
            panic!()
        };
        assert_eq!(s.name, "Новый");

        assert!(with_name(VLESS_REALITY, "  ").is_err());
        assert!(with_name(VLESS_REALITY, "a\nb").is_err());
        assert!(with_name(VLESS_REALITY, &"x".repeat(MAX_NAME_CHARS + 1)).is_err());
    }

    #[test]
    fn replace_server_swaps_one_line() {
        let trojan = "trojan://pass@example.com:443?sni=example.com#T";
        let body = format!("{VLESS_REALITY}\n{CHUNK_SEPARATOR}\n{trojan}\n{VLESS_REALITY}");
        let Entry::Server(target) = parse_uri(VLESS_REALITY).unwrap() else {
            panic!()
        };
        let other = "trojan://pass@other.example.com:443?sni=other.example.com#O";
        let new = replace_server(&body, &target, other).unwrap();
        let names: Vec<String> = parse_subscription_body(&new)
            .servers
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["O", "T"]);
        assert!(replace_server(&new, &target, other).is_none());
    }

    #[test]
    fn bom_before_base64_is_ignored() {
        let body = format!("\u{feff}{}", STANDARD.encode(VLESS_REALITY));
        assert_eq!(parse_subscription_body(&body).servers.len(), 1);
    }

    #[test]
    fn info_entries_are_not_servers() {
        let body = "\
            trojan://x@0.0.0.0:1#%D0%9E%D1%81%D1%82%D0%B0%D0%BB%D0%BE%D1%81%D1%8C%2010%20%D0%93%D0%91\n\
            trojan://x@127.0.0.2:443#Loopback\n\
            trojan://x@[::ffff:127.0.0.1]:443#MappedLoop\n\
            trojan://x@169.254.169.254:443#Meta\n\
            trojan://x@sub.localhost:443#SubLocal\n";
        let c = parse_subscription_body(body);
        assert!(c.servers.is_empty());
        assert_eq!(
            c.info,
            vec![
                "Осталось 10 ГБ",
                "Loopback",
                "MappedLoop",
                "Meta",
                "SubLocal",
            ]
        );
    }

    #[test]
    fn duplicates_are_dropped() {
        let body = format!("{VLESS_REALITY}\n{VLESS_REALITY}");
        let c = parse_subscription_body(&body);
        assert_eq!(c.servers.len(), 1);
        assert_eq!(c.duplicates, 1);
    }

    #[test]
    fn errors_do_not_leak_secrets() {
        let bad = "vless://b831381d-6324-4d53-ad4f-8cda48b30811@host:443?security=reality&sni=a.com&pbk=short";
        let err = parse_uri(bad).unwrap_err();
        let text = err.to_string();
        assert!(!text.contains("b831381d"));
        assert!(!text.contains("short"));
    }

    #[test]
    fn unknown_scheme_is_truncated() {
        let err = parse_uri("averyveryveryverylongscheme://x").unwrap_err();
        assert_eq!(err, ParseError::UnknownScheme("averyveryveryver".into()));
    }

    #[test]
    fn json_subscription_is_reported_unsupported() {
        let c = parse_subscription_body("{\"proxies\": []}");
        assert!(matches!(
            c.errors.as_slice(),
            [(0, ParseError::Unsupported(_))]
        ));
    }

    proptest::proptest! {
        #[test]
        fn parser_never_panics(s in "\\PC{0,512}") {
            let _ = parse_uri(&s);
            let _ = parse_subscription_body(&s);
        }

        #[test]
        fn parser_never_panics_on_vless_like(s in "vless://[a-z0-9@:.?=&#%-]{0,200}") {
            let _ = parse_uri(&s);
        }
    }
}
