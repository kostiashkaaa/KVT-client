<script lang="ts">
  // Нижняя строка карточки: «Обновить», «Пинг», «Расширенные» и копирование ссылки слева,
  // «Удалить» (с подтверждением) справа — подальше от «Обновить». Страницы провайдера —
  // в шапке, рядом с адресом его сайта.
  import { t } from "../i18n";
  import Icon from "../Icon.svelte";
  import { copySubscriptionLink, removeSubscription, type SubscriptionItem } from "../api";
  import { checks } from "../subscriptionsStore.svelte";
  import { customized } from "./format";
  import type { ListUi } from "./ui.svelte";

  let {
    s,
    ui,
    refreshing,
    refreshingAll,
    act,
    refresh,
  }: {
    s: SubscriptionItem;
    ui: ListUi;
    refreshing: string | null;
    refreshingAll: boolean;
    act: (fn: () => Promise<unknown>) => Promise<void>;
    refresh: (id: string) => Promise<void>;
  } = $props();

  /** Ссылка только что скопирована — на кнопке галочка. */
  let copied = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  $effect(() => () => clearTimeout(timer));

  async function copy() {
    let done = false;
    // Ошибку (буфер занят) показывает страница, как у остальных действий.
    await act(async () => {
      await copySubscriptionLink(s.id);
      done = true;
    });
    if (!done) return;
    copied = true;
    clearTimeout(timer);
    timer = setTimeout(() => (copied = false), 2000);
  }

  function toggleAdvanced() {
    ui.advanced = ui.advanced === s.id ? null : s.id;
  }
</script>

<div class="footer">
  <div class="tools">
    {#if s.byUrl}
      <button
        class="btn ghost"
        class:busy={refreshing === s.id || refreshingAll}
        disabled={refreshing !== null || refreshingAll}
        onclick={() => refresh(s.id)}
      >
        <Icon name="refresh" size={16} />{t("Обновить", "Update")}
      </button>
      {#if s.servers > 0}
        <button
          class="btn ghost"
          class:busy={checks.checking === s.id}
          disabled={checks.checking !== null || checks.fullChecking !== null}
          onclick={() => checks.check(s.id)}
          title={t("Пинг: только TCP-соединение, без TLS — не привлекает внимание DPI", "Ping: TCP connection only, no TLS — doesn't attract DPI attention")}
        >
          <Icon name="pulse" size={16} />{t("Пинг", "Ping")}
        </button>
      {/if}
      <button class="btn ghost" aria-expanded={ui.advanced === s.id} onclick={toggleAdvanced}>
        <Icon name="settings" size={16} />{t(`Расширенные${customized(s) ? " · настроено" : ""}`, `Advanced${customized(s) ? " · customized" : ""}`)}
      </button>
      <button
        class="btn ghost"
        onclick={copy}
        title={t("Ссылку кладёт в буфер сама программа: в окне она не показывается и в историю буфера Windows не попадает", "The app puts the link on the clipboard itself: it isn't shown in the window or saved to the Windows clipboard history")}
      >
        <Icon name={copied ? "check" : "copy"} size={16} />{copied ? t("Скопировано", "Copied") : t("Копировать ссылку", "Copy link")}
      </button>
    {/if}
  </div>

  <div class="remove">
    {#if ui.confirmRemove === s.id}
      <span class="caption appear">{s.byUrl ? t("Удалить подписку?", "Delete the subscription?") : t("Удалить все ключи?", "Delete all keys?")}</span>
      <button class="btn danger" onclick={() => act(() => removeSubscription(s.id)).then(() => (ui.confirmRemove = null))}>
        {t("Удалить", "Delete")}
      </button>
      <button class="btn" onclick={() => (ui.confirmRemove = null)}>{t("Отмена", "Cancel")}</button>
    {:else}
      <button
        class="btn ghost delete"
        onclick={() => (ui.confirmRemove = s.id)}
        aria-label={t(`Удалить ${s.title}`, `Delete ${s.title}`)}
      >
        <Icon name="trash" size={16} />{s.byUrl ? t("Удалить", "Delete") : t("Удалить все", "Delete all")}
      </button>
    {/if}
  </div>
</div>

<style>
  .footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    padding-top: var(--space-3);
    border-top: 1px solid var(--stroke);
  }

  /* Кнопки без рамки не выступают за края плиток: подсветка при наведении и у открытых
     «Расширенных» ровно по краю содержимого карточки. */
  .tools,
  .remove {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1);
  }

  /* Даже когда кнопки слева перенеслись на вторую строку, «Удалить» — справа. */
  .remove {
    gap: var(--space-2);
    margin-left: auto;
  }

  .caption {
    margin: 0;
  }

  .btn.ghost {
    min-height: 28px;
    padding: 0 var(--space-2);
    border-color: transparent;
    background: transparent;
    color: var(--text-2);
  }

  .btn.ghost:hover:not(:disabled) {
    background: var(--surface-hover);
    color: var(--text);
  }

  .btn.ghost[aria-expanded="true"] {
    background: var(--surface-hover);
    color: var(--text);
  }

  .btn.ghost.delete:hover:not(:disabled) {
    color: var(--danger);
  }

  .btn.danger {
    border-color: transparent;
    background: var(--danger);
    color: var(--accent-text);
  }

  .btn.danger:hover {
    background: var(--danger);
    opacity: 0.9;
  }
</style>
