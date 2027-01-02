// Dashboard 快捷日期区间的纯逻辑。保留点击预设这一意图，
// 因为周一或每月 1 日时多个预设可能算出完全相同的起止日期。

export type RangePreset = 'today' | 'yesterday' | 'week' | 'month';

export const RANGE_PRESETS: readonly RangePreset[] = ['today', 'yesterday', 'week', 'month'];

export interface DateRange {
  from: string;
  to: string;
}

export type RangeSelection =
  { source: 'preset'; preset: RangePreset; from: string; to: string } | { source: 'custom'; from: string; to: string };

const pad = (n: number) => String(n).padStart(2, '0');

function keyOf(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** 各快捷区间；now 可注入以便测试跨月、跨年和星期边界。 */
export function rangePresetDates(kind: RangePreset, now: Date = new Date()): DateRange {
  const d = new Date(now.getTime());
  const today = keyOf(d);
  if (kind === 'today') return { from: today, to: today };
  if (kind === 'yesterday') {
    d.setDate(d.getDate() - 1);
    return { from: keyOf(d), to: keyOf(d) };
  }
  if (kind === 'week') {
    const dow = (d.getDay() + 6) % 7; // 0 = 周一
    return { from: keyOf(new Date(d.getFullYear(), d.getMonth(), d.getDate() - dow)), to: today };
  }
  return { from: `${d.getFullYear()}-${pad(d.getMonth() + 1)}-01`, to: today };
}

export function presetSelection(kind: RangePreset, now: Date = new Date()): RangeSelection {
  return { source: 'preset', preset: kind, ...rangePresetDates(kind, now) };
}
