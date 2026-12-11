//! Аргументы winws2 для запуска: подстановка каталогов, игрового фильтра, YouTube WS и
//! своих списков в шаблон стратегии. Каталоги подставляет служба — свои.

use super::bat::{GAME_TCP, GAME_UDP, LISTS};
use super::lua::LUA;
use super::youtube_ws::{YoutubeWs, OPTIONS_MARKER, PROFILE_MARKER};
use super::Strategy;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Игровой фильтр Flowseal: обход для всех портов выше 1024 (по умолчанию выключен).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameFilter {
    #[default]
    Off,
    Tcp,
    Udp,
    All,
}

impl GameFilter {
    /// Выключенный фильтр Flowseal задаёт портом 12 — на нём ничего не работает.
    fn tcp(self) -> &'static str {
        match self {
            GameFilter::Tcp | GameFilter::All => "1024-65535",
            _ => "12",
        }
    }

    fn udp(self) -> &'static str {
        match self {
            GameFilter::Udp | GameFilter::All => "1024-65535",
            _ => "12",
        }
    }
}

pub struct RenderContext<'a> {
    /// Каталог скриптов Lua с завершающим разделителем.
    pub lua: &'a str,
    /// Каталог списков с завершающим разделителем.
    pub lists: &'a str,
    pub game: GameFilter,
    pub youtube_ws: YoutubeWs,
    /// Индекс сетевого интерфейса. В гибриде winws2 работает только на физическом
    /// интерфейсе и не трогает пакеты внутри TUN.
    pub interface: Option<u32>,
    /// «Только для игр»: остаются профили, которые выбирают трафик по IP-списку
    /// (`--ipset=`: игровой фильтр и обход по адресам), а профили по именам сайтов и
    /// голос Discord — нет. YouTube и Discord тогда идут как есть (например, через VPN
    /// на роутере), YouTube WS не подставляется.
    pub games_only: bool,
    /// Исходящий порт параллельного подбора: все фильтры winws2 (`--wf-*`)
    /// заменяются на этот один порт. Копия перехватывает только пробы окна с
    /// этого порта — обычный трафик не трогает и с другими копиями флота не
    /// пересекается. `--wf-tcp-out` совпадает и по исходному порту, и по порту
    /// адресата (фильтр `SrcPort`/`DstPort` в winws2).
    pub probe_port: Option<u16>,
}

/// Значение флага-ссылки на шаблон: `--template=i` → `i`.
fn value_of<'a>(profile: &'a [String], flag: &'static str) -> impl Iterator<Item = &'a str> {
    profile
        .iter()
        .filter_map(move |a| a.strip_prefix(flag).and_then(|v| v.strip_prefix('=')))
}

/// Профиль вместе со всем, что он получает из шаблонов через `--import` (списки
/// шаблона winws2 дописывает к спискам профиля).
fn effective<'a>(
    profile: &'a [String],
    templates: &'a HashMap<String, Vec<String>>,
    depth: u8,
) -> Vec<&'a String> {
    let mut out: Vec<&String> = profile.iter().collect();
    if depth < 8 {
        for name in value_of(profile, "--import") {
            if let Some(t) = templates.get(name) {
                out.extend(effective(t, templates, depth + 1));
            }
        }
    }
    out
}

/// Профиль выбирает трафик по IP-списку (сам или через шаблон).
fn by_address(profile: &[String], templates: &HashMap<String, Vec<String>>) -> bool {
    effective(profile, templates, 0)
        .iter()
        .any(|a| a.starts_with("--ipset="))
}

/// Готовые аргументы winws2.
///
/// Наши исключения добавляются в профили, где их нет (с учётом шаблонов):
/// `ipset-exclude-user.txt` (адреса VPN-серверов) — в каждый, `list-exclude-user.txt`
/// (SNI серверов, «Никогда не трогать», прокси Telegram) — в профили, которые и так
/// выбираются по имени хоста. У Flowseal они есть не везде: например, профили
/// `Youtube` и `Discord Media` идут без шаблонов с исключениями — и рукопожатие с
/// VPN-сервером, SNI которого совпал с доменом из списка, попадало бы под стратегию.
pub fn render(strategy: &Strategy, ctx: &RenderContext<'_>) -> Vec<String> {
    let mut out = Vec::with_capacity(strategy.args.len() + 32);
    // Флоту подбора интерфейс не нужен: VPN выключен, TUN нет.
    if let Some(index) = ctx.interface.filter(|_| ctx.probe_port.is_none()) {
        out.push(format!("--wf-iface={index}"));
    }
    let args: Vec<String> = strategy
        .args
        .iter()
        .flat_map(|a| match a.as_str() {
            OPTIONS_MARKER | PROFILE_MARKER if ctx.games_only => Vec::new(),
            OPTIONS_MARKER => ctx.youtube_ws.options(),
            PROFILE_MARKER => ctx.youtube_ws.profile(),
            _ => vec![a.clone()],
        })
        .map(|a| {
            a.replace(LUA, ctx.lua)
                .replace(LISTS, ctx.lists)
                .replace(GAME_TCP, ctx.game.tcp())
                .replace(GAME_UDP, ctx.game.udp())
        })
        // Флот подбора: свои фильтры winws2 не нужны — копия ловит только свой порт.
        .filter(|a| ctx.probe_port.is_none_or(|_| !a.starts_with("--wf-")))
        .collect();
    if let Some(port) = ctx.probe_port {
        out.push(format!("--wf-tcp-out={port}"));
    }
    let hostlist_exclude = format!("--hostlist-exclude={}list-exclude-user.txt", ctx.lists);
    let ipset_exclude = format!("--ipset-exclude={}ipset-exclude-user.txt", ctx.lists);

    // Профили — между `--new`; в первом ещё и общие параметры (`--wf-*`, `--lua-init`).
    let profiles: Vec<Vec<String>> = args
        .split(|a| a == "--new")
        .map(<[String]>::to_vec)
        .collect();
    let mut templates: HashMap<String, Vec<String>> = HashMap::new();
    for p in &profiles {
        if let Some(name) = value_of(p, "--template").next() {
            templates.insert(name.to_owned(), p.clone());
        }
    }
    let mut first = true;
    for (i, mut profile) in profiles.into_iter().enumerate() {
        // Шаблон сам не работает: исключения получат профили, которые его импортируют.
        let template = value_of(&profile, "--template").next().is_some();
        // Первый кусок — общие параметры (`--wf-*`, `--lua-init`): он остаётся всегда.
        if ctx.games_only && i > 0 && !template && !by_address(&profile, &templates) {
            continue;
        }
        if !first {
            out.push("--new".to_owned());
        }
        first = false;
        if !template && profile.iter().any(|a| a.starts_with("--filter-")) {
            let all = effective(&profile, &templates, 0);
            // По имени — только туда, где профиль и так выбирается по имени хоста.
            // Непустой хостлист (даже исключающий) делает профиль недоступным для
            // трафика без имени хоста: голос Discord по UDP, игровой фильтр по IP
            // перестали бы обрабатываться.
            let by_name = all.iter().any(|a| {
                a.starts_with("--hostlist=")
                    || a.starts_with("--hostlist-domains=")
                    || a.starts_with("--hostlist-exclude")
            });
            let has_ipset = all.contains(&&ipset_exclude);
            let has_hostlist = all.contains(&&hostlist_exclude);
            // По адресу — везде: имя хоста для этого не нужно.
            if !has_ipset {
                profile.push(ipset_exclude.clone());
            }
            if by_name && !has_hostlist {
                profile.push(hostlist_exclude.clone());
            }
        }
        out.append(&mut profile);
    }
    out
}
