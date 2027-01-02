<script lang="ts" generics="T extends string">
  interface ChoiceOption {
    value: T;
    label: string;
  }

  let {
    label,
    value,
    options,
    onchange,
    size = 'md',
  }: {
    label: string;
    value: T | null;
    options: readonly ChoiceOption[];
    onchange: (value: T) => void;
    size?: 'sm' | 'md';
  } = $props();
</script>

<div class="choice-group" role="group" aria-label={label} data-size={size}>
  {#each options as option (option.value)}
    <button type="button" aria-pressed={value === option.value} onclick={() => onchange(option.value)}>
      <span class="choice-mark" aria-hidden="true">✓</span>
      <span>{option.label}</span>
    </button>
  {/each}
</div>

<style>
  .choice-group {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }

  .choice-group button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    background: var(--card);
    border: 1px solid var(--border);
    color: var(--text-dim);
    border-radius: 7px;
    padding: 6px 12px;
    font-size: 12px;
    line-height: 1.2;
    cursor: pointer;
    transition:
      background-color 0.15s,
      border-color 0.15s,
      color 0.15s;
  }

  .choice-group[data-size='sm'] button {
    background: var(--card2);
    border-radius: 6px;
    padding: 3px 9px;
    font-size: 11px;
  }

  .choice-group button:hover:not([aria-pressed='true']) {
    background: var(--card2);
    color: var(--text);
    border-color: var(--choice-selected-border);
  }

  .choice-mark {
    display: inline-block;
    width: 0.85em;
    margin-right: 0.35em;
    text-align: center;
    color: var(--choice-selected-mark);
    font-weight: 700;
    visibility: hidden;
  }

  .choice-group button[aria-pressed='true'] {
    background: var(--choice-selected-bg);
    border-color: var(--choice-selected-border);
    color: var(--choice-selected-text);
    font-weight: 600;
  }

  .choice-group button[aria-pressed='true'] .choice-mark {
    visibility: visible;
  }

  .choice-group button:focus-visible {
    outline: 2px solid var(--choice-focus-ring);
    outline-offset: 2px;
  }
</style>
