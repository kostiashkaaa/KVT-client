<script lang="ts">
  import { t } from "./i18n";
  import { slide } from "svelte/transition";
  import Icon from "./Icon.svelte";
  import { country } from "./Flag.svelte";
  import { parts } from "./ServerName.svelte";
  import { type ServerSummary } from "./api";
  import { groupMetaParts, isExpired, isWorkingServer, latency, outcomeCell, sortServers, type Cell, type ServerSort } from "./serverCells";
  import { choice } from "./choiceStore.svelte";
  import { conn, connect, isActive } from "./connectionStore.svelte";
  import { checks, subs } from "./subscriptionsStore.svelte";
  import ServerRow from "./servers/ServerRow.svelte";
  import ServerToolbar from "./servers/ServerToolbar.svelte";

  // Список, выбор и проверки берутся из сторов окна; у списка один проп — «+»,
  // открывающий панель добавления (ею владеет окно).
  let { onadd }: { onadd: () => void } = $props();

  const groups = $derived(subs.groups);
  /** Ключ выбранного сервера. */
  const selected = $derived(choice.selected);
  const results = $derived(checks.results);
  /** Группа, которую сейчас пингуют. */
  const checking = $derived(checks.checking);
  /** Итоги полной проверки (приходят по одному). */
  const outcomes = $derived(checks.outcomes);
  /** Группа, которую сейчас проверяют полностью. */
  const fullChecking = $derived(checks.fullChecking);
  const refreshing = $derived(checks.refreshing);

  /** Ключ, удаление которого ждёт подтверждения. */
  let confirmKey = $state<string | null>(null);
  let removing = $state(false);

  async function remove(key: string) {
    removing = true;
    try {
      await checks.removeKey(key);
      confirmKey = null;
    } finally {
      removing = false;
    }
  }

  function activateServer(key: string) {
    choice.selected = key;
    if (choice.mode === "zapret") choice.mode = "vpn";
    if (!conn.busy && (!isActive(conn.status) || conn.connectedWith?.server === key)) {
      void connect();
    }
  }

  function cell(group: string, key: string): Cell {
    const o = outcomes[key];
    if (o) return outcomeCell(o);
    if (fullChecking === group || checking === group) return { text: "…", tone: "muted", hint: t("Проверяется", "Checking") };
    return latency(results[key]);
  }

  /** Названия серверов по ключу — для пометки «тот же сервер, что …». */
  const names = $derived(new Map(groups.flatMap((g) => g.servers.map((s) => [s.key, s.name] as const))));

  // Свёрнутые группы запоминаются на этом компьютере (только вид, не настройка).
  const COLLAPSED_KEY = "kvt.collapsed";
  function loadCollapsed(): string[] {
    try {
      const v: unknown = JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? "[]");
      return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];
    } catch {
      return [];
    }
  }
  let collapsed = $state<string[]>(loadCollapsed());
  function toggle(id: string) {
    collapsed = collapsed.includes(id) ? collapsed.filter((x) => x !== id) : [...collapsed, id];
    try {
      localStorage.setItem(COLLAPSED_KEY, JSON.stringify(collapsed));
    } catch {
      /* хранилище недоступно — просто не запомним */
    }
  }

  const total = $derived(groups.reduce((n, g) => n + g.servers.length, 0));

  /** Сортировка серверов внутри групп запоминается на этом компьютере. */
  const SORT_KEY = "kvt.sort";
  function loadSort(): ServerSort {
    try {
      const v = localStorage.getItem(SORT_KEY);
      if (v === "ping" || v === "result") return v;
    } catch {
      /* хранилище недоступно */
    }
    return "default";
  }
  let sort = $state<ServerSort>(loadSort());
  function setSort(next: ServerSort) {
    sort = next;
    try {
      localStorage.setItem(SORT_KEY, next);
    } catch {
      /* хранилище недоступно — просто не запомним */
    }
  }

  let query = $state("");
  let onlyWorking = $state(false);
  const hasChecks = $derived(Object.keys(results).length > 0 || Object.keys(outcomes).length > 0);
  const activeWorkingFilter = $derived(hasChecks && onlyWorking);
  const searching = $derived(query.trim().length > 0);
  const visible = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return groups
      .map((g) => {
        const filtered = g.servers.filter(
          (s) => (!q || matches(s, q)) && (!activeWorkingFilter || isWorkingServer(s.key, outcomes, results)),
        );
        return { g, servers: sortServers(filtered, sort, outcomes, results) };
      })
      .filter(({ servers }) => (!q && !activeWorkingFilter) || servers.length > 0);
  });
  /** Поиск по названию, а ещё по странам его флагов — коду («ee») или названию («эстония»). */
  function matches(s: ServerSummary, q: string): boolean {
    if (s.name.toLowerCase().includes(q)) return true;
    const codes = [s.flag, ...parts(s.name).flatMap((p) => ("code" in p ? [p.code] : []))];
    return codes.some((c) => c != null && (c === q || country(c).toLowerCase().startsWith(q)));
  }
  const found = $derived(visible.reduce((n, v) => n + v.servers.length, 0));

  function onListKey(e: KeyboardEvent) {
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) return;
    const list = e.currentTarget as HTMLElement | null;
    if (!list) return;
    const options = [...list.querySelectorAll<HTMLButtonElement>('[role="option"]')];
    if (options.length === 0) return;
    const idx = options.findIndex((o) => o === document.activeElement);
    if (idx < 0) return;
    e.preventDefault();
    const next =
      e.key === "Home"
        ? 0
        : e.key === "End"
          ? options.length - 1
          : e.key === "ArrowDown"
            ? Math.min(options.length - 1, idx + 1)
            : Math.max(0, idx - 1);
    options[next]?.focus();
  }

  // Длинные подписки (тысячи серверов) рисуются порциями: сначала PAGE строк,
  // следующая порция — когда прокрутка доходит до конца отрисованного. Иначе 10 000
  // строк — это 70 000 элементов, и окно замирает на секунды при каждом обновлении.
  const PAGE = 150;
  let limits = $state<Record<string, number>>({});
  $effect(() => {
    void query;
    void sort;
    void activeWorkingFilter;
    limits = {};
  });
  const limitOf = (id: string) => limits[id] ?? PAGE;
  function grow(id: string) {
    limits = { ...limits, [id]: limitOf(id) + PAGE };
  }

  /** Конец отрисованной части попал в область прокрутки (с запасом) — дорисовать.
   *  Корень — всегда окно: список прокручивается то внутри карточки (широкое окно),
   *  то вместе со страницей, и корень, выбранный при появлении абзаца, устаревал бы
   *  при смене режима — в одном из них авто-дорисовка ломалась, в другом росла без конца. */
  function more(node: HTMLElement, onvisible: () => void) {
    let callback = onvisible;
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting)) callback();
    }, { rootMargin: "600px 0px" });
    observer.observe(node);
    return {
      update(next: () => void) {
        callback = next;
      },
      destroy() {
        observer.disconnect();
      },
    };
  }
</script>

<section class="card list">
  <ServerToolbar
    {total}
    {found}
    {searching}
    {hasChecks}
    {sort}
    onsort={setSort}
    bind:query
    bind:onlyWorking
    {onadd}
  />

  <!-- В двух колонках список прокручивается здесь, под неподвижной шапкой; в одной —
       вместе со страницей (шапка прилипает к верху окна). -->
  <div class="body">
  {#if (searching || activeWorkingFilter) && visible.length === 0}
    <p class="empty caption">
      {activeWorkingFilter && !searching
        ? t("Рабочих серверов по итогам проверки нет.", "No working servers from the check results.")
        : t("Ничего не найдено", "Nothing found")}
      {#if activeWorkingFilter}
        <button class="btn ghost" onclick={() => (onlyWorking = false)}>{t("Показать все", "Show all")}</button>
      {/if}
    </p>
  {/if}

  {#each visible as { g, servers } (g.id)}
    {@const expired = isExpired(g.meta.expire)}
    {@const open = searching || activeWorkingFilter || !collapsed.includes(g.id)}
    <div class="group">
      <div class="group-head">
        <button class="toggle" aria-expanded={open} onclick={() => toggle(g.id)} disabled={searching || activeWorkingFilter}>
          <span class="chevron" class:closed={!open}><Icon name="chevron" size={16} /></span>
          <span class="group-title">{g.title}</span>
          <span class="caption">{g.servers.length}</span>
        </button>
        <span class="caption meta">
          {#each groupMetaParts(g.meta) as part, i (i)}{#if i > 0}{" · "}{/if}<span class:soon={part.soon}
              >{part.text}</span
            >{/each}
        </span>
        <div class="group-actions">
          {#if g.byUrl}
            <button
              class="btn ghost square"
              disabled={refreshing !== null}
              onclick={() => checks.refresh(g.id)}
              title={t("Обновить подписку", "Update subscription")}
              aria-label={t(`Обновить ${g.title}`, `Update ${g.title}`)}
            >
              <span class="glyph" class:spin={refreshing === g.id}><Icon name="refresh" size={16} /></span>
            </button>
          {/if}
          <!-- Подпись не меняется, поверх неё крутится кольцо — кнопки не прыгают. -->
          <button
            class="btn ghost"
            class:busy={checking === g.id}
            disabled={expired || checking !== null || fullChecking !== null}
            onclick={() => checks.check(g.id)}
            title={t("Пинг: только TCP-соединение, без TLS — не привлекает внимание DPI", "Ping: TCP connection only, no TLS — doesn't attract DPI attention")}
          >
            {t("Пинг", "Ping")}
          </button>
          <button
            class="btn ghost"
            class:busy={fullChecking === g.id}
            disabled={expired || checking !== null || fullChecking !== null}
            onclick={() => checks.runFullCheck(g.id)}
            title={t("Подключается к каждому серверу и скачивает 200 КБ. К одному серверу — не чаще двух раз в минуту; если провайдер заморозил соединения, серверы с тем же SNI несколько минут не проверяются", "Connects to each server and downloads 200 KB. At most twice a minute per server; if your ISP freezes connections, servers with the same SNI aren't checked for a few minutes")}
          >
            {t("Проверить", "Check")}
          </button>
        </div>
      </div>

      {#if open}
        <!-- Большие группы раскрываются сразу: анимация высоты длинного списка нагружала бы окно. -->
        <div class="group-body" transition:slide={{ duration: servers.length > 40 ? 0 : 180 }}>
        {#if g.meta.announce}
          <!-- Текст провайдера выводится только как текст, без разметки. -->
          <p class="announce">{g.meta.announce}</p>
        {/if}
        <ul role="listbox" aria-label={g.title} onkeydown={onListKey}>
          {#each servers.slice(0, limitOf(g.id)) as s (s.key)}
            <ServerRow
              server={s}
              cell={cell(g.id, s.key)}
              selected={selected === s.key}
              manual={!g.byUrl}
              sameAsName={s.sameAs ? names.get(s.sameAs) : undefined}
              confirming={confirmKey === s.key}
              {removing}
              onselect={() => (choice.selected = s.key)}
              onactivate={() => activateServer(s.key)}
              ontoggleconfirm={() => (confirmKey = confirmKey === s.key ? null : s.key)}
              onremove={() => void remove(s.key)}
              oncancelconfirm={() => (confirmKey = null)}
            />
          {/each}
        </ul>
        {#if servers.length > limitOf(g.id)}
          <p class="caption more" use:more={() => grow(g.id)}>
            {t(`Показано ${limitOf(g.id)} из ${servers.length}`, `Showing ${limitOf(g.id)} of ${servers.length}`)}
            <button class="btn ghost" onclick={() => grow(g.id)}>{t("Показать ещё", "Show more")}</button>
          </p>
        {/if}
        {#if g.errors > 0}
          <p class="caption skipped">{t(`Пропущено строк с ошибками: ${g.errors}`, `Lines skipped with errors: ${g.errors}`)}</p>
        {/if}
        </div>
      {/if}
    </div>
  {/each}
  </div>
</section>

<style>
  .list {
    container-type: inline-size;
    display: flex;
    flex-direction: column;
  }

  .body {
    flex: 1 1 auto;
    min-height: 0;
    padding-bottom: var(--space-1);
    overflow-y: auto;
    border-radius: 0 0 var(--radius-m) var(--radius-m);
    scrollbar-width: thin;
  }

  .more {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin: 0;
    padding: var(--space-3) var(--space-5);
  }

  .empty {
    margin: 0;
    padding: var(--space-4) var(--space-5);
  }

  .group + .group {
    border-top: 1px solid var(--stroke);
  }

  /* Края — по сетке карточки: стрелка над переключателями строк, кнопки — по правому
     краю «+» и колонки задержки (отступ кнопки-стрелки 8 + 12 = 20, как у карточки). */
  .group-head {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-5) var(--space-1) var(--space-3);
  }

  .toggle {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    height: 32px;
    padding: 0 var(--space-2);
    border: 0;
    border-radius: var(--radius-s);
    background: transparent;
    cursor: pointer;
  }

  .toggle:hover:not(:disabled) {
    background: var(--surface-hover);
  }

  .toggle {
    transition: background-color var(--dur-fast) var(--ease);
  }

  .toggle:disabled {
    cursor: default;
  }

  .chevron {
    display: inline-flex;
    color: var(--text-2);
    transition: transform var(--dur) var(--ease);
  }

  .chevron.closed {
    transform: rotate(-90deg);
  }

  .group-title {
    overflow: hidden;
    font-weight: 600;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .meta {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .soon {
    color: var(--warn);
  }

  .group-actions {
    display: flex;
    flex: none;
    gap: var(--space-1);
    margin-left: auto;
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

  /* Кнопка-иконка — квадрат высотой с соседние «Пинг» и «Проверить». */
  .btn.square {
    width: 28px;
    height: 28px;
    padding: 0;
  }

  .glyph {
    display: flex;
  }

  .spin {
    animation: spin 900ms linear infinite;
  }

  /* Индикатор обновления крутится и при выключенных эффектах анимации (см. app.css). */
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: spin 1.6s linear infinite !important;
    }
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .announce {
    margin: 0 var(--space-5) var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-s);
    background: var(--accent-subtle);
    white-space: pre-line;
  }

  .skipped {
    margin: 0;
    padding: 0 var(--space-5) var(--space-2);
  }

  /* Серверы — плитками: на широком окне в несколько столбцов, на узком — в один.
     Плитка не уже 220 px, чтобы название и протокол помещались. */
  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 220px), 1fr));
    gap: 6px;
    margin: 0;
    padding: 0 var(--space-3) var(--space-3);
    list-style: none;
  }

  /* Узкая колонка (узкое окно или список рядом с карточкой статуса): срок подписки
     переносится под название группы. */
  @container (max-width: 560px) {
    .group-head {
      flex-wrap: wrap;
    }

    .meta {
      order: 3;
      width: 100%;
      padding-left: var(--space-8);
    }
  }
</style>
