import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { LightweightStats } from './lib/api';
import CompareView from './CompareView.svelte';

// 锁定行为：快速切换对比范围时，先发后到的旧 A/B 响应不得覆盖新结果。
const m = vi.hoisted(() => ({ getLightweightStats: vi.fn(), getSettings: vi.fn() }));

vi.mock('./lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./lib/api')>();
  return {
    ...actual,
    api: {
      ...actual.api,
      getLightweightStats: m.getLightweightStats,
      getSettings: m.getSettings,
    },
  };
});

function deferred() {
  let resolve: (d: LightweightStats) => void = () => {};
  const promise = new Promise<LightweightStats>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

function stats(from: string, to: string, total: number): LightweightStats {
  return { from, to, total_active_seconds: total, trend: [], apps: [], categories: [] };
}

describe('CompareView', () => {
  beforeEach(() => {
    m.getLightweightStats.mockReset();
    m.getSettings.mockResolvedValue({ app_display_names: {} });
  });
  afterEach(() => cleanup());

  it('快速切换预设时旧响应不覆盖新结果', async () => {
    const pending: ReturnType<typeof deferred>[] = [];
    m.getLightweightStats.mockImplementation(() => {
      const d = deferred();
      pending.push(d);
      return d.promise;
    });

    render(CompareView);
    await waitFor(() => expect(pending.length).toBe(2));

    await fireEvent.click(screen.getByRole('button', { name: '本周 vs 上周' }));
    await waitFor(() => expect(pending.length).toBe(4));

    // 后发那次先到，界面应只显示它的日期与时长。
    pending[2].resolve(stats('2025-05-01', '2025-05-01', 7200));
    pending[3].resolve(stats('2025-05-02', '2025-05-02', 7200));
    await screen.findAllByText('2小时0分');
    await waitFor(() => expect(screen.getByText('2025-05-01 ~ 2025-05-01')).toBeTruthy());

    pending[0].resolve(stats('2020-01-01', '2020-01-01', 60));
    pending[1].resolve(stats('2020-01-02', '2020-01-02', 60));
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByText('2020-01-01 ~ 2020-01-01')).toBeNull();
    expect(screen.getAllByText('2小时0分').length).toBeGreaterThan(0);
  });

  it('预设随日期端点派生，交换或手改后清除', async () => {
    m.getLightweightStats.mockResolvedValue(stats('2025-05-02', '2025-05-02', 3600));
    const { container } = render(CompareView);
    await waitFor(() => expect(m.getLightweightStats).toHaveBeenCalledTimes(2));

    const group = screen.getByRole('group', { name: '对比预设' });
    const names = ['今天 vs 昨天', '昨天 vs 前日', '本周 vs 上周', '本月 vs 上月'];
    const pressedOf = (name: string) => within(group).getByRole('button', { name }).getAttribute('aria-pressed');
    const all = () => names.map(pressedOf);
    expect(all()).toEqual(['true', 'false', 'false', 'false']);

    await fireEvent.click(within(group).getByRole('button', { name: '本周 vs 上周' }));
    expect(all()).toEqual(['false', 'false', 'true', 'false']);

    await fireEvent.click(screen.getByRole('button', { name: /交换/ }));
    expect(all()).toEqual(['false', 'false', 'false', 'false']);

    await fireEvent.click(within(group).getByRole('button', { name: '本周 vs 上周' }));
    expect(all()).toEqual(['false', 'false', 'true', 'false']);
    const aFrom = container.querySelector<HTMLInputElement>('input[type="date"]');
    if (!aFrom) throw new Error('缺少 A 的起始日期输入框');
    await fireEvent.input(aFrom, { target: { value: '2020-01-01' } });
    expect(all()).toEqual(['false', 'false', 'false', 'false']);
  });
});
