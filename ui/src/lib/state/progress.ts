import type { Job } from '../api';
import { i18n } from '../i18n/index.svelte';
import { app } from './app.svelte';

/** Part done, 0 to 1; `null` when the total is not known. */
export const portion = ({ progress: p }: Job): number | null =>
  p.bytesTotal ? Math.min(1, p.bytesDone / p.bytesTotal) : p.filesTotal ? Math.min(1, p.filesDone / p.filesTotal) : null;

export function pace(j: Job): string {
  const { t } = i18n;
  const rate = app.rates[j.id];
  const { bytesDone, bytesTotal, filesDone } = j.progress;
  const out = [
    // The bytes of an archive are counted twice, written then read back: a share is clearer.
    j.kind === 'archive' && bytesTotal ? i18n.percent(bytesDone / bytesTotal)
      : bytesTotal ? `${i18n.bytes(bytesDone)} / ${i18n.bytes(bytesTotal)}`
        : t.scanProgress(i18n.number(filesDone), i18n.bytes(bytesDone)),
  ];
  // The size read by a scan is not a throughput: folders are listed, files are not read.
  // A search for duplicates begins with a scan of the new places.
  const scanning = j.kind === 'scan' || (j.kind === 'duplicates' && !bytesTotal);
  if (rate && !scanning && rate.perSecond > 0) {
    out.push(t.perSecond(i18n.bytes(rate.perSecond)));
    if (bytesTotal) out.push(t.remaining(i18n.duration((bytesTotal - bytesDone) / rate.perSecond)));
  }
  return out.join(', ');
}
