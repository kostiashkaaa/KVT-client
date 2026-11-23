<script lang="ts">
  // Расход трафика и срок подписки двумя подписанными блоками в одну строку. Только показ: что считать
  // и как назвать — в format.ts.
  import { t } from "../i18n";
  import type { Expiry, Usage } from "./format";

  let { use, exp }: { use: Usage | null; exp: Expiry | null } = $props();
</script>

<div class="stats" class:compact={use?.share == null}>
  {#if use}
    <div class="stat" class:grow={use.share !== null}>
      <span class="label">{t("Трафик", "Traffic")}</span>
      <span class="value {use.tone}">{use.text}</span>
      {#if use.share !== null}
        <div class="bar {use.tone}" role="progressbar" aria-label={t("Трафик", "Traffic")} aria-valuenow={Math.round(use.share * 100)} aria-valuemin="0" aria-valuemax="100">
          <span style:width={`${use.share * 100}%`}></span>
        </div>
      {/if}
    </div>
  {/if}
  {#if exp}
    <div class="stat">
      <span class="label">{t("Срок", "Expires")}</span>
      <span class="value {exp.tone}">{exp.text}</span>
    </div>
  {/if}
</div>

<style>
  .stats {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3) var(--space-8);
    padding: var(--space-3) var(--space-4);
    border-radius: var(--radius-s);
    background: color-mix(in srgb, var(--surface), var(--text) 4%);
  }

  .stat {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }

  /* Трафик с полосой забирает всё свободное место — полоса тянется на ширину, а «Срок»
     стоит у правого края ровно по своему тексту. Без полосы (лимита нет) блоки идут
     подряд слева: растягивать нечего. */
  .stat.grow {
    flex: 1 1 220px;
  }

  /* Полосы нет (лимита нет или нет данных о трафике) — растягивать нечего: блок
     сжимается по тексту, а не тянет за собой пустую серую плашку. */
  .stats.compact {
    align-self: flex-start;
    max-width: 100%;
  }

  .label {
    font-size: 12px;
    color: var(--text-3);
  }

  .value {
    color: var(--text);
  }

  .value.warn {
    color: var(--warn);
  }

  .value.danger {
    color: var(--danger);
  }

  .bar {
    height: 4px;
    border-radius: 2px;
    background: var(--stroke);
    overflow: hidden;
  }

  .bar span {
    display: block;
    height: 100%;
    border-radius: 2px;
    background: var(--accent);
    transition: width 300ms var(--ease);
  }

  .bar.warn span {
    background: var(--warn);
  }

  .bar.danger span {
    background: var(--danger);
  }
</style>
