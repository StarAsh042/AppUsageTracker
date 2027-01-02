import { describe, expect, it } from 'vitest';
import { RANGE_PRESETS, presetSelection, rangePresetDates } from './rangePresets';

// 用本地时间构造，避免时区把日期推前一天。
const at = (y: number, m: number, d: number) => new Date(y, m - 1, d);

describe('rangePresetDates', () => {
  it('today 与 yesterday 是单日', () => {
    const now = at(2026, 11, 16);
    expect(rangePresetDates('today', now)).toEqual({ from: '2026-11-16', to: '2026-11-16' });
    expect(rangePresetDates('yesterday', now)).toEqual({ from: '2026-11-15', to: '2026-11-15' });
  });

  it('昨天跨月跨年都正确', () => {
    expect(rangePresetDates('yesterday', at(2026, 1, 1))).toEqual({ from: '2025-12-31', to: '2025-12-31' });
    expect(rangePresetDates('yesterday', at(2026, 3, 1))).toEqual({ from: '2026-02-28', to: '2026-02-28' });
  });

  it('本周从周一到今天，周日也属于本周末尾', () => {
    // 2026-11-16 是周一，2026-11-22 是周日。
    expect(rangePresetDates('week', at(2026, 11, 16))).toEqual({ from: '2026-11-16', to: '2026-11-16' });
    expect(rangePresetDates('week', at(2026, 11, 18))).toEqual({ from: '2026-11-16', to: '2026-11-18' });
    expect(rangePresetDates('week', at(2026, 11, 22))).toEqual({ from: '2026-11-16', to: '2026-11-22' });
  });

  it('本周可以跨月、跨年', () => {
    expect(rangePresetDates('week', at(2026, 11, 1))).toEqual({ from: '2026-10-26', to: '2026-11-01' });
    expect(rangePresetDates('week', at(2027, 1, 1))).toEqual({ from: '2026-12-28', to: '2027-01-01' });
  });

  it('本月从当月 1 日到今天，闰年二月也能正确处理', () => {
    expect(rangePresetDates('month', at(2026, 11, 16))).toEqual({ from: '2026-11-01', to: '2026-11-16' });
    expect(rangePresetDates('month', at(2028, 3, 5))).toEqual({ from: '2028-03-01', to: '2028-03-05' });
  });

  it('周一与月初重合时今天、本周、本月端点相同，但预设来源仍各自独立', () => {
    const mondayFirst = at(2026, 6, 1); // 2026-06-01 是周一。
    expect(new Date(2026, 5, 1).getDay()).toBe(1);
    const dates = rangePresetDates('today', mondayFirst);
    expect(rangePresetDates('week', mondayFirst)).toEqual(dates);
    expect(rangePresetDates('month', mondayFirst)).toEqual(dates);
    expect(presetSelection('today', mondayFirst)).toEqual({ source: 'preset', preset: 'today', ...dates });
    expect(presetSelection('week', mondayFirst)).toEqual({ source: 'preset', preset: 'week', ...dates });
    expect(presetSelection('month', mondayFirst)).toEqual({ source: 'preset', preset: 'month', ...dates });
  });

  it('列出四个快捷预设', () => {
    expect(RANGE_PRESETS).toEqual(['today', 'yesterday', 'week', 'month']);
  });
});
