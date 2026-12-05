<script lang="ts">
  // «Только для игр»: zapret обходит DPI только для игровых серверов (IP-список Flowseal
  // и свои адреса), Discord, YouTube и сайты оставляет VPN или роутеру. Проверка и
  // подбор в этом режиме — по игровым платформам и хостингам (Rust, `CheckKind::Games`).
  import { untrack } from "svelte";
  import { t } from "../i18n";
  import { MAX_GAME_HOSTS, validGameHost, type ZapretChoice } from "../api";

  let { zapret = $bindable(), hybrid }: { zapret: ZapretChoice; hybrid: boolean } = $props();

  let text = $state("");
  let editing = $state(false);
  // Адреса могли смениться не здесь (импорт настроек): поле догоняет их, пока его не
  // правят. Только при смене самих адресов — иначе неверный ввод пропал бы вместе с ошибкой.
  let synced: string | null = null;
  $effect(() => {
    const joined = zapret.gameHosts.join("\n");
    if (joined === synced) return;
    synced = joined;
    untrack(() => {
      if (!editing) text = joined;
    });
  });

  /** «1.2.3.4:27015» и «host:port» — порт не нужен, zapret для игр берёт все порты выше 1024. */
  const withoutPort = (s: string) => {
    const m = /^([^:]+):\d{1,5}$/.exec(s);
    return m ? m[1]! : s;
  };
  const entries = $derived([
    ...new Set(
      text
        .split(/[\s,;]+/)
        .map((s) => withoutPort(s.trim().toLowerCase()))
        .filter(Boolean),
    ),
  ]);
  const invalid = $derived(entries.filter((e) => !validGameHost(e)));
  const tooMany = $derived(entries.length > MAX_GAME_HOSTS);

  function save() {
    editing = false;
    if (invalid.length > 0 || tooMany) return;
    if (entries.join("\n") !== zapret.gameHosts.join("\n")) zapret = { ...zapret, gameHosts: entries };
    text = entries.join("\n");
  }
</script>

<section class="card block">
  <div class="row">
    <div>
      <h2>{t("Только для игр", "Games only")}</h2>
      <p class="caption">
        {t("Когда YouTube и Discord уже работают (VPN на роутере), а игры не подключаются к серверам. Zapret трогает только адреса из IP-списка Flowseal и ваши серверы на портах выше 1024. Проверка и подбор — по игровым платформам, стратегия запоминается отдельно.", "When YouTube and Discord already work (VPN on the router) but games can't reach their servers. Zapret touches only addresses from Flowseal's IP list and your servers on ports above 1024. Checks and picking use game platforms; the strategy is remembered separately.")}
      </p>
    </div>
    <label class="switch">
      <input
        type="checkbox"
        role="switch"
        checked={zapret.gamesOnly}
        onchange={(e) => (zapret = { ...zapret, gamesOnly: e.currentTarget.checked })}
      />
      <span aria-hidden="true"></span><span class="sr">{t("Только для игр", "Games only")}</span>
    </label>
  </div>

  {#if zapret.gamesOnly && hybrid}
    <p class="note">
      {t("В «Гибриде» не действует: мимо VPN там идут только YouTube и Discord, игры — через VPN. Для игр выберите режим «Zapret».", "Doesn't apply in Hybrid: only YouTube and Discord bypass the VPN there, games go through it. For games, choose Zapret mode.")}
    </p>
  {/if}

  <div class="hosts">
    <label for="game-hosts">{t("Адреса серверов игр", "Game server addresses")}</label>
    <p class="caption">
      {t("IP, подсеть или домен — по одному в строке. Нужны, если серверов игры нет в списке Flowseal. Домены KVT разрешает при запуске zapret. Работают и без «Только для игр».", "IP, subnet or domain — one per line. Needed if the game's servers aren't on Flowseal's list. KVT resolves domains when zapret starts. They work without “Games only” too.")}
    </p>
    <textarea
      id="game-hosts"
      rows="3"
      spellcheck="false"
      placeholder={"203.0.113.10\n198.51.100.0/24\neu.game-servers.example"}
      bind:value={text}
      oninput={() => (editing = true)}
      onblur={save}
      aria-invalid={!editing && (invalid.length > 0 || tooMany)}
    ></textarea>
    {#if !editing && invalid.length > 0}
      <p class="error" role="alert">
        {t(`Не подходит: ${invalid.slice(0, 3).join(", ")}${invalid.length > 3 ? "…" : ""}. Нужен IP, подсеть или домен — адреса не сохранены.`, `Not valid: ${invalid.slice(0, 3).join(", ")}${invalid.length > 3 ? "…" : ""}. Use an IP, subnet or domain — addresses not saved.`)}
      </p>
    {:else if !editing && tooMany}
      <p class="error" role="alert">
        {t(`Больше ${MAX_GAME_HOSTS} адресов — сократите список или укажите подсети. Адреса не сохранены.`, `More than ${MAX_GAME_HOSTS} addresses — shorten the list or use subnets. Addresses not saved.`)}
      </p>
    {/if}
  </div>
</section>

<style>
  .block {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    padding: var(--space-5);
  }

  .row {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--space-6);
  }

  .row p,
  .hosts p {
    margin: var(--space-1) 0 0;
    max-width: var(--measure);
  }

  h2 {
    margin: 0;
  }

  .hosts {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .hosts p {
    margin: 0;
  }

  textarea {
    width: 100%;
    max-width: 520px;
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--stroke);
    border-bottom-color: var(--text-3);
    border-radius: var(--radius-s);
    background: var(--surface);
    font: 12px/18px var(--mono);
    resize: vertical;
    user-select: text;
    transition: border-color var(--dur-fast) var(--ease);
  }

  /* Как в Windows 11: снизу акцентная линия, высота поля не меняется. */
  textarea:focus {
    outline: none;
    border-bottom-color: var(--accent);
    box-shadow: inset 0 -1px 0 var(--accent);
  }

  textarea[aria-invalid="true"] {
    border-bottom-color: var(--danger);
  }

  .note {
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-left: 3px solid var(--warn);
    border-radius: var(--radius-s);
    background: var(--warn-subtle);
  }

  .error {
    color: var(--danger);
  }
</style>
