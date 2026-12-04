<script lang="ts">
  import { toMeter } from './meter';

  /** A horizontal level meter. `rms` is linear 0..1 from the engine. */
  let { rms, label }: { rms: number; label: string } = $props();
  const v = $derived(toMeter(rms));
</script>

<div class="meter" role="meter" aria-label={label} aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(v * 100)}>
  <i style:width="{v * 100}%"></i>
</div>

<style>
  .meter { height: 8px; border-radius: 4px; background: var(--hairline); overflow: hidden; min-width: 120px; flex: 1; }
  i { display: block; height: 100%; border-radius: 4px; background: var(--ember); transition: width 60ms linear; }
</style>
