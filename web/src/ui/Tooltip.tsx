// Accessible tooltips (SPEC §15.6): shown on hover and on keyboard focus,
// dismissed with Esc, linked with aria-describedby. Positioned with CSS
// classes plus a CSSOM custom property only, so `style-src 'self'` holds.

import type { ComponentChildren } from 'preact';
import { useEffect, useId, useLayoutEffect, useRef, useState } from 'preact/hooks';

const EDGE = 8;

/** Keeps an open tooltip inside the viewport: shifts it sideways, and
 *  flips it above its trigger when there is no room below. */
function clampToViewport(el: HTMLElement): void {
  el.style.setProperty('--tip-shift', '0px');
  el.classList.remove('above');
  const r = el.getBoundingClientRect();
  const trigger = el.parentElement?.getBoundingClientRect();
  if (trigger && r.bottom > window.innerHeight - EDGE && trigger.top - r.height - 6 > EDGE) {
    el.classList.add('above');
  }
  const max = document.documentElement.clientWidth - EDGE;
  let shift = 0;
  if (r.right > max) shift = max - r.right;
  if (r.left + shift < EDGE) shift = EDGE - r.left;
  el.style.setProperty('--tip-shift', `${Math.round(shift)}px`);
}

interface TipProps {
  text: string;
  /** Renders the trigger; pass the id to its `aria-describedby`. */
  children: (tipId: string) => ComponentChildren;
  class?: string;
  /** A fixed id for the tooltip, so other controls can reference it. */
  id?: string | undefined;
  /** Also open on click/tap (touch devices may not focus buttons on tap). */
  openOnClick?: boolean;
}

/** Wraps a trigger and shows `text` while it is hovered or focused. */
export function Tip({ text, children, class: cls, id: fixedId, openOnClick = false }: TipProps) {
  const autoId = `tip${useId()}`;
  const id = fixedId ?? autoId;
  const [open, setOpen] = useState(false);
  const tipRef = useRef<HTMLSpanElement>(null);

  // Esc also works while only hovering (focus elsewhere); with focus inside
  // the wrapper's own key handler catches it right away.
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
    };
  }, [open]);

  useLayoutEffect(() => {
    if (open && tipRef.current) clampToViewport(tipRef.current);
  }, [open]);

  const show = () => {
    setOpen(true);
  };
  const hide = () => {
    setOpen(false);
  };
  return (
    <span
      class={cls ? `tip ${cls}` : 'tip'}
      onMouseEnter={show}
      onMouseLeave={hide}
      onFocusCapture={show}
      onBlurCapture={hide}
      onClick={openOnClick ? show : undefined}
      onKeyDown={(e) => {
        if (e.key === 'Escape') hide();
      }}
    >
      {children(id)}
      <span ref={tipRef} role="tooltip" id={id} class={open ? 'tooltip open' : 'tooltip'}>
        {text}
      </span>
    </span>
  );
}

/** A small "i" button that explains the thing it sits next to. */
export function InfoTip({ label, text, id }: { label: string; text: string; id?: string | undefined }) {
  return (
    <Tip text={text} class="info-tip" id={id} openOnClick>
      {(tipId) => (
        <button type="button" class="info" aria-label={label} aria-describedby={tipId}>
          <span aria-hidden="true">i</span>
        </button>
      )}
    </Tip>
  );
}

/** A visible label with an info tooltip next to it. */
export function TipLabel(props: {
  for?: string | undefined;
  id?: string | undefined;
  text: ComponentChildren;
  tipLabel: string;
  tip: string;
  tipId?: string | undefined;
}): ComponentChildren {
  return (
    <span class="field-label">
      {props.for ? (
        <label for={props.for} id={props.id}>
          {props.text}
        </label>
      ) : (
        <span id={props.id}>{props.text}</span>
      )}
      <InfoTip label={props.tipLabel} text={props.tip} id={props.tipId} />
    </span>
  );
}
