//! Цели проверки zapret: сервисы Flowseal (Discord, YouTube) или игры.
//!
//! Игровой трафик — в основном UDP со своими протоколами, его напрямую не проверить.
//! Проверяется то, на что влияет zapret «для игр» (профили по IP-списку Flowseal):
//! открываются ли серверы входа игровых платформ и не обрывается ли загрузка с
//! зарубежных хостингов, где стоят серверы многих игр (ТСПУ замораживает такие
//! соединения после первых 16–20 КБ). Все адреса — из `ipset-all` Flowseal: цель вне
//! списка zapret для игр не трогает, и проверять её им незачем.

use serde::{Deserialize, Serialize};

/// Название (по-русски и по-английски) и адрес.
pub type Target = (&'static str, &'static str, &'static str);

const SERVICES: &[Target] = &[
    ("Discord", "Discord", "https://discord.com/"),
    (
        "Discord: подключение",
        "Discord: gateway",
        "https://gateway.discord.gg/",
    ),
    (
        "Discord: файлы",
        "Discord: files",
        "https://cdn.discordapp.com/",
    ),
    ("YouTube", "YouTube", "https://www.youtube.com/"),
    (
        "YouTube: картинки",
        "YouTube: images",
        "https://i.ytimg.com/",
    ),
    (
        "YouTube: видео",
        "YouTube: video",
        "https://redirector.googlevideo.com/",
    ),
];

/// Картинка YouTube больше 32 КБ: если поток встаёт на 16–20 КБ — это заморозка DPI.
const SERVICE_DOWNLOADS: &[Target] = &[(
    "YouTube: загрузка",
    "YouTube: download",
    "https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg",
)];

/// Серверы входа и магазины платформ. Любой ответ HTTP (и 403, и 404) — соединение
/// прошло DPI.
const GAMES: &[Target] = &[
    ("Steam", "Steam", "https://store.steampowered.com/"),
    ("Epic Games", "Epic Games", "https://store.epicgames.com/"),
    (
        "Riot Games (Valorant, LoL)",
        "Riot Games (Valorant, LoL)",
        "https://auth.riotgames.com/",
    ),
    ("Battle.net", "Battle.net", "https://eu.battle.net/"),
    ("EA", "EA", "https://www.ea.com/"),
    (
        "Minecraft: вход",
        "Minecraft: sign-in",
        "https://sessionserver.mojang.com/",
    ),
];

/// Страницы и файлы на хостингах больше 32 КБ (читается только начало). У Hetzner —
/// документация: с его серверов скорости рукопожатие schannel (Windows) не проходит
/// и без всякого DPI.
const GAME_DOWNLOADS: &[Target] = &[
    (
        "Хостинг Hetzner",
        "Hetzner hosting",
        "https://docs.hetzner.com/",
    ),
    (
        "Хостинг OVH",
        "OVH hosting",
        "https://proof.ovh.ca/files/1Mb.dat",
    ),
    (
        "Хостинг Vultr",
        "Vultr hosting",
        "https://fra-de-ping.vultr.com/vultr.com.100MB.bin",
    ),
    (
        "Cloudflare",
        "Cloudflare",
        "https://speed.cloudflare.com/__down?bytes=100000",
    ),
];

/// Что проверяет проверка zapret.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    /// Discord и YouTube — цели Flowseal.
    #[default]
    Services,
    /// Игровые платформы и хостинги — для режима «Только для игр».
    Games,
}

impl CheckKind {
    /// Цели, которые открываются по TLS 1.3 и TLS 1.2.
    pub fn targets(self) -> &'static [Target] {
        match self {
            CheckKind::Services => SERVICES,
            CheckKind::Games => GAMES,
        }
    }

    /// Загрузки больше 32 КБ — проверка на заморозку.
    pub fn downloads(self) -> &'static [Target] {
        match self {
            CheckKind::Services => SERVICE_DOWNLOADS,
            CheckKind::Games => GAME_DOWNLOADS,
        }
    }

    /// Сколько всего проверок: две на цель и по одной на загрузку.
    pub fn max(self) -> u32 {
        (self.targets().len() * 2 + self.downloads().len()) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_are_https_and_named_in_both_languages() {
        for kind in [CheckKind::Services, CheckKind::Games] {
            for (ru, en, url) in kind.targets().iter().chain(kind.downloads()) {
                assert!(url.starts_with("https://"), "{url}");
                assert!(!ru.is_empty() && !en.is_empty(), "{url}");
            }
        }
        assert_eq!(CheckKind::Services.max(), 13);
        assert_eq!(CheckKind::Games.max(), 16);
    }
}
