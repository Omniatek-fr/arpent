export async function scenario({ step, click, type, text, until, run, pause, port, share, existsSync, join }) {
  await step('2-server', async () => {
    await click('button', 'Add a server');
    await type('dialog input', `127.0.0.1:${port}`);
    await click('dialog button', 'Add');
    await text('prive');
  });
  await step('3-login', async () => {
    await click('button', 'More actions: 127.0.0.1');
    await click('[role=menuitem]', 'Sign in with another account');
    await type('dialog label.row input', 'essai');
    await type('dialog input#password', 'essai-mdp');
    await click('dialog button', 'Sign in');
    await until('no dialog left', "return !document.querySelector('dialog[open]')");
    await text('essai');
  });
  await step('4-explorer', async () => {
    await click('button.open', 'prive');
    await text('Vacances');
    await click('button', 'Scan');
    await until('folder size', "return [...document.querySelectorAll('.row')].some((r) => r.innerText.includes('Vacances') && /MB/.test(r.innerText))");
    await pause(600);
  });
  await step('4b-cabinet', async () => {
    await until('Vacances clicked once', `
      const row = [...document.querySelectorAll('.row')].find((r) => /^Vacances$/m.test(r.innerText));
      if (!row) return false;
      for (const t of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click'])
        row.dispatchEvent(new PointerEvent(t, { bubbles: true, button: 0 }));
      return true`);
    await until('its content in the cabinet', "const t = document.querySelector('.cabinet')?.innerText ?? ''; return t.includes('plan.csv') && t.includes('été') && !t.includes('film.mp4')");
    await pause(400);
  });
  await step('4c-tree', async () => {
    await click('button', 'Tree');
    await until('Vacances opened in place', `
      const row = [...document.querySelectorAll('.row')].find((r) => /^Vacances$/m.test(r.innerText));
      if (row?.getAttribute('aria-expanded') === 'false') row.querySelector('.twist').click();
      return [...document.querySelectorAll('.row')].some((r) => r.innerText.includes('plan.csv'))`);
    await pause(400);
  });
  await step('4d-about', async () => {
    await click('button', 'by Omniatek');
    await text('Version 0.');
    await text('MIT License');
    await click('dialog button', 'Close');
    await click('button', 'List');
  });
  const archive = async () => {
    await until('row selected', `
      const row = [...document.querySelectorAll('.row')].find((r) => /^Vacances$/m.test(r.innerText));
      if (!row) return false;
      for (const t of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click'])
        row.dispatchEvent(new PointerEvent(t, { bubbles: true, button: 0 }));
      return true`);
    await click('button', 'Compress');
    await pause(700);
  };
  await step('5-compress', archive);
  await step('6-question', async () => {
    await click('dialog button', 'Create the archive');
    await text('Delete the source folder?');
  });
  await step('7-kept', async () => {
    await click('dialog button', 'No, keep both');
    await text('Vacances.zip');
    if (!existsSync(join(share, 'Vacances/plan.csv'))) throw new Error('the source should still be there');
  });
  await step('8-deleted', async () => {
    await archive();
    await click('dialog button', 'Create the archive');
    await text('Delete the source folder?');
    await click('dialog button', 'Yes, delete the source');
    for (let i = 0; i < 60 && existsSync(join(share, 'Vacances')); i++) await pause(100);
    if (existsSync(join(share, 'Vacances'))) throw new Error('the source should be gone');
    if (!existsSync(join(share, 'Vacances (2).zip'))) throw new Error('the archive should be there');
    await until('row gone', "return ![...document.querySelectorAll('.row')].some((r) => /^Vacances$/m.test(r.innerText))");
  });
  const original = join(share, 'Photos/2019/IMG_1.jpg');
  const copy = join(share, 'Old computer/Photos/2019/IMG_1.jpg');
  const gone = async (path) => {
    for (let i = 0; i < 60 && existsSync(path); i++) await pause(100);
    if (existsSync(path)) throw new Error(`${path} should be gone`);
  };
  await step('9-duplicates', async () => {
    await click('nav button', 'Duplicates');
    await until('the share chosen', `
      const label = [...document.querySelectorAll('main li label')].find((l) => l.innerText.includes('prive'));
      const box = label?.querySelector('input');
      if (box && !box.checked) box.click();
      return box?.checked`);
    await click('button', 'Find duplicates');
    await text('3 files in common');
    const pairs = await run("return document.querySelectorAll('main button[aria-expanded]').length");
    if (pairs !== 1) throw new Error(`one pair expected, ${pairs} found`);
  });
  const setAside = async () => {
    await until('the pair opened', `
      const pair = [...document.querySelectorAll('main button[aria-expanded]')].find((b) => b.innerText.includes('files in common'));
      if (pair?.getAttribute('aria-expanded') === 'false') pair.click();
      return [...document.querySelectorAll('main label')].some((l) => l.innerText.trim().startsWith('Keep '))`);
    await until('the original kept', `
      const label = [...document.querySelectorAll('main label')].find((l) => /^Keep [AB]/.test(l.innerText.trim()) && !l.innerText.includes('Old computer'));
      label?.querySelector('input').click();
      return !!label`);
    await click('main button', 'Set aside…');
    await click('dialog button', 'Set aside');
    await gone(copy);
    if (!existsSync(original)) throw new Error('the original should still be there');
  };
  await step('10-set-aside', async () => {
    await setAside();
    await text('Put everything back');
  });
  await step('11-put-back', async () => {
    await click('main button', 'Put everything back');
    await until('no batch left', "return !document.body.innerText.includes('Put everything back')");
    if (!existsSync(copy)) throw new Error('the copy should be back');
  });
  await step('12-emptied', async () => {
    await click('main button', 'New search');
    await click('button', 'Find duplicates');
    await setAside();
    await click('main button', 'Empty…');
    await click('dialog button', 'Delete permanently');
    await until('no batch left', "return !document.body.innerText.includes('Put everything back')");
    await gone(join(share, 'Arpent-duplicates'));
    if (!existsSync(original) || existsSync(copy)) throw new Error('only the original should be there');
  });
}
