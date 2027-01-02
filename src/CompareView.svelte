<script lang="ts">
  import { api, fmtDuration, categoryLabel, CATEGORY_PALETTE, type LightweightStats } from './lib/api';
  import {
    deltaClass,
    formatDelta,
    localDateKey,
    matchComparePreset,
    orderedDelta as rawDelta,
    presetRange,
    type ComparePreset,
  } from './lib/compare';
  import ChoiceGroup from './lib/ChoiceGroup.svelte';
  import { lang, translate } from './lib/i18n';

  // 默认对比「今天」vs「昨天」：A = 昨天，B = 今天（A 仍是较早的一侧，变化率方向不变）
  let aFrom = $state(localDateKey(-1));
  let aTo = $state(localDateKey(-1));
  let bFrom = $state(localDateKey());
  let bTo = $state(localDateKey());
  let aData = $state<LightweightStats | null>(null);
  let bData = $state<LightweightStats | null>(null);
  let loading = $state(false);
  // 请求序号：日期范围变化会连续触发加载，丢弃较慢的旧请求。
  let loadSeq = 0;
  let aliases = $state<Map<string, string>>(new Map());

  const t = $derived((s: string, params?: Record<string, string | number>) => translate($lang, s, params));
  const presetOptions = $derived.by((): { value: ComparePreset; label: string }[] => [
    { value: 'today', label: `${t('今天')} vs ${t('昨天')}` },
    { value: 'yesterday', label: `${t('昨天')} vs ${t('前日')}` },
    { value: 'week', label: `${t('本周')} vs ${t('上周')}` },
    { value: 'month', label: `${t('本月')} vs ${t('上月')}` },
  ]);
  // 只从 A/B 的四个端点派生，手动改日期或交换后自动落到 null。
  const activePreset = $derived(matchComparePreset({ from: aFrom, to: aTo }, { from: bFrom, to: bTo }));

  $effect(() => {
    api.getSettings().then((s) => {
      aliases = new Map(Object.entries(s.app_display_names ?? {}));
    });
    load();
  });

  async function load() {
    const seq = ++loadSeq;
    loading = true;
    try {
      const [a, b] = await Promise.all([api.getLightweightStats(aFrom, aTo), api.getLightweightStats(bFrom, bTo)]);
      if (seq !== loadSeq) return; // 陈旧响应
      aData = a;
      bData = b;
    } finally {
      if (seq === loadSeq) loading = false;
    }
  }

  function swap() {
    [aFrom, bFrom] = [bFrom, aFrom];
    [aTo, bTo] = [bTo, aTo];
    // 修改 aFrom/aTo/bFrom/bTo 会让 $effect 自动重新加载，无需手动 load()。
  }

  function preset(kind: ComparePreset) {
    const r = presetRange(kind);
    aFrom = r.a.from;
    aTo = r.a.to;
    bFrom = r.b.from;
    bTo = r.b.to;
    // 同上，由 $effect 统一触发加载。
  }

  interface CmpRow {
    key: string;
    name: string;
    cat: string;
    a: number;
    b: number;
  }

  const appRows = $derived.by(() => {
    if (!aData || !bData) return [];
    const m = new Map<string, CmpRow>();
    for (const a of aData.apps) {
      m.set(a.app_key, {
        key: a.app_key,
        name: aliases.get(a.app_key) || a.display_name,
        cat: a.category,
        a: a.active_seconds,
        b: 0,
      });
    }
    for (const b of bData.apps) {
      const e = m.get(b.app_key);
      if (e) {
        e.b = b.active_seconds;
      } else {
        m.set(b.app_key, {
          key: b.app_key,
          name: aliases.get(b.app_key) || b.display_name,
          cat: b.category,
          a: 0,
          b: b.active_seconds,
        });
      }
    }
    return [...m.values()].sort((x, y) => Math.max(y.a, y.b) - Math.max(x.a, x.b)).slice(0, 40);
  });

  const catRows = $derived.by(() => {
    if (!aData || !bData) return [];
    const m = new Map<string, CmpRow>();
    for (const c of aData.categories) {
      m.set(c.name, { key: c.name, name: c.name, cat: c.name, a: c.seconds, b: 0 });
    }
    for (const c of bData.categories) {
      const e = m.get(c.name);
      if (e) e.b = c.seconds;
      else m.set(c.name, { key: c.name, name: c.name, cat: c.name, a: 0, b: c.seconds });
    }
    return [...m.values()].sort((x, y) => Math.max(y.a, y.b) - Math.max(x.a, x.b));
  });

  // 一次性为每行算出配色，避免 catColor() 在渲染时对每个单元格做 O(n) 的 findIndex。
  const catColorMap = $derived.by(() => {
    const m = new Map<string, string>();
    catRows.forEach((c, idx) => {
      const top = c.name.split('/')[0].trim();
      if (!m.has(top)) m.set(top, CATEGORY_PALETTE[idx % CATEGORY_PALETTE.length]);
    });
    return m;
  });

  function catColor(name: string): string {
    const top = name.split('/')[0].trim();
    return catColorMap.get(top) ?? CATEGORY_PALETTE[0];
  }

  // 变化率始终按「较新周期 vs 较旧周期」计算，避免 A/B 日期顺序导致负号颠倒
  const aIsOlder = $derived(aFrom <= bFrom);

  function orderedDelta(a: number, b: number): number | null {
    return rawDelta(a, b, aIsOlder);
  }

  function deltaText(a: number, b: number): string {
    return formatDelta(orderedDelta(a, b), t('新增'));
  }

  function deltaCls(a: number, b: number): string {
    return deltaClass(orderedDelta(a, b));
  }

  // 用循环代替展开，避免行数很多时触发 RangeError 与参数栈开销。
  function maxOf(rows: CmpRow[]): number {
    let max = 1;
    for (const r of rows) {
      const v = Math.max(r.a, r.b);
      if (v > max) max = v;
    }
    return max;
  }

  const appMax = $derived(maxOf(appRows));
  const catMax = $derived(maxOf(catRows));
</script>

<div class="cmp">
  <div class="toolbar">
    <span class="tag a">A</span>
    <input type="date" bind:value={aFrom} max={aTo} />
    <span class="tilde">{t('至')}</span>
    <input type="date" bind:value={aTo} min={aFrom} />
    <span class="tag b">B</span>
    <input type="date" bind:value={bFrom} max={bTo} />
    <span class="tilde">{t('至')}</span>
    <input type="date" bind:value={bTo} min={bFrom} />
    <button class="ghost" onclick={swap}>⇄ {t('交换')}</button>
    <div class="spacer"></div>
    <ChoiceGroup label={t('对比预设')} value={activePreset} options={presetOptions} onchange={preset} />
  </div>

  {#if aData && bData}
    <div class="cards">
      <div class="card">
        <div class="label"><span class="tag a">A</span> {aData.from} ~ {aData.to}</div>
        <div class="value">{fmtDuration(aData.total_active_seconds)}</div>
      </div>
      <div class="card">
        <div class="label"><span class="tag b">B</span> {bData.from} ~ {bData.to}</div>
        <div class="value">{fmtDuration(bData.total_active_seconds)}</div>
      </div>
      <div class="card">
        <div class="label">{t('变化')}</div>
        <div class="value {deltaCls(aData.total_active_seconds, bData.total_active_seconds)}">
          {orderedDelta(aData.total_active_seconds, bData.total_active_seconds) === null
            ? '—'
            : deltaText(aData.total_active_seconds, bData.total_active_seconds)}
        </div>
        <div class="hint2">{aIsOlder ? 'B vs A' : 'A vs B'}</div>
      </div>
    </div>

    <div class="panel">
      <div class="panel-title">{t('应用对比')}</div>
      <div class="head">
        <span class="c-name">{t('应用')}</span>
        <span class="c-bars">{t('A vs B（时长）')}</span>
      </div>
      <div class="rows">
        {#each appRows as r (r.key)}
          <div class="row" title={r.key}>
            <span class="c-name">{r.name}<span class="c-cat">{categoryLabel(r.cat, $lang)}</span></span>
            <span class="c-bars">
              <span class="duo">
                <span class="bar a" style="width:{(r.a / appMax) * 100}%"><i>{fmtDuration(r.a)}</i></span>
                <span class="bar b" style="width:{(r.b / appMax) * 100}%"><i>{fmtDuration(r.b)}</i></span>
              </span>
              <span class="c-delta {deltaCls(r.a, r.b)}">{deltaText(r.a, r.b)}</span>
            </span>
          </div>
        {:else}
          <div class="empty">{t('暂无数据')}</div>
        {/each}
      </div>
    </div>

    <div class="panel">
      <div class="panel-title">{t('分类对比')}</div>
      <div class="rows">
        {#each catRows as r (r.key)}
          <div class="row">
            <span class="c-name">
              <span class="sw" style="background:{catColor(r.name)}"></span>{categoryLabel(r.name, $lang)}
            </span>
            <span class="c-bars">
              <span class="duo">
                <span class="bar a" style="width:{(r.a / catMax) * 100}%"><i>{fmtDuration(r.a)}</i></span>
                <span class="bar b" style="width:{(r.b / catMax) * 100}%"><i>{fmtDuration(r.b)}</i></span>
              </span>
              <span class="c-delta {deltaCls(r.a, r.b)}">{deltaText(r.a, r.b)}</span>
            </span>
          </div>
        {:else}
          <div class="empty">{t('暂无数据')}</div>
        {/each}
      </div>
    </div>
  {:else}
    <div class="loading">{loading ? t('加载中') + '…' : ''}</div>
  {/if}
</div>

<style>
  .cmp {
    height: 100%;
    display: flex;
    flex-direction: column;
    padding: 14px 18px;
    gap: 14px;
    overflow-y: auto;
  }

  .toolbar {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .tag {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 20px;
    height: 20px;
    border-radius: 6px;
    font-size: 12px;
    font-weight: 700;
    color: #fff;
    flex: none;
  }

  .tag.a {
    background: #565d6e;
  }

  .tag.b {
    background: var(--accent);
  }

  .tilde {
    color: var(--text-dim);
    font-size: 12px;
  }

  input[type='date'] {
    background: var(--card);
    border: 1px solid var(--border);
    color: var(--text);
    border-radius: 7px;
    padding: 5px 8px;
    font-size: 12px;
  }

  .ghost {
    background: transparent;
    border: 1px solid var(--border);
    color: var(--text-dim);
    border-radius: 7px;
    padding: 6px 12px;
    cursor: pointer;
    font-size: 12px;
  }

  .ghost:hover {
    color: var(--text);
    border-color: var(--accent);
  }

  .spacer {
    flex: 1;
  }

  .cards {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 12px;
  }

  .card {
    background: var(--glass-card, var(--card));
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 14px 16px;
  }

  .card .label {
    color: var(--text-dim);
    font-size: 12px;
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .card .value {
    font-size: 22px;
    font-weight: 700;
    margin-top: 6px;
  }

  .card .value.up {
    color: var(--warn);
  }

  .card .value.down {
    color: var(--ok);
  }

  .hint2 {
    color: var(--text-dim);
    font-size: 11px;
    margin-top: 2px;
  }

  .panel {
    background: var(--glass-card, var(--card));
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 14px 16px;
  }

  .panel-title {
    font-weight: 600;
    margin-bottom: 10px;
  }

  .head {
    color: var(--text-dim);
    font-size: 11px;
    display: grid;
    grid-template-columns: 220px 1fr;
    gap: 12px;
    padding-bottom: 6px;
    border-bottom: 1px solid var(--border);
  }

  .rows {
    display: flex;
    flex-direction: column;
  }

  .row {
    display: grid;
    grid-template-columns: 220px 1fr;
    gap: 12px;
    align-items: center;
    padding: 6px 4px;
    border-radius: 8px;
  }

  .row:hover {
    background: var(--card2);
  }

  .c-name {
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .c-cat {
    color: var(--text-dim);
    font-size: 11px;
  }

  .sw {
    width: 9px;
    height: 9px;
    border-radius: 3px;
    display: inline-block;
    flex: none;
  }

  .c-bars {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }

  .duo {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }

  .bar {
    height: 12px;
    border-radius: 3px;
    min-width: 2px;
    display: flex;
    align-items: center;
    overflow: hidden;
  }

  .bar i {
    font-style: normal;
    font-size: 10px;
    color: rgba(255, 255, 255, 0.85);
    padding-left: 6px;
    white-space: nowrap;
  }

  .bar.a {
    background: #565d6e;
  }

  .bar.b {
    background: linear-gradient(90deg, #4f8cff, #7aa8ff);
  }

  .c-delta {
    width: 52px;
    text-align: right;
    font-size: 12px;
    font-variant-numeric: tabular-nums;
    flex: none;
  }

  .c-delta.up {
    color: var(--warn);
  }

  .c-delta.down {
    color: var(--ok);
  }

  .empty {
    color: var(--text-dim);
    padding: 16px 0;
    text-align: center;
    font-size: 13px;
  }

  .loading {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-dim);
  }
</style>
