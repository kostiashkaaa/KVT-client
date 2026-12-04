<script lang="ts">
  import { kvtCubeUrl } from "./textures";

  // Знак KVT в теме «Блоки»: травяной блок с буквами K, V, T на трёх гранях.
  let { scale = 1 }: { scale?: number } = $props();
  const src = $derived(kvtCubeUrl(scale));
</script>

{#if src}
  <img class="kvt-cube" {src} width={Math.round(32 * scale)} height={Math.round(35 * scale)} alt="KVT" />
{/if}

<style>
  .kvt-cube {
    display: block;
    flex: none;
    image-rendering: pixelated;
  }
</style>
