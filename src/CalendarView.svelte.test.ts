import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { LightweightStats } from './lib/api';
import { lang } from './lib/i18n';
import CalendarView from './CalendarView.svelte';

// 锁定行为：切换月/年时连续触发加载，慢返回的旧请求不得覆盖新范围的总时长。
const m = vi.hoisted(() => ({ getLightweightStats: vi.fn() }));

vi.mock('./lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./lib/api')>();
  return { ...actual, api: { ...actual.api, getLightweightStats: m.getLightweightStats } };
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

describe('CalendarView', () => {
  afterEach(() => {
    cleanup();
    lang.set('zh');
  });

  it('快速切换月/年时旧响应不覆盖新结果', async () => {
    m.getLightweightStats.mockReset();
    const pending: ReturnType<typeof deferred>[] = [];
    m.getLightweightStats.mockImplementation(() => {
      const d = deferred();
      pending.push(d);
      return d.promise;
    });

    const { container } = render(CalendarView);
    await waitFor(() => expect(pending.length).toBe(1));

    await fireEvent.click(screen.getByRole('button', { name: '年' }));
    await waitFor(() => expect(pending.length).toBe(2));

    const total = container.querySelector('.total');
    if (!total) throw new Error('缺少总时长元素');

    pending[1].resolve(stats('2025-01-01', '2025-12-31', 7200));
    await waitFor(() => expect(total.textContent).toBe('2小时0分'));

    pending[0].resolve(stats('2025-12-01', '2025-12-31', 60));
    await new Promise((r) => setTimeout(r, 20));
    expect(total.textContent).toBe('2小时0分');
    cleanup();
  });

  it('英文界面星期表头与月/年按钮正常渲染', async () => {
    m.getLightweightStats.mockReset();
    m.getLightweightStats.mockResolvedValue(stats('2025-12-01', '2025-12-31', 7200));
    lang.set('en');

    const { container } = render(CalendarView);
    await waitFor(() => expect(m.getLightweightStats).toHaveBeenCalledTimes(1));

    const weekdays = [...container.querySelectorAll('.week-head span')].map((s) => s.textContent);
    expect(weekdays).toEqual(['M', 'T', 'W', 'T', 'F', 'S', 'S']);
    expect(screen.getByRole('button', { name: 'Month' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Year' })).toBeTruthy();

    await fireEvent.click(screen.getByRole('button', { name: 'Year' }));
    await waitFor(() => expect(m.getLightweightStats).toHaveBeenCalledTimes(2));
  });

  it('月/年切换只有一个选中', async () => {
    m.getLightweightStats.mockReset();
    m.getLightweightStats.mockResolvedValue(stats('2025-12-01', '2025-12-31', 7200));
    render(CalendarView);
    await waitFor(() => expect(m.getLightweightStats).toHaveBeenCalledTimes(1));

    const group = screen.getByRole('group', { name: '日历视图' });
    const pressedOf = (name: string) => within(group).getByRole('button', { name }).getAttribute('aria-pressed');
    expect([pressedOf('月'), pressedOf('年')]).toEqual(['true', 'false']);

    await fireEvent.click(within(group).getByRole('button', { name: '年' }));
    expect([pressedOf('月'), pressedOf('年')]).toEqual(['false', 'true']);
  });
});
