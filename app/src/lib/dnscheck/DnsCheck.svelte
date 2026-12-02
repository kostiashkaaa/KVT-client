<script lang="ts" module>
  import type { DnsReport } from "../api";

  // Итог проверки DNS живёт дольше вкладки.
  const st = $state({
    report: null as DnsReport | null,
    running: false,
    error: null as string | null,
    applied: false,
  });
</script>

<script lang="ts">
  import { t } from "../i18n";
  import Icon from "../Icon.svelte";
  import { dnsCatalog, dnsCheck, type PathStatus, type Resolver } from "../api";
  import { choice } from "../choiceStore.svelte";

  let {
    connected,
    autorun = false,
    onautorun,
  }: {
    connected: boolean;
    autorun?: boolean;
    onautorun?: () => void;
  } = $props();

  const dns = $derived(choice.dns);

  let resolvers = $state<Resolver[]>([]);
  $effect(() => {
    void dnsCatalog().then((r) => (resolvers = r));
  });

  async function run() {
    if (st.running || connected) return;
    st.running = true;
    st.error = null;
    st.applied = false;
    try {
      st.report = await dnsCheck();
    } catch (e) {
      st.error = e instanceof Error ? e.message : String(e);
    } finally {
      st.running = false;
    }
  }

  $effect(() => {
    if (!autorun) return;
    onautorun?.();
    if (!connected) void run();
  });

  function cell(p: PathStatus): { text: string; tone: string; hint?: string } {
    switch (p.state) {
      case "works":
        return { text: t(`${p.ms} мс`, `${p.ms} ms`), tone: "ok" };
      case "intercepted":
        return { text: t("перехват", "intercepted"), tone: "warning", hint: t(`Отвечает ${p.by}, а не этот резолвер`, `${p.by} answers, not this resolver`) };
      case "blocked":
        return { text: t("нет ответа", "no response"), tone: "fail", hint: t("Скорее всего, заблокирован провайдером", "Most likely blocked by your ISP") };
      case "failed":
        return { text: t("ошибка", "error"), tone: "fail", hint: p.reason };
      case "not_checked":
        return { text: "—", tone: "none", hint: t("Резолвер не поддерживает этот способ", "The resolver doesn't support this method") };
    }
  }

  const recommended = $derived(
    st.report ? (resolvers.find((r) => r.id === st.report?.recommendedLocal) ?? null) : null,
  );
</script>

<section class="card block" id="dns-check">
  <div class="row">
    <div>
      <h2>{t("Проверка DNS", "DNS check")}</h2>
      <p class="muted">
        {t("Какие DNS-серверы доступны из этой сети, не перехватывает ли провайдер запросы и не подменяет ли адреса заблокированных сайтов. Около 30 коротких запросов.", "Which DNS servers are reachable from this network, whether your ISP intercepts queries and spoofs addresses of blocked sites. About 30 short queries.")}
      </p>
    </div>
    <button
      class="btn"
      class:busy={st.running}
      disabled={st.running || connected}
      title={connected ? t("Отключите VPN: проверка смотрит на сеть провайдера напрямую", "Disconnect the VPN: the check looks at your ISP's network directly") : undefined}
      onclick={run}
    >
      <Icon name="globe" size={16} />{st.report ? t("Проверить снова", "Check again") : t("Проверить DNS", "Check DNS")}
    </button>
  </div>
  {#if connected}
    <p class="caption">{t("Работает при отключённом VPN: смотрит на сеть провайдера напрямую.", "Works with the VPN off: looks at your ISP's network directly.")}</p>
  {/if}
  {#if st.error}
    <p class="error-text appear">{st.error}</p>
  {/if}

  {#if st.report}
    <div class="verdict appear {st.report.tone}" role="status">
      <div>
        <strong>{st.report.title}</strong>
        <p>{st.report.detail}</p>
      </div>
    </div>

    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th scope="col">{t("Резолвер", "Resolver")}</th>
            <th scope="col">UDP</th>
            <th scope="col">DoT</th>
            <th scope="col">DoH</th>
          </tr>
        </thead>
        <tbody>
          {#each st.report.resolvers as r (r.id)}
            <tr>
              <th scope="row">{r.title}</th>
              {#each [r.udp, r.dot, r.doh] as p, i (i)}
                {@const c = cell(p)}
                <td class={c.tone} title={c.hint}>{c.text}</td>
              {/each}
            </tr>
          {/each}
        </tbody>
      </table>
    </div>

    {#if st.report.spoofing.length > 0}
      <ul class="results">
        {#each st.report.spoofing as f (f.source + f.domain)}
          <li class="warning">
            <strong>{f.domain}: {f.source}</strong>
            <span>
              {#if f.kind === "denied"}
                {t("отвечает «такого сайта нет», хотя он существует", "answers “no such site”, although it exists")}
              {:else}
                {t(`возвращает ${f.got.join(", ")} — адрес заглушки`, `returns ${f.got.join(", ")} — a block-page address`)}
              {/if}
            </span>
          </li>
        {/each}
      </ul>
    {/if}

    <p class="caption">
      {t(`DNS этой сети: ${st.report.systemServer ?? "не определён"}`, `This network's DNS: ${st.report.systemServer ?? "unknown"}`)}{#if st.report.systemEgress}{t(`, на самом деле отвечает ${st.report.systemEgress}`, `, actually answered by ${st.report.systemEgress}`)}{/if}.
    </p>

    {#if recommended && dns.local !== recommended.id}
      <div class="suggest appear">
        <span>{t(`Для сайтов, которые открываются напрямую, лучше подойдёт ${recommended.title}.`, `For sites that open directly, ${recommended.title} is a better fit.`)}</span>
        <button
          class="btn"
          onclick={() => {
            choice.dns = { ...choice.dns, local: recommended.id };
            st.applied = true;
          }}>{t("Использовать", "Use")}</button
        >
      </div>
    {:else if st.applied && recommended}
      <p class="caption appear">{t(`${recommended.title} выбран — заработает при следующем подключении.`, `${recommended.title} selected — it takes effect on the next connection.`)}</p>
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

  #dns-check {
    scroll-margin-top: var(--space-5);
  }

  .row {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--space-6);
  }

  .row p {
    margin: var(--space-1) 0 0;
    max-width: var(--measure);
  }

  .row .btn {
    flex: none;
  }

  .caption {
    margin: 0;
  }

  .error-text {
    margin: 0;
    color: var(--danger);
  }

  .verdict {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    padding: var(--space-3) var(--space-4);
    border-left: 3px solid var(--ok);
    border-radius: var(--radius-s);
    background: var(--ok-subtle);
  }

  .verdict.warning {
    border-left-color: var(--warn);
    background: var(--warn-subtle);
  }

  .verdict.error {
    border-left-color: var(--danger);
    background: var(--danger-subtle);
  }

  .verdict p {
    margin: var(--space-1) 0 0;
  }

  .table-wrap {
    overflow-x: auto;
  }

  table {
    width: 100%;
    border-collapse: collapse;
    font-variant-numeric: tabular-nums;
  }

  th,
  td {
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--stroke);
    text-align: left;
    white-space: nowrap;
  }

  thead th {
    font-weight: 400;
    color: var(--text-3);
    font-size: 12px;
  }

  tbody th {
    font-weight: 600;
  }

  td.ok {
    color: var(--ok);
  }

  td.warning {
    color: var(--warn);
  }

  td.fail {
    color: var(--danger);
  }

  td.none {
    color: var(--text-3);
  }

  td[title] {
    cursor: help;
  }

  .suggest {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    padding: var(--space-3) var(--space-4);
    border-radius: var(--radius-s);
    background: var(--accent-subtle);
  }

  @container (max-width: 620px) {
    .row,
    .verdict,
    .suggest {
      flex-direction: column;
      align-items: stretch;
    }

    .row .btn,
    .suggest .btn {
      align-self: flex-start;
    }
  }
</style>
