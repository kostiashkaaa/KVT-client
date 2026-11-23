<script lang="ts">
  // Шапка карточки: название, сведения об обновлении, откуда грузится подписка и ссылки
  // провайдера. Кнопки действий («Обновить», «Удалить» и другие) — в нижней строке
  // (SubscriptionFooter).
  import { t } from "../i18n";
  import Icon from "../Icon.svelte";
  import { openSubscriptionLink, type SubscriptionItem } from "../api";
  import { details } from "./format";

  let {
    s,
    act,
  }: {
    s: SubscriptionItem;
    act: (fn: () => Promise<unknown>) => Promise<void>;
  } = $props();
</script>

<div class="head">
  <h2 class="title" title={s.title}>{s.title}</h2>
  <p class="caption">{details(s)}</p>
  <!-- Откуда грузится подписка и страницы провайдера. Только адрес сайта: ссылка с
       токеном — секрет, её копирует кнопка внизу. -->
  {#if s.linkHost || s.supportUrl || s.webPageUrl}
    <div class="provider">
      {#if s.linkHost}
        <p class="caption host" title={t("Откуда загружается подписка", "Where the subscription is loaded from")}>
          <Icon name="globe" size={14} />{s.linkHost}<span class="mask">/•••</span>
        </p>
      {/if}
      {#if s.supportUrl}
        <button class="link" onclick={() => act(() => openSubscriptionLink(s.id, "support"))}>
          <Icon name="external" size={14} />{t("Поддержка", "Support")}
        </button>
      {/if}
      {#if s.webPageUrl}
        <button class="link" onclick={() => act(() => openSubscriptionLink(s.id, "site"))}>
          <Icon name="external" size={14} />{t("Личный кабинет", "Account page")}
        </button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .head {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }

  .title {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .caption {
    margin: 0;
  }

  .provider {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-4);
  }

  /* Ссылки провайдера — того же размера, что строка с адресом, но кнопками. */
  .link {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    padding: 0;
    border: 0;
    background: none;
    color: var(--text-2);
    font-size: 12px;
    cursor: pointer;
  }

  .link:hover {
    color: var(--text);
    text-decoration: underline;
  }

  .link:focus-visible {
    border-radius: var(--radius-s);
    box-shadow: var(--focus);
    outline: none;
  }

  .host {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    font-family: var(--mono);
  }

  .mask {
    color: var(--text-3);
  }
</style>
