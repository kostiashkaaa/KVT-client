// Что показать в ячейке задержки сервера и в строке «протокол · транспорт»: общее для
// списка на главной и списка серверов в карточке подписки. Чистые функции; `t()` зовётся
// внутри них, а не на уровне модуля — язык окна ставится до монтирования.

import { t } from "./i18n";
import type { Outcome, QuickResult, ServerSummary } from "./api";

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
