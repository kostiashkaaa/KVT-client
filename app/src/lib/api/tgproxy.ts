import { inTauri, invoke } from "./bridge";

// ── Прокси для Telegram Desktop ──

export interface TgProxyStatus {
  /** Прокси сейчас работает. */
  running: boolean;
  /** Почему не запустился, если пытались. */
  error: string | null;
  port: number;
  /** Версия прокси (tg-ws-proxy-rs), закреплённая в KVT. */
  version: string;
  /** Сколько доменов Cloudflare в работе. */
  domains: number;
  /** Когда список доменов получен (секунды Unix); null — встроенный, свежий не получен. */
  domainsUpdated: number | null;
}

export interface DomainsRefresh {
  /** Список изменился. */
  changed: boolean;
  /** Прокси работал и перезапущен с новым списком. */
  restarted: boolean;
}

export async function tgProxyStatus(): Promise<TgProxyStatus> {
  if (!inTauri) {
    return {
      running: true,
      error: null,
      port: 1443,
      version: "2.7.2",
      domains: 20,
      domainsUpdated: Math.floor(Date.now() / 1000) - 3 * 3600,
    };
  }
  return invoke<TgProxyStatus>("tg_proxy_status");
}

/** Последняя вышедшая версия прокси (ответ GitHub живёт 6 часов). KVT её не скачивает:
 *  прокси закреплён по SHA-256 и обновляется вместе с KVT. */
export async function tgProxyLatest(force = false): Promise<string> {
  if (!inTauri) {
    await new Promise((r) => setTimeout(r, 400));
    return "2.7.3";
  }
  return invoke<string>("tg_proxy_latest", { force });
}

/** Свежий список доменов Cloudflare у Flowseal сразу; изменился — прокси перезапускается. */
export async function tgProxyRefreshDomains(): Promise<DomainsRefresh> {
  if (!inTauri) {
    await new Promise((r) => setTimeout(r, 800));
    return { changed: true, restarted: true };
  }
  return invoke<DomainsRefresh>("tg_proxy_refresh_domains");
}

/** Открывает в Telegram Desktop окно «Подключить прокси». */
export async function tgProxyOpen(): Promise<void> {
  if (!inTauri) return;
  await invoke("tg_proxy_open");
}

/** Ссылка `tg://proxy` для ручного подключения. */
export async function tgProxyLink(): Promise<string> {
  if (!inTauri)
    return "tg://proxy?server=127.0.0.1&port=1443&secret=dd00000000000000000000000000000000";
  return invoke<string>("tg_proxy_link");
}
