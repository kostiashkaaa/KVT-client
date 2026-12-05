// Состояние zapret, общее для главной и вкладки Zapret. Живёт дольше страниц:
// можно уйти на другую вкладку, а начатый подбор или проверка допишут итог сюда.

import { tick } from "svelte";
import {
  onZapretCheck,
  setChoice,
  zapretAutoselect,
  zapretCheck,
  zapretDiagnose,
  zapretLast,
  type CheckKind,
  type CheckRecord,
  type ZapretDiagnosis,
  type ZapretPick,
  type ZapretProgress,
} from "./api";
import { choice, currentChoice } from "./choiceStore.svelte";
import { conn } from "./connectionStore.svelte";

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

export const pick = $state({
  running: false,
  progress: null as ZapretProgress | null,
  result: null as ZapretPick | null,
  error: null as string | null,
});

export const check = $state({
  running: false,
  last: null as CheckRecord | null,
  error: null as string | null,
});

export const diagnosis = $state({
  running: false,
  result: null as ZapretDiagnosis | null,
  error: null as string | null,
});

/** Что проверяют проверка и подбор: Rust решает так же — по «Только для игр». */
const kindNow = (): CheckKind => (choice.zapret.gamesOnly ? "games" : "services");

/** Подбор стратегии: кнопка на главной, во вкладке или «Почему не работает?». */
export async function startAutoselect() {
  await autoselect(null);
}

/** «Подобрать для игр»: включает «Только для игр» и подбирает стратегию по играм. */
export async function startGamesPick() {
  await autoselect(true);
}

async function autoselect(gamesOnly: boolean | null) {
  if (pick.running) return;
  pick.running = true;
  pick.result = null;
  pick.error = null;
  pick.progress = null;
  try {
    if (gamesOnly !== null && choice.zapret.gamesOnly !== gamesOnly) {
      choice.zapret = { ...choice.zapret, gamesOnly };
      await settle();
    }
    pick.result = await zapretAutoselect((p) => (pick.progress = p), kindNow());
  } catch (e) {
    pick.error = message(e);
  } finally {
    pick.running = false;
  }
}

export async function runCheck() {
  if (check.running || pick.running) return;
  check.running = true;
  check.error = null;
  try {
    check.last = await zapretCheck(kindNow());
  } catch (e) {
    check.error = message(e);
  } finally {
    check.running = false;
  }
}

/** Rust подбирает по своему выбору: новый режим должен дойти до него. Запущенный zapret
 *  `watchReconnect` перезапустит с новым режимом — подбор ждёт, иначе прервался бы. */
async function settle() {
  await tick();
  for (let i = 0; conn.busy && i < 600; i++) await new Promise((r) => setTimeout(r, 100));
  if (choice.restored) await setChoice(currentChoice());
}

export async function runDiagnosis() {
  if (diagnosis.running || pick.running) return;
  diagnosis.running = true;
  diagnosis.error = null;
  try {
    diagnosis.result = await zapretDiagnose();
  } catch (e) {
    diagnosis.error = message(e);
  } finally {
    diagnosis.running = false;
  }
}

// Итоги автопроверки и подбора приходят событием; при запуске — последний из Rust.
let listening = false;
export function listenChecks() {
  if (listening) return;
  listening = true;
  void zapretLast().then((r) => {
    if (r && !check.last) check.last = r;
  });
  onZapretCheck((r) => (check.last = r));
}
