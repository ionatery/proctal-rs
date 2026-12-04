<script lang="ts">
  import Icon from '../design/Icon.svelte';
  import { dismissToast, toasts } from './toast.svelte';
</script>

<div class="toasts" role="status" aria-live="polite">
  {#each toasts.items as t (t.id)}
    <button type="button" class="toast" data-kind={t.kind} data-leaving={t.leaving ? '' : undefined} onclick={() => dismissToast(t.id)}>
      <Icon name={t.kind === 'ok' ? 'check' : 'stop'} size={14} />{t.text}
    </button>
  {/each}
</div>
