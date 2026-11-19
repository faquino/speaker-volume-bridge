import { expect, test, type Page } from '@playwright/test';

// Fork: the speaker input format changes as audio starts and stops, and no
// speaker event reports it. The Diagnostics page read it only on focus or a
// page change, so it kept showing "No input" while audio played in another
// app. A redraw of the window also reset it to "Unavailable".

async function openPreview(page: Page, query: string): Promise<void> {
  await page.addInitScript(() => {
    Object.assign(window, {
      isTauri: true,
      __TAURI_INTERNALS__: { metadata: { currentWindow: { label: 'main' } } },
    });
  });
  await page.goto(`/preview.html?${query}`);
}

async function invoke(page: Page, command: string, args?: unknown): Promise<unknown> {
  return page.evaluate(
    async ([name, payload]) => {
      const host = window as unknown as {
        __TAURI_INTERNALS__: { invoke: (command: string, args?: unknown) => Promise<unknown> };
      };
      return host.__TAURI_INTERNALS__.invoke(name as string, payload);
    },
    [command, args] as const,
  );
}

async function openDiagnostics(page: Page, platform: string): Promise<void> {
  await openPreview(page, `platform=${platform}`);
  await page.getByRole('button', { name: 'Diagnostics', exact: true }).click();
  await expect(page.locator('#diagnostic-audio-input')).toHaveText('Stereo PCM (simulated)');
}

for (const platform of ['macos', 'windows', 'linux']) {
  test(`${platform} Diagnostics follows the speaker input format without focus`, async ({
    page,
  }) => {
    await openDiagnostics(page, platform);

    // Playback stops in another app: nothing in Settings is clicked or focused.
    await invoke(page, 'preview_set_input_format', { format: 'PCM 2.0 no audio' });
    await expect(page.locator('#diagnostic-audio-input')).toHaveText('PCM 2.0 no audio', {
      timeout: 6_000,
    });
  });

  test(`${platform} the expanded technical details follow the speaker too`, async ({ page }) => {
    await openDiagnostics(page, platform);
    await page.locator('#technical-details summary').click();
    await expect(page.locator('#diagnostic-payload')).toContainText('Stereo PCM (simulated)');

    // Move the focus away from Settings, as when another app plays.
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await invoke(page, 'preview_set_input_format', { format: 'No input' });
    await expect(page.locator('#diagnostic-payload')).toContainText(
      '"audioInputFormat": "No input"',
      {
        timeout: 6_000,
      },
    );
  });

  test(`${platform} a redraw keeps the input format shown`, async ({ page }) => {
    await openPreview(page, `platform=${platform}&revisions=true`);
    await page.getByRole('button', { name: 'Diagnostics', exact: true }).click();
    await expect(page.locator('#diagnostic-audio-input')).toHaveText('Stereo PCM (simulated)');

    // A change from another account redraws the window. Read the row in the
    // same task as the redraw, before any reading could write it again.
    const changed = (await invoke(page, 'preview_change_elsewhere')) as {
      configurationRevision: number;
    };
    const shown = page.evaluate(
      () =>
        new Promise<string | null>((resolve) => {
          const app = document.querySelector('#app')!;
          new MutationObserver((_, observer) => {
            observer.disconnect();
            resolve(document.querySelector('#diagnostic-audio-input')?.textContent ?? null);
          }).observe(app, { childList: true });
        }),
    );
    await invoke(page, 'plugin:event|emit', {
      event: 'configuration-changed',
      payload: changed.configurationRevision,
    });
    expect(await shown).toBe('Stereo PCM (simulated)');
  });

  test(`${platform} a closed Settings window stops reading the speaker`, async ({ page }) => {
    await openDiagnostics(page, platform);

    // Closing Settings only hides the window; the page stays "visible".
    await invoke(page, 'preview_set_window_visible', { visible: false });
    // A reading already under way may still end.
    await page.waitForTimeout(1_500);
    const before = (await invoke(page, 'preview_diagnostics_reads')) as number;
    await page.waitForTimeout(5_000);
    expect(await invoke(page, 'preview_diagnostics_reads')).toBe(before);

    // Shown again, it reads again.
    await invoke(page, 'preview_set_window_visible', { visible: true });
    await invoke(page, 'preview_set_input_format', { format: 'No input' });
    await expect(page.locator('#diagnostic-audio-input')).toHaveText('No input', {
      timeout: 6_000,
    });
  });
}
