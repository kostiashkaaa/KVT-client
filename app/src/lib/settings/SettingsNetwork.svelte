<script lang="ts">
  import { t } from "../i18n";
  import Icon from "../Icon.svelte";
  import {
    currentNetwork,
    dnsCatalog,
    onNetworkChanged,
    type Mode,
    type NetworkProfile,
    type NetworkView,
    type OnJoin,
    type Resolver,
  } from "../api";
  import { choice } from "../choiceStore.svelte";

  let resolvers = $state<Resolver[]>([]);
  $effect(() => {
    void dnsCatalog()
      .then((r) => (resolvers = r))
      .catch(() => (resolvers = []));
  });
  const tunnelResolvers = $derived(resolvers.filter((r) => r.tunnel));

  let here = $state<NetworkView>({ network: null, profile: null });
  $effect(() => {
    void currentNetwork()
      .then((v) => (here = v))
      .catch(() => {});
    return onNetworkChanged((v) => (here = v));
  });

  const known = $derived(here.network ? choice.networks.some((p) => p.key === here.network?.key) : false);

  function remember() {
    const n = here.network;
    if (!n || known) return;
    choice.networks = [...choice.networks, { key: n.key, name: n.label, onJoin: "nothing", mode: null }];
  }

  function update(key: string, patch: Partial<NetworkProfile>) {
    choice.networks = choice.networks.map((p) => (p.key === key ? { ...p, ...patch } : p));
  }

  /** Пустое название не сохраняем: поле возвращается к прежнему. */
  function rename(p: NetworkProfile, input: HTMLInputElement) {
    const name = input.value.trim();
    if (!name) {
      input.value = p.name;
      return;
    }
    update(p.key, { name });
  }

  function forget(key: string) {
    choice.networks = choice.networks.filter((p) => p.key !== key);
  }

  const kinds = { wifi: "Wi-Fi", ethernet: t("Кабель", "Cable"), mobile: t("Мобильная сеть", "Mobile network"), other: t("Сеть", "Network") } as const;
  const onJoinOptions: { id: OnJoin; label: string }[] = [
    { id: "nothing", label: t("Не трогать VPN", "Leave the VPN as is") },
    { id: "connect", label: t("Включать VPN", "Turn the VPN on") },
    { id: "disconnect", label: t("Выключать VPN", "Turn the VPN off") },
  ];
  const modeOptions: { id: Mode | ""; label: string }[] = [
    { id: "", label: t("Не менять режим", "Keep the mode") },
    { id: "vpn", label: t("Режим VPN", "VPN mode") },
    { id: "hybrid", label: t("Режим «Гибрид»", "Hybrid mode") },
    { id: "zapret", label: t("Режим Zapret", "Zapret mode") },
  ];
</script>

<section class="card block">
  <div class="row">
    <div>
      <h2>Kill switch</h2>
      <p class="muted">
        {t("Если VPN оборвётся или пропадёт после сбоя службы, интернет будет закрыт, пока вы не нажмёте «Отключить». Ни один запрос не уйдёт мимо туннеля. При остановке службы или перезагрузке компьютера блокировка снимается.", "If the VPN drops or the service restarts after a crash, the internet stays blocked until you press “Disconnect”. Not a single request leaves outside the tunnel. Stopping the service or restarting the computer lifts the block.")}
      </p>
    </div>
    <label class="switch">
      <input type="checkbox" role="switch" bind:checked={choice.killSwitch} />
      <span aria-hidden="true"></span>
      <span class="sr">Kill switch</span>
    </label>
  </div>
  <p class="caption">{t("Действует в режимах «VPN» и «Гибрид».", "Works in VPN and Hybrid modes.")}</p>
</section>

<section class="card block">
  <div class="row">
    <div>
      <h2>{t("Автопереключение сервера", "Auto-switch server")}</h2>
      <p class="muted">
        {t("Раз в минуту KVT проверяет одним маленьким запросом, идут ли данные через туннель. Если сервер перестал отвечать, KVT подключится к следующему рабочему серверу подписки — не чаще трёх раз за полчаса.", "Once a minute KVT checks with one small request whether data goes through the tunnel. If the server stops responding, KVT connects to the next working server in the subscription — at most three times per half hour.")}
      </p>
    </div>
    <label class="switch">
      <input type="checkbox" role="switch" bind:checked={choice.autoSwitch} />
      <span aria-hidden="true"></span>
      <span class="sr">{t("Автопереключение сервера", "Auto-switch server")}</span>
    </label>
  </div>
</section>

<section class="card block">
  <h2>DNS</h2>
  <div class="field">
    <label for="dns-local">
      <span>{t("Для сайтов, которые открываются напрямую", "For sites that open directly")}</span>
      <span class="caption">{t("Обычный DNS. Российский резолвер отдаёт ближайшие узлы российских CDN.", "Plain DNS. A Russian resolver returns the nearest nodes of Russian CDNs.")}</span>
    </label>
    <select id="dns-local" value={choice.dns.local} onchange={(e) => (choice.dns = { ...choice.dns, local: e.currentTarget.value })}>
      {#each resolvers as r (r.id)}
        <option value={r.id}>{r.title} · {r.udp}</option>
      {/each}
    </select>
  </div>
  <div class="field">
    <label for="dns-remote">
      <span>{t("Для всего остального", "For everything else")}</span>
      <span class="caption">{t("Зашифрованный DoH внутри туннеля: провайдер не видит, какие сайты вы открываете.", "Encrypted DoH inside the tunnel: your ISP can't see which sites you open.")}</span>
    </label>
    <select id="dns-remote" value={choice.dns.remote} onchange={(e) => (choice.dns = { ...choice.dns, remote: e.currentTarget.value })}>
      {#each tunnelResolvers as r (r.id)}
        <option value={r.id}>{r.title} (DoH)</option>
      {/each}
    </select>
  </div>
  <p class="caption">{t("Какой DNS быстрее в вашей сети, подскажет «Проверка DNS» в разделе «Проверка».", "The “DNS check” in the “Check” section shows which DNS is faster on your network.")}</p>
</section>

<section class="card block">
  <h2>{t("Сети", "Networks")}</h2>
  <p class="muted intro">
    {t("KVT узнаёт сеть по роутеру и может сам включать VPN дома, выключать его в доверенной сети или менять режим.", "KVT recognizes a network by its router and can turn the VPN on at home, off on a trusted network, or change the mode.")}
  </p>

  <div class="here">
    <Icon name="wifi" size={16} />
    {#if here.network}
      <span>{t("Сейчас:", "Now:")} <strong>{here.network.label}</strong> <span class="caption">· {kinds[here.network.kind]}</span></span>
      {#if !known}
        <button class="btn" onclick={remember}>{t("Запомнить эту сеть", "Remember this network")}</button>
      {/if}
    {:else}
      <span class="muted">{t("Нет подключения к сети", "No network connection")}</span>
    {/if}
  </div>

  {#if choice.networks.length > 0}
    <ul class="profiles">
      {#each choice.networks as p (p.key)}
        <li class:current={p.key === here.network?.key}>
          <input
            class="name"
            aria-label={t("Название сети", "Network name")}
            value={p.name}
            maxlength="40"
            onchange={(e) => rename(p, e.currentTarget)}
          />
          <select
            aria-label={t("При подключении к сети", "When connecting to the network")}
            value={p.onJoin}
            onchange={(e) => update(p.key, { onJoin: e.currentTarget.value as OnJoin })}
          >
            {#each onJoinOptions as o (o.id)}
              <option value={o.id}>{o.label}</option>
            {/each}
          </select>
          <select
            aria-label={t("Режим в этой сети", "Mode on this network")}
            value={p.mode ?? ""}
            onchange={(e) => update(p.key, { mode: (e.currentTarget.value || null) as Mode | null })}
          >
            {#each modeOptions as o (o.id)}
              <option value={o.id}>{o.label}</option>
            {/each}
          </select>
          <button class="btn forget" aria-label={t(`Забыть сеть «${p.name}»`, `Forget network “${p.name}”`)} onclick={() => forget(p.key)}>{t("Забыть", "Forget")}</button>
        </li>
      {/each}
    </ul>
    <p class="caption">{t("Действие срабатывает, когда компьютер подключается к сети.", "The action fires when the computer connects to the network.")}</p>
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

  .row p,
  .intro {
    margin: var(--space-1) 0 0;
    max-width: var(--measure);
  }

  .caption {
    margin: 0;
  }

  .field {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
  }

  .field label {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .field select {
    flex: none;
    min-width: 220px;
  }

  .here {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 32px;
  }

  .here .btn {
    margin-left: auto;
  }

  .profiles {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .profiles li {
    display: grid;
    grid-template-columns: minmax(120px, 1fr) auto auto auto;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2);
    border: 1px solid var(--stroke);
    border-radius: var(--radius-s);
  }

  .profiles li.current {
    border-color: var(--accent);
  }

  .name {
    min-width: 0;
    height: 30px;
    padding: 0 var(--space-2);
    border: 1px solid transparent;
    border-radius: var(--radius-s);
    background: transparent;
    user-select: text;
  }

  .name:hover,
  .name:focus {
    border-color: var(--stroke);
    background: var(--surface);
  }

  @container (max-width: 620px) {
    .field {
      flex-direction: column;
      align-items: stretch;
    }

    .profiles li {
      grid-template-columns: 1fr;
    }
  }
</style>
