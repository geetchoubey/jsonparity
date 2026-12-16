// Live O001 validation of array-key paths and ignore patterns (SPEC §11.2). Mirrors the core's
// pattern parser (crates/core/src/path.rs) so each rule's field can show its
// own message while typing; the engine validates again on `options`.

class PatternError extends Error {
  constructor(
    readonly at: number,
    readonly reason: string,
  ) {
    super(reason);
  }
}

const isNameStart = (c: string | undefined) => c !== undefined && /[A-Za-z_$]/.test(c);
const isNameChar = (c: string | undefined) => c !== undefined && /[A-Za-z0-9_$-]/.test(c);
const isDigit = (c: string | undefined) => c !== undefined && c >= '0' && c <= '9';

class Parser {
  i = 0;
  /** The last step names object keys (`.name`, `["s"]`, `.*`). */
  lastIsKey = false;
  constructor(private readonly s: string[]) {}

  peek(): string | undefined {
    return this.s[this.i];
  }

  eat(c: string): boolean {
    if (this.peek() !== c) return false;
    this.i += 1;
    return true;
  }

  fail(reason: string): never {
    throw new PatternError(this.i + 1, reason);
  }

  expect(c: string, reason: string): void {
    if (!this.eat(c)) this.fail(reason);
  }

  get done(): boolean {
    return this.i >= this.s.length;
  }

  step(): void {
    this.lastIsKey = true;
    const c = this.peek();
    if (c === '[') {
      this.bracket(false);
      return;
    }
    if (c !== '.') this.fail("expected '.' or '['");
    this.i += 1;
    const descendant = this.eat('.');
    if (descendant && this.peek() === '[') {
      this.bracket(true);
      return;
    }
    this.dotBody();
  }

  dotBody(): void {
    if (this.eat('*')) return;
    if (!isNameStart(this.peek())) this.fail("expected a name or '*'");
    while (isNameChar(this.peek())) this.i += 1;
  }

  bracket(descendant: boolean): void {
    this.i += 1;
    const c = this.peek();
    if (c === '*') {
      this.i += 1;
      this.lastIsKey = false;
    } else if (c === '"') this.string();
    else if (isDigit(c)) {
      if (descendant) this.fail("an index cannot follow '..'");
      this.index();
      this.lastIsKey = false;
    } else this.fail("expected '*', a string or an index");
    this.expect(']', "expected ']'");
  }

  string(): void {
    let j = this.i + 1;
    while (j < this.s.length && this.s[j] !== '"') j += this.s[j] === '\\' ? 2 : 1;
    if (j >= this.s.length) this.fail('unterminated string');
    try {
      JSON.parse(this.s.slice(this.i, j + 1).join(''));
    } catch {
      this.fail('invalid string literal');
    }
    this.i = j + 1;
  }

  index(): void {
    const start = this.i;
    while (isDigit(this.peek())) this.i += 1;
    const digits = this.s.slice(start, this.i).join('');
    if (digits.length > 1 && digits.startsWith('0')) {
      this.i = start;
      this.fail('index has a leading zero');
    }
    if (Number(digits) > 0xffff_ffff) {
      this.i = start;
      this.fail('index out of range');
    }
  }
}

const message = (e: PatternError) => `Invalid path pattern at character ${e.at}: ${e.reason}`;

/** Parses `src`; returns the parser, or the O001 message. */
function parse(src: string): Parser | string {
  const p = new Parser(Array.from(src));
  try {
    p.expect('$', "a pattern starts with '$'");
    while (!p.done) p.step();
    return p;
  } catch (e) {
    if (!(e instanceof PatternError)) throw e;
    return message(e);
  }
}

/** `null` if `src` is a valid pattern, else the O001 message. */
export function patternError(src: string): string | null {
  const p = parse(src);
  return typeof p === 'string' ? p : null;
}

/** The core's O001 reason for an ignore pattern ending with an index. */
export const IGNORE_END_REASON = 'an ignore pattern must end with a key step';

/** `null` if `src` is a valid ignore pattern (one that ends with a key
 *  step, SPEC §11.1), else the O001 message. */
export function ignorePatternError(src: string): string | null {
  const p = parse(src);
  if (typeof p === 'string') return p;
  return p.lastIsKey ? null : message(new PatternError(p.i + 1, IGNORE_END_REASON));
}
