<script lang="ts">
  import { t } from "../i18n";
  import Banner from "../Banner.svelte";
  import { checkUpdateNow, update as newVersion } from "../update.svelte";
  import { choice } from "../choiceStore.svelte";
  import {
    aboutInfo,
    openLink,
    zapretInfo,
    type About,
    type LinkTarget,
  } from "../api";

  let { onrestartonboarding }: { onrestartonboarding: () => void } = $props();

  let about = $state<About | null>(null);
  let flowseal = $state<string | null>(null);
  let linkError = $state<string | null>(null);
  $effect(() => {
    void aboutInfo()
      .then((a) => (about = a))
      .catch(() => (about = null));
    void zapretInfo()
      .then((z) => (flowseal = z.version))
      .catch(() => (flowseal = null));
  });
  const coreTitles: Record<string, string> = {
    xray: "Xray",
    "sing-box": "sing-box",
    "sing-box-awg": "sing-box (AmneziaWG)",
    wintun: "Wintun",
  };
  // Новая версия: что известно из фоновой проверки, и кнопка «Проверить сейчас».
  const release = $derived(newVersion.status);
  let checking = $state(false);
  async function checkNow() {
    checking = true;
    try {
      await checkUpdateNow();
    } finally {
      checking = false;
    }
  }

  async function open(target: LinkTarget) {
    linkError = null;
    try {
      await openLink(target);
    } catch (e) {
      linkError = String(e);
    }
  }
</script>

<section class="card block">
  <h2>{t("О программе", "About")}</h2>
  {#if about}
    <dl class="versions">
      <dt>KVT</dt>
      <dd>{about.version}</dd>
      {#each Object.entries(about.cores) as [id, version] (id)}
        <dt>{coreTitles[id] ?? id}</dt>
        <dd>{version}</dd>
      {/each}
      {#if flowseal}
        <dt>zapret (Flowseal)</dt>
        <dd>{flowseal}</dd>
      {/if}
    </dl>
  {/if}
  {#if release?.available}
    <Banner tone="info">
      {t(`Вышла KVT ${release.latest}. Скачайте её на странице загрузки — настройки и подписки сохранятся.`, `KVT ${release.latest} is out. Download it from the download page — your settings and subscriptions will be kept.`)}
      {#snippet action()}
        <button class="btn btn-primary" onclick={() => void open("latest")}>{t("Скачать", "Download")}</button>
      {/snippet}
    </Banner>
  {/if}
  <div class="row">
    <div>
      <h3>{t("Сообщать о новой версии", "Notify about new versions")}</h3>
      <p class="muted">
        {t("Раз в 12 часов KVT спрашивает у GitHub номер последней версии. Скачиваете и устанавливаете её вы сами: KVT ничего не загружает.", "Every 12 hours KVT asks GitHub for the latest version number. You download and install it yourself: KVT downloads nothing.")}
      </p>
      <p class="caption">
        {#if checking}
          {t("Проверяем…", "Checking…")}
        {:else if release?.error}
          {t(`Не удалось проверить: ${release.error}`, `Couldn't check: ${release.error}`)}
        {:else if release?.latest && !release.available}
          {t("Установлена последняя версия", "You have the latest version")}
        {/if}
        <button class="btn ghost" onclick={() => void checkNow()} disabled={checking}>{t("Проверить сейчас", "Check now")}</button>
      </p>
    </div>
    <label class="switch">
      <input type="checkbox" role="switch" bind:checked={choice.checkUpdates} />
      <span aria-hidden="true"></span>
      <span class="sr">{t("Сообщать о новой версии", "Notify about new versions")}</span>
    </label>
  </div>
  <p class="muted">
    {t("KVT — свободная программа под лицензией GPL-3.0. В составе: Xray (MPL-2.0), sing-box и его форк sing-box-lx для AmneziaWG (GPL-3.0), Wintun, WinDivert (LGPL-3.0), zapret и Flowseal (MIT), flag-icons (MIT), Tauri (MIT / Apache-2.0). Страна сервера по IP-адресу — база DB-IP Country Lite (CC BY 4.0).", "KVT is free software under the GPL-3.0 license. Includes: Xray (MPL-2.0), sing-box and its sing-box-lx fork for AmneziaWG (GPL-3.0), Wintun, WinDivert (LGPL-3.0), zapret and Flowseal (MIT), flag-icons (MIT), Tauri (MIT / Apache-2.0). The country of a server by its IP address comes from the DB-IP Country Lite database (CC BY 4.0).")}
  </p>
  <div class="links">
    <button class="btn" onclick={onrestartonboarding}>{t("Подсказки первого запуска", "First-run tips")}</button>
    <button class="btn" onclick={() => void open("releases")}>{t("Страница загрузки", "Download page")}</button>
    <button class="btn" onclick={() => void open("source")}>{t("Исходники", "Source code")}</button>
    <button class="btn" onclick={() => void open("channel")}>{t("Новости в Telegram", "News on Telegram")}</button>
    <!-- Название и надпись — как просит лицензия DB-IP, на любом языке одинаковые. -->
    <button class="btn" onclick={() => void open("dbip")}>IP Geolocation by DB-IP</button>
    {#if about?.licenses}
      <button class="btn" onclick={() => void open("licenses")}>{t("Тексты лицензий", "License texts")}</button>
    {/if}
  </div>
  {#if linkError}
    <p class="caption error-text">{linkError}</p>
  {/if}
</section>

<style>
  .block {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-5);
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

  .caption {
    margin: 0;
  }

  /* Высота строки как у h2: переключатель справа встаёт по центру заголовка. */
  h3 {
    font-size: 14px;
    line-height: 22px;
  }

  .error-text {
    color: var(--danger);
  }

  .versions {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-1) var(--space-4);
    margin: 0;
    font-variant-numeric: tabular-nums;
  }

  .versions dt {
    color: var(--text-2);
  }

  .versions dd {
    margin: 0;
    user-select: text;
  }

  .links {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
</style>
