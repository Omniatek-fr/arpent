// Writes the file that tells installed copies about a new version.
// Usage: node scripts/latest-json.mjs <version> <folder with the packages and their .sig> <base URL> <notes.en> <notes.fr>
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const [version, folder, base, en, fr] = process.argv.slice(2);
if (!fr) throw new Error('usage: latest-json.mjs <version> <folder> <base URL> <notes.en> <notes.fr>');
const files = readdirSync(folder);
const platform = (end) => {
  const found = files.filter((f) => f.endsWith(end) && f.includes(`_${version}_`));
  if (found.length !== 1) throw new Error(`${found.length} files for ${version} ending with ${end}`);
  return { url: `${base}/${encodeURIComponent(found[0])}`, signature: readFileSync(join(folder, `${found[0]}.sig`), 'utf8').trim() };
};
const [deb, appimage, nsis] = ['.deb', '.AppImage', '-setup.exe'].map(platform);
const text = (file) => readFileSync(file, 'utf8').trim();
const latest = {
  version, pub_date: new Date().toISOString(), notes: text(en), notesFr: text(fr),
  platforms: {
    'linux-x86_64-deb': deb, 'linux-x86_64-appimage': appimage, 'linux-x86_64': appimage,
    'windows-x86_64-nsis': nsis, 'windows-x86_64': nsis,
  },
};
writeFileSync(join(folder, 'latest.json'), `${JSON.stringify(latest, null, 2)}\n`);
console.log(`latest.json for ${version}`);
