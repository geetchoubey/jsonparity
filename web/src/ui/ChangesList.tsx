// List of changes (SPEC §14.5): a virtualized side panel with the kind
// symbol, display path and preview `a → b`. Enter on an item jumps to it.

import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { Op } from '../worker/protocol';
import { oneLine } from '../state/format';
import { app, KIND_LABEL, KIND_SYMBOL } from '../state/store';
import { virtualWindow, type Viewport } from '../state/virtual';

const ITEM_H = 26;
const PREVIEW_CHARS = 60;

function preview(op: Op): string {
  const cut = (s: string | null) => {
    const t = oneLine(s);
    return t.length > PREVIEW_CHARS ? `${t.slice(0, PREVIEW_CHARS)}…` : t;
  };
  if (op.kind === 'add') return cut(op.preview.b);
  if (op.kind === 'remove') return cut(op.preview.a);
  if (op.kind === 'move') return `[${op.from ?? '?'}] → [${op.to ?? '?'}]`;
  return `${cut(op.preview.a)} → ${cut(op.preview.b)}`;
}

function focusItem(list: HTMLElement, pos: number): void {
  const btn = list.querySelector<HTMLButtonElement>(`[data-pos="${pos}"]`);
  if (btn) {
    btn.focus();
    return;
  }
  // Not rendered yet: scroll it into the window, then focus.
  list.scrollTop = Math.max(0, pos * ITEM_H - list.clientHeight / 2);
  requestAnimationFrame(() => list.querySelector<HTMLButtonElement>(`[data-pos="${pos}"]`)?.focus());
}

export function ChangesList({ dimmed }: { dimmed: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const [vp, setVp] = useState<Viewport>({ scrollTop: 0, height: 400 });
  const ops = app.visibleOps.value;
  const current = app.current.value;
  const win = virtualWindow(vp, ops.length, ITEM_H, 4);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      setVp({ scrollTop: el.scrollTop, height: el.clientHeight });
    });
    ro.observe(el);
    return () => {
      ro.disconnect();
    };
  }, []);

  // Keep the current change visible in the list.
  const currentPos = current === null ? -1 : ops.findIndex((o) => o.i === current);
  useEffect(() => {
    const el = ref.current;
    if (!el || currentPos < 0) return;
    const top = currentPos * ITEM_H;
    if (top < el.scrollTop || top + ITEM_H > el.scrollTop + el.clientHeight) {
      el.scrollTop = Math.max(0, top - el.clientHeight / 2);
    }
  }, [currentPos]);

  const items = [];
  for (let pos = win.first; pos < win.end; pos++) {
    const op = ops[pos];
    if (!op) continue;
    const path = op.b?.path ?? op.a?.path ?? '$';
    const text = preview(op);
    items.push(
      <li key={op.i} class="change" role="listitem" style={{ top: `${win.top(pos)}px` }}>
        <button
          type="button"
          data-pos={pos}
          class={op.i === current ? 'change-btn current' : 'change-btn'}
          aria-current={op.i === current ? 'true' : undefined}
          title={`${KIND_LABEL[op.kind]} ${path}: ${text}`}
          disabled={dimmed}
          onClick={() => {
            app.jumpTo(op.i);
          }}
          onKeyDown={(e) => {
            const list = ref.current;
            if (!list) return;
            if (e.key === 'ArrowDown' && pos + 1 < ops.length) {
              e.preventDefault();
              focusItem(list, pos + 1);
            } else if (e.key === 'ArrowUp' && pos > 0) {
              e.preventDefault();
              focusItem(list, pos - 1);
            }
          }}
        >
          <span class={`sym k-${op.kind}`} role="img" aria-label={KIND_LABEL[op.kind]}>
            {KIND_SYMBOL[op.kind]}
          </span>
          <span class="change-path">{path}</span>
          <span class="change-preview">{text}</span>
        </button>
      </li>,
    );
  }

  return (
    <div
      class={dimmed ? 'changes dimmed' : 'changes'}
      ref={ref}
      onScroll={(e) => {
        const el = e.currentTarget;
        setVp({ scrollTop: el.scrollTop, height: el.clientHeight });
      }}
    >
      <ul
        class="changes-list"
        role="list"
        aria-label="List of changes"
        data-testid="changes-list"
        style={{ height: `${win.height}px` }}
      >
        {items}
      </ul>
    </div>
  );
}
