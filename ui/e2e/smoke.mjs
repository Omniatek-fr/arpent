// Drives the built interface with the demonstration engine: sign-in, the cabinet, the tree,
// the archive flow with both answers, then the duplicates. Needs Playwright (local, or global through NODE_PATH).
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

  // One click on a folder: the cabinet shows its content, every item, as thick as it is big.
  const showing = (name) => page.locator('.insight h2', { hasText: new RegExp(`^${name}$`) }).waitFor();
  const shelf = (name) => page.locator('.layer:not([inert])').getByRole('option', { name: new RegExp(`^${name}`) });
  await row('Projects').click();
  await showing('Projects');
  const [plans, site, station] = await Promise.all(['house plans', 'old website', 'weather-station'].map(async (n) => (await shelf(n).boundingBox()).height));
  // 12.8 GB against 2.23 GB, and the smallest one still readable.
  assert.ok(Math.abs(plans / site - 5.74) < 0.15, `${plans} / ${site}`);
  assert.ok(station >= 21);
  // Two folders: the open one, with both marked.
  await row('Photos').click({ modifiers: ['Control'] });
  await showing('Data');
  await page.waitForFunction(() => document.querySelectorAll('.layer:not([inert]) .shelf[aria-selected=true]').length === 2);
  // Deeper and back in the cabinet; the table stays where it is.
  await shelf('Photos').click();
  await showing('Photos');
  assert.equal(await row('Photos').getAttribute('aria-selected'), 'true');
  await shelf('2023').click();
  await showing('2023');
  await page.keyboard.press('ArrowLeft');
  await showing('Photos');
  await page.getByRole('button', { name: 'Up to Data' }).click();
  await showing('Data');
  assert.equal(await row('Music').count(), 1);
  // Fast moves with the arrow keys end on the right folder.
  await row('Disk images').click();
  for (const key of ['ArrowDown', 'ArrowDown', 'ArrowDown', 'ArrowDown', 'ArrowUp', 'ArrowUp']) await page.keyboard.press(key);
  await showing('Survey archives');

  // Tree: folders open in place, at any depth, and stay open after an operation.
  await page.getByRole('button', { name: 'Tree', exact: true }).click();
  await row('Projects').click();
  for (const name of ['house plans', 'scans']) {
    await page.keyboard.press('ArrowRight');
    await row(name).waitFor();
    await page.keyboard.press('ArrowRight');
  }
  assert.equal(await row('scans').getAttribute('aria-level'), '3');
  await page.keyboard.press('F2');
  await page.keyboard.type('sheets');
  await page.keyboard.press('Enter');
  await row('sheets').waitFor();
  await showing('sheets');
  await page.getByRole('button', { name: 'New folder in sheets' }).waitFor();
  // A folder and something inside it: one item to delete.
  await row('house plans').click({ modifiers: ['Control'] });
  await page.keyboard.press('Delete');
  await dialog.getByText('Move this item to the trash?').waitFor();
  await page.keyboard.press('Escape');
  // 100 000 rows below other rows: only those in view are in the page.
  await row('house plans').click();
  await page.keyboard.press('ArrowLeft');
  await row('weather-station').click();
  await page.keyboard.press('ArrowRight');
  await row('readings').click();
  await page.keyboard.press('ArrowRight');
  await page.waitForFunction(() => Number(document.querySelector('.grid').getAttribute('aria-rowcount')) > 100_000);
  assert.ok(await page.locator('.rows > *').count() < 80);
  await showing('readings');
  assert.ok(await page.locator('.shelf').count() < 80);
  await page.getByRole('button', { name: 'Close all folders of the tree' }).click();
  assert.equal(await page.locator('.grid').getAttribute('aria-rowcount'), '11');
  await page.getByRole('button', { name: 'List', exact: true }).click();

  // Hidden items: a last line gives their number and size, and "Show" displays them.
  await row('Photos').dblclick();
  await row('contact-sheet').waitFor();
  const rest = page.locator('.note', { hasText: '1 hidden item' });
  await rest.getByText('210 MB').waitFor();
  assert.equal(await rest.getAttribute('aria-rowindex'), String(Number(await page.locator('.grid').getAttribute('aria-rowcount'))));
  assert.equal(await row('\\.thumbnails').count(), 0);
  await page.locator('.status').getByText('10 items, 1 hidden').waitFor();
  await rest.getByRole('button', { name: 'Show' }).click();
  await row('\\.thumbnails').waitFor();
  assert.equal(await rest.count(), 0);
  await page.keyboard.press('Control+h');
  await rest.waitFor();
  await page.getByRole('button', { name: 'Up to Data' }).click();
  await row('Projects').waitFor();

  // Permanent deletion from the trash dialog: same item, focus on Cancel, the red button confirms.
  await row('résumé\\.txt').click();
  await page.keyboard.press('Delete');
  await dialog.getByText('Move this item to the trash?').waitFor();
  await dialog.getByRole('button', { name: 'Delete permanently…' }).click();
  await dialog.getByText('Permanently delete this item?').waitFor();
  await dialog.getByText('résumé.txt', { exact: true }).waitFor();
  assert.equal(await page.evaluate(() => document.activeElement?.textContent), 'Cancel');
  await page.keyboard.press('Escape');
  assert.equal(await dialog.count(), 0);
  await row('résumé\\.txt').waitFor();
  await page.keyboard.press('Delete');
  await dialog.getByRole('button', { name: 'Delete permanently…' }).click();
  await page.waitForTimeout(800);
  await dialog.getByRole('button', { name: 'Delete permanently', exact: true }).click();
  await row('résumé\\.txt').waitFor({ state: 'detached' });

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
  await dialog.getByText(/^Version \d+\.\d+\.\d+$/).waitFor();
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

  // Duplicates: from the menu of a disk, with a pause; the pair opened during the search
  // stays open while results come in.
  await page.goto(url);
  const main = page.getByRole('main');
  const button = (name) => main.getByRole('button', { name, exact: true });
  await place('Data').click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Find duplicates here' }).click();
  assert.equal(await main.getByRole('checkbox', { name: /^Data/ }).isChecked(), true);
  await button('Find duplicates').click();
  const pair = main.getByRole('button', { name: /laptop-2023 pictures/, expanded: false }).first();
  await pair.click();
  await main.getByText('Pause the search first.').waitFor();
  await button('Pause').click();
  await button('Resume').click();
  await main.getByText('Search in progress').waitFor();
  await button('Pause').waitFor({ state: 'detached' });
  await main.getByText(/^100 of \d/).waitFor();
  // Nothing is chosen in advance.
  assert.equal(await main.getByRole('radio', { checked: true }).count(), 0);
  assert.equal(await button('Set aside…').isDisabled(), true);
  await main.getByRole('radio', { name: /^Keep B/ }).click();
  await button('Set aside…').click();
  const asked = await dialog.getByRole('heading').innerText();
  await dialog.getByText('Folder kept: Data / Photos').waitFor();
  await dialog.getByRole('button', { name: 'Set aside' }).click();
  await main.getByRole('heading', { name: 'Set aside' }).waitFor();
  const [, moved] = asked.match(/^Set (\d+) files aside\?$/);
  assert.equal(await main.getByText(new RegExp(`^${moved} files, `)).count(), 2);
  await pair.waitFor({ state: 'detached' });
  await button('Put everything back').click();
  await main.getByRole('heading', { name: 'Set aside' }).waitFor({ state: 'detached' });

  // What was put back is not in the results: a button searches again.
  await main.getByText('Files were put back: search again to see them.').waitFor();
  await button('Search again').click();
  await main.getByText('Files were put back').waitFor({ state: 'detached' });
  await pair.waitFor();

  // By files: the last copy cannot be checked. What was read before the pause and since
  // is not read again.
  await main.getByRole('tab', { name: 'By files' }).click();
  await button('Pause').waitFor({ state: 'detached' });
  const boxes = main.locator('.group').first().getByRole('checkbox');
  assert.equal(await main.getByRole('checkbox', { checked: true }).count(), 0);
  await boxes.first().click();
  assert.equal(await boxes.last().isDisabled(), true);
  await main.getByText(/^1 file checked/).waitFor();
  await button('Set aside…').click();
  await dialog.getByRole('button', { name: 'Set aside' }).click();
  await button('Empty…').click();
  await dialog.getByText('Permanently delete this file?').waitFor();
  await dialog.getByRole('button', { name: 'Delete permanently' }).click();
  await button('Empty…').waitFor({ state: 'detached' });

  // Three copies of each file in one folder: every extra copy is announced and listed. Then
  // the disk is unplugged: the list forgets the files only after a question.
  await page.goto(`${url}?duplicates=unplugged`);
  await place('Data').click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Find duplicates here' }).click();
  await button('Find duplicates').click();
  await button('Pause').click({ trial: true });
  await button('Pause').waitFor({ state: 'detached' });
  await main.getByRole('button', { name: /^2022-03 Coast.* 6 extra copies/ }).click();
  await main.getByRole('cell', { name: /\([23]\)\.raw$/ }).nth(5).waitFor();
  await button('Set aside…').click();
  await dialog.getByText('Set 6 files aside?').waitFor();
  await dialog.getByRole('button', { name: 'Set aside' }).click();
  await button('Put everything back').click();
  const forget = button('Remove from the list…');
  await forget.click();
  await dialog.getByText('Arpent will no longer be able to put these 6 files back').waitFor();
  await page.keyboard.press('Escape');
  await forget.click();
  await dialog.getByRole('button', { name: 'Remove from the list' }).click();
  await main.getByRole('heading', { name: 'Set aside' }).waitFor({ state: 'detached' });

  assert.deepEqual(problems, []);
  console.log('smoke: ok');
} finally {
  await browser.close();
  await server.close();
}
