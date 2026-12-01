import { describe, expect, it } from 'vitest';
import { isNewerVersion, normalizeVersion, shouldPrompt } from './update';

describe('isNewerVersion', () => {
  it('按语义版本比较，忽略前导 v', () => {
    expect(isNewerVersion('v1.2.3', '1.2.2')).toBe(true);
    expect(isNewerVersion('1.3.0', '1.2.9')).toBe(true);
    expect(isNewerVersion('2.0.0', '1.9.9')).toBe(true);
    expect(isNewerVersion('1.2.3', '1.2.3')).toBe(false);
    expect(isNewerVersion('1.2.2', '1.2.3')).toBe(false);
  });

  it('正式版高于同版本预发布版', () => {
    expect(isNewerVersion('1.2.3', '1.2.3-beta.1')).toBe(true);
    expect(isNewerVersion('1.2.3-rc.1', '1.2.3-beta.2')).toBe(true);
    expect(isNewerVersion('1.2.3-beta.2', '1.2.3-rc.1')).toBe(false);
  });

  it('非法或空版本一律不提示', () => {
    expect(isNewerVersion('', '1.2.3')).toBe(false);
    expect(isNewerVersion('1.2.3', '')).toBe(false);
    expect(isNewerVersion('banana', '1.2.3')).toBe(false);
  });
});

describe('shouldPrompt', () => {
  it('没有更新信息时不提示', () => {
    expect(shouldPrompt(null, '1.2.3', '')).toBe(false);
  });

  it('新版本高于当前版本时提示', () => {
    expect(shouldPrompt({ version: '1.3.0' }, '1.2.3', '')).toBe(true);
  });

  it('忽略的版本相同不再提示', () => {
    expect(shouldPrompt({ version: '1.3.0' }, '1.2.3', '1.3.0')).toBe(false);
  });

  it('更高版本出现时再次提示', () => {
    expect(shouldPrompt({ version: '1.4.0' }, '1.2.3', '1.3.0')).toBe(true);
  });

  it('忽略版本低于当前版本时按当前版本比较', () => {
    expect(shouldPrompt({ version: '1.3.0' }, '1.3.0', '1.2.0')).toBe(false);
    expect(shouldPrompt({ version: '1.4.0' }, '1.3.0', '1.2.0')).toBe(true);
  });
});

describe('normalizeVersion', () => {
  it('去掉前导 v 和空白', () => {
    expect(normalizeVersion('  v1.2.3  ')).toBe('1.2.3');
    expect(normalizeVersion('1.2.3')).toBe('1.2.3');
  });
});
