<script lang="ts">
  import { translate } from './i18n';
  import { normalizeVersion, type UpdatePrompt } from './update';

  interface Props {
    prompt: UpdatePrompt;
    lang: 'zh' | 'en';
    onInstall: () => void;
    onIgnore: () => void;
    onDismiss: () => void;
  }

  let { prompt, lang, onInstall, onIgnore, onDismiss }: Props = $props();
  const t = $derived((s: string, params?: Record<string, string | number>) => translate(lang, s, params));
</script>

{#if prompt.phase !== 'hidden'}
  <div class="update-toast" role="status">
    <div class="title">{t('发现新版本')} v{normalizeVersion(prompt.version)}</div>
    {#if prompt.phase === 'available' && prompt.notes}
      <div class="notes">{prompt.notes}</div>
    {/if}
    {#if prompt.phase === 'installing'}
      <div class="notes">{t('正在下载安装更新…')}</div>
    {/if}
    {#if prompt.phase === 'failed'}
      <div class="notes error">{t('更新失败')}: {prompt.message}</div>
    {/if}
    <div class="actions">
      {#if prompt.phase === 'available'}
        <button class="primary" onclick={onInstall}>{t('开始更新')}</button>
        <button onclick={onIgnore}>{t('忽略更新')}</button>
      {:else if prompt.phase === 'failed'}
        <button class="primary" onclick={onInstall}>{t('重试')}</button>
      {/if}
      {#if prompt.phase !== 'installing'}
        <button class="close" onclick={onDismiss} aria-label="关闭">×</button>
      {/if}
    </div>
  </div>
{/if}

<style>
  .update-toast {
    position: fixed;
    right: 20px;
    bottom: 44px;
    z-index: 1000;
    width: 320px;
    padding: 14px 16px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--card);
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.28);
    font-size: 13px;
  }

  .title {
    font-weight: 600;
    margin-bottom: 6px;
  }

  .notes {
    color: var(--text-dim);
    line-height: 1.5;
    max-height: 96px;
    overflow: auto;
    white-space: pre-wrap;
    word-break: break-word;
  }

  .notes.error {
    color: var(--danger);
  }

  .actions {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 12px;
  }

  .actions button {
    border: 1px solid var(--border);
    border-radius: 6px;
    background: transparent;
    color: var(--text);
    padding: 5px 12px;
    cursor: pointer;
    font-size: 12px;
  }

  .actions button.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }

  .actions button:disabled {
    opacity: 0.6;
    cursor: default;
  }

  .actions button.close {
    margin-left: auto;
    border: none;
    padding: 2px 8px;
    font-size: 18px;
    color: var(--text-dim);
  }
</style>
