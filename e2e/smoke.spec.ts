import { readFile } from 'node:fs/promises';
import path from 'node:path';

import { browser, expect } from '@wdio/globals';

describe('R1 startup smoke', () => {
  it('opens settings, changes the idle threshold, saves, and sees the confirmation', async () => {
    const settingsNav = await browser.$('//nav//button[contains(., "设置")]');
    await settingsNav.waitForDisplayed({ timeout: 20000 });
    await settingsNav.click();

    const idleInput = await browser.$('//label[span[contains(., "空闲阈值")]]/input[@type="number"]');
    await idleInput.waitForDisplayed({ timeout: 20000 });
    await idleInput.setValue('90');

    const saveButton = await browser.$('//button[contains(@class, "primary") and contains(., "保存设置")]');
    await saveButton.waitForDisplayed({ timeout: 20000 });
    await saveButton.click();

    const status = await browser.$('//span[contains(@class, "status")]');
    await status.waitForDisplayed({ timeout: 20000 });
    await browser.waitUntil(async () => (await status.getText()).includes('已保存'), {
      timeout: 20000,
      timeoutMsg: '保存确认未出现',
    });
    expect(await status.getText()).toContain('已保存');

    const settingsPath = path.join(process.env.LOCALAPPDATA ?? '', 'AppUsageTracker', 'settings.json');
    const persistedThreshold = async (): Promise<number | undefined> => {
      try {
        const parsed = JSON.parse(await readFile(settingsPath, 'utf8')) as {
          idle_threshold_seconds?: number;
        };
        return parsed.idle_threshold_seconds;
      } catch {
        return undefined;
      }
    };
    await browser.waitUntil(async () => (await persistedThreshold()) === 90, {
      timeout: 10000,
      timeoutMsg: `settings.json 未写入新阈值: ${settingsPath}`,
    });
    expect(await persistedThreshold()).toBe(90);
  });

  afterEach(async function () {
    if (this.currentTest?.state === 'failed') {
      try {
        await browser.saveScreenshot('e2e/screenshots/smoke-failure.png');
      } catch (error) {
        void error;
      }
    }
  });
});
