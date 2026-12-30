// What the user points at is what an operation receives: each case here once acted on
// another item. Same requirements as smoke.mjs.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { preview } from 'vite';

const { chromium } = createRequire(import.meta.url)('playwright');
const server = await preview({ root: new URL('..', import.meta.url).pathname, preview: { port: 0 } });
const browser = await chromium.launch();

async function open(place = 'Data', query = '') {
  const page = await browser.newPage({ locale: 'en-US', viewport: { width: 1280, height: 800 } });
  page.on('pageerror', (e) => { throw e; });
  await page.goto(server.resolvedUrls.local[0] + query);
  await page.locator('nav .item.leaf', { hasText: place }).click();
  await page.locator('.shelf').first().waitFor();
  const row = (name) => page.locator('.row', { has: page.locator('.name', { hasText: new RegExp(`^${name}$`) }) });
  const shelf = (name) => page.locator('.shelf', { has: page.locator('.label .name', { hasText: new RegExp(`^${name}$`) }) });
  /** Name of what Delete proposes. */
  const proposed = async () => {
    const names = await page.locator('dialog[open] li').allInnerTexts();
    await page.keyboard.press('Escape');
    return names.map((n) => n.split('\n')[0]);
  };
  const shows = (title) => page.waitForFunction((t) => document.querySelector('.insight')?.innerText.includes(t), title);
  return { page, row, shelf, proposed, shows };
}

const cases = {
  async 'the outlined shelf, not its folder'() {
    const { page, row, shelf, proposed } = await open();
    await row('Projects').click();
    await shelf('old website').waitFor();
    await page.locator('.layer:not([inert]) .scroller').focus();
    while (!(await page.locator('.shelf.focused', { hasText: 'old website' }).count())) await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Delete');
    assert.deepEqual(await proposed(), ['old website']);
  },
  async 'the outlined shelf after going back up'() {
    const { page, row, shelf, proposed } = await open();
    await row('Photos').click();
    await shelf('2023').waitFor();
    await page.locator('.layer:not([inert]) .scroller').focus();
    await page.keyboard.press('ArrowDown');
    const name = await page.locator('.shelf.focused .label .name').innerText();
    await page.keyboard.press('Enter');
    await shelf(name).waitFor({ state: 'detached' });
    await page.waitForTimeout(400);
    await page.keyboard.press('ArrowLeft');
    await shelf(name).waitFor();
    await page.waitForTimeout(400);
    await page.keyboard.press('Delete');
    assert.deepEqual(await proposed(), [name]);
  },
  async 'a right click on the arrow of a row'() {
    const { page, row, proposed } = await open();
    await page.getByRole('button', { name: 'Tree', exact: true }).click();
    await row('Music').click();
    await row('Photos').locator('.twist').click({ button: 'right' });
    await page.getByRole('menuitem', { name: /^Delete(?! permanently)/ }).click();
    assert.deepEqual(await proposed(), ['Photos']);
    await row('résumé.txt').locator('.twist').click();
    await page.keyboard.press('Delete');
    assert.deepEqual(await proposed(), ['résumé.txt']);
  },
  async 'a click that ends a rename'() {
    const { page, row, proposed } = await open();
    await row('Music').click();
    await page.keyboard.press('F2');
    await page.keyboard.type('Songs');
    await row('Photos').click();
    await row('Songs').waitFor();
    await page.waitForTimeout(400);
    await page.keyboard.press('Delete');
    assert.deepEqual(await proposed(), ['Photos']);
  },
  async 'the shelves of the former disk'() {
    const { page, shelf } = await open('Data', '?slow');
    await page.locator('nav .item.leaf', { hasText: 'Media' }).click();
    await page.locator('.row', { hasText: 'Films' }).waitFor();
    assert.equal(await shelf('Survey archives').count(), 0);
  },
  async 'a folder deleted from the cabinet'() {
    const { page, row, shelf, shows } = await open();
    await row('Projects').click();
    await shelf('house plans').click();
    await shows('house plans');
    await page.waitForTimeout(400);
    await page.keyboard.press('Delete');
    await page.locator('dialog[open] .btn.primary').click();
    await shelf('old website').waitFor();
    assert.equal(await shelf('house plans').count(), 0);
    assert.equal(await page.getByText('not in the last scan').count(), 0);
  },
  async 'same names say where they are'() {
    const { page, row } = await open('Media');
    await page.getByRole('button', { name: 'Tree', exact: true }).click();
    for (const name of ['Series', 'Harbour', 'The Atlas']) {
      await row(name).locator('.twist').click();
      await page.waitForTimeout(300);
    }
    const seasons = row('Season 1');
    await seasons.nth(0).click();
    await seasons.nth(1).click({ modifiers: ['Control'] });
    await page.keyboard.press('Delete');
    const text = await page.locator('dialog[open]').innerText();
    assert.ok(text.includes('Series/Harbour') && text.includes('Series/The Atlas'), text);
  },
  async 'keyboard in and out of an empty folder'() {
    const { page, shelf } = await open();
    await page.locator('.layer:not([inert]) .scroller').focus();
    while (!(await page.locator('.shelf.focused', { hasText: 'Empty folder' }).count())) await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await page.getByText('No file to show in this folder.').waitFor();
    await page.waitForTimeout(300);
    await page.keyboard.press('ArrowLeft');
    await shelf('Photos').waitFor();
  },
};

cases['a new version: refused signature, cancel, later'] = async () => {
  const page = await browser.newPage({ locale: 'en-US', viewport: { width: 1280, height: 800 } });
  await page.goto(server.resolvedUrls.local[0] + '?update=password');
  await page.getByRole('button', { name: 'See what is new' }).click();
  const dialog = page.locator('dialog[open]');
  assert.ok((await dialog.innerText()).includes('asks for your password'));
  await dialog.getByRole('button', { name: 'Install and restart' }).click();
  await dialog.locator('progress').waitFor();
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await dialog.getByRole('button', { name: 'Install and restart' }).click();
  await dialog.getByText('does not carry the signature').waitFor();
  await dialog.getByRole('button', { name: 'Later' }).click();
  assert.equal(await dialog.count(), 0);
  assert.equal(await page.getByText('is available').count(), 0);
};

let failed = 0;
for (const [name, check] of Object.entries(cases)) {
  try {
    await check();
    console.log('ok', name);
  } catch (e) {
    failed++;
    console.error('FAILED', name, '\n', e.message);
  }
}
await browser.close();
await server.close();
process.exit(failed ? 1 : 0);
