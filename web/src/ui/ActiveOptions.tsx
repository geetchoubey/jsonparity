// "Options active" chips above the results (issue #7): one chip per option
// class that differs from the default, from the same data as the collapsed
// options panel. A chip jumps to the panel and opens it.

import { useEffect, useRef, useState } from 'preact/hooks';
import { app } from '../state/store';
import { ERRORS_SUMMARY, optionsHaveErrors, summaryParts } from '../state/optionsSummary';
import { revealOptions } from './OptionsBar';

export function ActiveOptions() {
  const o = app.options.value;
  const parts = summaryParts(o);
  const errors = optionsHaveErrors(o);
  const shown = parts.length > 0 || errors;
  const row = useRef<HTMLDivElement>(null);
  // Which sides of the row have more chips out of sight, for the edge shadows.
  const [more, setMore] = useState({ left: false, right: false });
  const chipKey = parts.join('|') + (errors ? '!' : '');

  useEffect(() => {
    const el = row.current;
    if (!el) return;
    const update = () => {
      setMore({
        left: el.scrollLeft > 1,
        right: el.scrollLeft + el.clientWidth < el.scrollWidth - 1,
      });
    };
    update();
    el.addEventListener('scroll', update, { passive: true });
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(update);
    ro?.observe(el);
    return () => {
      el.removeEventListener('scroll', update);
      ro?.disconnect();
    };
  }, [shown, chipKey]);

  if (!shown) return null;
  return (
    <div
      class="active-options-wrap"
      data-more-left={more.left ? 'true' : 'false'}
      data-more-right={more.right ? 'true' : 'false'}
    >
    <div ref={row} class="active-options" role="group" aria-label="Active options" data-testid="active-options">
      {parts.map((text, i) => (
        <button
          key={`${i}-${text}`}
          type="button"
          class="active-chip"
          data-testid="active-chip"
          title="Go to the options"
          onClick={revealOptions}
        >
          {text}
        </button>
      ))}
      {errors && (
        <button
          type="button"
          class="active-chip active-chip-errors"
          data-testid="active-chip-errors"
          onClick={revealOptions}
        >
          {ERRORS_SUMMARY}
        </button>
      )}
    </div>
    </div>
  );
}
