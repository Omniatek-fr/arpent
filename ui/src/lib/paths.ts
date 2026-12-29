import type { Target } from './api';

export const join = (dir: string, name: string) => (dir ? `${dir}/${name}` : name);
export const parentOf = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf('/')));
export const nameOf = (path: string) => path.slice(path.lastIndexOf('/') + 1);
export const isWithin = (path: string, dir: string) => dir === '' || path === dir || path.startsWith(`${dir}/`);
export const sameTarget = (a: Target, b: Target) => a.location === b.location && a.path === b.path;

/** Control and direction characters could disguise a name ("exe.photo.jpg"): made visible. */
export const shown = (name: string) =>
  name.replace(/[\u0000-\u001f\u007f-\u009f\u200e\u200f\u2028-\u202e\u2066-\u2069]/g, '\ufffd');
