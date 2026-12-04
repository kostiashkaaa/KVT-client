//! Данные для окна: серверы и подписки без секретов, снимок выбора, каталоги
//! резолверов и списков.

use super::*;

/// Название сервера для трея и уведомлений, где флаг картинкой не нарисовать:
/// название как в подписке, флаги-эмодзи — кодами стран («RU→EE для wifi»).
pub(crate) fn display_name(s: &Server) -> String {
    kvt_core::flag::plain_name(&s.name)
}

/// Название без ведущего флага и флаг страны для картинки: из названия, а если его
/// нет — по адресу-IP сервера (`geo`). Одно правило для всех мест, где окно рисует
/// флаг (список, главная, трей, ключи вручную); фильтр «Расширенных» (`catalog`)
/// видит тот же флаг.
pub(crate) fn name_and_flag(s: &Server) -> (String, Option<String>) {
    let f = kvt_core::flag::split_flags(&s.name);
    let flag = f.flag.or_else(|| crate::geo::address_flag(&s.address));
    (f.name, flag)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerSummary {
    pub(crate) key: String,
    pub(crate) name: String,
    /// Страна (`nl`): по первому флагу в названии, а если его нет — по адресу-IP
    /// сервера (`geo`, без сети; у доменных адресов флага нет).
    pub(crate) flag: Option<String>,
    // Адреса, порта и SNI нет: окну они не нужны, а это данные сервера (CLAUDE.md).
    pub(crate) protocol: &'static str,
    pub(crate) transport: &'static str,
    pub(crate) security: &'static str,
    pub(crate) core: CoreKind,
    /// Тот же сервер, что у ключа выше в списке (другое только название).
    pub(crate) same_as: Option<String>,
}

impl ServerSummary {
    pub(super) fn same_as(mut self, key: Option<String>) -> Self {
        self.same_as = key;
        self
    }

    pub(super) fn new(s: &Server, key: &str) -> Self {
        let transport = catalog::transport_kind(&s.transport);
        let security = match &s.security {
            Security::None => "none",
            Security::Tls(_) => "tls",
            Security::Reality(_) => "reality",
        };
        let (name, flag) = name_and_flag(s);
        Self {
            key: key.to_owned(),
            name,
            flag,
            protocol: s.protocol.kind(),
            transport,
            security,
            core: select_core(s).core,
            same_as: None,
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SubscriptionInfo {
    pub(crate) title: Option<String>,
    pub(crate) used_bytes: Option<u64>,
    pub(crate) total_bytes: Option<u64>,
    /// Unix-время окончания.
    pub(crate) expire: Option<u64>,
    pub(crate) support_url: Option<String>,
    pub(crate) announce: Option<String>,
}

impl From<&SubscriptionMeta> for SubscriptionInfo {
    fn from(m: &SubscriptionMeta) -> Self {
        Self {
            title: m.title.clone(),
            used_bytes: m.used_bytes(),
            total_bytes: m.total,
            expire: m.expire,
            support_url: m.support_url.clone(),
            announce: m.announce.clone(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Snapshot {
    pub(crate) groups: Vec<catalog::Group>,
    pub(crate) choice: Choice,
}

/// Состояние для интерфейса, открытого заново из трея.
#[tauri::command]
pub(super) fn snapshot(state: State<'_, AppState>) -> Result<Snapshot, String> {
    Ok(Snapshot {
        groups: state.groups.lock().map_err(crate::errors::state)?.clone(),
        choice: state.choice.lock().map_err(crate::errors::state)?.clone(),
    })
}

/// Интерфейс сообщает выбор сервера, режима, kill switch и маршрутизации.
#[tauri::command]
pub(super) fn set_choice(
    mut choice: Choice,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    {
        // Чтение, сохранение и замена — под одной блокировкой: иначе «Недавние» и
        // выбор, которые тем временем поменяли трей или автопереключение, потерялись бы.
        let mut current = state.choice.lock().map_err(crate::errors::state)?;
        choice.recent = current.recent.clone();
        choice.autostart_offered = current.autostart_offered;
        choice.language = current.language;
        choice.services = current.services.clone();
        // Линию Flowseal подбора окно не меняет: без неё подбор сбросился бы при запуске.
        choice.zapret.engine = current.zapret.engine;
        if let Some(key) = choice
            .server
            .clone()
            .filter(|k| current.server.as_ref() != Some(k))
        {
            choice.remember(&key);
        }
        save_choice(&app, &choice)?;
        *current = choice;
    }
    tray::invalidate(&app);
    tgproxy::kick(&app);
    Ok(())
}

/// Резолверы для настроек DNS.
#[tauri::command]
pub(super) fn dns_catalog() -> &'static [kvt_core::dns::Resolver] {
    kvt_core::dns::RESOLVERS
}

/// Списки itdoginfo (podkop) для раздела «Маршрутизация».
#[tauri::command]
pub(super) fn list_catalog() -> &'static [kvt_core::lists::ListInfo] {
    kvt_core::lists::ITDOG_LISTS
}

/// Свой сайт для раздела «Маршрутизация»: адрес в том виде, в каком он попадёт в
/// правило (`https://www.Example.com/x` → `example.com`), или понятная ошибка.
#[tauri::command]
pub(super) fn check_route_target(target: String) -> Result<String, String> {
    Ok(presets::custom_display(&target)?.to_owned())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RouteExplain {
    host: String,
    action: &'static str,
    source: &'static str,
    hint: String,
    note: Option<String>,
}

fn cidr_contains(rule_cidr: &str, target: std::net::IpAddr) -> bool {
    let (ip_str, prefix) = match rule_cidr.split_once('/') {
        Some((a, p)) => (a, p.parse::<u8>().ok()),
        None => (rule_cidr, None),
    };
    let Ok(net_ip) = ip_str.parse::<std::net::IpAddr>() else {
        return false;
    };
    match (net_ip, target) {
        (std::net::IpAddr::V4(a), std::net::IpAddr::V4(b)) => {
            let p = prefix.unwrap_or(32).min(32);
            let mask = if p == 0 { 0 } else { u32::MAX << (32 - p) };
            (u32::from(a) & mask) == (u32::from(b) & mask)
        }
        (std::net::IpAddr::V6(a), std::net::IpAddr::V6(b)) => {
            let p = prefix.unwrap_or(128).min(128);
            let mask = if p == 0 { 0 } else { u128::MAX << (128 - p) };
            (u128::from(a) & mask) == (u128::from(b) & mask)
        }
        _ => false,
    }
}

fn action_name(a: kvt_core::routing::Action) -> &'static str {
    match a {
        kvt_core::routing::Action::Proxy => "proxy",
        kvt_core::routing::Action::Direct => "direct",
        kvt_core::routing::Action::Zapret => "zapret",
        kvt_core::routing::Action::Block => "block",
    }
}

fn explain(
    target: &str,
    routing: &RoutingSettings,
    mode: Option<&str>,
    zapret: &zapret::ZapretChoice,
) -> Result<RouteExplain, String> {
    use kvt_core::routing::{Layer, Matcher};
    let host = presets::custom_display(target)?;
    let matcher = presets::custom_matcher(target)?;
    let mut plan = presets::from_settings(routing);
    let is_hybrid = mode == Some("hybrid");
    if is_hybrid {
        plan.extend(presets::zapret_youtube_discord());
    }
    if zapret.telegram {
        plan.extend(tgproxy::route_rules(is_hybrid, zapret.telegram_route));
    }

    let matched = match &matcher {
        Matcher::IpCidr(cidr) => {
            let ip_str = cidr.split('/').next().unwrap_or(cidr.as_str());
            let ip = ip_str.parse::<std::net::IpAddr>().ok();
            plan.ordered().into_iter().find(|r| match &r.matcher {
                Matcher::IpCidr(c) => ip.is_some_and(|addr| cidr_contains(c, addr)),
                _ => false,
            })
        }
        Matcher::DomainSuffix(domain) => {
            let d = domain.as_str();
            let sets: Vec<&str> = kvt_core::services::all()
                .iter()
                .filter(|svc| {
                    let h = svc.host();
                    d == h || d.ends_with(&format!(".{h}"))
                })
                .flat_map(|svc| svc.sets.iter().map(String::as_str))
                .collect();
            plan.ordered().into_iter().find(|r| match &r.matcher {
                Matcher::DomainSuffix(s) => d == *s || d.ends_with(&format!(".{s}")),
                Matcher::Domain(exact) => d == *exact,
                Matcher::DomainKeyword(k) => d.contains(k.as_str()),
                Matcher::RuleSet(name) => sets.contains(&name.as_str()),
                _ => false,
            })
        }
        _ => None,
    };

    let (action, source, hint, note) = match matched {
        Some(rule) => {
            let (src, msg) = match (&rule.layer, &rule.matcher) {
                (Layer::System, _) => (
                    "system",
                    kvt_core::i18n::tr(
                        "Системное правило (локальная сеть или служебный узел).",
                        "System rule (local network or service endpoint).",
                    )
                    .to_owned(),
                ),
                (Layer::User, Matcher::RuleSet(_)) => (
                    "override",
                    kvt_core::i18n::tr(
                        "По выбранному правилу в списке «Сервисы и категории».",
                        "By your override in “Services and categories”.",
                    )
                    .to_owned(),
                ),
                (Layer::User, _) => (
                    "custom",
                    kvt_core::i18n::tr(
                        "По вашему списку «Свои сайты» (имеет приоритет над общими списками).",
                        "By your “Custom sites” list (takes priority over blocklists).",
                    )
                    .to_owned(),
                ),
                (Layer::Zapret, _) => (
                    "zapret",
                    kvt_core::i18n::tr(
                        "В режиме «Гибрид» идёт через zapret без VPN.",
                        "In Hybrid mode this goes via zapret without the VPN.",
                    )
                    .to_owned(),
                ),
                (Layer::Preset, Matcher::RuleSet(_)) => (
                    "preset",
                    kvt_core::i18n::tr(
                        "По встроенному списку сервисов/блокировок.",
                        "By the built-in service/block list.",
                    )
                    .to_owned(),
                ),
                (Layer::Preset, _) => (
                    "preset",
                    kvt_core::i18n::tr(
                        "По пресету (домен .ru/.рф/.su или обновления Windows).",
                        "By preset (.ru/.рф/.su domain or Windows Update).",
                    )
                    .to_owned(),
                ),
                (Layer::Provider, _) => (
                    "preset",
                    kvt_core::i18n::tr("По правилу подписки.", "By subscription rule.").to_owned(),
                ),
            };
            (action_name(rule.action), src, msg, None)
        }
        None => {
            let note = matches!(matcher, Matcher::DomainSuffix(_)).then(|| {
                kvt_core::i18n::tr(
                    "Точное попадание в бинарные списки (itdog / runetfreedom) ядро проверяет при подключении: заблокированные сайты из них пойдут через VPN.",
                    "Exact membership in binary lists (itdog / runetfreedom) is checked by the core on connect: blocked sites listed there go via VPN.",
                )
                .to_owned()
            });
            (
                action_name(plan.final_action),
                "final",
                kvt_core::i18n::tr(
                    "По правилу «Всё остальное».",
                    "By the “Everything else” setting.",
                )
                .to_owned(),
                note,
            )
        }
    };

    Ok(RouteExplain {
        host,
        action,
        source,
        hint,
        note,
    })
}

/// Офлайн-объяснение маршрута для сайта или IP по текущим правилам «Маршрутизации».
#[tauri::command]
pub(super) fn explain_route(
    target: String,
    routing: RoutingSettings,
    state: State<'_, AppState>,
) -> Result<RouteExplain, String> {
    let (mode, zapret) = {
        let guard = state.choice.lock().map_err(crate::errors::state)?;
        (guard.mode.clone(), guard.zapret.clone())
    };
    explain(&target, &routing, mode.as_deref(), &zapret)
}

/// Экспорт настроек и правил маршрутизации (без ключей и подписок) в JSON.
#[tauri::command]
pub(super) async fn export_settings(state: State<'_, AppState>) -> Result<bool, String> {
    let bytes = {
        let guard = state.choice.lock().map_err(crate::errors::state)?;
        settings::export_json(&guard).map_err(|e| e.to_string())?
    };
    let picked = tokio::task::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title(kvt_core::i18n::tr(
                "Экспорт настроек KVT",
                "Export KVT settings",
            ))
            .set_file_name("kvt-settings.json")
            .add_filter("JSON", &["json"])
            .save_file()
    })
    .await
    .map_err(|_| crate::errors::state_text())?;
    let Some(path) = picked else {
        return Ok(false);
    };
    std::fs::write(&path, &bytes).map_err(|e| {
        crate::errors::io(
            kvt_core::i18n::tr("Не удалось сохранить настройки", "Couldn't save settings"),
            &e,
        )
    })?;
    Ok(true)
}

/// Импорт настроек и правил маршрутизации из JSON (без подписок и ключей).
#[tauri::command]
pub(super) async fn import_settings(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<Vec<String>>, String> {
    use tauri::Emitter as _;
    let picked = tokio::task::spawn_blocking(move || {
        rfd::FileDialog::new()
            .set_title(kvt_core::i18n::tr(
                "Импорт настроек KVT",
                "Import KVT settings",
            ))
            .add_filter("JSON", &["json"])
            .pick_file()
    })
    .await
    .map_err(|_| crate::errors::state_text())?;
    let Some(path) = picked else {
        return Ok(None);
    };
    let meta = std::fs::metadata(&path).map_err(|e| {
        crate::errors::io(
            kvt_core::i18n::tr(
                "Не удалось открыть файл настроек",
                "Couldn't open the settings file",
            ),
            &e,
        )
    })?;
    if meta.len() > 1024 * 1024 {
        return Err(kvt_core::i18n::tr(
            "Файл больше 1 МБ — не похоже на настройки KVT.",
            "File is over 1 MB — doesn't look like KVT settings.",
        )
        .into());
    }
    let bytes = std::fs::read(&path).map_err(|e| {
        crate::errors::io(
            kvt_core::i18n::tr(
                "Не удалось прочитать файл настроек",
                "Couldn't read the settings file",
            ),
            &e,
        )
    })?;
    let lost = {
        let mut guard = state.choice.lock().map_err(crate::errors::state)?;
        let (merged, lost) = settings::import_json(&bytes, &guard)?;
        save_choice(&app, &merged).map_err(|e| e.to_string())?;
        *guard = merged;
        lost
    };
    tray::invalidate(&app);
    tgproxy::kick(&app);
    let _ = app.emit(watchdog::CHOICE_EVENT, ());
    Ok(Some(lost))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kvt_core::parser::{parse_uri, Entry as Parsed};

    fn summary(address: &str, name: &str) -> ServerSummary {
        let uri = format!(
            "vless://b831381d-6324-4d53-ad4f-8cda48b30811@{address}:443?security=reality&sni=a.com&pbk=Z84J2IelR9ch3k8VtlVhhs5ycBUlXA7wHBWcBrjqnAw#{name}"
        );
        match parse_uri(&uri).unwrap() {
            Parsed::Server(s) => ServerSummary::new(&s, "k"),
            Parsed::Info(_) => panic!("ожидался сервер"),
        }
    }

    #[test]
    fn flag_comes_from_the_name_else_from_an_ip_address() {
        // Нет эмодзи, адрес — IP: флаг по адресу, название как есть.
        let s = summary("8.8.8.8", "Home");
        assert_eq!((s.flag.as_deref(), s.name.as_str()), (Some("us"), "Home"));
        // Эмодзи в названии главнее адреса: провайдер знает лучше.
        let s = summary("8.8.8.8", "%F0%9F%87%B3%F0%9F%87%B1%20Home");
        assert_eq!((s.flag.as_deref(), s.name.as_str()), (Some("nl"), "Home"));
        // Домен — страну без DNS не узнать; частный адрес страны не имеет.
        assert_eq!(summary("node.example.com", "Cloud").flag, None);
        assert_eq!(summary("192.168.1.10", "Lan").flag, None);
    }

    #[test]
    fn explain_route_respects_custom_preset_and_hybrid() {
        use kvt_core::routing::presets::CustomRule;
        use kvt_core::routing::Action;
        let mut routing = RoutingSettings::default();
        routing.custom.push(CustomRule {
            target: "custom.example".into(),
            action: Action::Direct,
        });
        let zap = zapret::ZapretChoice::default();
        let custom = explain("https://sub.custom.example/a", &routing, Some("vpn"), &zap).unwrap();
        assert_eq!((custom.action, custom.source), ("direct", "custom"));

        let ru = explain("ozon.ru", &routing, Some("vpn"), &zap).unwrap();
        assert_eq!((ru.action, ru.source), ("direct", "preset"));

        let yt_hybrid = explain("www.youtube.com", &routing, Some("hybrid"), &zap).unwrap();
        assert_eq!((yt_hybrid.action, yt_hybrid.source), ("zapret", "zapret"));

        let lan = explain("192.168.1.50", &routing, Some("vpn"), &zap).unwrap();
        assert_eq!((lan.action, lan.source), ("direct", "system"));
    }
}
