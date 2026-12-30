// A real update of the real application (Linux), from a server on this machine. The copy
// must be built with a test key and the address http://127.0.0.1:8099/latest.json.
// Usage: node e2e/update.mjs <arpent or AppImage> <folder with latest.json and the packages> <expected: updated | refused | cancelled>
import { execFileSync, spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, readFileSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join, resolve } from 'node:path';

const [binary, folder] = process.argv.slice(2, 4).map((p) => resolve(p));
const expected = process.argv[4];
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
/** Processes of the application itself: its name is that of the program in every package. */
const running = () => {
  try {
    return execFileSync('pgrep', ['-x', 'arpent'], { encoding: 'utf8' }).trim().split('\n');
  } catch {
    return [];
  }
};
const server = createServer((q, r) => {
  const file = join(folder, basename(decodeURIComponent(q.url)));
  if (!existsSync(file)) return void r.writeHead(404).end();
  const body = readFileSync(file);
  r.writeHead(200, { 'content-length': body.length }).end(body);
}).listen(8099, '127.0.0.1');
const home = mkdtempSync(join(tmpdir(), 'arpent-update-'));
const env = { ...process.env, XDG_CONFIG_HOME: join(home, 'c'), XDG_DATA_HOME: join(home, 'd'), XDG_CACHE_HOME: join(home, 'k') };
const driver = spawn('tauri-driver', [], { env, stdio: 'ignore' });
const call = async (method, path, body) => {
  const r = await fetch(`http://127.0.0.1:4444${path}`, { method, body: body && JSON.stringify(body), headers: { 'content-type': 'application/json' } });
  const { value } = await r.json();
  if (value?.error) throw new Error(`${value.error}: ${value.message}`);
  return value;
};
let session;
for (let i = 0; i < 60 && !session; i++) {
  await pause(500);
  session = await call('POST', '/session', { capabilities: { alwaysMatch: { 'tauri:options': { application: binary } } } }).then((v) => v.sessionId, () => undefined);
}
let failed = false;
try {
  if (!session) throw new Error('Arpent did not start');
  await call('POST', `/session/${session}/timeouts`, { script: 120_000 });
  const ask = (command, args = {}) => call('POST', `/session/${session}/execute/async`, {
    script: `const done = arguments[arguments.length - 1];
      window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then((ok) => done({ ok }), (refusal) => done({ refusal }));`,
    args: [command, args],
  });
  const about = await ask('about');
  const found = await ask('check_update', { asked: true });
  console.log('running', about.ok.version, '| found', found.ok ? `${found.ok.version} ${found.ok.how}` : JSON.stringify(found));
  const before = running();
  const result = await ask('install_update').catch((e) => ({ gone: e.message.slice(0, 80) }));
  console.log('install', JSON.stringify(result));
  const code = result.refusal?.code;
  const got = result.gone ? 'updated' : { updateRefused: 'refused', cancelled: 'cancelled' }[code] ?? code;
  if (got !== expected) throw new Error(`expected ${expected}, got ${got}`);
  if (got === 'updated') {
    let after = [];
    for (let i = 0; i < 40 && !after.length; i++) {
      await pause(500);
      after = running().filter((pid) => !before.includes(pid));
    }
    if (!after.length) throw new Error('the new version did not start');
    // Still there after a moment: it did not give way to the old one.
    await pause(5000);
    if (!running().includes(after[0])) throw new Error('the new version did not stay');
    console.log('started again, process', after[0]);
  } else {
    const again = await ask('about');
    if (again.ok?.version !== about.ok.version) throw new Error('the application should still work');
  }
} catch (e) {
  failed = true;
  console.error(e.message);
}
await pause(4000);
if (session && expected !== 'updated') await call('DELETE', `/session/${session}`).catch(() => {});
driver.kill();
server.close();
process.exit(failed ? 1 : 0);
