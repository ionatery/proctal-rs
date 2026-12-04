<script lang="ts">
  let { label, hint = '', on, change }: { label: string; hint?: string; on: boolean; change: (v: boolean) => void } = $props();
</script>

<div class="row">
  <div class="row-text"><span>{label}</span>{#if hint}<small>{hint}</small>{/if}</div>
  <button type="button" class="switch" role="switch" aria-checked={on} aria-label={label} onclick={() => change(!on)}><i></i></button>
</div>
