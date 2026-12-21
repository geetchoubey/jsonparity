// Rows are formatted by the worker on request (SPEC §14.3). The cache holds
// pages of rows and asks for missing pages while rendering.

import { signal } from '@preact/signals';
import type { Row } from '../worker/protocol';

export const ROW_PAGE = 200;

export class RowCache {
  /** Bumped whenever rows arrive or the cache resets (re-render). */
  readonly tick = signal(0);
  /** Total rows; `-1` until the first page tells it (one-pane view). */
  total = 0;
  /** Stale results keep their rows but fetch nothing new. */
  frozen = false;
  private readonly pages = new Map<number, Row[]>();
  private readonly pending = new Map<number, number>();
  private readonly requested = new Set<number>();

  constructor(private readonly fetch: (start: number, count: number) => number) {}

  reset(total: number): void {
    this.total = total;
    this.pages.clear();
    this.pending.clear();
    this.requested.clear();
    this.tick.value += 1;
    if (total < 0) this.request(0);
  }

  /** A loaded page of rows, without requesting it. */
  page(p: number): readonly Row[] | undefined {
    return this.pages.get(p);
  }

  /** Row `i`, or `undefined` while its page is loading. */
  row(i: number): Row | undefined {
    const page = Math.floor(i / ROW_PAGE);
    const rows = this.pages.get(page);
    if (rows) return rows[i - page * ROW_PAGE];
    this.request(page);
    return undefined;
  }

  private request(page: number): void {
    if (this.frozen || this.requested.has(page)) return;
    this.requested.add(page);
    this.pending.set(this.fetch(page * ROW_PAGE, ROW_PAGE), page);
  }

  /** Handles a `rowsResult`; returns whether it was this cache's. */
  receive(req: number, json: string, total: number): boolean {
    const page = this.pending.get(req);
    if (page === undefined) return false;
    this.pending.delete(req);
    this.pages.set(page, JSON.parse(json) as Row[]);
    if (this.total < 0) this.total = total;
    this.tick.value += 1;
    return true;
  }
}
