<script lang="ts">
  // Версии и данные прокси для Telegram в карточке «Версия и обслуживание»: версия прокси
  // и есть ли новее, «Обновить прокси» (последний релиз tg-ws-proxy-rs без выпуска KVT) и
  // «Вернуть версию из KVT», сколько доменов Cloudflare и когда они получены, «Обновить домены».
  import { count, t } from "../i18n";
  import {
    tgProxyLatest,
    tgProxyRefreshDomains,
    tgProxyReset,
    tgProxyStatus,
    tgProxyUpdate,
    type TgProxyStatus,
  } from "../api";
  import { ago } from "../services/format";

  const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

  let status = $state<TgProxyStatus | null>(null);
  let latest = $state<string | null>(null);
  let latestError = $state(false);
  let checkingLatest = $state(true);
  let refreshing = $state(false);
  let updating = $state(false);
  let result = $state<string | null>(null);
  let failed = $state(false);

  const loadStatus = () => tgProxyStatus().then((s) => (status = s)).catch(() => {});
  $effect(() => void loadStatus());

  // Один запрос к GitHub при открытии вкладки (ответ кэшируется на 6 часов).
  $effect(() => {
    tgProxyLatest(false)
      .then((v) => (latest = v))
      .catch(() => (latestError = true))
      .finally(() => (checkingLatest = false));
  });

  function newer(a: string, b: string): boolean {
    const pa = a.split(".").map(Number);
    const pb = b.split(".").map(Number);
    for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
      const x = pa[i] ?? 0;
      const y = pb[i] ?? 0;
      if (x !== y) return x > y;
    }
    return false;
  }
  const updateAvailable = $derived(latest && status ? newer(latest, status.version) : false);

  async function updateProxy() {
    updating = true;
    result = null;
    failed = false;
    try {
      const r = await tgProxyUpdate();
      result = !r.installed
        ? t(`Новее нет: работает ${r.version}.`, `Nothing newer: ${r.version} is running.`)
        : r.restarted
          ? t(`Прокси обновлён до ${r.version} и перезапущен.`, `The proxy is updated to ${r.version} and restarted.`)
          : t(`Прокси обновлён до ${r.version}, версия запустится со следующим включением.`, `The proxy is updated to ${r.version}; it starts next time the proxy runs.`);
      await loadStatus();
    } catch (e) {
      failed = true;
      result = message(e);
    } finally {
      updating = false;
    }
  }

  async function resetProxy() {
    updating = true;
    result = null;
    failed = false;
    try {
      const restarted = await tgProxyReset();
      await loadStatus();
      const v = status?.bundledVersion ?? "";
      result = restarted
        ? t(`Возвращена версия ${v} из KVT, прокси перезапущен.`, `Back to ${v} from KVT; the proxy restarted.`)
        : t(`Возвращена версия ${v} из KVT.`, `Back to ${v} from KVT.`);
    } catch (e) {
      failed = true;
      result = message(e);
    } finally {
      updating = false;
    }
  }

  async function refreshDomains() {
    refreshing = true;
    result = null;
    failed = false;
    try {
      const r = await tgProxyRefreshDomains();
      result = !r.changed
        ? t("Список не изменился — у Flowseal те же домены.", "The list hasn't changed — Flowseal has the same domains.")
        : r.restarted
          ? t("Список обновлён, прокси перезапущен. Маршруты VPN и исключения zapret возьмут его при следующем подключении.", "The list is updated and the proxy restarted. VPN routes and zapret exclusions pick it up on the next connection.")
          : t("Список обновлён. Прокси возьмёт его при запуске, маршруты VPN и исключения zapret — при следующем подключении.", "The list is updated. The proxy uses it on start; VPN routes and zapret exclusions, on the next connection.");
      await loadStatus();
    } catch (e) {
      failed = true;
      result = message(e);
    } finally {
      refreshing = false;
    }
  }
</script>

{#if status}
  <div class="tginfo">
    <h3>{t("Прокси Telegram", "Telegram proxy")}</h3>
    <dl class="facts">
      <dt>tg-ws-proxy-rs</dt>
      <dd>
        {status.version}
        <span class="caption">
          {#if status.updated}
            {t(`· обновлён из окна, в KVT — ${status.bundledVersion}`, `· updated here; KVT ships ${status.bundledVersion}`)}
          {/if}
          {#if updateAvailable && latest}
            {t(`· вышла ${latest}`, `· ${latest} is out`)}
          {:else if latest}
            {t("· последняя", "· latest")}
          {:else if latestError}
            {t("· новую версию узнать не вышло", "· couldn't check for a new version")}
          {:else if checkingLatest}
            {t("· проверка…", "· checking…")}
          {/if}
        </span>
      </dd>
      <dt>{t("Домены Cloudflare", "Cloudflare domains")}</dt>
      <dd>
        {count(status.domains, ["домен", "домена", "доменов"], ["domain", "domains"])}
        <span class="caption">
          {#if status.domainsUpdated !== null}
            {t(`· получены ${ago(status.domainsUpdated)}`, `· fetched ${ago(status.domainsUpdated)}`)}
          {:else}
            {t("· встроенный список, свежий не получен", "· built-in list, no fresh one yet")}
          {/if}
        </span>
      </dd>
    </dl>
    {#if status.updateRejected}
      <p class="note">
        {t(`Версия ${status.updateRejected} завершилась сразу после запуска — KVT вернулся к ${status.bundledVersion} из поставки.`, `Version ${status.updateRejected} exited right after starting — KVT went back to ${status.bundledVersion} it ships with.`)}
      </p>
    {/if}
    <div class="actions">
      {#if updateAvailable && latest}
        <button class="btn" class:busy={updating} disabled={updating} onclick={updateProxy}>
          {t(`Обновить прокси до ${latest}`, `Update the proxy to ${latest}`)}
        </button>
      {/if}
      {#if status.updated}
        <button class="btn" class:busy={updating} disabled={updating} onclick={resetProxy}>
          {t("Вернуть версию из KVT", "Use the version from KVT")}
        </button>
      {/if}
      <button class="btn" class:busy={refreshing} disabled={refreshing} onclick={refreshDomains}>
        {t("Обновить домены", "Update domains")}
      </button>
    </div>
    {#if result}<p class={failed ? "note" : "caption"}>{result}</p>{/if}
    <p class="caption">
      {t("Домены медиа берутся из репозитория Flowseal/tg-ws-proxy раз в 6 часов, без ожидания релиза. Сама программа прокси — tg-ws-proxy-rs, порт tg-ws-proxy на Rust (MIT).", "Media domains come from the Flowseal/tg-ws-proxy repository every 6 hours, without waiting for a release. The proxy itself is tg-ws-proxy-rs, a Rust port of tg-ws-proxy (MIT).")}
      {t("Версия из KVT проверена при выпуске. Новую KVT берёт из релизов valnesfjord/tg-ws-proxy-rs: сверяет архив с SHA-256 от GitHub и ставит, только если программа понимает настройки KVT.", "The version in KVT is checked at release. A newer one comes from valnesfjord/tg-ws-proxy-rs releases: KVT checks the archive against GitHub's SHA-256 and installs it only if the program understands KVT's settings.")}
    </p>
  </div>
{/if}

<style>
  .tginfo {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding-top: var(--space-4);
    border-top: 1px solid var(--stroke);
  }

  h3 {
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

  .facts {
    display: grid;
    grid-template-columns: 160px 1fr;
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
