<script lang="ts" module>
  import type { SpriteName } from "./pixels";
  /** Значок темы «Блоки»; «hybrid» — щит и стена рядом (VPN плюс zapret). */
  export type PixelIconName = SpriteName | "hybrid";
</script>

<script lang="ts">
  import Pixel from "./Pixel.svelte";
  import { SPRITES } from "./pixels";

  let { name, scale = 2 }: { name: PixelIconName; scale?: number } = $props();
</script>

{#if name === "hybrid"}
  <span class="pair">
    <Pixel sprite={SPRITES.shield} {scale} />
    <Pixel sprite={SPRITES.wall} {scale} />
  </span>
{:else}
  <Pixel sprite={SPRITES[name]} {scale} />
{/if}

<style>
  .pair {
    display: inline-flex;
    flex: none;
    gap: 2px;
  }
</style>
