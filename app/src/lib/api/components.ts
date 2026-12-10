import { t } from "../i18n";
import { inTauri, invoke } from "./bridge";

// ── Компоненты: вкладка настроек ──

/** Что с одним файлом компонента (по SHA-256 против манифеста сборки). */
export type FileState = "ok" | "missing" | "altered";

export interface FileStatus {
  /** Куда файл должен лечиться (`licenses/…` для текстов лицензий).
   *  Показывается только имя файла без каталога. */
  name: string;
  state: FileState;
}

export interface ComponentStatus {
  /** Как в `cores\versions.json`: xray, sing-box, sing-box-awg, wintun. */
  id: string;
  /** Версия, закреплённая в этой сборке KVT. */
  version: string;
  /** Сам файл и его лицензия. */
  files: FileStatus[];
}

export interface ListsCheck {
  /** itdog или runetfreedom. */
  origin: string;
  /** Unix-время последней успешной проверки. */
  checked: number;
}

export interface ComponentsReport {
  /** По порядку манифеста: Xray, sing-box, sing-box (AmneziaWG), Wintun. */
  components: ComponentStatus[];
  lists: ListsCheck[];
  /** Уже идёт «Восстановить» — второй не начнётся. */
  repairing: boolean;
}

export interface TgProxyHealth {
  version: string;
  /** Скачан кнопкой «Обновить прокси», а не из поставки KVT. */
  updated: boolean;
  /** Файл цел: хэш сходится. */
  intact: boolean;
}

export interface ComponentsView {
  cores: ComponentsReport;
  tgproxy: TgProxyHealth;
}

export interface ComponentsRepairReport {
  /** Восстановлено полностью (id).
   *  Тексты шагов уже пришли от службы на языке окна. */
  repaired: string[];
  /** Файлы заняты работающим ядром — отключите VPN и повторите (id). */
  busy: string[];
  steps: string[];
}

/** Данные превью — функцией: `t()` читает язык при вызове. */
const previewStatus = (): ComponentsView => ({
  cores: {
    components: ["xray", "sing-box", "sing-box-awg", "wintun"].map((id) => ({
      id,
      version:
        id === "xray" ? "26.10.31" : id === "wintun" ? "0.14.1" : id === "sing-box" ? "1.14.4" : "1.14.4-lx.35",
      files: [
        { name: id === "wintun" ? "wintun.dll" : `${id}.exe`, state: "ok" },
        { name: "LICENSE.txt", state: "ok" },
      ],
    })),
    lists: [
      { origin: "itdog", checked: Math.floor(Date.now() / 1000) - 3 * 3600 },
      { origin: "runetfreedom", checked: Math.floor(Date.now() / 1000) - 2 * 24 * 3600 },
    ],
    repairing: false,
  },
  tgproxy: { version: "2.7.2", updated: false, intact: true },
});

export async function componentsStatus(): Promise<ComponentsView> {
  if (!inTauri) {
    await new Promise((r) => setTimeout(r, 300));
    return previewStatus();
  }
  return invoke<ComponentsView>("components_status");
}

export async function componentsRepair(): Promise<ComponentsRepairReport> {
  if (!inTauri) {
    await new Promise((r) => setTimeout(r, 1200));
    return {
      repaired: [],
      busy: [],
      steps: [t("Всё цело — восстанавливать нечего", "Everything is intact — nothing to restore")],
    };
  }
  return invoke<ComponentsRepairReport>("components_repair");
}
