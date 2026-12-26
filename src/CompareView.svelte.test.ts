import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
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
});
