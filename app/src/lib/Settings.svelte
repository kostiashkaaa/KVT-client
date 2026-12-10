<script lang="ts" module>
  export type SettingsTab = "network" | "app" | "components" | "about";

  const st = $state({
    tab: "network" as SettingsTab,
  });
</script>

<script lang="ts">
  import { t } from "./i18n";
  import Icon from "./Icon.svelte";
  import SubTabs, { type SubTab } from "./SubTabs.svelte";
  import SettingsAbout from "./settings/SettingsAbout.svelte";
  import SettingsApp from "./settings/SettingsApp.svelte";
  import SettingsComponents from "./settings/SettingsComponents.svelte";
  import SettingsNetwork from "./settings/SettingsNetwork.svelte";
  import { conn, connect, settingsKey } from "./connectionStore.svelte";
  import { update as newVersion } from "./update.svelte";

  // Один проп — «Подсказки первого запуска»: окно владеет навигацией и подсказками.
  let { onrestartonboarding }: { onrestartonboarding: () => void } = $props();

  // После смены языка окно перезагружается и возвращается прямо на вкладку «Приложение».
  $effect(() => {
    try {
      const saved = sessionStorage.getItem("kvt.settingsTab");
      sessionStorage.removeItem("kvt.settingsTab");
      if (saved === "network" || saved === "app" || saved === "components" || saved === "about") st.tab = saved;
    } catch {
      // Хранилище недоступно — остаётся текущая вкладка.
    }
  });

  const tabs: SubTab<SettingsTab>[] = $derived([
    { id: "network", label: t("Защита и сеть", "Protection & network") },
    { id: "app", label: t("Приложение", "App") },
    { id: "components", label: t("Компоненты", "Components") },
    { id: "about", label: t("О программе", "About"), badge: Boolean(newVersion.status?.available) },
  ]);

  /** Работает VPN (в режиме «VPN» или «Гибрид»). */
  const connected = $derived(conn.status?.state === "connected");
  /** Kill switch или DNS изменены после подключения. */
  const pending = $derived(
    conn.status?.state === "connected" && !!conn.connectedWith && conn.connectedWith.settings !== settingsKey(),
  );
  const busy = $derived(conn.busy);
</script>

<div class="page">
  <SubTabs {tabs} bind:current={st.tab} label={t("Разделы настроек", "Settings sections")} />

  {#if st.tab === "network"}
    <SettingsNetwork />
  {:else if st.tab === "app"}
    <SettingsApp />
  {:else if st.tab === "components"}
    <SettingsComponents />
  {:else}
    <SettingsAbout {onrestartonboarding} />
  {/if}

  {#if pending}
    <div class="apply card appear" role="status">
      <Icon name="info" size={16} />
      <span>{t("Kill switch и DNS заработают после переподключения.", "The kill switch and DNS take effect after reconnecting.")}</span>
      <button class="btn btn-primary" class:busy disabled={busy} onclick={connect}>
        <Icon name="refresh" size={16} />{t("Переподключить", "Reconnect")}
      </button>
    </div>
  {:else if connected && st.tab === "network"}
    <p class="caption hint">{t("Kill switch и DNS применяются при переподключении — кнопка появится здесь.", "The kill switch and DNS apply on reconnect — the button will appear here.")}</p>
  {/if}
</div>

<style>
  .page {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    container-type: inline-size;
  }

  .hint {
    margin: 0;
  }

  /* Переподключение — внизу экрана, пока правят настройки выше. */
  .apply {
    position: sticky;
    bottom: var(--space-3);
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
    border-color: var(--accent);
    box-shadow: 0 4px 16px rgb(0 0 0 / 0.12);
  }

  .apply > span {
    flex: 1;
  }

  .apply .btn {
    flex: none;
  }
</style>
