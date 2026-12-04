<script lang="ts">
  import { lang, t, type LangChoice } from "../i18n";
  import { setBlocksSound, setTheme, theme, type ThemeChoice } from "../theme.svelte";
  import { choice } from "../choiceStore.svelte";
  import {
    autostartState,
    exportSettings,
    getLanguage,
    importSettings,
    setAutostart,
    setLanguage,
    type AutostartState,
  } from "../api";

  // Автозапуск хранится в реестре Windows: его можно выключить и в «Диспетчере задач».
  let autostartNow = $state<AutostartState>("off");
  const autostart = $derived(autostartNow === "on");
  let autostartError = $state<string | null>(null);
  $effect(() => {
    void autostartState()
      .then((v) => (autostartNow = v))
      .catch(() => (autostartNow = "off"));
  });
  async function toggleAutostart(input: HTMLInputElement) {
    autostartError = null;
    try {
      await setAutostart(input.checked);
    } catch (e) {
      autostartError = String(e);
    }
    // Источник правды — реестр. Переключатель ставим и сам: если значение не
    // изменилось (запись не удалась), Svelte его не перерисует.
    autostartNow = await autostartState().catch(() => (input.checked ? "off" : "on"));
    input.checked = autostart;
  }

  const themes: { id: ThemeChoice; label: string }[] = [
    { id: "auto", label: t("Как в Windows", "Same as Windows") },
    { id: "light", label: t("Светлая", "Light") },
    { id: "dark", label: t("Тёмная", "Dark") },
    { id: "blocks", label: t("Блоки", "Blocks") },
  ];

  // Язык: названия языков — на самих языках, чтобы найти свой в любом интерфейсе.
  const languages: { id: LangChoice; label: string }[] = [
    { id: "auto", label: t("Как в Windows", "Same as Windows") },
    { id: "ru", label: "Русский" },
    { id: "en", label: "English" },
  ];
  let langChoice = $state<LangChoice>("auto");
  let langError = $state<string | null>(null);
  void getLanguage()
    .then((info) => (langChoice = info.choice))
    .catch(() => {});

  /** Трей и уведомления меняют язык сразу; окно перезагружается и остаётся на этой вкладке. */
  async function pickLanguage(picked: LangChoice) {
    if (picked === langChoice) return;
    const prev = langChoice;
    langChoice = picked;
    langError = null;
    try {
      const info = await setLanguage(picked);
      if (info.lang !== lang()) {
        try {
          sessionStorage.setItem("kvt.page", "settings");
          sessionStorage.setItem("kvt.settingsTab", "app");
        } catch {
          // Без хранилища окно откроется на главной — не страшно.
        }
        location.reload();
      }
    } catch (e) {
      langChoice = prev;
      langError = String(e);
    }
  }

  let transferBusy = $state(false);
  let transferNote = $state<{ text: string; error: boolean } | null>(null);

  async function doExport() {
    transferBusy = true;
    transferNote = null;
    try {
      if (await exportSettings()) {
        transferNote = { text: t("Настройки сохранены.", "Settings saved."), error: false };
      }
    } catch (e) {
      transferNote = { text: e instanceof Error ? e.message : String(e), error: true };
    } finally {
      transferBusy = false;
    }
  }

  async function doImport() {
    transferBusy = true;
    transferNote = null;
    try {
      const lost = await importSettings();
      if (lost !== null) {
        transferNote = {
          text: lost.length
            ? t(`Настройки загружены (пропущено: ${lost.join(", ")}).`, `Settings imported (skipped: ${lost.join(", ")}).`)
            : t("Настройки и правила маршрутизации загружены.", "Settings and routing rules imported."),
          error: false,
        };
      }
    } catch (e) {
      transferNote = { text: e instanceof Error ? e.message : String(e), error: true };
    } finally {
      transferBusy = false;
    }
  }
</script>

<section class="card block">
  <h2>{t("Работа в фоне", "Background")}</h2>
  <div class="row">
    <div>
      <h3>{t("Запускать вместе с Windows", "Start with Windows")}</h3>
      <p class="muted">{t("KVT стартует свёрнутым в трей — окно не появляется.", "KVT starts minimized to the tray — no window appears.")}</p>
    </div>
    <label class="switch">
      <input
        type="checkbox"
        role="switch"
        checked={autostart}
        onchange={(e) => void toggleAutostart(e.currentTarget)}
      />
      <span aria-hidden="true"></span>
      <span class="sr">{t("Запускать вместе с Windows", "Start with Windows")}</span>
    </label>
  </div>
  {#if autostartError}
    <p class="caption error-text">{autostartError}</p>
  {:else if autostartNow === "blocked"}
    <p class="caption error-text">
      {t("Автозапуск KVT выключен в Windows («Диспетчер задач» → «Автозагрузка»). Включите переключатель — запрет снимется.", "KVT autostart is disabled in Windows (Task Manager → Startup apps). Turn the switch on to lift the block.")}
    </p>
  {:else if autostartNow === "other"}
    <p class="caption error-text">
      {t("В автозагрузке другая копия KVT. Включите переключатель, чтобы при входе в Windows запускалась эта.", "Another copy of KVT is in autostart. Turn the switch on so this one starts when you sign in to Windows.")}
    </p>
  {/if}
  <div class="row">
    <div>
      <h3>{t("Подключаться при запуске", "Connect on startup")}</h3>
      <p class="muted">{t("К выбранному серверу, в выбранном режиме — как кнопка «Подключить».", "To the selected server, in the selected mode — like the “Connect” button.")}</p>
    </div>
    <label class="switch">
      <input type="checkbox" role="switch" bind:checked={choice.connectOnStart} />
      <span aria-hidden="true"></span>
      <span class="sr">{t("Подключаться при запуске", "Connect on startup")}</span>
    </label>
  </div>
  <div class="row">
    <div>
      <h3>{t("Уведомления Windows", "Windows notifications")}</h3>
      <p class="muted">
        {t("Пока окно закрыто: сервер заменён, соединение прервано, zapret перестал справляться. Без звука. Когда окно открыто, сообщения видны в нём.", "While the window is closed: server switched, connection lost, zapret stopped working. No sound. When the window is open, messages appear in it.")}
      </p>
    </div>
    <label class="switch">
      <input type="checkbox" role="switch" bind:checked={choice.notifications} />
      <span aria-hidden="true"></span>
      <span class="sr">{t("Уведомления Windows", "Windows notifications")}</span>
    </label>
  </div>
  <div class="row">
    <div>
      <h3>{t("Мини-панель в трее", "Tray mini-panel")}</h3>
      <p class="muted">{t("Мини-панель у значка в трее. Выключена — клик по значку открывает окно.", "A mini-panel by the tray icon. When off, clicking the icon opens the window.")}</p>
    </div>
    <label class="switch">
      <input type="checkbox" role="switch" bind:checked={choice.miniPanel} />
      <span aria-hidden="true"></span>
      <span class="sr">{t("Мини-панель в трее", "Tray mini-panel")}</span>
    </label>
  </div>
</section>

<section class="card block">
  <div class="field">
    <div class="label">
      <h2 id="theme-title">{t("Тема", "Theme")}</h2>
      <span class="caption">{t("«Как в Windows» и «Блоки» следуют за системой.", "“Same as Windows” and “Blocks” follow the system.")}</span>
    </div>
    <div class="segmented" role="radiogroup" aria-labelledby="theme-title">
      {#each themes as opt (opt.id)}
        <label class:checked={theme.choice === opt.id}>
          <input
            type="radio"
            name="theme"
            value={opt.id}
            checked={theme.choice === opt.id}
            onchange={() => setTheme(opt.id)}
          />
          {opt.label}
        </label>
      {/each}
    </div>
  </div>
  {#if theme.choice === "blocks" && !theme.pickme}
    <div class="row">
      <div>
        <h3>{t("Звук достижения", "Advancement sound")}</h3>
        <p class="muted">{t("Короткий перезвон, когда KVT подключился.", "A short chime when KVT connects.")}</p>
      </div>
      <label class="switch">
        <input
          type="checkbox"
          role="switch"
          checked={theme.sound}
          onchange={(e) => setBlocksSound(e.currentTarget.checked)}
        />
        <span aria-hidden="true"></span>
        <span class="sr">{t("Звук достижения", "Advancement sound")}</span>
      </label>
    </div>
  {/if}
</section>

<section class="card block">
  <div class="field">
    <div class="label">
      <h2 id="lang-title">{t("Язык", "Language")}</h2>
      <span class="caption">{t("Окно перезапустится на выбранном языке.", "The window will reload in the chosen language.")}</span>
    </div>
    <div class="segmented" role="radiogroup" aria-labelledby="lang-title">
      {#each languages as opt (opt.id)}
        <label class:checked={langChoice === opt.id}>
          <input
            type="radio"
            name="language"
            value={opt.id}
            checked={langChoice === opt.id}
            onchange={() => void pickLanguage(opt.id)}
          />
          {opt.label}
        </label>
      {/each}
    </div>
  </div>
  {#if langError}
    <p class="caption error-text">{langError}</p>
  {/if}
</section>

<section class="card block">
  <h2>{t("Перенос настроек", "Settings backup")}</h2>
  <p class="muted intro">
    {t("Сохраняет правила маршрутизации («Свои сайты», списки), DNS, профили сетей и параметры zapret в файл JSON. Подписки и ключи серверов не выгружаются.", "Saves routing rules (Custom sites, lists), DNS, network profiles and zapret options to a JSON file. Subscriptions and server keys aren't exported.")}
  </p>
  <div class="actions">
    <button class="btn" disabled={transferBusy} onclick={() => void doExport()}>{t("Экспорт настроек…", "Export settings…")}</button>
    <button class="btn" disabled={transferBusy} onclick={() => void doImport()}>{t("Импорт настроек…", "Import settings…")}</button>
  </div>
  {#if transferNote}
    <p class="caption" class:error-text={transferNote.error}>{transferNote.text}</p>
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

  .field {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
  }

  .label {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  /* Три варианта в одну полосу, как выбор режима на главной. */
  .segmented {
    display: flex;
    flex: none;
    padding: 2px;
    border: 1px solid var(--stroke);
    border-radius: var(--radius-s);
    background: var(--bg);
  }

  .segmented label {
    position: relative;
    padding: 4px var(--space-3);
    border-radius: 3px;
    color: var(--text-2);
    white-space: nowrap;
    cursor: pointer;
    transition:
      background-color var(--dur-fast) var(--ease),
      color var(--dur-fast) var(--ease);
  }

  .segmented label:hover {
    color: var(--text);
  }

  .segmented label.checked {
    background: var(--surface);
    color: var(--text);
    box-shadow: var(--shadow-card), 0 0 0 1px var(--stroke);
  }

  .segmented input {
    position: absolute;
    inset: 0;
    margin: 0;
    opacity: 0;
    cursor: pointer;
  }

  .segmented label:has(input:focus-visible) {
    box-shadow: var(--focus);
  }

  /* Высота строки как у h2: переключатель справа встаёт по центру заголовка. */
  h3 {
    font-size: 14px;
    line-height: 22px;
  }

  .error-text {
    color: var(--danger);
  }

  .intro {
    margin: 0;
    max-width: var(--measure);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  @container (max-width: 620px) {
    .field {
      flex-direction: column;
      align-items: stretch;
    }
  }
</style>
