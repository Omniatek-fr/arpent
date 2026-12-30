<script lang="ts">
  /** `null`: the total is not known. */
  let { value, label }: { value: number | null; label: string } = $props();
</script>

<div class={['meter', { unknown: value === null }]} role="progressbar" aria-label={label} aria-valuemin="0" aria-valuemax="100" aria-valuenow={value === null ? undefined : Math.round(value * 100)}>
  <div style:width={value === null ? '100%' : `${value * 100}%`}></div>
</div>

<style>
  .meter { height: 6px; background: var(--line); overflow: hidden; }
  .meter div { height: 100%; background: var(--accent); }
  .unknown div { background: repeating-linear-gradient(90deg, var(--accent) 0 12px, transparent 12px 24px); background-size: 24px 100%; animation: slide 900ms linear infinite; }
  @keyframes slide { to { background-position: 24px 0; } }
</style>
