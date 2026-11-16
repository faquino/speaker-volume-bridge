import { expect, test, type Page } from '@playwright/test';

// Fork (ADR 0905): a service that polls the speaker sends a change notice
// every few seconds. When each speaker read took longer than that, every
// refresh was discarded and the settings window stayed empty.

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

/** A speaker change notice every 300 ms, as from a service that polls. */
async function sendNotices(page: Page): Promise<void> {
  await page.evaluate(() => {
    const host = window as unknown as {
      __TAURI_INTERNALS__: { invoke: (command: string, args?: unknown) => Promise<unknown> };
    };
    window.setInterval(() => {
      void host.__TAURI_INTERNALS__.invoke('plugin:event|emit', {
        event: 'speaker-settings-changed',
        payload: null,
      });
    }, 300);
  });
}

for (const platform of ['macos', 'windows', 'linux']) {
  test(`${platform} Settings fills in while speaker notices come faster than reads`, async ({
    page,
  }) => {
    // Each device read takes 800 ms.
    await openPreview(page, `platform=${platform}&readDelay=800`);
    await sendNotices(page);

    await expect(page.locator('#sonos-device option:checked')).toHaveText('Living Room (Sonos)');
    await expect(
      page.locator('#audio-output option', { hasText: 'Built-in speakers' }),
    ).toHaveCount(1);
    await page.getByRole('button', { name: 'Speaker', exact: true }).click();
    await expect(page.locator('[data-speaker-setting="loudness"]')).toBeChecked();
    await expect(page.locator('[data-speaker-setting="loudness"]')).toBeEnabled();
  });

  test(`${platform} a speaker change shows while notices keep coming`, async ({ page }) => {
    await openPreview(page, `platform=${platform}&readDelay=800`);
    await page.getByRole('button', { name: 'Speaker', exact: true }).click();
    const loudness = page.locator('[data-speaker-setting="loudness"]');
    await expect(loudness).toBeChecked();
    await expect(loudness).toBeEnabled();
    // Full refreshes (at load and on opening the page, one after the other)
    // have ended.
    await page.waitForTimeout(2500);

    // Loudness changes on the speaker itself, as from the Sonos app. Only the
    // readings that notices ask for can bring it in: nothing is clicked or
    // focused.
    await invoke(page, 'set_speaker_setting', { setting: 'loudness', enabled: false });
    await sendNotices(page);
    await expect(loudness).not.toBeChecked();
  });

  test(`${platform} a refresh that started before a change elsewhere does not undo it`, async ({
    page,
  }) => {
    await openPreview(page, `platform=${platform}&readDelay=800&revisions=true`);
    await expect(page.locator('#sonos-device option:checked')).toHaveText('Living Room (Sonos)');

    // Opening a page starts a full refresh. While its device reads run,
    // another account changes the settings and the window draws them.
    await page.getByRole('button', { name: 'General', exact: true }).click();
    const changed = (await invoke(page, 'preview_change_elsewhere')) as {
      configurationRevision: number;
    };
    await invoke(page, 'plugin:event|emit', {
      event: 'configuration-changed',
      payload: changed.configurationRevision,
    });
    // The refresh then ends.
    await page.waitForTimeout(1500);

    // A change made now is made against the newest settings.
    await page.locator('[name="startAtLogin"]').check();
    await expect
      .poll(async () => {
        const shown = (await invoke(page, 'get_snapshot')) as {
          configuration: { startAtLogin: boolean };
        };
        return shown.configuration.startAtLogin;
      })
      .toBe(true);
    await expect(page.locator('#notice')).toBeEmpty();
  });
}
