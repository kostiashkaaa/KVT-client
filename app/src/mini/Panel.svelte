<script lang="ts">
  import { fade } from "svelte/transition";
  import { inApp, onPanelShown, panelClose, panelReady } from "../lib/api";
  import Alerts from "./Alerts.svelte";
  import Footer from "./Footer.svelte";
  import ModeTiles from "./ModeTiles.svelte";
  import QuickChips from "./QuickChips.svelte";
  import ServerPick from "./ServerPick.svelte";
  import ServicesRow from "./ServicesRow.svelte";
  import StatusHeader from "./StatusHeader.svelte";
  import { panel, refresh, start, status } from "./store.svelte";

  /** Столько страница ждёт первые данные: дольше — окно показывается с каркасом. */
  const DATA_WAIT_MS = 300;
  /** Кадры в скрытом окне могут не идти (страницу считают невидимой): ждать их дольше
   *  этого незачем — окно показывается и так. */
  const PAINT_WAIT_MS = 60;
  /** Rust не прислал событие показа — панель проявляется сама, иначе она осталась бы
   *  невидимой. */
  const REVEAL_FALLBACK_MS = 500;

  $effect(() => start());

  const sv = $derived(status());
  const view = $derived(panel.view);
  /** Службы нет: настраивать нечего, остаётся «Запустить службу». */
  const down = $derived(panel.polled && panel.status === null);
  /** Режимы, сервер, сервисы и переключатели — пока есть что настраивать. */
  const settings = $derived(!down && !sv.blocked);

  let root = $state<HTMLElement | null>(null);

  // Окно показывается один раз — готовым: когда пришли данные и страница нарисована с
  // ними. Так нет ни каркаса, ни смены размера на глазах. Если данные не пришли за
  // `DATA_WAIT_MS` (служба отвечает долго), окно открывается с каркасом, а размер потом
  // поправляется.
  let gaveUp = $state(false);
  const ready = $derived((panel.polled && view !== null) || gaveUp);
  $effect(() => {
    const timer = setTimeout(() => (gaveUp = true), DATA_WAIT_MS);
    return () => clearTimeout(timer);
  });

  /** Два кадра подряд (или `PAINT_WAIT_MS`): после них страница точно нарисована. */
  function painted(): Promise<void> {
    return new Promise((resolve) => {
      const timer = setTimeout(resolve, PAINT_WAIT_MS);
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          clearTimeout(timer);
          resolve();
        }),
      );
    });
  }

  /** Доигрывает начатые анимации (проявление блоков, `in:fade`): показанное окно не
   *  должно играть их заново поверх своего появления. Бесконечные (пульс каркаса, кольцо
   *  подключения) не трогаем — `finish()` на них бросает. */
  function settle() {
    for (const animation of document.getAnimations()) {
      try {
        animation.finish();
      } catch {
        // Бесконечная анимация — пусть идёт.
      }
    }
  }

  // Высота зависит от состояния (плашка, список серверов, режим «Zapret»): сообщаем её
  // Rust при каждом изменении, он заново ставит окно у значка. Первое сообщение — и
  // повод показать окно, поэтому оно уходит, когда страница готова (`ready`) и
  // нарисована, а подписка на события Rust уже есть.
  let reported = 0;
  $effect(() => {
    const el = root;
    if (!el || !ready) return;
    let stopped = false;
    let observer: ResizeObserver | undefined;
    const report = () => {
      const height = Math.ceil(el.getBoundingClientRect().height);
      if (height === reported) return;
      reported = height;
      void panelReady(height);
    };
    void Promise.all([subscribed, painted()]).then(() => {
      if (stopped) return;
      settle();
      report();
      observer = new ResizeObserver(report);
      observer.observe(el);
      setTimeout(() => {
        if (!stopped && !revealed) reveal();
      }, REVEAL_FALLBACK_MS);
    });
    return () => {
      stopped = true;
      observer?.disconnect();
    };
  });

  // Появление панели — по событию Rust: он шлёт его при каждом показе окна. Проявляется
  // только первый показ. Повторный (окно живёт минуту после закрытия, страница не
  // монтируется заново) содержимое не трогает: скрытая страница кадров не рисует, и окно
  // сначала показало бы старый кадр — «погасить и проявить заново» вышло бы миганием.
  // Данные при этом читаются сразу, не дожидаясь опроса: они могли устареть.
  // `visibilitychange` не годится: окно скрывается, а WebView остаётся «видимым».
  let revealed = false;
  function reveal() {
    const el = root;
    if (!el) return;
    if (revealed) {
      void refresh();
      return;
    }
    revealed = true;
    el.classList.add("revealed");
  }
  const subscribed = onPanelShown(reveal);
  $effect(() => () => void subscribed.then((off) => off()));
  // Превью в браузере: окна нет — панель всплывает на месте, как только отрисована.
  $effect(() => {
    if (!inApp && root) reveal();
  });
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && void panelClose()} />

<div class="panel" class:framed={!inApp} bind:this={root} role="dialog" aria-label="KVT">
  {#if panel.polled && view}
    <div class="content" in:fade={{ duration: 150 }}>
      <StatusHeader {sv} {down} />
      <Alerts {sv} {down} />
      {#if settings}
        <ModeTiles />
        {#if view.mode !== "zapret"}<ServerPick />{/if}
        <ServicesRow />
        <QuickChips />
      {/if}
      <Footer />
    </div>
  {:else}
    <!-- Каркас — только если данные не пришли за 0,3 с: обычно окно открывается сразу с
         содержимым. По очертаниям — как готовая панель. -->
    <div class="skeleton" aria-hidden="true">
      <span class="sk status"></span>
      <span class="sk tiles"></span>
      <span class="sk server"></span>
      <span class="sk chips"></span>
    </div>
  {/if}
</div>

<style>
  /* Окно панели без рамки: подложку и скругление даёт система, страница заполняет окно.
     Подложка --panel: на Windows 11 под ней Acrylic и она прозрачная (флаг data-mica
     ставит Rust), карточки панели остаются плотными; на Windows 10 — как --surface. */
  :global(html),
  :global(body) {
    overflow: hidden;
    background: var(--panel);
  }

  .panel {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-4) var(--space-4) var(--space-2);
    background: var(--panel);
    /* Всплытие при первом показе окна: до него страница ждёт в скрытом окне (событие
       Rust). Рамка и Acrylic окна появляются сразу, поэтому подъём небольшой —
       содержимое не «ездит» внутри неподвижной рамки. */
    opacity: 0;
    transform: translateY(6px);
  }

  /* Класс вешает `reveal()` при показе окна — Svelte его в шаблоне не видит. */
  .panel:global(.revealed) {
    opacity: 1;
    transform: none;
    transition:
      opacity 160ms var(--ease),
      transform 160ms var(--ease);
  }

  .content {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .skeleton {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  /* Очертания готовой панели: строка статуса, плитки режимов, сервер, быстрые
     переключатели. Пульс — как индикатор «ждём», по очереди. */
  .sk {
    display: block;
    border-radius: var(--radius-m);
    background: var(--stroke);
    animation: kvt-pulse 1.2s ease-in-out infinite;
  }

  .sk:nth-child(2) {
    animation-delay: 150ms;
  }

  .sk:nth-child(3) {
    animation-delay: 300ms;
  }

  .sk:nth-child(4) {
    animation-delay: 450ms;
  }

  .sk.status {
    height: 48px;
  }

  .sk.tiles {
    height: 76px;
  }

  .sk.server {
    height: 48px;
  }

  .sk.chips {
    height: 32px;
  }

  /* В браузерном превью окна нет: панель рисуется карточкой, как в окошке Windows 11. */
  .panel.framed {
    width: 360px;
    margin: var(--space-6) auto;
    border: 1px solid var(--stroke);
    border-radius: 8px;
    box-shadow: 0 8px 32px rgb(0 0 0 / 0.32);
  }

  :global(html:has(.panel.framed)),
  :global(body:has(.panel.framed)) {
    overflow: auto;
    background: var(--bg);
  }
</style>
