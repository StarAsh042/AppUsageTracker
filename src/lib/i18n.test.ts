import { describe, expect, it } from 'vitest';
import enRaw from '../../src-tauri/locales/en-US.json?raw';

// 词条只有一份：界面 key、后端 t! key 都必须有非空英文译文，且 JSON 里不能有重复 key。
const frontendSources = import.meta.glob('../**/*.{svelte,ts}', {
  query: '?raw',
  import: 'default',
  eager: true,
}) as Record<string, string>;
const rustSources = import.meta.glob('../../src-tauri/src/**/*.rs', {
  query: '?raw',
  import: 'default',
  eager: true,
}) as Record<string, string>;

const en = JSON.parse(enRaw) as Record<string, string>;

function collect(src: string, re: RegExp, group = 1): string[] {
  const keys: string[] = [];
  for (const m of src.matchAll(re)) keys.push(String(m[group]).replace(/\\(['"\\])/g, '$1'));
  return keys;
}

function hasKey(key: string): boolean {
  return Object.prototype.hasOwnProperty.call(en, key) && en[key].trim().length > 0;
}

describe('en-US 词条完整性', () => {
  it('原始 JSON 没有重复 key，所有译文非空', () => {
    const counts = new Map<string, number>();
    for (const m of enRaw.matchAll(/^ {2}"((?:\\.|[^"\\])*)"\s*:/gm)) {
      const key = JSON.parse('"' + m[1] + '"') as string;
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
    expect(Object.keys(en).length).toBe(counts.size);
    const duplicates = [...counts.entries()].filter(([, n]) => n > 1).map(([k]) => k);
    expect(duplicates).toEqual([]);
    const empty = Object.entries(en)
      .filter(([, v]) => !v.trim())
      .map(([k]) => k);
    expect(empty).toEqual([]);
  });

  it('界面与后端的字面量 key 都有英文译文', () => {
    const frontend = Object.entries(frontendSources)
      .filter(([file]) => !file.endsWith('.test.ts'))
      .flatMap(([file, src]) =>
        collect(src, /\bt\(\s*(['"])((?:\\.|(?!\1)[\s\S])*?)\1/g, 2).map((key) => [file, key] as [string, string]),
      );
    const rust = Object.entries(rustSources).flatMap(([file, src]) =>
      collect(src, /\bt!\(\s*"((?:[^"\\]|\\.)*)"/g).map((key) => [file, key] as [string, string]),
    );
    const missing = [...frontend, ...rust].filter(([, key]) => !hasKey(key));
    expect(missing).toEqual([]);
    for (const key of ['产出', '中性', '分心']) expect(en[key]).toBeTruthy();
  });
});
