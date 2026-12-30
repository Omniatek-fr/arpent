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
    await text('Version 0.2');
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
}
