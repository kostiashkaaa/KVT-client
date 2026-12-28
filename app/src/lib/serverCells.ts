// Что показать в ячейке задержки сервера и в строке «протокол · транспорт»: общее для
// списка на главной и списка серверов в карточке подписки. Чистые функции; `t()` зовётся
// внутри них, а не на уровне модуля — язык окна ставится до монтирования.

import { locale, t } from "./i18n";
import type { Outcome, QuickResult, ServerSummary, SubscriptionInfo } from "./api";

export type Cell = { text: string; tone: "" | "good" | "bad" | "muted" | "warn"; hint: string };

export function outcomeCell(o: Outcome): Cell {
  if (o.kind === "deferred") {
    return {
      text: t("позже", "later"),
      tone: "muted",
      hint: t(`Не проверялся, чтобы не вызвать заморозку у провайдера. Повторите через ${Math.ceil(o.retry_after_secs / 60)} мин`, `Not checked to avoid triggering throttling by your ISP. Try again in ${Math.ceil(o.retry_after_secs / 60)} min`),
    };
  }
  const ms = o.latency_ms != null ? t(`${o.latency_ms} мс`, `${o.latency_ms} ms`) : "";
  switch (o.verdict) {
    case "works":
      return { text: ms || t("работает", "works"), tone: "good", hint: t("Работает: отклик через туннель и загрузка 200 КБ", "Works: response through the tunnel and a 200 KB download") };
    case "slow":
      return { text: ms || t("медленно", "slow"), tone: "warn", hint: t("Работает, но отвечает медленно", "Works, but responds slowly") };
    case "data_frozen":
      return { text: t("режет DPI", "cut by DPI"), tone: "bad", hint: t("Соединение обрывается после первых килобайт — провайдер режет этот сервер", "The connection drops after the first kilobytes — your ISP is cutting this server") };
    case "tls_frozen":
      return { text: t("заморожен", "frozen"), tone: "bad", hint: t("Провайдер притормозил соединение — попробуйте позже или другой сервер", "Your ISP stalled the connection — try later or another server") };
    case "unreachable":
      return { text: t("нет связи", "unreachable"), tone: "bad", hint: t("Сервер недоступен — возможно, заблокирован его IP", "Server unreachable — its IP may be blocked") };
    case "dns_failed":
      return { text: "DNS", tone: "bad", hint: t("Не удалось найти адрес сервера", "Couldn't find the server address") };
    case "rejected":
      return { text: t("отклонён", "rejected"), tone: "bad", hint: t("Сервер отклонил подключение — возможно, подписка устарела", "The server rejected the connection — the subscription may have expired") };
    case "config_error":
      return { text: t("не поддерж.", "unsupported"), tone: "muted", hint: t("Этот сервер не поддерживается ядром KVT", "This server isn't supported by KVT's core") };
  }
}

export function latency(r: QuickResult | undefined): Cell {
  switch (r?.kind) {
    case "reachable":
      return {
        text: t(`${r.latency_ms} мс`, `${r.latency_ms} ms`),
        tone: r.latency_ms < 300 ? "good" : "",
        hint: t("Время TCP-соединения до сервера", "TCP connection time to the server"),
      };
    case "unreachable":
      return { text: t("нет связи", "unreachable"), tone: "bad", hint: t("Сервер не принимает соединения — возможно, его IP заблокирован", "The server doesn't accept connections — its IP may be blocked") };
    case "dns_failed":
      return { text: "DNS", tone: "bad", hint: t("Не удалось найти адрес сервера", "Couldn't find the server address") };
    case "not_applicable":
      return { text: "UDP", tone: "muted", hint: t("Hysteria2 и TUIC работают по UDP — проверяются только при подключении", "Hysteria2 and TUIC use UDP — they're only checked when connecting") };
    default:
      return { text: "—", tone: "muted", hint: "" };
  }
}

/** «VLESS · REALITY»: протокол, транспорт и защита без «обычных» значений. */
export function serverLabel(s: ServerSummary): string {
  const parts = [s.protocol, s.transport, s.security].filter((p) => p && p !== "none" && p !== "tcp" && p !== "udp");
  return parts.join(" · ").toUpperCase();
}

export type ServerSort = "default" | "ping" | "result";

function serverRank(
  key: string,
  sort: Exclude<ServerSort, "default">,
  outcomes: Record<string, Outcome>,
  results: Record<string, QuickResult>,
): [tier: number, ms: number] {
  const o = outcomes[key];
  const r = results[key];
  if (sort === "ping") {
    if (o?.kind === "checked") {
      if (o.verdict === "works") return o.latency_ms != null ? [0, o.latency_ms] : [1, 0];
      if (o.verdict === "slow") return o.latency_ms != null ? [0, o.latency_ms] : [1, 1];
      return [3, 0];
    }
    if (o?.kind === "deferred") return [2, 0];
    if (r?.kind === "reachable") return [0, r.latency_ms];
    if (r?.kind === "unreachable" || r?.kind === "dns_failed") return [3, 0];
    return [2, 0];
  }
  if (o?.kind === "checked") {
    const ms = o.latency_ms ?? Number.MAX_SAFE_INTEGER;
    switch (o.verdict) {
      case "works":
        return [0, ms];
      case "slow":
        return [1, ms];
      case "tls_frozen":
      case "data_frozen":
      case "rejected":
        return [4, ms];
      default:
        return [5, 0];
    }
  }
  if (o?.kind === "deferred") return [3, 0];
  if (r?.kind === "reachable") return [2, r.latency_ms];
  if (r?.kind === "unreachable" || r?.kind === "dns_failed") return [5, 0];
  return [3, 0];
}

/** Подходит ли сервер под быстрый фильтр «Только рабочие» по итогам последней проверки. */
export function isWorkingServer(
  key: string,
  outcomes: Record<string, Outcome>,
  results: Record<string, QuickResult>,
): boolean {
  const o = outcomes[key];
  if (o) return o.kind === "checked" && (o.verdict === "works" || o.verdict === "slow");
  const r = results[key];
  return r?.kind === "reachable";
}

const GB = 2 ** 30;
const gb = (bytes: number) => (bytes / GB).toLocaleString(locale(), { maximumFractionDigits: 1 });

export function isExpired(expire: number | null, now = Date.now()): boolean {
  return expire != null && expire * 1000 <= now;
}

/** «34 из 100 ГБ · до 19 декабря»; срок подсвечивается, когда кончается. */
export function groupMetaParts(m: SubscriptionInfo): { text: string; soon: boolean }[] {
  const parts: { text: string; soon: boolean }[] = [];
  if (m.usedBytes != null && m.totalBytes) {
    parts.push({
      text: t(`${gb(m.usedBytes)} из ${gb(m.totalBytes)} ГБ`, `${gb(m.usedBytes)} of ${gb(m.totalBytes)} GB`),
      soon: false,
    });
  }
  if (m.expire != null) {
    const days = Math.ceil((m.expire * 1000 - Date.now()) / 86_400_000);
    if (isExpired(m.expire)) parts.push({ text: t("закончилась", "expired"), soon: true });
    else {
      const date = new Date(m.expire * 1000).toLocaleDateString(locale(), { day: "numeric", month: "long" });
      parts.push({ text: t(`до ${date}`, `until ${date}`), soon: days <= 3 });
    }
  }
  return parts;
}

/** Сортировка серверов группы без изменения исходного порядка при равных показателях. */
export function sortServers(
  servers: ServerSummary[],
  sort: ServerSort,
  outcomes: Record<string, Outcome>,
  results: Record<string, QuickResult>,
): ServerSummary[] {
  if (sort === "default" || servers.length < 2) return servers;
  return servers
    .map((s, idx) => ({ s, idx, rank: serverRank(s.key, sort, outcomes, results) }))
    .sort((a, b) => a.rank[0] - b.rank[0] || a.rank[1] - b.rank[1] || a.idx - b.idx)
    .map((x) => x.s);
}
