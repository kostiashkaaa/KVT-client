<script lang="ts" module>
  export type SubTab<Id extends string = string> = {
    id: Id;
    label: string;
    badge?: boolean;
  };
</script>

<script lang="ts" generics="T extends string">
  let {
    tabs,
    current = $bindable(),
    label,
  }: {
    tabs: SubTab<T>[];
    current: T;
    label: string;
  } = $props();

  function onKey(e: KeyboardEvent, idx: number) {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight" && e.key !== "Home" && e.key !== "End") return;
    e.preventDefault();
    const last = tabs.length - 1;
    const next =
      e.key === "Home"
        ? 0
        : e.key === "End"
          ? last
          : e.key === "ArrowRight"
            ? (idx + 1) % tabs.length
            : (idx - 1 + tabs.length) % tabs.length;
    const item = tabs[next];
    if (!item) return;
    current = item.id;
    const parent = (e.currentTarget as HTMLElement).parentElement;
    parent?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[next]?.focus();
  }
</script>

<div class="subtabs" role="tablist" aria-label={label}>
  {#each tabs as tab, i (tab.id)}
    <button
      role="tab"
      type="button"
      aria-selected={current === tab.id}
      tabindex={current === tab.id ? 0 : -1}
      class:active={current === tab.id}
      onclick={() => (current = tab.id)}
      onkeydown={(e) => onKey(e, i)}
    >
      <span>{tab.label}</span>
      {#if tab.badge}<i class="dot" aria-hidden="true"></i>{/if}
    </button>
  {/each}
</div>

<style>
  .subtabs {
    display: inline-flex;
    flex-wrap: wrap;
    align-self: flex-start;
    gap: 2px;
    padding: 3px;
    border: 1px solid var(--stroke);
    border-radius: var(--radius-m);
    background: var(--surface);
    box-shadow: var(--shadow-card);
  }

  button {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 var(--space-3);
    border: 0;
    border-radius: var(--radius-s);
    background: transparent;
    color: var(--text-2);
    font-weight: 500;
    cursor: pointer;
    transition:
      background-color var(--dur-fast) var(--ease),
      color var(--dur-fast) var(--ease);
  }

  button:hover:not(.active) {
    background: var(--surface-hover);
    color: var(--text);
  }

  button.active {
    background: var(--accent-subtle);
    color: var(--accent);
    font-weight: 600;
  }

  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: #e5484d;
  }
</style>
