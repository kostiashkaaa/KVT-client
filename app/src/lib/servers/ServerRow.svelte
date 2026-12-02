<script lang="ts">
  import { slide } from "svelte/transition";
  import { t } from "../i18n";
  import Icon from "../Icon.svelte";
  import Flag from "../Flag.svelte";
  import ServerName from "../ServerName.svelte";
  import type { ServerSummary } from "../api";
  import { serverLabel, type Cell } from "../serverCells";

  let {
    server,
    cell,
    selected,
    manual,
    sameAsName,
    confirming,
    removing,
    onselect,
    onactivate,
    ontoggleconfirm,
    onremove,
    oncancelconfirm,
  }: {
    server: ServerSummary;
    cell: Cell;
    selected: boolean;
    manual: boolean;
    sameAsName: string | undefined;
    confirming: boolean;
    removing: boolean;
    onselect: () => void;
    onactivate: () => void;
    ontoggleconfirm: () => void;
    onremove: () => void;
    oncancelconfirm: () => void;
  } = $props();
</script>

<li class="item" class:manual>
  <button
    class="row"
    role="option"
    aria-selected={selected}
    class:selected
    title={t("Двойной клик — подключить", "Double-click to connect")}
    onclick={onselect}
    ondblclick={onactivate}
  >
    <Flag code={server.flag} width={24} />
    <span class="info">
      <span class="name"><ServerName name={server.name} /></span>
      <span class="sub"
        >{serverLabel(server)}{#if sameAsName}<span
            class="same"
            title={t("Тот же адрес, порт и ключ — отличается только название. Автопереключение его не перебирает.", "Same address, port and key — only the name differs. Auto-switch skips it.")}
            > {t(`· тот же сервер, что «${sameAsName}»`, `· same server as “${sameAsName}”`)}</span
          >{/if}</span
      >
    </span>
    <!-- Новый итог проверки проявляется, а не подменяет прежний скачком. -->
    {#key cell.text}
      <span class="latency {cell.tone}" title={cell.hint}>{cell.text}</span>
    {/key}
  </button>
  <!-- Ключ, добавленный вручную, удаляется по одному; подписку провайдер
       обновляет сам — её серверы удаляются только всей подпиской. -->
  {#if manual}
    <button
      class="remove"
      class:shown={confirming}
      title={t("Удалить ключ", "Delete key")}
      aria-label={t(`Удалить ключ ${server.name}`, `Delete key ${server.name}`)}
      onclick={ontoggleconfirm}
    >
      <Icon name="trash" size={16} />
    </button>
  {/if}
</li>
{#if confirming && manual}
  <li class="confirm" transition:slide={{ duration: 150 }}>
    <span class="caption">
      {t(`Удалить ключ «${server.name}»?`, `Delete key “${server.name}”?`)}{#if selected} {t("Если VPN подключён к нему, он отключится.", "If the VPN is connected to it, it will disconnect.")}{/if}
    </span>
    <button class="btn danger" disabled={removing} onclick={onremove}>
      {#if removing}<span class="spinner" aria-hidden="true"></span>{/if}{t("Удалить", "Delete")}
    </button>
    <button class="btn" disabled={removing} onclick={oncancelconfirm}>{t("Отмена", "Cancel")}</button>
  </li>
{/if}

<style>
  /* Корзина у ручных ключей: появляется поверх колонки задержки при наведении,
     строка не меняет ширину. */
  .item {
    position: relative;
  }

  .row {
    --tile: color-mix(in srgb, var(--surface), var(--text) 4%);
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: center;
    gap: var(--space-3);
    width: 100%;
    min-height: 52px;
    padding: 6px var(--space-3);
    border: 0;
    border-radius: 6px;
    background: var(--tile);
    text-align: left;
    cursor: pointer;
    transition:
      background-color var(--dur-fast) var(--ease),
      box-shadow var(--dur-fast) var(--ease);
  }

  .row:hover {
    background: color-mix(in srgb, var(--surface), var(--text) 8%);
  }

  .row:active {
    background: color-mix(in srgb, var(--surface), var(--text) 11%);
  }

  /* Выбранный — акцентная рамка и подсветка, без отдельной радиокнопки. */
  .row.selected {
    background: var(--accent-subtle);
    box-shadow: inset 0 0 0 1px var(--accent);
  }

  .row:focus-visible {
    outline: none;
    box-shadow: var(--focus);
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
    min-height: 16px;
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
    animation: kvt-fade var(--dur) var(--ease) backwards;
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

  .remove {
    position: absolute;
    top: 50%;
    right: var(--space-2);
    display: flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-s);
    background: var(--surface);
    color: var(--text-2);
    cursor: pointer;
    opacity: 0;
    transform: translateY(-50%);
    transition:
      opacity var(--dur-fast) var(--ease),
      background-color var(--dur-fast) var(--ease),
      color var(--dur-fast) var(--ease);
  }

  .item.manual:hover .remove,
  .item.manual .remove:focus-visible,
  .remove.shown {
    opacity: 1;
  }

  /* Задержка уступает место кнопке, пока та видна. */
  .item.manual:hover .latency,
  .item.manual:has(.remove:focus-visible) .latency,
  .item.manual:has(.remove.shown) .latency {
    visibility: hidden;
  }

  .remove:hover,
  .remove.shown {
    background: var(--surface-hover);
    color: var(--danger);
  }

  .confirm {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    grid-column: 1 / -1;
    padding: var(--space-1) var(--space-3) var(--space-2);
  }

  .confirm .caption {
    flex: 1;
    min-width: 0;
  }

  .btn.danger {
    border-color: transparent;
    background: var(--danger);
    color: var(--accent-text);
  }

  .btn.danger:hover:not(:disabled) {
    background: var(--danger);
    opacity: 0.9;
  }
</style>
