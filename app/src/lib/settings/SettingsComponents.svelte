<script lang="ts">
  // Вкладка «Компоненты»: состояние всего, от чего зависит работа KVT, и
  // «Восстановить недостающее» — докачать битые и отсутствующие ядра и Wintun
  // до версий, закреплённых в этой сборке. Обновление zapret и прокси Telegram
  // остаются на своих страницах; новые версии ядер приходят с обновлением KVT.
  import { t } from "../i18n";
  import Icon from "../Icon.svelte";
  import {
    componentsRepair,
    componentsStatus,
    zapretInfo,
    type ComponentStatus,
    type ComponentsRepairReport,
    type ComponentsView,
    type FileState,
    type FileStatus,
    type ZapretInfo,
  } from "../api";

  const titles: Record<string, string> = {
    xray: "Xray",
    "sing-box": "sing-box",
    "sing-box-awg": "sing-box (AmneziaWG)",
    wintun: "Wintun",
  };

  const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

  let view = $state<ComponentsView | null>(null);
  let zapret = $state<ZapretInfo | null>(null);
  let error = $state<string | null>(null);
  let checking = $state(false);
  let restoring = $state(false);
  let report = $state<ComponentsRepairReport | null>(null);
  let repairError = $state<string | null>(null);

  async function load() {
    checking = true;
    error = null;
    try {
      // Оба вопроса идут параллельно: списки и ядра — у службы, комплект zapret —
      // он же, но своим отчётом.
      [view, zapret] = await Promise.all([
        componentsStatus(),
        zapretInfo().catch(() => null),
      ]);
    } catch (e) {
      error = message(e);
      view = null;
    } finally {
      checking = false;
    }
  }
  $effect(() => void load());

  function worst(files: FileStatus[]): FileState {
    if (files.some((f) => f.state === "missing")) return "missing";
    if (files.some((f) => f.state === "altered")) return "altered";
    return "ok";
  }

  /** Чинить есть что: ядра или Wintun не целы. */
  const broken = $derived(
    view ? view.cores.components.some((c) => worst(c.files) !== "ok") : false,
  );
  /** Служба уже восстанавливает (например, из другого окна). */
  const busyRepairing = $derived(Boolean(view?.cores.repairing) || restoring);

  function stateText(state: FileState): string {
    return state === "ok"
      ? t("цел", "intact")
      : state === "missing"
        ? t("отсутствует", "missing")
        : t("не совпадает с поставкой", "doesn't match the shipped copy");
  }

  /** Имя файла без каталога — путь вроде `licenses\Xray-LICENSE.txt` ни к чему. */
  function baseName(name: string): string {
    return name.split(/[\\/]/).pop() ?? name;
  }

  function problems(c: ComponentStatus): string {
    const bad = c.files.filter((f) => f.state !== "ok").map((f) => baseName(f.name));
    return bad.join(", ");
  }

  function agoText(checked: number): string {
    const hours = Math.max(0, Math.floor((Date.now() / 1000 - checked) / 3600));
    if (hours < 1) return t("меньше часа назад", "less than an hour ago");
    if (hours < 48) return t(`${hours} ч назад`, `${hours} h ago`);
    const days = Math.floor(hours / 24);
    return t(`${days} дн назад`, `${days} d ago`);
  }

  function listsText(): string {
    const lists = view?.cores.lists ?? [];
    if (lists.length === 0) return t("ещё не скачивались", "not downloaded yet");
    return lists.map((l) => `${l.origin} — ${agoText(l.checked)}`).join("; ");
  }

  async function repair() {
    restoring = true;
    repairError = null;
    report = null;
    try {
      report = await componentsRepair();
      await load();
    } catch (e) {
      repairError = message(e);
    } finally {
      restoring = false;
    }
  }
</script>

<section class="card block">
  <h2>{t("Компоненты", "Components")}</h2>
  {#if view}
    <dl class="facts">
      {#each view.cores.components as c (c.id)}
        {@const state = worst(c.files)}
        <dt>{titles[c.id] ?? c.id}</dt>
        <dd class:bad={state !== "ok"}>
          {c.version}
          <span class="caption">
            · {stateText(state)}
            {#if state !== "ok"}· {problems(c)}{/if}
          </span>
        </dd>
      {/each}
      {#if zapret}
        <dt>zapret (Flowseal)</dt>
        <dd class:bad={!zapret.ok}>
          {zapret.version}
          <span class="caption">
            · {zapret.ok ? t(`целы, стратегий: ${zapret.strategies}`, `intact, strategies: ${zapret.strategies}`) : t(`повреждены: ${zapret.problem}`, `damaged: ${zapret.problem}`)}
          </span>
        </dd>
      {/if}
      <dt>{t("Прокси Telegram", "Telegram proxy")}</dt>
      <dd class:bad={!view.tgproxy.intact}>
        {view.tgproxy.version}
        <span class="caption">
          · {view.tgproxy.intact ? t("цел", "intact") : t("файл повреждён", "the file is damaged")}
          {#if view.tgproxy.updated}· {t("скачан «Обновить прокси»", "downloaded via “Update proxy”")}{/if}
        </span>
      </dd>
      <dt>{t("Списки маршрутизации", "Routing lists")}</dt>
      <dd>{listsText()}</dd>
    </dl>
  {:else if checking}
    <p class="caption">{t("Проверяем…", "Checking…")}</p>
  {:else}
    <p class="caption">
      {t("Служба KVT не отвечает — сведения о компонентах недоступны.", "The KVT service doesn't respond — component information is unavailable.")}
    </p>
  {/if}
  {#if error}<p class="caption" title={error}>{t(`Ошибка: ${error}`, `Error: ${error}`)}</p>{/if}

  <div class="actions">
    <button class="btn ghost" class:busy={checking} disabled={checking || busyRepairing} onclick={() => void load()}>
      <Icon name="refresh" size={16} />{t("Проверить заново", "Check again")}
    </button>
    {#if broken || busyRepairing || report}
      <button
        class="btn btn-primary"
        class:busy={restoring}
        disabled={!broken || busyRepairing}
        onclick={() => void repair()}
      >
        <Icon name="download" size={16} />{t("Восстановить недостающее", "Restore missing")}
      </button>
    {/if}
  </div>
  {#if busyRepairing && !report}
    <p class="caption">{t("Идёт восстановление — это может занять несколько минут.", "A restore is running — it can take a few minutes.")}</p>
  {/if}

  <p class="caption">
    {t(
      "«Восстановить» докачивает отсутствующие или изменённые ядра и Wintun до версий, закреплённых в этой сборке KVT, со сверкой SHA-256 — те же файлы, что ставит установщик. Новые версии ядер приходят только с обновлением KVT. Скачивает и ставит служба: при работающем VPN — сначала напрямую, при неудаче через туннель; файлы работающего ядра не подменяются.",
      "“Restore” re-downloads missing or altered cores and Wintun to the versions pinned in this KVT build, with SHA-256 checks — the same files the installer puts down. New core versions only come with KVT updates. The service downloads and installs them: with the VPN on it tries directly first, then through the tunnel; the running core's files aren't replaced.",
    )}
  </p>
  <p class="caption">
    {t(
      "Обновление zapret и прокси Telegram — своими кнопками на их страницах; списки маршрутизации служба обновляет сама.",
      "zapret and the Telegram proxy update from their own buttons on their pages; the service updates routing lists on its own.",
    )}
  </p>

  {#if repairError}<p class="note">{repairError}</p>{/if}
  {#if report}
    <ul class="results">
      {#each report.steps as s, i (i)}
        <li><span>{s}</span></li>
      {/each}
    </ul>
    {#if report.busy.length > 0}
      <p class="note">
        {t(
          "Часть файлов занята работающим ядром. Отключите VPN и нажмите «Восстановить недостающее» ещё раз.",
          "Some files are in use by the running core. Disconnect the VPN and press “Restore missing” again.",
        )}
      </p>
    {/if}
  {/if}
</section>

<style>
  .block {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-5);
  }

  h2 {
    margin: 0;
  }

  .caption {
    margin: 0;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .note {
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-left: 3px solid var(--warn);
    border-radius: var(--radius-s);
    background: var(--warn-subtle);
  }

  .bad {
    color: var(--danger);
  }

  .facts {
    display: grid;
    grid-template-columns: 180px 1fr;
    gap: var(--space-2) var(--space-4);
    margin: 0;
  }

  .facts dt {
    color: var(--text-2);
  }

  .facts dd {
    margin: 0;
  }

  @container (max-width: 620px) {
    .facts {
      grid-template-columns: 1fr;
    }

    .facts dd {
      margin-bottom: var(--space-1);
    }
  }
</style>
