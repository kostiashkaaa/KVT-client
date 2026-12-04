<script lang="ts">
  import Pixel from "./Pixel.svelte";
  import { ORB_GREEN, ORB_MAP } from "./pixels";

  // Сфера опыта вместо круглой кнопки: выключено — маленькая и серая, идёт
  // подключение — растёт и наливается цветом, подключено — большая, зелёная, парит
  // и искрится. Нет данных — жёлтая, kill switch держит интернет — красная.
  let { power, scale = 5 }: { power: string; scale?: number } = $props();
  const state = $derived(power.split(" "));
  const sparks = [
    [10, 18, 0],
    [82, 13, 0.5],
    [87, 68, 0.9],
    [13, 76, 0.3],
    [47, 3, 1.1],
  ] as const;
</script>

<span
  class="orb"
  class:on={state.includes("on")}
  class:pending={state.includes("pending")}
  class:warn={state.includes("warn")}
  class:danger={state.includes("danger")}
  aria-hidden="true"
>
  <span class="ball"><Pixel sprite={{ map: ORB_MAP, colors: ORB_GREEN }} {scale} /></span>
  {#if state.includes("on") && !state.includes("warn") && !state.includes("danger")}
    {#each sparks as [left, top, delay] (left)}
      <i class="spark" style:left="{left}%" style:top="{top}%" style:animation-delay="{delay}s"></i>
    {/each}
  {/if}
</span>

<style>
  .orb {
    position: relative;
    display: grid;
    place-items: center;
    pointer-events: none;
  }

  .ball {
    display: block;
    transform: scale(0.6);
    filter: grayscale(1) brightness(1.05);
    transition:
      transform 300ms cubic-bezier(0.2, 0.8, 0.2, 1),
      filter 300ms ease;
  }

  /* Наведение на выключенную — сфера чуть подрастает: «нажми меня». */
  :global(button:hover:not(:disabled)) > .orb:not(.on):not(.pending) .ball {
    transform: scale(0.7);
    filter: grayscale(0.6) brightness(1.1);
  }

  .pending .ball {
    animation: orb-grow 1.1s steps(5) infinite;
  }

  .on .ball {
    transform: none;
    filter: none;
    animation:
      orb-bob 1.8s ease-in-out infinite,
      orb-glow 1.2s steps(2) infinite;
  }

  .on.warn .ball {
    filter: hue-rotate(-45deg) saturate(1.3);
    animation: none;
  }

  .on.danger .ball {
    filter: hue-rotate(-95deg) saturate(1.6);
    animation: none;
  }

  @keyframes orb-grow {
    from {
      transform: scale(0.55);
      filter: grayscale(1);
    }
    to {
      transform: scale(1);
      filter: grayscale(0);
    }
  }

  @keyframes orb-bob {
    50% {
      transform: translateY(-4px);
    }
  }

  @keyframes orb-glow {
    0%,
    100% {
      filter: drop-shadow(0 0 6px rgb(150 240 60 / 0.5));
    }
    50% {
      filter: hue-rotate(-28deg) brightness(1.08) drop-shadow(0 0 12px rgb(210 255 90 / 0.75));
    }
  }

  .spark {
    position: absolute;
    width: 4px;
    height: 4px;
    background: #eaffb0;
    animation: orb-spark 1.4s steps(2) infinite;
  }

  @keyframes orb-spark {
    50% {
      opacity: 0;
    }
  }

  /* Без анимаций Windows: подключение всё равно видно — сфера медленно растёт. */
  @media (prefers-reduced-motion: reduce) {
    .pending .ball {
      animation: orb-grow 2.2s steps(5) infinite !important;
    }
  }
</style>
