// Drives the built interface with the demonstration engine: sign-in, then the archive
// flow with both answers. Needs Playwright (local, or global through NODE_PATH).
// Usage: npm run build && npm run smoke
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { preview } from 'vite';

const { chromium } = createRequire(import.meta.url)('playwright');
const server = await preview({ root: fileURLToPath(new URL('..', import.meta.url)), preview: { port: 0 } });
const url = server.resolvedUrls.local[0];
const browser = await chromium.launch();
const problems = [];

try {
  const page = await browser.newPage({ locale: 'en-US' });
  page.setDefaultTimeout(15_000);
  page.on('pageerror', (e) => problems.push(e.message));
  page.on('console', (m) => m.type() === 'error' && problems.push(m.text()));
  page.on('request', (r) => r.url().startsWith(url) || r.url().startsWith('data:') || problems.push(`outside request: ${r.url()}`));
  await page.goto(`${url}?deletion=stop`);

  const place = (name) => page.locator('nav').getByRole('button', { name: new RegExp(`^${name}`) });
  const row = (name) => page.getByRole('row', { name: new RegExp(`^${name}`) });
  const dialog = page.getByRole('dialog');

  // A wrong password keeps the dialog open; the right one shows the shares.
  await place('boreal').click();
  await dialog.getByLabel('User name').fill('demo');
  await dialog.locator('#password').fill('wrong');
  await page.keyboard.press('Enter');
  await dialog.getByText('User name or password refused').waitFor();
  await dialog.locator('#password').fill('demo');
  await page.keyboard.press('Enter');
  await place('Family').waitFor();
  assert.equal(await dialog.count(), 0);

  // The late answer of a closed dialog leaves the next one open.
  await page.getByRole('button', { name: 'Add a server' }).first().click();
  await dialog.getByLabel('Name or address').fill('late');
  await page.keyboard.press('Enter');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+,');
  await place('late').waitFor();
  await page.waitForTimeout(100);
  assert.equal(await dialog.getByRole('heading', { name: 'Settings' }).count(), 1);
  await page.keyboard.press('Escape');

  // A server that answers at another address: the dialog says where the password goes.
  await page.getByRole('button', { name: 'Try again' }).first().click();
  await dialog.getByText('cumulus was at 192.0.2.31 and now answers at 192.0.2.77.').waitFor();
  await dialog.getByLabel('User name').fill('demo');
  await dialog.locator('#password').fill('demo');
  await page.keyboard.press('Enter');
  await page.getByRole('main').getByText('192.0.2.77', { exact: true }).waitFor();

  await place('Data').click();
  // Two names without a valid text look the same: both are listed, with the others.
  await row('unreadable-').nth(1).waitFor();
  await row('Projects').dblclick();
  const archive = async (name) => {
    await row(name).click();
    await page.getByRole('button', { name: 'Compress', exact: true }).click();
    await dialog.getByRole('button', { name: 'Create the archive' }).click();
    await page.getByText('Verifying the archive').waitFor();
    await dialog.getByText('Delete the source folder?').waitFor();
    assert.equal(await page.evaluate(() => document.activeElement?.textContent), 'No, keep both');
  };

  // "No", with Escape: both stay.
  await archive('old website');
  await page.keyboard.press('Escape');
  await row('old website\\.zip').waitFor();
  assert.equal(await row('old website').count(), 2);

  // "Yes": only the archive stays.
  await archive('house plans');
  await dialog.getByRole('button', { name: 'Yes, delete the source' }).click();
  await page.getByText('A part of the source folder was deleted.').waitFor();
  // The offer stays once the failure is removed from the list.
  await page.getByRole('button', { name: 'Remove from the list: house plans' }).first().click();
  await page.getByText('Source folder deletion').waitFor({ state: 'detached' });
  await page.getByRole('button', { name: 'Delete the source…' }).first().click();
  await dialog.getByRole('button', { name: 'Yes, delete the source' }).click();
  await page.waitForFunction(() => ![...document.querySelectorAll('.row .cut.name')].some((n) => n.textContent === 'house plans'));
  await row('house plans\\.zip').waitFor();

  // An unreadable file: no deletion is offered.
  await page.getByRole('button', { name: 'Parent folder' }).click();
  await row('Survey archives').click();
  await page.getByRole('button', { name: 'Compress', exact: true }).click();
  await dialog.getByRole('button', { name: 'Create the archive' }).click();
  await dialog.getByText('Archive created, source folder kept').waitFor();
  await dialog.getByText('Survey archives/locked.xyz').waitFor();
  assert.equal(await dialog.getByRole('button', { name: /delete/i }).count(), 0);

  // Help: F1 from any screen, sections with the arrows, Escape gives the focus back.
  await page.keyboard.press('Escape');
  await row('Survey archives').first().click();
  await page.keyboard.press('F1');
  await dialog.getByRole('tab', { name: 'Getting started', selected: true }).waitFor();
  await page.keyboard.press('End');
  await dialog.getByText('Designed and developed by Omniatek').waitFor();
  await dialog.getByText('Version 0.2.0').waitFor();
  await dialog.getByText('THE SOFTWARE IS PROVIDED').waitFor();
  const opened = [];
  page.on('console', (m) => m.text().startsWith('link: ') && opened.push(m.text().slice(6)));
  for (const name of ['omniatek.fr', 'Source code', 'Report a problem', 'See their licences']) await dialog.getByRole('button', { name }).click();
  await page.waitForTimeout(50);
  assert.deepEqual(opened, ['omniatek', 'source', 'issues', 'components']);
  // The text scrolls with the keyboard.
  await dialog.getByRole('tab', { name: 'Keyboard shortcuts' }).click();
  await page.keyboard.press('Tab');
  await page.keyboard.press('End');
  await page.waitForFunction(() => document.querySelector('#help-panel').scrollTop > 100);
  await page.keyboard.press('Escape');
  assert.equal(await dialog.count(), 0);
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute('role')), 'grid');

  // The key does not replace a dialog where something is being typed.
  await page.getByRole('button', { name: 'Add a server' }).first().click();
  await page.keyboard.press('F1');
  assert.equal(await dialog.getByLabel('Name or address').count(), 1);
  await page.keyboard.press('Escape');

  // The name of the maker opens "About", also with the sidebar collapsed. A link that
  // does not open says so in the dialog.
  await page.goto(`${url}?links=stop`);
  for (const collapsed of [false, true]) {
    if (collapsed) await page.keyboard.press('Control+b');
    await page.locator('nav').getByRole('button', { name: 'by Omniatek' }).click();
    await dialog.getByRole('tab', { name: 'About', selected: true }).waitFor();
    await dialog.getByRole('button', { name: 'Source code' }).click();
    await dialog.getByRole('alert').getByText('Source code: The system could not open this.').waitFor();
    await page.keyboard.press('Escape');
  }

  assert.deepEqual(problems, []);
  console.log('smoke: ok');
} finally {
  await browser.close();
  await server.close();
}
