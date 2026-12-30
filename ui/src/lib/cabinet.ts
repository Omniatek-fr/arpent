import { isWithin } from './paths';

/** A shelf as thin as this still shows its name. */
export const LEAST = 22;
/** The board under each shelf. */
export const BOARD = 3;
/** Share of the height that always follows the sizes, even below hundreds of thin shelves. */
const TRUE_PART = 0.62;

/** Height of each shelf, board not counted. They fill `height` in proportion to the sizes,
 *  except those that would be too thin. Many thin ones make the cabinet higher than `height`. */
export function thicknesses(sizes: number[], height: number): number[] {
  const up = sizes.toSorted((a, b) => a - b);
  const room = height - sizes.length * BOARD;
  /** Pixels per byte, once the thin shelves have taken their share. */
  const scale = (shared: (thin: number) => number) => {
    let rest = up.reduce((a, s) => a + s, 0);
    let thin = 0;
    while (thin < up.length && (rest <= 0 || (up[thin]! * shared(thin)) / rest < LEAST)) rest -= up[thin++]!;
    return { thin, shared: shared(thin), ratio: rest > 0 ? shared(thin) / rest : 0 };
  };
  let out = scale((thin) => room - thin * LEAST);
  const least = height * TRUE_PART;
  if (out.thin && out.shared < least) out = scale(() => least);
  return sizes.map((s) => Math.max(LEAST, s * out.ratio));
}

/** The item of `folder` that is `path` or holds it; `null` outside of the folder. */
export function childHolding(folder: string, path: string): string | null {
  if (path === folder || !isWithin(path, folder)) return null;
  const end = path.indexOf('/', folder ? folder.length + 1 : 0);
  return end < 0 ? path : path.slice(0, end);
}
