<script lang="ts">
  import { icons, type IconName } from '../lib/icons';
  let { name, size = 16 }: { name: IconName; size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 16 16" aria-hidden="true"><path d={icons[name]} /></svg>

<style>
  svg { flex: none; display: block; fill: none; stroke: currentColor; stroke-width: 1.4; stroke-linecap: square; stroke-linejoin: miter; }
</style>
