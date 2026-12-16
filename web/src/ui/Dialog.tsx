// The app's modal dialog (shortcuts, one-pane view, diagnostic report).

import type { ComponentChildren } from 'preact';
import { useEffect, useRef } from 'preact/hooks';

/** A native modal <dialog> bound to a signal-driven `open` flag. */
export function Dialog(props: {
  open: boolean;
  label: string;
  onClose: () => void;
  testId: string;
  wide?: boolean;
  children: ComponentChildren;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current;
    if (!d) return;
    if (props.open && !d.open) d.showModal();
    if (!props.open && d.open) d.close();
  }, [props.open]);
  return (
    <dialog
      ref={ref}
      class={props.wide ? 'dialog wide' : 'dialog'}
      aria-label={props.label}
      data-testid={props.testId}
      onClose={props.onClose}
    >
      <div class="dialog-head">
        <h2>{props.label}</h2>
        <button type="button" aria-label="Close" onClick={props.onClose}>
          ×
        </button>
      </div>
      {props.open && props.children}
    </dialog>
  );
}
