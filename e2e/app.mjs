// Drives the real application (WebKitGTK, Linux) through tauri-driver, on a throwaway
// Samba server. Needs: tauri-driver, WebKitWebDriver, smbd, a display (xvfb-run).
// Usage: node e2e/app.mjs <arpent binary> <work folder>
import { spawn, execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync, existsSync, rmSync, symlinkSync } from 'node:fs';
import { join, resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { scenario } from './scenario.mjs';

const [binary, work] = process.argv.slice(2).map((p) => resolve(p));
const samba = join(dirname(fileURLToPath(import.meta.url)), '../scripts/samba-essai.sh');
const PORT = '14480';
const HUB = 'http://127.0.0.1:4444';
const pause = (ms) => new Promise((r) => setTimeout(r, ms));

rmSync(work, { recursive: true, force: true });
const share = join(work, 'samba/prive');
mkdirSync(join(share, 'Vacances/été'), { recursive: true });
writeFileSync(join(share, 'Vacances/été/notes.txt'), 'bonjour '.repeat(400_000));
writeFileSync(join(share, 'Vacances/plan.csv'), 'a;b;c\n'.repeat(200_000));
writeFileSync(join(share, 'film.mp4'), Buffer.alloc(5_000_000, 7));
// The same photos twice, and a link that the server follows: that one is not a copy.
for (const folder of ['Photos/2019', 'Old computer/Photos/2019']) {
  mkdirSync(join(share, folder), { recursive: true });
  for (const n of [1, 2, 3]) writeFileSync(join(share, folder, `IMG_${n}.jpg`), Buffer.alloc(3_000_000, n));
}
symlinkSync('Photos', join(share, 'Link'));
execFileSync(samba, ['start', join(work, 'samba'), PORT], { stdio: 'ignore' });

const home = join(work, 'home');
mkdirSync(home, { recursive: true });
const env = { ...process.env, HOME: home, XDG_CONFIG_HOME: join(home, 'c'), XDG_DATA_HOME: join(home, 'd'), XDG_CACHE_HOME: join(home, 'k') };
const driver = spawn('tauri-driver', [], { env, stdio: ['ignore', 'inherit', 'inherit'] });

async function call(method, path, body) {
  const r = await fetch(HUB + path, { method, body: body && JSON.stringify(body), headers: { 'content-type': 'application/json' } });
  const { value } = await r.json();
  if (value?.error) throw new Error(`${path}: ${value.error} ${value.message}`);
  return value;
}
let session;
const s = (method, path, body) => call(method, `/session/${session}${path}`, body);
const run = (script, ...args) => s('POST', '/execute/sync', { script, args });
async function until(what, script, ...args) {
  for (let i = 0; i < 100; i++) {
    const v = await run(script, ...args);
    if (v) return v;
    await pause(150);
  }
  await shot('failure');
  throw new Error(`waited in vain: ${what}\n${await run('return document.body.innerText')}`);
}
const text = (t) => until(t, 'return document.body.innerText.includes(arguments[0])', t);
async function element(css, t) {
  const found = await until(`${css} ${t ?? ''}`, `
    return [...document.querySelectorAll(arguments[0])].reverse().find((e) => e.offsetParent !== null && !e.disabled &&
      (arguments[1] === null || e.innerText.trim() === arguments[1] || e.ariaLabel === arguments[1])) ?? null`, css, t ?? null);
  return Object.values(found)[0];
}
const KEY = 'element-6066-11e4-a52e-4f735466cecf';
/** The page can still move: servers are found meanwhile. */
async function click(css, t) {
  for (let i = 0; ; i++) {
    const id = await element(css, t);
    await run("arguments[0].scrollIntoView({ block: 'center' })", { [KEY]: id });
    try {
      return await s('POST', `/element/${id}/click`, {});
    } catch (e) {
      if (i === 4) throw e;
      await pause(300);
    }
  }
}
const type = async (css, value) => s('POST', `/element/${await element(css)}/value`, { text: value });
async function shot(name) {
  writeFileSync(join(work, `${name}.png`), Buffer.from(await s('GET', '/screenshot'), 'base64'));
}
async function step(name, f) {
  await f();
  await shot(name);
  console.log('ok', name);
}

let failed = false;
try {
  for (let i = 0; i < 50 && !session; i++) {
    await pause(200);
    session = await call('POST', '/session', { capabilities: { alwaysMatch: { 'tauri:options': { application: binary } } } })
      .then((v) => v.sessionId, (e) => (i === 49 ? Promise.reject(e) : undefined));
  }
  await s('POST', '/window/rect', { width: 1280, height: 820 });
  await step('1-storage', () => until('a local disk', "return document.body.innerText.includes('System') || document.body.innerText.includes('/build')"));
  console.log((await run('return document.body.innerText')).slice(0, 1500));
  if (process.env.STOP) throw new Error('stop');
  await scenario({ step, click, type, text, until, run, element, pause, port: PORT, share, existsSync, join, s });
} catch (e) {
  failed = true;
  console.error(e);
} finally {
  if (session) await call('DELETE', `/session/${session}`).catch(() => {});
  driver.kill();
  execFileSync(samba, ['stop', join(work, 'samba'), PORT], { stdio: 'ignore' });
}
process.exit(failed ? 1 : 0);
