<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import Dashboard from './Dashboard.svelte';
  import TimelineView from './TimelineView.svelte';
  import CalendarView from './CalendarView.svelte';
  import CompareView from './CompareView.svelte';
  import SettingsView from './SettingsView.svelte';
  import { api, fmtDuration, stateLabel, type LiveStatus } from './lib/api';
  import { lang, translate } from './lib/i18n';
  import { errCode, errText } from './lib/errors';
  import UpdateToast from './lib/UpdateToast.svelte';
  import { shouldPrompt, normalizeVersion, type UpdatePrompt } from './lib/update';

  let view = $state<'dashboard' | 'timeline' | 'calendar' | 'compare' | 'settings'>('dashboard');
  let live = $state<LiveStatus | null>(null);
  let version = $state('');
  let paused = $state(false);
  let widgetVisible = $state(false);
  let focusDate = $state<string | null>(null);
  let restTip = $state(false);
  let restTimer: ReturnType<typeof setTimeout> | undefined;
  // 监控线程单轮采样崩溃：后端已捕获并继续，这里只让用户知道发生过
  let monitorTip = $state(false);
  // 备份恢复 / 清空数据后自增，重挂载数据视图以重新拉数据
  let dataEpoch = $state(0);
  // 自动更新提示：启动时检查一次，忽略的版本记进设置。
  let updatePrompt = $state<UpdatePrompt>({ phase: 'hidden' });
  let ignoredUpdateVersion = $state('');
  let handledVersions = new Set<string>();

  const t = $derived((s: string, params?: Record<string, string | number>) => translate($lang, s, params));

  $effect(() => {
    api.getVersion().then((v) => (version = v));
    api.getSettings().then((s) => {
      applyTheme(s.theme);
      widgetVisible = s.show_floating_widget;
      lang.set(s.language === 'en' ? 'en' : 'zh');
      ignoredUpdateVersion = s.ignored_update_version ?? '';
      checkUpdateOnStart();
    });
    const un1 = listen<LiveStatus>('usage://tick', (e) => {
      live = e.payload;
      paused = e.payload.state === 'Paused';
    });
    const un2 = listen<string>('ui://navigate', (e) => {
      view = (e.payload as typeof view) ?? 'dashboard';
    });
    const un3 = listen<{ theme?: string; language?: string }>('app://settings', (e) => {
      applyTheme(e.payload?.theme);
      lang.set(e.payload?.language === 'en' ? 'en' : 'zh');
      // 分类 / 别名等设置变化会影响排行数据，重挂载数据视图重新拉取
      dataEpoch += 1;
    });
    const un4 = listen('ui://rest', () => {
      restTip = true;
      clearTimeout(restTimer);
      restTimer = setTimeout(() => (restTip = false), 30_000);
    });
    // 悬浮窗显示状态（顶栏按钮 / 托盘 / 悬浮窗自身关闭都会同步）
    const un5 = listen<boolean>('widget://visibility', (e) => {
      widgetVisible = e.payload === true;
    });
    const un6 = listen('app://data', () => {
      dataEpoch += 1;
    });
    const un7 = listen('monitor://panicked', () => {
      monitorTip = true;
    });
    // 禁用 WebView 默认右键菜单（排行右键分类等自定义菜单不受影响）
    const prevent = (e: Event) => e.preventDefault();
    window.addEventListener('contextmenu', prevent);
    return () => {
      un1.then((f) => f());
      un2.then((f) => f());
      un3.then((f) => f());
      un4.then((f) => f());
      un5.then((f) => f());
      un6.then((f) => f());
      un7.then((f) => f());
      window.removeEventListener('contextmenu', prevent);
    };
  });

  function applyTheme(theme?: string) {
    document.documentElement.classList.toggle('theme-light', theme === 'light');
  }

  function onPickDate(date: string) {
    focusDate = date;
    view = 'dashboard';
  }

  // 日历选中的日期只消费一次：Dashboard 应用后立刻清空，
  // 否则 from/to 会被永久钉在那一天，重新进入也回不到今天。
  function consumeFocusDate() {
    focusDate = null;
  }

  async function togglePause() {
    paused = !paused;
    await api.setPaused(paused);
  }

  async function toggleWidget() {
    widgetVisible = await api.toggleWidget();
  }

  // 启动约 5 秒后静默检查一次更新：失败直接忽略，不打扰用户。
  async function checkUpdateOnStart() {
    await new Promise((resolve) => setTimeout(resolve, 5000));
    try {
      const info = await api.checkUpdate();
      if (!info) return;
      const candidate = normalizeVersion(info.version);
      if (handledVersions.has(candidate)) return;
      const current = normalizeVersion(await api.getVersion());
      if (!shouldPrompt({ version: candidate }, current, normalizeVersion(ignoredUpdateVersion))) return;
      handledVersions.add(candidate);
      updatePrompt = { phase: 'available', version: candidate, notes: info.notes };
    } catch {
      // 网络不通或 endpoint 异常：静默，设置页仍可手动检查。
    }
  }

  async function ignoreUpdate() {
    if (updatePrompt.phase !== 'available') return;
    const version = updatePrompt.version;
    ignoredUpdateVersion = version;
    updatePrompt = { phase: 'hidden' };
    try {
      const settings = await api.getSettings();
      await api.saveSettings({ ...settings, ignored_update_version: version });
    } catch {
      // 写盘失败不阻塞本次会话；下次启动仍按旧值判断。
    }
  }

  async function installUpdate() {
    if (updatePrompt.phase !== 'available' && updatePrompt.phase !== 'failed') return;
    const version = updatePrompt.version;
    updatePrompt = { phase: 'installing', version };
    try {
      await api.installUpdate();
    } catch (e) {
      // 正常路径安装器会退出应用；只有失败才回到这里。
      if (errCode(e) === 'update-latest') {
        updatePrompt = { phase: 'hidden' };
      } else {
        updatePrompt = { phase: 'failed', version, message: errText(e) };
      }
    }
  }

  function dismissUpdate() {
    updatePrompt = { phase: 'hidden' };
  }
</script>

<div class="app">
  <header>
    <div class="brand">
      <span class="logo">⏱</span>
      <span>{t('软件使用时间统计')}</span>
    </div>
    <div class="live">
      {#if live}
        <span class="dot {live.state.toLowerCase()}"></span>
        <span>{stateLabel(live.state, $lang)}</span>
        <span class="sep">·</span>
        <span>{t('今日')} {fmtDuration(live.today_total_seconds)}</span>
      {/if}
    </div>
    <nav>
      <button class:active={widgetVisible} onclick={toggleWidget}>{t('悬浮窗')}</button>
      <button class:active={view === 'dashboard'} onclick={() => (view = 'dashboard')}>{t('仪表盘')}</button>
      <button class:active={view === 'timeline'} onclick={() => (view = 'timeline')}>{t('时间线')}</button>
      <button class:active={view === 'calendar'} onclick={() => (view = 'calendar')}>{t('日历')}</button>
      <button class:active={view === 'compare'} onclick={() => (view = 'compare')}>{t('对比')}</button>
      <button class:active={view === 'settings'} onclick={() => (view = 'settings')}>{t('设置')}</button>
      <button onclick={togglePause}>{paused ? t('恢复监控') : t('暂停监控')}</button>
    </nav>
  </header>

  {#if restTip}
    <div class="rest-banner">
      ⏸ {t('已连续使用较久，建议起身休息一下')}
      <button onclick={() => (restTip = false)}>{t('知道了')}</button>
    </div>
  {/if}

  {#if monitorTip}
    <div class="rest-banner">
      ⚠ {t('监控遇到异常，已自动恢复')}
      <button onclick={() => (monitorTip = false)}>{t('知道了')}</button>
    </div>
  {/if}

  <main>
    {#if view === 'settings'}
      <SettingsView />
    {:else}
      {#key dataEpoch}
        {#if view === 'dashboard'}
          <Dashboard {focusDate} onConsume={consumeFocusDate} />
        {:else if view === 'timeline'}
          <TimelineView initialDate={focusDate ?? undefined} />
        {:else if view === 'calendar'}
          <CalendarView onPick={(d) => onPickDate(d)} />
        {:else if view === 'compare'}
          <CompareView />
        {/if}
      {/key}
    {/if}
  </main>

  <footer>v{version} · {t('仅统计前台活跃时间')} · {t('数据保存在本地')}</footer>
</div>

<UpdateToast
  prompt={updatePrompt}
  lang={$lang}
  onInstall={installUpdate}
  onIgnore={ignoreUpdate}
  onDismiss={dismissUpdate}
/>

<style>
  .app {
    height: 100vh;
    display: flex;
    flex-direction: column;
    /* 半透明底让 Mica/亚克力背板透出 */
    background: color-mix(in srgb, var(--bg) 84%, transparent);
  }

  header {
    display: flex;
    align-items: center;
    gap: 18px;
    padding: 12px 18px;
    border-bottom: 1px solid var(--border);
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 15px;
    font-weight: 600;
  }

  .logo {
    font-size: 18px;
  }

  .live {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-dim);
    font-size: 13px;
  }

  .sep {
    opacity: 0.5;
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--ok);
  }

  .dot.idle {
    background: var(--warn);
  }

  .dot.locked,
  .dot.suspended,
  .dot.paused {
    background: var(--danger);
  }

  nav {
    margin-left: auto;
    display: flex;
    gap: 8px;
  }

  nav button {
    background: var(--card);
    color: var(--text-dim);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 7px 16px;
    cursor: pointer;
    font-size: 13px;
    transition: all 0.15s;
  }

  nav button:hover {
    color: var(--text);
    border-color: var(--accent);
  }

  nav button.active {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }

  main {
    flex: 1;
    overflow: hidden;
  }

  .rest-banner {
    display: flex;
    align-items: center;
    gap: 14px;
    background: rgba(245, 166, 35, 0.14);
    border-bottom: 1px solid rgba(245, 166, 35, 0.4);
    color: var(--warn);
    padding: 8px 18px;
    font-size: 13px;
  }

  .rest-banner button {
    margin-left: auto;
    background: transparent;
    border: 1px solid rgba(245, 166, 35, 0.4);
    color: var(--warn);
    border-radius: 6px;
    padding: 3px 12px;
    cursor: pointer;
  }

  footer {
    padding: 8px 18px;
    border-top: 1px solid var(--border);
    color: var(--text-dim);
    font-size: 12px;
  }
</style>
