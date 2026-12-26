// 更新提示的纯逻辑。后端 check_update 返回的版本号可能带 v 前缀、
// 预发布或构建元数据，比较集中在这里，组件只消费结果。

export type UpdatePrompt =
  | { phase: 'hidden' }
  | { phase: 'available'; version: string; notes: string }
  | { phase: 'installing'; version: string }
  | { phase: 'failed'; version: string; message: string };

interface SemVer {
  major: number;
  minor: number;
  patch: number;
  pre: string[];
}

/** 解析 x.y.z[-预发布][+构建]，前导 v 可选。非法返回 null。 */
export function parseVersion(raw: string): SemVer | null {
  const s = raw.trim().replace(/^v/i, '');
  const m = /^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$/.exec(s);
  if (!m) return null;
  const major = Number(m[1]);
  const minor = Number(m[2]);
  const patch = Number(m[3]);
  if (![major, minor, patch].every(Number.isSafeInteger)) return null;
  const pre = m[4] ? m[4].split('.') : [];
  return { major, minor, patch, pre };
}

function cmpPre(a: string[], b: string[]): number {
  if (a.length === 0 && b.length === 0) return 0;
  if (a.length === 0) return 1; // 正式版高于预发布版
  if (b.length === 0) return -1;
  for (let i = 0; i < Math.min(a.length, b.length); i++) {
    const x = a[i];
    const y = b[i];
    if (x === y) continue;
    const xn = /^\d+$/.test(x);
    const yn = /^\d+$/.test(y);
    if (xn && yn) return Number(x) - Number(y);
    if (xn) return -1; // 数字标识符低于非数字标识符
    if (yn) return 1;
    return x < y ? -1 : 1;
  }
  return a.length - b.length;
}

/** candidate 是否严格高于 baseline。任一版本非法时返回 false（保守不打扰）。 */
export function isNewerVersion(candidate: string, baseline: string): boolean {
  const a = parseVersion(candidate);
  const b = parseVersion(baseline);
  if (!a || !b) return false;
  if (a.major !== b.major) return a.major > b.major;
  if (a.minor !== b.minor) return a.minor > b.minor;
  if (a.patch !== b.patch) return a.patch > b.patch;
  return cmpPre(a.pre, b.pre) > 0;
}

/** 当前版本 + 已忽略版本 → 是否应当提示。 */
export function shouldPrompt(info: { version: string } | null, current: string, ignored: string): boolean {
  if (!info) return false;
  const base = ignored && isNewerVersion(ignored, current) ? ignored : current;
  return isNewerVersion(info.version, base);
}

export function normalizeVersion(raw: string): string {
  return raw.trim().replace(/^v/i, '');
}
