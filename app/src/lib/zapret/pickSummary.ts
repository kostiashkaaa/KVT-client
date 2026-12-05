// Итог подбора одной фразой — общий для карточки на главной и вкладки Zapret.

import { t } from "../i18n";
import type { ZapretPick } from "../api";

/** `failed` — что советовать, если ни одна стратегия не помогла: у карточки и вкладки свой. */
export function pickSummary(r: ZapretPick, failed: string): string {
  const games = r.kind === "games";
  if (r.cancelled && !r.best) return t("Подбор остановлен.", "Picking stopped.");
  if (r.best) {
    return games
      ? t(
          `Для игр лучше всего работает ${r.bestTitle}: ${r.score} из ${r.max} (без zapret — ${r.baseline}). Выбрана для этой сети.`,
          `${r.bestTitle} works best for games: ${r.score} of ${r.max} (without zapret — ${r.baseline}). Chosen for this network.`,
        )
      : t(
          `Лучше всего работает ${r.bestTitle}: ${r.score} из ${r.max} (без zapret — ${r.baseline}). Выбрана для этой сети.`,
          `${r.bestTitle} works best: ${r.score} of ${r.max} (without zapret — ${r.baseline}). Chosen for this network.`,
        );
  }
  if (r.baseline === r.max) {
    return games
      ? t(
          "Игровые платформы и хостинги открываются и без zapret. Если игра всё равно не подключается к серверам — добавьте их адреса в «Только для игр» и включите zapret.",
          "Game platforms and hosting open even without zapret. If a game still can't reach its servers, add their addresses under “Games only” and turn zapret on.",
        )
      : t(
          "Discord и YouTube открываются и без zapret — для них он в этой сети не нужен. Игры проверяются отдельно.",
          "Discord and YouTube open even without zapret — they don't need it on this network. Games are checked separately.",
        );
  }
  return failed;
}

/** Предложить подбор для игр: сервисам zapret не нужен, а про игры ещё ничего не известно. */
export const offerGames = (r: ZapretPick): boolean =>
  r.kind === "services" && !r.best && !r.cancelled && r.baseline === r.max;
