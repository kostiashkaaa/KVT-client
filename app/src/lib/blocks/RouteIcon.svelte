<script lang="ts">
  import type { ServiceVia } from "../api";
  import { blocks } from "../theme.svelte";
  import Pixel from "./Pixel.svelte";
  import { SPRITES, type SpriteName } from "./pixels";

  // Путь трафика сервиса в теме «Блоки»: щит — VPN, стена со стрелкой — zapret,
  // травяной блок — напрямую. У прокси и «закрыт» значка нет — хватает подписи.
  let { via }: { via: ServiceVia } = $props();
  const ICONS: Partial<Record<ServiceVia, SpriteName>> = { vpn: "shield", zapret: "wall", direct: "grass" };
  const name = $derived(blocks() ? ICONS[via] : undefined);
</script>

{#if name}
  <span class="route-icon"><Pixel sprite={SPRITES[name]} scale={name === "grass" ? 1.5 : 1.2} /></span>
{/if}

<style>
  .route-icon {
    display: inline-flex;
    vertical-align: -2px;
    margin-right: 4px;
  }
</style>
