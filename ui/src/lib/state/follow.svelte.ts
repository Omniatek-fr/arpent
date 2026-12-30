import type { ApiError, Target } from '../api';
import { toApiError } from '../backend';

export interface Answer<T> { target: Target; value: T | null; error: ApiError | null }
const PATIENCE = 150;
const SLOW = 400;

/** What the scan says of the folder that the panels show. The answer stays until the next
 *  one is there. Of the folders asked while one is being read, only the last is read; it
 *  does not wait for the end of a long reading. */
export class Follow<T> {
  answer = $state.raw<Answer<T> | null>(null);
  /** The answer takes long enough to say so. */
  slow = $state(false);
  #read: (target: Target) => Promise<T>;
  #wanted: Target | null = null;
  #turn = 0;
  #busy = false;
  #late: ReturnType<typeof setTimeout> | undefined;

  constructor(read: (target: Target) => Promise<T>) {
    this.#read = read;
  }
  ask(target: Target) {
    this.#wanted = target;
    this.#late ??= setTimeout(() => (this.slow = true), SLOW);
    if (!this.#busy) void this.#next();
  }
  async #next() {
    this.#busy = false;
    const target = this.#wanted;
    if (!target) return;
    this.#wanted = null;
    this.#busy = true;
    const turn = ++this.#turn;
    const patience = setTimeout(() => void this.#next(), PATIENCE);
    const answer: Answer<T> = { target, value: null, error: null };
    try {
      answer.value = await this.#read(target);
    } catch (e) {
      answer.error = toApiError(e);
    }
    clearTimeout(patience);
    if (turn !== this.#turn) return;
    if (!this.#wanted) {
      clearTimeout(this.#late);
      this.#late = undefined;
      this.slow = false;
      this.answer = answer;
    }
    void this.#next();
  }
}
