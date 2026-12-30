import type { Job } from '../api';
import { i18n } from '../i18n/index.svelte';
import { app } from './app.svelte';

/** A search for duplicates first waits for the scan of its places, which is another operation. */
const waiting = ({ kind, progress: p }: Job) => kind === 'duplicates' && !p.bytesTotal && !p.filesTotal;
export const scanOf = (j: Job): Job | undefined =>
  waiting(j) ? app.running.find((s) => s.kind === 'scan' && s.title === j.progress.current) : undefined;

/** Part done, 0 to 1; `null` when the total is not known. */
export function portion(j: Job): number | null {
  const { progress: p } = scanOf(j) ?? j;
  return p.bytesTotal ? Math.min(1, p.bytesDone / p.bytesTotal) : p.filesTotal ? Math.min(1, p.filesDone / p.filesTotal) : null;
}
/** What is being read. */
export const reading = (j: Job): string => (waiting(j) ? (scanOf(j)?.progress.current ?? '') : j.progress.current);

export function pace(j: Job): string {
  const { t } = i18n;
  if (waiting(j)) {
    const scan = scanOf(j);
    return scan ? t.jobRunning.scan + t.colon + pace(scan) : t.dup.preparing;
  }
  const rate = app.rates[j.id];
  const { bytesDone, bytesTotal, filesDone } = j.progress;
  const out = [
    // The bytes of an archive are counted twice, written then read back: a share is clearer.
    j.kind === 'archive' && bytesTotal ? i18n.percent(bytesDone / bytesTotal)
      : bytesTotal ? `${i18n.bytes(bytesDone)} / ${i18n.bytes(bytesTotal)}`
        : t.scanProgress(i18n.number(filesDone), i18n.bytes(bytesDone)),
  ];
  // The size read by a scan is not a throughput: folders are listed, files are not read.
  if (rate && j.kind !== 'scan' && rate.perSecond > 0) {
    out.push(t.perSecond(i18n.bytes(rate.perSecond)));
    if (bytesTotal) out.push(t.remaining(i18n.duration((bytesTotal - bytesDone) / rate.perSecond)));
  }
  return out.join(', ');
}
