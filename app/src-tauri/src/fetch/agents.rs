//! Выбор и очередь User-Agent при загрузке подписки.

use super::Client;

/// Как KVT представляется серверу подписки. Панели провайдеров (Remnawave,
/// Marzban и др. выбирают формат по User-Agent: незнакомому клиенту отвечают 404.
/// v2rayNG и Happ получают конфиги Xray в JSON — в них бывают серверы, которых нет в
/// списке ссылок (у провайдера из беты — все серверы Hysteria2); v2rayN 6 и Hiddify —
/// обычный список ссылок. Своё имя в строке остаётся — провайдер видит, кто пришёл.
/// Пробуем по очереди, пока в ответе не найдутся серверы; подписка запоминает, кто
/// сработал (ключ — без версии, чтобы смена версии в строке его не сбрасывала).
pub(super) fn user_agent(key: &str) -> Option<String> {
    let kvt = concat!("KVT/", env!("CARGO_PKG_VERSION"));
    let client = match key {
        "v2rayng" => "v2rayNG/1.10.5",
        "v2rayn" => "v2rayN/6.60",
        "hiddify" => "Hiddify/2.5.7",
        // Часть провайдеров отдаёт серверы только «своему» клиенту Happ.
        "happ" => "Happ/3.6.1",
        // Только по выбору пользователя: в очередь не входят.
        "incy" => "INCY/3.3.4",
        "v2raytun" => "v2RayTun/5.19.62",
        "kvt" => return Some(kvt.to_owned()),
        _ => return None,
    };
    Some(format!("{client} {kvt}"))
}

/// Клиенты, которых можно выбрать у подписки.
pub const PROFILES: [&str; 7] = [
    "v2rayng", "v2rayn", "hiddify", "happ", "incy", "v2raytun", "kvt",
];
/// Очередь «Авто».
const QUEUE: [&str; 5] = ["v2rayng", "v2rayn", "hiddify", "happ", "kvt"];
/// Ключ, под которым запоминается свой User-Agent.
pub const CUSTOM: &str = "custom";

/// Очередь клиентов: выбранный пользователем — единственный; иначе запомненный —
/// первым, остальные в обычном порядке.
pub(super) fn agent_order(
    client: Client<'_>,
    remembered: Option<&str>,
) -> Vec<(&'static str, String)> {
    let one = |key: &'static str| user_agent(key).map(|a| (key, a));
    match client {
        Client::Custom(agent) => vec![(CUSTOM, agent.to_owned())],
        Client::Profile(key) => match PROFILES.into_iter().find(|k| *k == key) {
            Some(k) => one(k).into_iter().collect(),
            None => agent_order(Client::Auto, remembered),
        },
        Client::Auto => {
            let mut agents: Vec<_> = QUEUE.into_iter().filter_map(one).collect();
            if let Some(i) = agents.iter().position(|(key, _)| Some(*key) == remembered) {
                let first = agents.remove(i);
                agents.insert(0, first);
            }
            agents
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_clients_first_own_name_kept() {
        let agents = agent_order(Client::Auto, None);
        assert!(agents[0].1.starts_with("v2rayNG/"));
        assert!(agents.iter().all(|(_, a)| a.contains("KVT/")));
        assert!(PROFILES.iter().all(|k| user_agent(k).is_some()));
    }

    #[test]
    fn chosen_client_is_the_only_one() {
        let incy = agent_order(Client::Profile("incy"), Some("happ"));
        assert_eq!(incy.len(), 1);
        assert!(incy[0].1.starts_with("INCY/"));
        let custom = agent_order(Client::Custom("Happ/3.7.0"), None);
        assert_eq!(custom, [(CUSTOM, "Happ/3.7.0".to_owned())]);
        // Профиля, которого больше нет, — обычная очередь.
        assert_eq!(
            agent_order(Client::Profile("clash"), None).len(),
            QUEUE.len()
        );
    }

    #[test]
    fn remembered_client_goes_first() {
        let keys = |r| {
            agent_order(Client::Auto, r)
                .into_iter()
                .map(|(k, _)| k)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            keys(Some("happ")),
            ["happ", "v2rayng", "v2rayn", "hiddify", "kvt"]
        );
        assert_eq!(keys(None), ["v2rayng", "v2rayn", "hiddify", "happ", "kvt"]);
        // Ключ, которого больше нет, — обычный порядок.
        assert_eq!(keys(Some("clash")), keys(None));
    }
}
