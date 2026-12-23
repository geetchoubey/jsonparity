import { describe, expect, it } from 'vitest';
import { jumpShown } from './JumpToResults';

describe('jump-to-results visibility', () => {
  it('shows when the results arrive out of view', () => {
    expect(jumpShown(true, false, false)).toBe(true);
  });
  it('stays hidden when the results arrive in view', () => {
    expect(jumpShown(true, true, false)).toBe(false);
  });
  it('hides once the results come into view', () => {
    expect(jumpShown(false, true, true)).toBe(false);
  });
  it('does not reappear after it hid', () => {
    expect(jumpShown(false, false, false)).toBe(false);
  });
  it('stays while the results remain out of view', () => {
    expect(jumpShown(false, false, true)).toBe(true);
  });
});
