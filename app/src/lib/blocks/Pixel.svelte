<script lang="ts">
  import { cells, type Sprite } from "./pixels";

  // Пиксельный рисунок по карте: клетка — квадрат scale×scale, без сглаживания.
  let { sprite, scale = 2 }: { sprite: Sprite; scale?: number } = $props();
  const img = $derived(cells(sprite));
</script>

<svg
  class="pixel"
  viewBox="0 0 {img.w} {img.h}"
  width={img.w * scale}
  height={img.h * scale}
  shape-rendering="crispEdges"
  aria-hidden="true"
>
  {#each img.rects as r (r.x + "," + r.y)}
    <rect x={r.x} y={r.y} width="1.02" height="1.02" fill={r.fill} />
  {/each}
</svg>

<style>
  .pixel {
    display: block;
    flex: none;
  }
</style>
