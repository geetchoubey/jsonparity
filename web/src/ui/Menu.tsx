// A header menu button (the "Try it out" samples and the theme choice).
// Keyboard: Enter, Space or ↓ open it on the first item (↑ on the last);
// ↑/↓, Home and End move; Esc closes it and returns focus to the button;
// Tab or a click outside closes it.

import type { ComponentChildren } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';

export interface MenuItem {
  key: string;
  content: ComponentChildren;
  /** Set for a single-choice menu: the item renders as `menuitemradio`. */
  checked?: boolean;
  describedBy?: string;
  onSelect: () => void;
}

/** The index to focus after `key`, from `current` of `count` items. */
const MOVES: Record<string, (current: number, count: number) => number> = {
  ArrowDown: (i, n) => (i + 1) % n,
  ArrowUp: (i, n) => (i - 1 + n) % n,
  Home: () => 0,
  End: (_i, n) => n - 1,
};

export function Menu(props: {
  id: string;
  class: string;
  /** The trigger's visible content (a chevron follows it). */
  label: ComponentChildren;
  /** The trigger's accessible name, when it differs from its text. */
  ariaLabel?: string;
  /** The menu's accessible name. */
  menuLabel: string;
  items: MenuItem[];
}) {
  const { items } = props;
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  /** The item to focus once the menu has rendered. */
  const pending = useRef(0);

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) trigger.current?.focus();
  };

  const show = (focusIndex: number) => {
    pending.current = focusIndex;
    setOpen(true);
  };

  useEffect(() => {
    if (!open) return;
    refs.current[pending.current]?.focus();
    const outside = (e: PointerEvent) => {
      if (!wrap.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('pointerdown', outside);
    return () => {
      document.removeEventListener('pointerdown', outside);
    };
  }, [open]);

  const onTriggerKey = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    show(e.key === 'ArrowDown' ? 0 : items.length - 1);
  };

  const onMenuKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      close(true);
      return;
    }
    if (e.key === 'Tab') {
      close(false);
      return;
    }
    const move = MOVES[e.key];
    if (!move) return;
    e.preventDefault();
    const current = refs.current.indexOf(document.activeElement as HTMLButtonElement);
    refs.current[move(Math.max(current, 0), items.length)]?.focus();
  };

  return (
    <div class={`menu ${props.class}`} ref={wrap}>
      <button
        ref={trigger}
        type="button"
        class="link menu-button"
        aria-label={props.ariaLabel}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? props.id : undefined}
        onClick={() => {
          if (open) close(false);
          else show(0);
        }}
        onKeyDown={onTriggerKey}
      >
        {props.label}
        <svg class="chevron" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
          <path d="M3.5 6 8 10.5 12.5 6" />
        </svg>
      </button>
      {open && (
        <div id={props.id} class="menu-items" role="menu" aria-label={props.menuLabel} onKeyDown={onMenuKey}>
          {items.map((item, i) => (
            <button
              key={item.key}
              ref={(el) => {
                refs.current[i] = el;
              }}
              type="button"
              role={item.checked === undefined ? 'menuitem' : 'menuitemradio'}
              aria-checked={item.checked}
              tabIndex={-1}
              aria-describedby={item.describedBy}
              onClick={() => {
                close(true);
                item.onSelect();
              }}
            >
              {item.content}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
