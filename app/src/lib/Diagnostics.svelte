<script lang="ts" module>
  import type { Diagnosis } from "./api";

  export type DiagTab = "diagnose" | "network" | "audit";

  // Результаты и выбранная подвкладка живут дольше страницы: вкладку можно сменить,
  // а начатая проверка допишет итог сюда и он будет на месте при возврате.
  const st = $state({
    tab: "diagnose" as DiagTab,
    diagnosis: null as Diagnosis | null,
    /** Состояние службы, при котором шла проверка «Почему не работает?». */
    diagnosedIn: null as string | null,
    diagnosing: false,
    diagnoseError: null as string | null,
  });
</script>

<script lang="ts">
  import { tick } from "svelte";
  import { t } from "./i18n";
  import Icon from "./Icon.svelte";
  import SubTabs, { type SubTab } from "./SubTabs.svelte";
  import DiagExport from "./DiagExport.svelte";
  import PcAudit from "./PcAudit.svelte";
  import DnsCheck from "./dnscheck/DnsCheck.svelte";
  import SiteCheck from "./sitecheck/SiteCheck.svelte";
  import ServiceTiles from "./services/ServiceTiles.svelte";
  import VpnCheck from "./vpncheck/VpnCheck.svelte";
  import { troubleshoot, type Fix } from "./api";
  import { choice } from "./choiceStore.svelte";
  import { conn } from "./connectionStore.svelte";

  // Статус и режим — из сторов окна. Пропсы — действия, которыми владеет окно:
  // «починить» (навигация) и автозапуск проверки с главной.
  let {
    onfix,
    autorun,
    onautorun,
  }: {
    onfix: (fix: Fix) => void;
    /** «Почему не работает?» нажали с главной: запустить проверку сразу. */
    autorun: boolean;
    onautorun: () => void;
  } = $props();

  const connected = $derived(conn.status?.state === "connected");
  /** Состояние службы (`status.state`): итог проверки устаревает, когда оно меняется. */
  const vpnState = $derived(conn.status?.state ?? "none");
  /** Выбранный режим: от него зависит набор сервисов. */
  const mode = $derived(choice.mode);

  const tabs: SubTab<DiagTab>[] = $derived([
    { id: "diagnose", label: t("Диагноз и сервисы", "Diagnosis & services") },
    { id: "network", label: t("Сеть и сайты", "Network & sites") },
    { id: "audit", label: t("Аудит ПК", "PC audit") },
  ]);

  let autoDns = $state(false);

  /** `service` — id сервиса с плитки: ответ про него; без него — общий поиск причины. */
  async function diagnose(service?: string) {
    if (st.diagnosing) return;
    st.diagnosing = true;
    st.diagnoseError = null;
    const before = vpnState;
    try {
      st.diagnosis = await troubleshoot(service);
      st.diagnosedIn = before;
    } catch (e) {
      st.diagnoseError = e instanceof Error ? e.message : String(e);
    } finally {
      st.diagnosing = false;
    }
  }

  /** ✗ на плитке сервиса: искать причину прямо здесь, карточка ниже; Rust отвечает про
   *  этот сервис (`conclude_for`). */
  function whyService(service: string) {
    st.tab = "diagnose";
    document.getElementById("why-card")?.scrollIntoView({ behavior: "smooth", block: "start" });
    void diagnose(service);
  }

  $effect(() => {
    if (!autorun) return;
    onautorun();
    st.tab = "diagnose";
    void diagnose();
  });

  function fixLabel(fix: Fix): string {
    switch (fix.kind) {
      case "connect":
        return t("Подключить", "Connect");
      case "disconnect":
        return t("Отключить", "Disconnect");
      case "switch_server":
        return t(`Переключиться на «${fix.name}»`, `Switch to “${fix.name}”`);
      case "refresh_subscription":
        return t("Обновить подписку", "Update subscription");
      case "add_subscription":
        return t("Добавить подписку", "Add subscription");
      case "open_dns_check":
        return t("Проверить DNS", "Check DNS");
      case "zapret_autoselect":
        return t("Подобрать стратегию", "Pick a strategy");
      case "restore_components":
        return t("Восстановить компоненты", "Restore components");
    }
  }

  /** Подключились, отключились или включили zapret после проверки: вывод и кнопка уже не про сейчас. */
  const stale = $derived(st.diagnosis !== null && st.diagnosedIn !== vpnState);

  async function applyFix(fix: Fix) {
    if (fix.kind === "open_dns_check") {
      st.tab = "network";
      autoDns = true;
      await tick();
      document.getElementById("dns-check")?.scrollIntoView({ behavior: "smooth" });
      return;
    }
    onfix(fix);
  }
</script>

<div class="page">
  <SubTabs {tabs} bind:current={st.tab} label={t("Разделы проверки", "Check sections")} />

  {#if st.tab === "diagnose"}
    <ServiceTiles {mode} {vpnState} onwhy={whyService} />

    <section class="card block" id="why-card">
      <div class="row">
        <div>
          <h2>{t("Почему не работает?", "Why isn't it working?")}</h2>
          <p class="muted">
            {t("По шагам проверяет сеть, службу KVT, подписку, сервер и туннель и говорит, что не так. К серверу — не больше одного соединения.", "Checks the network, the KVT service, the subscription, the server and the tunnel step by step and tells you what's wrong. At most one connection to the server.")}
          </p>
        </div>
        <button class="btn btn-primary" class:busy={st.diagnosing} disabled={st.diagnosing} onclick={() => diagnose()}>
          <Icon name="help" size={16} />{st.diagnosis ? t("Проверить снова", "Check again") : t("Найти причину", "Find the cause")}
        </button>
      </div>

      {#if st.diagnoseError}
        <p class="error-text appear">{st.diagnoseError}</p>
      {/if}

      {#if st.diagnosis}
        <div class="verdict appear {st.diagnosis.tone}" class:stale role="status">
          <div>
            <strong>{st.diagnosis.title}</strong>
            {#if st.diagnosis.detail}<p>{st.diagnosis.detail}</p>{/if}
            {#if stale}<p class="stale-note">{t("Подключение изменилось после проверки — проверьте снова.", "The connection changed after the check — check again.")}</p>{/if}
          </div>
          {#if st.diagnosis.fix && !stale}
            {@const fix = st.diagnosis.fix}
            <button class="btn btn-primary" onclick={() => void applyFix(fix)}>{fixLabel(fix)}</button>
          {/if}
        </div>
        <ol class="results steps">
          {#each st.diagnosis.steps as step, i (i)}
            <li class={step.state}>
              <strong>{step.title}</strong>
              <span>{step.detail}</span>
            </li>
          {/each}
        </ol>
      {/if}

      <div class="row export">
        <p class="caption">
          {t("Не помогло? Сохраните диагностику — журналы и итоги проверок без ключей и адресов серверов — и приложите её к сообщению об ошибке.", "Didn't help? Save diagnostics — logs and check results without keys or server addresses — and attach it to your bug report.")}
        </p>
        <DiagExport />
      </div>
    </section>
  {:else if st.tab === "network"}
    <VpnCheck />
    <SiteCheck />
    <DnsCheck {connected} autorun={autoDns} onautorun={() => (autoDns = false)} />
  {:else}
    <PcAudit {connected} />
  {/if}
</div>

<style>
  /* Карточки перестраиваются по ширине самой страницы, а не окна. */
  .page {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    container-type: inline-size;
  }

  .block {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-5);
  }

  /* Прокрутка к карточке с плитки сервиса (и кадр README) не прижимает её к краю. */
  #why-card {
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

  .row.export :global(.btn) {
    flex: none;
  }

  .row.export {
    align-items: center;
    padding-top: var(--space-3);
    border-top: 1px solid var(--stroke);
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

  .verdict .btn {
    flex: none;
  }

  /* Шаги — короткие строки: название слева, итог справа. */
  .steps li {
    flex-direction: row;
    align-items: baseline;
    gap: var(--space-4);
    padding: var(--space-1) var(--space-3);
    background: transparent;
  }

  .steps li strong {
    flex: none;
    width: 150px;
    font-weight: 600;
  }

  .steps li.ok {
    background: transparent;
  }

  .stale-note {
    color: var(--text-2);
  }

  @container (max-width: 620px) {
    .row,
    .verdict {
      flex-direction: column;
      align-items: stretch;
    }

    .row .btn,
    .verdict .btn,
    .row.export :global(.btn) {
      align-self: flex-start;
    }

    .steps li {
      flex-direction: column;
      gap: 0;
    }

    .steps li strong {
      width: auto;
    }
  }
</style>
