<script lang="ts">
  // Серверы подписки по ссылке — тем же списком, что и на главной, но только для чтения:
  // флаг, название, протокол и задержка. Адресов и ключей в окне нет, так и здесь.
  // Выбрать сервер и подключиться можно на главной.
  import { slide } from "svelte/transition";
  import { t } from "../i18n";
  import Flag from "../Flag.svelte";
  import Icon from "../Icon.svelte";
  import ServerName from "../ServerName.svelte";
  import { latency, outcomeCell, serverLabel, type Cell } from "../serverCells";
  import { checks, subs } from "../subscriptionsStore.svelte";
  import type { ListUi } from "./ui.svelte";

  let { id, ui }: { id: string; ui: ListUi } = $props();

  /** Сначала рисуется столько строк; остальное — по кнопке (в подписке бывают тысячи). */
  const PAGE = 50;
  /** Столько серверов раскрыто сразу; больше — свёрнуто, пока не откроют. */
  const OPEN_UP_TO = 12;

  const group = $derived(subs.groups.find((g) => g.id === id));
  const servers = $derived(group?.servers ?? []);
  const open = $derived(ui.serversOpen(id, servers.length <= OPEN_UP_TO));
  let shown = $state(PAGE);

  function cell(key: string): Cell {
    const o = checks.outcomes[key];
    if (o) return outcomeCell(o);
    if (checks.fullChecking === id || checks.checking === id) return { text: "…", tone: "muted", hint: t("Проверяется", "Checking") };
    return latency(checks.results[key]);
  }
</script>

{#if group && servers.length > 0}
  <div class="servers">
    <div class="bar">
      <button class="toggle" aria-expanded={open} onclick={() => ui.toggleServers(id, servers.length <= OPEN_UP_TO)}>
        <span class="chevron" class:closed={!open}><Icon name="chevron" size={16} /></span>
        <span>{t("Серверы", "Servers")}</span>
        <span class="caption">{servers.length}</span>
      </button>
    </div>

    {#if open}
      <div transition:slide={{ duration: servers.length > 40 ? 0 : 160 }}>
        <ul aria-label={t(`Серверы подписки ${group.title}`, `Servers of ${group.title}`)}>
          {#each servers.slice(0, shown) as s (s.key)}
            {@const l = cell(s.key)}
            <li>
              <Flag code={s.flag} width={24} />
              <span class="info">
                <span class="name"><ServerName name={s.name} /></span>
                <span class="sub">{serverLabel(s)}</span>
              </span>
              <span class="latency {l.tone}" title={l.hint}>{l.text}</span>
            </li>
          {/each}
        </ul>
        {#if servers.length > shown}
          <button class="btn ghost more" onclick={() => (shown += PAGE)}>
            {t(
              `Показать ещё ${Math.min(PAGE, servers.length - shown)} (осталось ${servers.length - shown})`,
              `Show ${Math.min(PAGE, servers.length - shown)} more (${servers.length - shown} left)`,
            )}
          </button>
        {/if}
      </div>
    {/if}
  </div>
{/if}

<style>
  /* Плитки — по краям карточки, как статистика выше и кнопка «Обновить» в шапке. */
  .servers {
    margin: 0;
  }

  .bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
  }

  .toggle {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 32px;
    padding: 0 var(--space-2);
    border: 0;
    border-radius: var(--radius-s);
    background: transparent;
    font-weight: 600;
    cursor: pointer;
    transition: background-color var(--dur-fast) var(--ease);
  }

  .toggle:hover {
    background: var(--surface-hover);
  }

  .chevron {
    display: inline-flex;
    color: var(--text-2);
    transition: transform var(--dur) var(--ease);
  }

  .chevron.closed {
    transform: rotate(-90deg);
  }

  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 260px), 1fr));
    gap: 6px;
    margin: var(--space-1) 0 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--space-3);
    min-height: 48px;
    padding: 4px var(--space-3);
    border-radius: 6px;
    background: color-mix(in srgb, var(--surface), var(--text) 4%);
  }

  .info {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  /* Эмодзи в названиях (⚡, 🚀) — цветным шрифтом Windows. */
  .name,
  .sub {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .name {
    font-family: var(--font), "Segoe UI Emoji";
    line-height: 20px;
  }

  .sub {
    font-size: 12px;
    line-height: 16px;
    color: var(--text-3);
  }

  .latency {
    min-width: 44px;
    font-size: 12px;
    text-align: right;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
    color: var(--text-2);
  }

  .latency.good {
    color: var(--ok);
  }

  .latency.bad {
    color: var(--danger);
  }

  .latency.warn {
    color: var(--warn);
  }

  .latency.muted {
    color: var(--text-3);
  }

  .caption {
    margin: 0;
  }

  .btn.ghost {
    min-height: 28px;
    border-color: transparent;
    background: transparent;
    color: var(--text-2);
  }

  .btn.ghost:hover:not(:disabled) {
    background: var(--surface-hover);
    color: var(--text);
  }

  .more {
    margin: var(--space-2) 0 0;
  }
</style>
