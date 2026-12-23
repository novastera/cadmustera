import { test as base } from '@e2e-dev/mobile';
import { expect } from 'e2e';

// Installs the build under test once per device.
const test = base.extend<object, { installed: void }>({
  installed: [
    async ({ device }, use) => {
      // On Android, reinstalling an app that is not there fails.
      await device.installApp(undefined, { reinstall: await device.isAppInstalled() });
      await use();
    },
    { scope: 'worker', auto: true },
  ],
});

test('extracts a PDF to a directory', async ({ app, screen }) => {
  await app.open();
  await screen.getByTestId('extract-pdf').tap();
  await expect(screen.getByTestId('status')).toHaveText('done');
  await expect(screen.getByTestId('title')).toHaveText('Fixture Report');
  await expect(screen.getByTestId('text')).toContainText('# Introduction');
  await expect(screen.getByTestId('text')).toContainText('Second page reuses the red figure.');
  await expect(screen.getByTestId('image-count')).toHaveText('images: 1');
  await expect(screen.getByTestId('image-status')).toHaveText('image loaded');
  await app.screenshot('extracted');
});

test('extracts a DOCX to an object', async ({ app, screen }) => {
  await app.open();
  await screen.getByTestId('extract-docx').tap();
  await expect(screen.getByTestId('status')).toHaveText('done');
  await expect(screen.getByTestId('text')).toContainText(
    '中文 日本語カナ 한국어 العربية Русский Ελληνικά हिन्दी ไทย',
  );
  await expect(screen.getByTestId('text')).toContainText('מחיר 12 USD');
  await expect(screen.getByTestId('image-count')).toHaveText('images: 1');
  await expect(screen.getByTestId('image-status')).toHaveText('image loaded');
  await app.screenshot('extracted');
});

test('rejects an encrypted PDF, and keeps working', async ({ app, screen }) => {
  await app.open();
  await screen.getByTestId('extract-encrypted').tap();
  await expect(screen.getByTestId('status')).toContainText('error extraction_failed');
  await screen.getByTestId('extract-pdf').tap();
  await expect(screen.getByTestId('status')).toHaveText('done');
});
