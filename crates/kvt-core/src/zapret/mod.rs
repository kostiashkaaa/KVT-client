//! zapret из [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube).
//!
//! Стратегии Flowseal — это `.bat`-файлы. Мы их не запускаем: они вызывают
//! `service.bat`, меняют настройки TCP и убивают чужие процессы. Вместо этого
//! из файла извлекаются аргументы `winws2.exe`, каждый флаг сверяется с белым
//! списком, а пути подставляет служба — только свои каталоги. winws2 работает от
//! SYSTEM и выполняет Lua, поэтому лишний флаг (`--debug=@файл`, `--lua-init=код`) —
//! это запись в любой файл или любой код.
//!
//! Состав: `release` — релизы и хэши программ и скриптов; `strategy` — стратегия и
//! порядок; `bat` — разбор `.bat`; `lua` — проверка Lua-аргументов; `youtube_ws` —
//! режим YouTube WS; `render` — аргументы для запуска; `lists` — пользовательские списки.

mod bat;
mod lists;
mod lua;
mod release;
mod render;
mod strategy;
#[cfg(test)]
mod tests;
mod youtube_ws;

pub use bat::parse_bat;
pub use lists::{
    user_lists, valid_address, valid_domain, valid_game_host, UserLists, EMPTY_HOSTLIST,
    EMPTY_IPSET, MAX_GAME_HOSTS,
};
pub use release::{
    archive_url, binary_known, lua_known, lua_scripts, newer, parse_release, parse_releases,
    valid_version, Release, ReleaseError, ARCHIVE_SHA256, BINARIES, BINARY_HASHES, ENGINE_MAJOR,
    FLOWSEAL_VERSION, LUA_HASHES, RELEASES_API,
};
pub use render::{render, GameFilter, RenderContext};
pub use strategy::{sort, title, valid_id, Strategy, ZapretError, PREFERRED_ORDER};
pub use youtube_ws::YoutubeWs;
