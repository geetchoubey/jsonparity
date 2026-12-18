import { describe, expect, it } from 'vitest';
import { DEFAULT_OPTIONS, type UiOptions } from './options';
import {
  OPTIONS_OPEN_KEY,
  optionsHaveErrors,
  readOptionsOpen,
  saveOptionsOpen,
  shortSummary,
  summarizeOptions,
  summaryParts,
} from './optionsSummary';

const opts = (change: (o: UiOptions) => void = () => undefined): UiOptions => {
  const o = structuredClone(DEFAULT_OPTIONS);
  change(o);
  return o;
};

describe('summarizeOptions', () => {
  it('says Defaults when nothing is set, ignoring blank rows and a dormant epsilon', () => {
    expect(summarizeOptions(opts())).toBe('Defaults');
    expect(
      summarizeOptions(
        opts((o) => {
          o.rules.push({ path: '', type: 'field', fields: '' });
          o.ignore.push('  ');
          o.tolerance.epsilon = '0.5';
        }),
      ),
    ).toBe('Defaults');
  });

  it('lists every option class that differs, in a fixed order', () => {
    const s = summarizeOptions(
      opts((o) => {
        o.rules.push({ path: '$.users[*]', type: 'field', fields: 'id' });
        o.tolerance = { mode: 'rel', epsilon: '0.001' };
        o.ignore = ['$.a', '$.b'];
        o.sortKeys = true;
      }),
    );
    expect(s).toBe('Match $.users[*] by id · Tolerance 0.1% · 2 ignored · sorted keys');
  });

  it('names a single ignore path and an absolute tolerance', () => {
    const s = summarizeOptions(
      opts((o) => {
        o.tolerance = { mode: 'abs', epsilon: '1e-9' };
        o.ignore = ['$.updatedAt'];
      }),
    );
    expect(s).toBe('Tolerance ±1e-9 · Ignore $.updatedAt');
  });

  it('describes composite and first-of keys and counts many rules', () => {
    expect(
      summarizeOptions(
        opts((o) => {
          o.rules.push({ path: '$.a', type: 'composite', fields: 'type, id' });
          o.rules.push({ path: '$.b', type: 'firstOf', fields: 'id, _id' });
        }),
      ),
    ).toBe('Match $.a by type + id · Match $.b by first of id, _id');
    expect(
      summarizeOptions(
        opts((o) => {
          for (const p of ['$.a', '$.b', '$.c']) o.rules.push({ path: p, type: 'field', fields: 'id' });
        }),
      ),
    ).toBe('3 key rules');
  });

  it('flags invalid values rather than hiding them', () => {
    const badTol = opts((o) => {
      o.tolerance = { mode: 'abs', epsilon: 'x' };
    });
    expect(summarizeOptions(badTol)).toBe('Tolerance (invalid)');
    const badIgnore = opts((o) => {
      o.ignore = ['$.a', '$'];
    });
    expect(summarizeOptions(badIgnore)).toContain('(1 invalid)');
  });
});

describe('options panel preference', () => {
  const store = (v: string | null) => ({ getItem: () => v });

  it('defaults to open when wide and collapsed when narrow', () => {
    expect(readOptionsOpen(store(null), false)).toBe(true);
    expect(readOptionsOpen(store(null), true)).toBe(false);
    expect(readOptionsOpen(null, true)).toBe(false);
  });

  it('lets an explicit choice override the width default', () => {
    expect(readOptionsOpen(store('1'), true)).toBe(true);
    expect(readOptionsOpen(store('0'), false)).toBe(false);
    expect(readOptionsOpen(store('junk'), true)).toBe(false);
  });

  it('stores only the flag, and survives blocked storage', () => {
    const seen: [string, string][] = [];
    saveOptionsOpen({ setItem: (k, v) => void seen.push([k, v]) }, false);
    expect(seen).toEqual([[OPTIONS_OPEN_KEY, '0']]);
    const blocked = () => {
      throw new Error('blocked');
    };
    expect(() => {
      saveOptionsOpen({ setItem: blocked }, true);
    }).not.toThrow();
    expect(readOptionsOpen({ getItem: blocked }, false)).toBe(true);
  });
});

describe('shortSummary and optionsHaveErrors', () => {
  it('shortens to whether anything is set', () => {
    expect(shortSummary(opts())).toBe('Defaults');
    expect(shortSummary(opts((o) => { o.sortKeys = true; }))).toBe('Options are set');
  });

  it('flags invalid options and not blank or valid ones', () => {
    expect(optionsHaveErrors(opts())).toBe(false);
    expect(optionsHaveErrors(opts((o) => { o.rules.push({ path: '', type: 'field', fields: '' }); }))).toBe(false);
    expect(optionsHaveErrors(opts((o) => { o.tolerance = { mode: 'abs', epsilon: '0' }; }))).toBe(true);
    expect(optionsHaveErrors(opts((o) => { o.tolerance = { mode: 'abs', epsilon: '0.5' }; }))).toBe(false);
    expect(optionsHaveErrors(opts((o) => { o.rules.push({ path: '$.a[*]', type: 'field', fields: '' }); }))).toBe(true);
    expect(optionsHaveErrors(opts((o) => { o.ignore.push('$.['); }))).toBe(true);
  });
});

describe('summaryParts (the active-options chips)', () => {
  it('gives no chips at the defaults, so none are shown', () => {
    expect(summaryParts(opts())).toEqual([]);
  });

  it('gives one chip per option class, and joins to the panel summary', () => {
    const o = opts((x) => {
      x.rules.push({ path: '$.users[*]', type: 'field', fields: 'id' });
      x.tolerance = { mode: 'rel', epsilon: '0.001' };
      x.ignore = ['$.a', '$.b'];
      x.sortKeys = true;
    });
    expect(summaryParts(o)).toEqual(['Match $.users[*] by id', 'Tolerance 0.1%', '2 ignored', 'sorted keys']);
    expect(summaryParts(o).join(' · ')).toBe(summarizeOptions(o));
  });

  it('updates as options change', () => {
    expect(summaryParts(opts((x) => { x.tolerance = { mode: 'abs', epsilon: '0.5' }; }))).toEqual(['Tolerance ±0.5']);
    expect(summaryParts(opts((x) => { x.tolerance = { mode: 'off', epsilon: '0.5' }; }))).toEqual([]);
  });
});
