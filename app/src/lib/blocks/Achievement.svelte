<script lang="ts">
  import { t } from "../i18n";
  import { conn, isActive } from "../connectionStore.svelte";
  import { selectedServer } from "../subscriptionsStore.svelte";
  import { blocks, theme } from "../theme.svelte";
  import Pixel from "./Pixel.svelte";
  import { ORB_GREEN, ORB_MAP } from "./pixels";
  import { chime } from "./chime";

  // Тема «Блоки»: при подключении сверху выезжает «Достижение получено!» и звучит
  // перезвон (выключается в «Настройках»). Только на переход «не подключено →
  // подключено»: открытое при работающем VPN окно молчит.

  let shown = $state(false);
  let text = $state("");
  /** Прошлое состояние; null — служба ещё не ответила ни разу. */
  let was: boolean | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;

  $effect(() => {
    // Переподключение (смена сервера, режима, автосмена) идёт через «подключение»:
    // его не запоминаем, иначе каждое переподключение праздновалось бы заново.
    if (!conn.polled || conn.status?.state === "connecting") return;
    const now = isActive(conn.status);
    const before = was;
    was = now;
    if (!now || before !== false || !blocks()) return;
    const server = selectedServer();
    text =
      conn.status?.state === "zapret"
        ? t("Zapret включён", "Zapret is on")
        : server
          ? t(`Подключено: ${server.name}`, `Connected: ${server.name}`)
          : t("Подключено", "Connected");
    shown = true;
    if (theme.sound) chime();
    clearTimeout(timer);
    timer = setTimeout(() => (shown = false), 4200);
  });

  $effect(() => () => clearTimeout(timer));
</script>

<!-- Заголовок статуса и так объявляет подключение диктору: тост — только для глаз. -->
<div class="ach" class:shown aria-hidden="true">
  <span class="slot"><Pixel sprite={{ map: ORB_MAP, colors: ORB_GREEN }} scale={2} /></span>
  <span class="text">
    <b>{t("Достижение получено!", "Advancement made!")}</b>
    <span>{text}</span>
  </span>
</div>

<style>
  .ach {
    position: fixed;
    top: 12px;
    right: 16px;
    z-index: 60;
    display: flex;
    align-items: center;
    gap: 12px;
    width: 280px;
    padding: 10px 12px;
    background: #212121;
    border: 2px solid #000;
    box-shadow:
      inset 2px 2px 0 #555,
      inset -2px -2px 0 #0b0b0b,
      4px 4px 0 rgb(0 0 0 / 0.4);
    pointer-events: none;
    transform: translateY(calc(-100% - 20px));
    transition: transform 450ms cubic-bezier(0.2, 0.8, 0.2, 1);
  }

  .ach.shown {
    transform: none;
  }

  .slot {
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    height: 40px;
    background: #8b8b8b;
    border: 2px solid #000;
    box-shadow:
      inset 2px 2px 0 #fff6,
      inset -2px -2px 0 #0006;
  }

  .text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  b {
    color: #ffff55;
    font: 9px/14px var(--blk-pixel, var(--font));
    text-shadow: 2px 2px 0 #3f3f15;
  }

  .text span {
    overflow: hidden;
    color: #fff;
    font-size: 12px;
    font-weight: 600;
    line-height: 16px;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  /* Высокая контрастность: системные цвета вместо своих. */
  @media (forced-colors: active) {
    .ach {
      border-color: CanvasText;
      background: Canvas;
    }
    b,
    .text span {
      color: CanvasText;
    }
  }
</style>
