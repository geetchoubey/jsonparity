import { describe, expect, it } from 'vitest';
import { emptyBaseline, isDirty } from './dirty';
import { DEFAULT_OPTIONS, OPTIONS_KEY, removeOptions, saveOptions, type UiOptions } from './options';
import { sampleById } from './sample';

const opts = (): UiOptions => structuredClone(DEFAULT_OPTIONS);

describe('isDirty', () => {
  it('is clean for empty inputs and default options', () => {
    expect(isDirty('', '', opts(), emptyBaseline())).toBe(false);
    expect(isDirty('  \n', '', opts(), emptyBaseline())).toBe(false);
  });

  it('is dirty after typing, a file card, or an options change', () => {
    expect(isDirty('{}', '', opts(), emptyBaseline())).toBe(true);
    expect(isDirty('', null, opts(), emptyBaseline())).toBe(true);
    const o = opts();
    o.tolerance = { mode: 'rel', epsilon: '0.1' };
    expect(isDirty('', '', o, emptyBaseline())).toBe(true);
  });

  it('measures against the loaded sample, not the empty default', () => {
    const s = sampleById('inventory');
    const base = { a: s.a, b: s.b, options: structuredClone(s.options) };
    expect(isDirty(s.a, s.b, structuredClone(s.options), base)).toBe(false);
    expect(isDirty(s.a + ' ', s.b, structuredClone(s.options), base)).toBe(false); // whitespace only at the ends
    expect(isDirty(s.a.replace('qty', 'quantity'), s.b, structuredClone(s.options), base)).toBe(true);
    expect(isDirty(s.a, s.b, opts(), base)).toBe(true);
    expect(isDirty('', '', opts(), base)).toBe(true);
  });
});

describe('saved options', () => {
  it('removeOptions forgets them', () => {
    const items = new Map<string, string>();
    const store = {
      getItem: (k: string) => items.get(k) ?? null,
      setItem: (k: string, v: string) => void items.set(k, v),
      removeItem: (k: string) => void items.delete(k),
    };
    saveOptions(store, { ...opts(), sortKeys: true });
    expect(items.has(OPTIONS_KEY)).toBe(true);
    removeOptions(store);
    expect(items.has(OPTIONS_KEY)).toBe(false);
  });
});
