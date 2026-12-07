import { t } from "../i18n";
import { inTauri, invoke, listen } from "./bridge";
import type { DiagnosisStep } from "./network";
import { demo } from "./preview";

// ── Этап 4: zapret (Flowseal) ──

export type GameFilter = "off" | "tcp" | "udp" | "all";

/** Режим YouTube WS (профиль Flowseal для загрузки видео): выключен или один из трёх. */
export type YoutubeWs = "off" | "fake" | "disorder" | "disorder2";

/** Что проверяет проверка zapret: Discord и YouTube или игровые платформы и хостинги. */
export type CheckKind = "services" | "games";

/** Сколько своих адресов игр можно добавить (`MAX_GAME_HOSTS` в kvt-core). */
export const MAX_GAME_HOSTS = 256;

/** IPv6 проверяет разбор URL — тот же строгий, что у браузера. */
function isIpv6(s: string): boolean {
  if (!s.includes(":")) return false;
  try {
    return new URL(`http://[${s}]/`).hostname.length > 2;
  } catch {
    return false;
  }
}

/** Адрес сервера игры: IP или подсеть (не /0) или домен с точкой. Как `valid_game_host`. */
export function validGameHost(s: string): boolean {
  const cidr = /^([0-9a-fA-F:.]+)(?:\/(\d{1,3}))?$/.exec(s);
  if (cidr) {
    const ip = cidr[1]!;
    const v4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(ip);
    const max = v4 ? 32 : 128;
    const okIp = v4 ? v4.slice(1).every((o) => Number(o) <= 255) : isIpv6(ip);
    const prefix = cidr[2] === undefined ? max : Number(cidr[2]);
    if (okIp && prefix >= 1 && prefix <= max) return true;
    if (v4 || ip.includes(":")) return false;
  }
  return (
    s.length <= 253 &&
    s.includes(".") &&
    s.split(".").every((l) => /^[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?$/.test(l))
  );
}

/** «1.2.3.4:27015» и «[2001:db8::1]:27015» — порт не нужен: zapret для игр берёт все
 *  порты выше 1024, поэтому адрес сохраняется без него. Скобки IPv6 снимаются. */
export function stripGamePort(s: string): string {
  const m = /^(\[[^\]]+\]|[^:]+):\d{1,5}$/.exec(s);
  return (m ? m[1]! : s).replace(/^\[(.+)\]$/, "$1");
}

export interface ZapretStrategy {
  /** Имя файла стратегии Flowseal без .bat: «general (ALT4)». */
  id: string;
  /** «ALT4», «Основная». */
  title: string;
  recommended: boolean;
  /** Нужны TCP timestamps (стратегия подделывает tcp_ts). */
  needsTimestamps: boolean;
}

export interface ZapretChoice {
  /** Выбранная вручную стратегия; null — основная. */
  strategy: string | null;
  gameFilter: GameFilter;
  /** Разрешить включать TCP timestamps для стратегий, которым они нужны. */
  tcpTimestamps: boolean;
  /** Режим YouTube WS; по умолчанию — «disorder», как у Flowseal. */
  youtubeWs: YoutubeWs;
  /** Итог автоподбора для каждой сети. */
  byNetwork: Record<string, string>;
  /** Обход по IP-списку Flowseal, а не только по доменам. */
  ipset: boolean;
  /** Проверять работу раз в полчаса и после смены сети. */
  autoCheck: boolean;
  /** Если стратегия перестала работать — подобрать новую (режим «Zapret»). */
  autoPick: boolean;
  /** Прокси для Telegram Desktop: работает, пока KVT подключён, в любом режиме. */
  telegram: boolean;
  /** Путь прокси в «Гибриде»: сначала через VPN или всегда мимо него. */
  telegramRoute: TelegramRoute;
  /** Линия Flowseal, под которую подобран `byNetwork` (окно его не меняет). */
  engine?: number;
  /** «Только для игр»: zapret трогает лишь игровой трафик (IP-список), YouTube и Discord — нет. */
  gamesOnly: boolean;
  /** Свои адреса серверов игр: домены или IP/подсети. */
  gameHosts: string[];
  /** Итог автоподбора для игр — для каждой сети отдельно от `byNetwork`. */
  gamesByNetwork: Record<string, string>;
}

export type TelegramRoute = "vpn_first" | "direct";

export const defaultZapret = (): ZapretChoice => ({
  strategy: null,
  gameFilter: "off",
  tcpTimestamps: true,
  youtubeWs: "disorder",
  byNetwork: {},
  ipset: false,
  autoCheck: true,
  autoPick: true,
  telegram: true,
  telegramRoute: "direct",
  gamesOnly: false,
  gameHosts: [],
  gamesByNetwork: {},
});

/** Итоги автоподбора для текущего режима: для игр — свои. */
export function picksOf(z: ZapretChoice): Record<string, string> {
  return (z.gamesOnly ? z.gamesByNetwork : z.byNetwork) ?? {};
}

/** Выбор стратегии вручную: подбор для этой сети (в текущем режиме) забывается. */
export function withStrategy(z: ZapretChoice, id: string, networkKey: string | null): ZapretChoice {
  const picks = { ...picksOf(z) };
  if (networkKey) delete picks[networkKey];
  return z.gamesOnly
    ? { ...z, strategy: id, gamesByNetwork: picks }
    : { ...z, strategy: id, byNetwork: picks };
}

/** Стратегия для сети: подобранная для неё, иначе выбранная, иначе основная. */
export function strategyFor(
  z: ZapretChoice,
  networkKey: string | null,
): string {
  return (
    (networkKey ? picksOf(z)[networkKey] : undefined) ??
    z.strategy ??
    "general"
  );
}

/** «general (ALT4)» → «ALT4», «general» → «Основная». */
export function strategyTitle(id: string): string {
  const m = /^general \((.+)\)$/.exec(id);
  return m ? m[1]! : id === "general" ? t("Основная", "Main") : id;
}

export interface ZapretConflict {
  /** Служба Windows (иначе процесс). */
  service: boolean;
  name: string;
}

export interface ZapretPick {
  /** Что проверялось: сервисы или игры. */
  kind: CheckKind;
  best: string | null;
  bestTitle: string | null;
  score: number;
  max: number;
  /** Сколько проверок проходит без zapret. */
  baseline: number;
  tested: number;
  cancelled: boolean;
  /** Все проверенные стратегии с результатом. */
  tried: { id: string; title: string; passed: number }[];
}

export interface ZapretProgress {
  /** 0 — проверка без zapret, дальше — номер стратегии. */
  index: number;
  total: number;
  title: string;
  score: number | null;
  max: number;
}

// Функция, а не константа: strategyTitle() зовёт t(), который читает язык при вызове
// (на уровне модуля он ещё не выбран).
const previewStrategies = (): ZapretStrategy[] => [
  "general",
  "general (ALT)",
  "general (ALT2)",
  "general (ALT4)",
  "general (FAKE TLS AUTO)",
  "general (SIMPLE FAKE)",
  "general (ALT5)",
].map((id, i) => ({
  id,
  title: strategyTitle(id),
  recommended: i !== 6,
  needsTimestamps: i === 2,
}));

export async function zapretStrategies(): Promise<ZapretStrategy[]> {
  if (!inTauri) return previewStrategies();
  return invoke<ZapretStrategy[]>("zapret_strategies");
}

export async function zapretConflicts(): Promise<ZapretConflict[]> {
  if (!inTauri) return demo ? [] : [{ service: true, name: "GoodbyeDPI" }];
  return invoke<ZapretConflict[]>("zapret_conflicts");
}

export async function zapretStopConflicts(): Promise<ZapretConflict[]> {
  if (!inTauri) return [];
  return invoke<ZapretConflict[]>("zapret_stop_conflicts");
}

let previewCancel = false;

/** `kind` нужен только превью: в приложении цели выбирает Rust по настройкам. */
export async function zapretAutoselect(
  onProgress: (p: ZapretProgress) => void,
  kind: CheckKind = "services",
): Promise<ZapretPick> {
  if (!inTauri) {
    const max = kind === "games" ? 16 : 13;
    previewCancel = false;
    const strategies = previewStrategies();
    const total = strategies.length;
    onProgress({ index: 0, total, title: t("Без zapret", "Without zapret"), score: null, max });
    await new Promise((r) => setTimeout(r, 500));
    onProgress({ index: 0, total, title: t("Без zapret", "Without zapret"), score: 4, max });
    const tried: ZapretPick["tried"] = [];
    for (const [i, s] of strategies.slice(0, 4).entries()) {
      if (previewCancel) {
        return {
          kind,
          best: null,
          bestTitle: null,
          score: 4,
          max,
          baseline: 4,
          tested: i,
          cancelled: true,
          tried,
        };
      }
      onProgress({ index: i + 1, total, title: s.title, score: null, max });
      await new Promise((r) => setTimeout(r, 700));
      const passed = i === 3 ? max : 6 + i;
      tried.push({ id: s.id, title: s.title, passed });
      onProgress({
        index: i + 1,
        total,
        title: s.title,
        score: passed,
        max,
      });
    }
    return {
      kind,
      best: "general (ALT4)",
      bestTitle: "ALT4",
      score: max,
      max,
      baseline: 4,
      tested: 4,
      cancelled: false,
      tried,
    };
  }
  const off = await listen<ZapretProgress>("zapret-progress", (e) =>
    onProgress(e.payload),
  );
  try {
    return await invoke<ZapretPick>("zapret_autoselect");
  } finally {
    off();
  }
}

export async function zapretAutoselectCancel(): Promise<void> {
  if (!inTauri) {
    previewCancel = true;
    return;
  }
  await invoke("zapret_autoselect_cancel");
}

export interface ZapretInfo {
  /** Версия комплекта, который сейчас используется. */
  version: string;
  /** Версия, с которой поставляется KVT. */
  bundledVersion: string;
  /** Комплект обновлён кнопкой «Обновить». */
  updated: boolean;
  /** Файлы целы, хэши программ сходятся. */
  ok: boolean;
  problem: string | null;
  strategies: number;
  /** Стратегии, не прошедшие белый список флагов. */
  rejected: string[];
  driver: "missing" | "stopped" | "running";
}

export interface FlowsealRelease {
  /** Последний стабильный релиз линии 2.x — её KVT умеет ставить. */
  version: string;
  zipUrl: string;
  sha256: string;
  /** Следующая линия Flowseal (3.x), если вышла, — в том числе предварительная
   *  (`3.0.0-rc`). KVT её не ставит: перейдёт вместе с обновлением KVT. */
  newerLine: string | null;
}

export interface MaintenanceReport {
  version: string;
  changed: boolean;
  binariesUpdated: boolean;
  steps: string[];
}

export interface TargetCheck {
  name: string;
  /** Задержка по TLS 1.3 и TLS 1.2; null — не открылось. */
  tls13: number | null;
  tls12: number | null;
}

export interface DownloadCheck {
  name: string;
  /** Загрузка больше 32 КБ прошла без обрыва. */
  ok: boolean;
}

export interface ZapretCheck {
  kind: CheckKind;
  targets: TargetCheck[];
  downloads: DownloadCheck[];
  passed: number;
  max: number;
  latencyMs: number;
}

export interface CheckRecord {
  /** Unix-время. */
  at: number;
  /** Стратегия во время проверки; null — zapret не работал. */
  strategy: string | null;
  check: ZapretCheck;
}

export type ZapretFix =
  "repair" | "stop_conflicts" | "autoselect" | "allow_timestamps" | "enable";

export interface ZapretDiagnosis {
  tone: "ok" | "warning" | "error";
  title: string;
  detail: string;
  steps: DiagnosisStep[];
  fix: ZapretFix | null;
  check: ZapretCheck | null;
}

export type ZapretAutoEvent =
  | { kind: "picked"; title: string; passed: number; max: number }
  | { kind: "unhealthy"; passed: number; max: number };

const previewCheck = (passed: number, kind: CheckKind = "services"): ZapretCheck => {
  const games = kind === "games";
  const rows: [string, number | null, number | null][] = games
    ? [
        ["Steam", 520, 560],
        ["Epic Games", 410, 430],
        ["Riot Games (Valorant, LoL)", 620, 650],
        ["Battle.net", 380, 400],
        ["EA", 450, 470],
        [t("Minecraft: вход", "Minecraft: sign-in"), 300, 330],
      ]
    : [
        ["Discord", 480, 530],
        [t("Discord: подключение", "Discord: gateway"), 570, null],
        [t("Discord: файлы", "Discord: files"), 470, 520],
        ["YouTube", 390, 410],
        [t("YouTube: картинки", "YouTube: images"), 320, 370],
        [t("YouTube: видео", "YouTube: video"), 300, 360],
      ];
  const downloads: DownloadCheck[] = games
    ? [
        { name: t("Хостинг Hetzner", "Hetzner hosting"), ok: true },
        { name: t("Хостинг OVH", "OVH hosting"), ok: false },
        { name: t("Хостинг Vultr", "Vultr hosting"), ok: true },
        { name: "Cloudflare", ok: true },
      ]
    : [{ name: t("YouTube: загрузка", "YouTube: download"), ok: true }];
  return {
    kind,
    targets: rows.map(([name, tls13, tls12]) => ({ name, tls13, tls12 })),
    downloads,
    passed,
    max: games ? 16 : 13,
    latencyMs: 4700,
  };
};

export async function zapretInfo(): Promise<ZapretInfo> {
  if (!inTauri) {
    return {
      version: "2.0.0",
      bundledVersion: "2.0.0",
      updated: false,
      ok: true,
      problem: null,
      strategies: 24,
      rejected: [],
      driver: "stopped",
    };
  }
  return invoke<ZapretInfo>("zapret_info");
}

export async function zapretLatest(force = false): Promise<FlowsealRelease> {
  if (!inTauri) {
    await new Promise((r) => setTimeout(r, 400));
    return { version: "2.0.1", zipUrl: "", sha256: "", newerLine: null };
  }
  return invoke<FlowsealRelease>("zapret_latest", { force });
}

export async function zapretUpdate(): Promise<MaintenanceReport> {
  if (!inTauri) {
    await new Promise((r) => setTimeout(r, 1200));
    return {
      version: "2.0.1",
      changed: true,
      binariesUpdated: true,
      steps: [
        t("Скачан релиз 2.0.1 (SHA-256 сверен с GitHub)", "Downloaded release 2.0.1 (SHA-256 checked against GitHub)"),
        t("Стратегий: 24", "Strategies: 24"),
        t("winws2, WinDivert и скрипты Lua — проверенные версии", "winws2, WinDivert and Lua scripts are verified versions"),
      ],
    };
  }
  return invoke<MaintenanceReport>("zapret_update");
}

export async function zapretRepair(): Promise<MaintenanceReport> {
  if (!inTauri) {
    await new Promise((r) => setTimeout(r, 1200));
    return {
      version: "2.0.0",
      changed: true,
      binariesUpdated: false,
      steps: [
        t("Рабочие списки сброшены — создадутся при запуске", "Working lists reset — they'll be recreated on start"),
        t("Файлы комплекта целы (Flowseal 2.0.0)", "Bundle files are intact (Flowseal 2.0.0)"),
        t("Драйвер WinDivert удалён — установится заново при запуске", "WinDivert driver removed — it'll be reinstalled on start"),
      ],
    };
  }
  return invoke<MaintenanceReport>("zapret_repair");
}

/** `kind` нужен только превью: в приложении цели выбирает Rust по настройкам. */
export async function zapretCheck(kind: CheckKind = "services"): Promise<CheckRecord> {
  if (!inTauri) {
    await new Promise((r) => setTimeout(r, 1200));
    return {
      at: Math.floor(Date.now() / 1000),
      strategy: "general (ALT4)",
      check: previewCheck(kind === "games" ? 15 : 12, kind),
    };
  }
  return invoke<CheckRecord>("zapret_check");
}

export async function zapretLast(): Promise<CheckRecord | null> {
  if (!inTauri) return null;
  return invoke<CheckRecord | null>("zapret_last");
}

export async function zapretDiagnose(): Promise<ZapretDiagnosis> {
  if (!inTauri) {
    await new Promise((r) => setTimeout(r, 1500));
    return {
      tone: "error",
      title: t("Стратегия не помогает в этой сети", "The strategy doesn't help on this network"),
      detail:
        t("С «ALT4» открывается 5 из 13 проверок. Провайдеры блокируют по-разному — подберите стратегию. Если не поможет ни одна, переустановите zapret.", "With “ALT4”, 5 of 13 checks open. ISPs block in different ways — pick a strategy. If none helps, reinstall zapret."),
      steps: [
        { title: t("Служба KVT", "KVT service"), state: "ok", detail: t("Работает", "Working") },
        {
          title: t("Файлы zapret", "zapret files"),
          state: "ok",
          detail: t("Flowseal 2.0.0, стратегий: 24", "Flowseal 2.0.0, strategies: 24"),
        },
        { title: t("Другие обходы", "Other bypasses"), state: "ok", detail: t("Не найдены", "None found") },
        { title: "zapret", state: "ok", detail: t("Работает, стратегия «ALT4»", "Working, strategy “ALT4”") },
        {
          title: t("Мешающая программа", "Interfering app"),
          state: "warning",
          detail:
            t("AdGuard — мешает Discord; добавьте Discord в исключения AdGuard", "AdGuard — interferes with Discord; add Discord to AdGuard's exclusions"),
        },
        {
          title: t("Discord и YouTube", "Discord and YouTube"),
          state: "fail",
          detail: t("Открывается 5 из 13 проверок", "5 of 13 checks open"),
        },
      ],
      fix: "autoselect",
      check: previewCheck(5),
    };
  }
  return invoke<ZapretDiagnosis>("zapret_diagnose");
}

export function onZapretCheck(
  handler: (record: CheckRecord) => void,
): () => void {
  if (!inTauri) return () => {};
  const off = listen<CheckRecord>("zapret-check", (e) => handler(e.payload));
  return () => void off.then((f) => f());
}

export function onZapretAuto(
  handler: (event: ZapretAutoEvent) => void,
): () => void {
  if (!inTauri) return () => {};
  const off = listen<ZapretAutoEvent>("zapret-auto", (e) => handler(e.payload));
  return () => void off.then((f) => f());
}
