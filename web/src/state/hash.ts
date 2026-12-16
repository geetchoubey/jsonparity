// URL hash loading (SPEC §6.4): `#left=<data: value>&right=<data: value>`.

export interface HashInputs {
  left: Uint8Array | null;
  right: Uint8Array | null;
  /** A value was present but not an accepted `data:` form (toast). */
  unsupported: boolean;
}

export const HASH_TOAST = 'Only data: values are supported in the URL; nothing was fetched.';

/** Splits `a=1&b=2`. Each part is decoded with `decodeURIComponent`, which
 *  (unlike `URLSearchParams`) keeps `+`, so standard base64 survives. */
export function hashParams(hash: string): Map<string, string> {
  const out = new Map<string, string>();
  const body = hash.startsWith('#') ? hash.slice(1) : hash;
  for (const part of body.split('&')) {
    if (part === '') continue;
    const eq = part.indexOf('=');
    const key = eq < 0 ? part : part.slice(0, eq);
    const value = eq < 0 ? '' : part.slice(eq + 1);
    out.set(safeDecode(key), safeDecode(value));
  }
  return out;
}

function safeDecode(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

/** Standard base64 or base64url, padding optional, whitespace ignored. */
export function decodeBase64Any(b64: string): Uint8Array | null {
  const clean = b64.replace(/\s+/g, '').replace(/-/g, '+').replace(/_/g, '/').replace(/=+$/, '');
  if (!/^[A-Za-z0-9+/]*$/.test(clean) || clean.length % 4 === 1) return null;
  const padded = clean + '='.repeat((4 - (clean.length % 4)) % 4);
  try {
    const bin = atob(padded);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  } catch {
    return null;
  }
}

const BASE64_PREFIXES = ['data:application/json;base64,', 'data:text/plain;base64,', 'data:base64,'];

/** Decodes one accepted `data:` value to bytes, or `null`. */
export function decodeDataValue(value: string): Uint8Array | null {
  const lower = value.slice(0, 40).toLowerCase();
  if (lower.startsWith('data:,')) return new TextEncoder().encode(value.slice('data:,'.length));
  const prefix = BASE64_PREFIXES.find((p) => lower.startsWith(p));
  return prefix ? decodeBase64Any(value.slice(prefix.length)) : null;
}

export function parseHashInputs(hash: string): HashInputs {
  const params = hashParams(hash);
  let unsupported = false;
  const side = (name: string): Uint8Array | null => {
    const value = params.get(name);
    if (value === undefined) return null;
    const bytes = decodeDataValue(value);
    if (!bytes) unsupported = true;
    return bytes;
  };
  const left = side('left');
  const right = side('right');
  return { left, right, unsupported };
}
