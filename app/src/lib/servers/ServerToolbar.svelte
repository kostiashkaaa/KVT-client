<script lang="ts">
  import { tick } from "svelte";
  import { t } from "../i18n";
  import Icon from "../Icon.svelte";
  import type { ServerSort } from "../serverCells";

  let {
    total,
    found,
    searching,
    hasChecks,
    sort,
    onsort,
    query = $bindable(""),
    onlyWorking = $bindable(false),
    onadd,
  }: {
    total: number;
    found: number;
    searching: boolean;
    hasChecks: boolean;
    sort: ServerSort;
    onsort: (next: ServerSort) => void;
    query: string;
    onlyWorking: boolean;
    onadd: () => void;
  } = $props();

  /** Поиск появляется, когда серверов много, или по Ctrl+F; ищет сразу во всех группах. */
  const SEARCH_FROM = 8;
  let forceSearch = $state(false);
  let searchEl = $state<HTMLInputElement | null>(null);
  const showSearch = $derived(total > SEARCH_FROM || forceSearch || searching);
  const activeWorkingFilter = $derived(hasChecks && onlyWorking);

  function onWindowKey(e: KeyboardEvent) {
    if (e.defaultPrevented || !(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
    if (e.key.toLowerCase() !== "f" || total === 0) return;
    if (document.querySelector('[aria-modal="true"]')) return;
    e.preventDefault();
    forceSearch = true;
    void tick().then(() => {
      searchEl?.focus();
      searchEl?.select();
    });
  }

  function onSearchKey(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    if (query) {
      query = "";
    } else {
      forceSearch = false;
      searchEl?.blur();
    }
  }
</script>

<svelte:window onkeydown={onWindowKey} />

<header class="toolbar">
  <h2>{t("Серверы", "Servers")}</h2>
  <span class="caption">{total}</span>
  {#if showSearch}
    <input
      bind:this={searchEl}
      class="search"
      type="search"
      placeholder={t("Поиск по всем подпискам", "Search all subscriptions")}
      title={t("Поиск (Ctrl+F)", "Search (Ctrl+F)")}
      aria-label={t("Поиск сервера", "Search servers")}
      autocomplete="off"
      spellcheck="false"
      bind:value={query}
      onkeydown={onSearchKey}
    />
    {#if searching}<span class="caption">{t(`${found} из ${total}`, `${found} of ${total}`)}</span>{/if}
  {/if}
  <div class="controls">
    {#if hasChecks}
      <button
        class="btn filter"
        class:active={activeWorkingFilter}
        aria-pressed={activeWorkingFilter}
        title={t("Показать только рабочие и доступные по пингу", "Show only working and ping-reachable servers")}
        onclick={() => (onlyWorking = !onlyWorking)}
      >
        {t("Рабочие", "Working")}
      </button>
    {/if}
    {#if total > 1}
      <select
        class="sort"
        aria-label={t("Сортировка серверов", "Sort servers")}
        title={t("Порядок серверов в группах", "Server order in groups")}
        value={sort}
        onchange={(e) => onsort(e.currentTarget.value as ServerSort)}
      >
        <option value="default">{t("По порядку", "Default")}</option>
        <option value="ping">{t("По пингу", "By ping")}</option>
        <option value="result">{t("По результату", "By result")}</option>
      </select>
    {/if}
    <button
      class="btn add"
      onclick={onadd}
      title={t("Добавить подписку или ключ", "Add a subscription or key")}
      aria-label={t("Добавить подписку или ключ", "Add a subscription or key")}
    >
      <Icon name="plus" size={16} />
    </button>
  </div>
</header>

<style>
  /* Панель с поиском, сортировкой и «+» остаётся на месте, пока прокручивается длинный список. */
  .toolbar {
    position: sticky;
    /* Прилипает к краю окна, а не к отступу страницы: сверху ничего не просвечивает. */
    top: calc(-1 * var(--page-pad-top, 0px));
    z-index: 1;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-4) var(--space-5) var(--space-3);
    border-bottom: 1px solid var(--stroke);
    border-radius: var(--radius-m) var(--radius-m) 0 0;
    background: var(--surface);
  }

  .search {
    flex: 1 1 160px;
    min-width: 140px;
    max-width: 320px;
    height: 30px;
    margin-left: var(--space-2);
    padding: 0 var(--space-3);
    border: 1px solid var(--stroke);
    border-bottom-color: var(--text-3);
    border-radius: var(--radius-s);
    background: var(--surface);
    user-select: text;
    transition: border-color var(--dur-fast) var(--ease);
  }

  /* Акцентная линия снизу без изменения высоты поля. */
  .search:focus {
    outline: none;
    border-bottom-color: var(--accent);
    box-shadow: inset 0 -1px 0 var(--accent);
  }

  .controls {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    flex: none;
    margin-left: auto;
  }

  .sort {
    height: 32px;
    max-width: 150px;
    font-size: 13px;
  }

  .filter {
    min-height: 32px;
    padding: 0 var(--space-2);
    font-size: 13px;
  }

  .filter.active {
    border-color: var(--accent);
    background: var(--accent-subtle);
    color: var(--accent);
  }

  /* Акцентом, как выбранный режим на главной: на тёмном фоне серая кнопка терялась. */
  .add {
    width: 32px;
    padding: 0;
    border-color: var(--accent);
    background: var(--accent-subtle);
    color: var(--accent);
  }

  .add:hover:not(:disabled) {
    background: color-mix(in srgb, var(--accent-subtle), var(--accent) 18%);
  }

  .add:active:not(:disabled) {
    background: color-mix(in srgb, var(--accent-subtle), var(--accent) 8%);
    color: var(--accent);
  }
</style>
