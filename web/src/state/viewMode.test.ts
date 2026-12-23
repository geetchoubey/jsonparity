import { describe, expect, it } from 'vitest';
import { VIEW_MODE_KEY, effectiveViewMode, readViewChoice, saveViewChoice } from './viewMode';

describe('view mode preference', () => {
  const store = (v: string | null) => ({ getItem: () => v });

  it('uses a versioned key', () => {
    expect(VIEW_MODE_KEY).toMatch(/:v\d+$/);
  });
  it('defaults to unified when narrow and split when wide', () => {
    expect(effectiveViewMode(null, true)).toBe('unified');
    expect(effectiveViewMode(null, false)).toBe('split');
  });
  it('lets an explicit choice win at any width', () => {
    expect(effectiveViewMode('split', true)).toBe('split');
    expect(effectiveViewMode('unified', false)).toBe('unified');
  });
  it('reads only valid stored values', () => {
    expect(readViewChoice(store('unified'))).toBe('unified');
    expect(readViewChoice(store('split'))).toBe('split');
    expect(readViewChoice(store('junk'))).toBeNull();
    expect(readViewChoice(null)).toBeNull();
  });
  it('survives blocked storage', () => {
    const blocked = () => {
      throw new Error('blocked');
    };
    expect(() => {
      saveViewChoice({ setItem: blocked }, 'split');
    }).not.toThrow();
    expect(readViewChoice({ getItem: blocked })).toBeNull();
    const seen: [string, string][] = [];
    saveViewChoice({ setItem: (k, v) => void seen.push([k, v]) }, 'unified');
    expect(seen).toEqual([[VIEW_MODE_KEY, 'unified']]);
  });
});
