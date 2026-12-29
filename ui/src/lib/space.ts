import type { Location, Space } from './api';

export const usedRatio = (s: Space) => (s.total > 0 ? Math.min(1, Math.max(0, (s.total - s.free) / s.total)) : 0);
export const isFull = (s: Space | null) => !!s && s.total > 0 && usedRatio(s) > 0.9;

/** One entry for each real disk: locations on the same disk count once. */
export function disks(locations: Location[]): { space: Space; places: Location[] }[] {
  const groups = new Map<string, { space: Space; places: Location[] }>();
  for (const l of locations) {
    if (!l.space) continue;
    const key = l.spaceGroup ?? `\0${l.id}`;
    const known = groups.get(key);
    if (known) known.places.push(l);
    else groups.set(key, { space: l.space, places: [l] });
  }
  return [...groups.values()];
}
