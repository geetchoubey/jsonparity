// "Options active" chips above the results (issue #7): one chip per option
// class that differs from the default, from the same data as the collapsed
// options panel. A chip jumps to the panel and opens it.

import { app } from '../state/store';
import { ERRORS_SUMMARY, optionsHaveErrors, shortSummary, summaryParts, DEFAULTS_SUMMARY } from '../state/optionsSummary';
import { revealOptions } from './OptionsBar';

export function ActiveOptions() {
  const o = app.options.value;
  const parts = summaryParts(o);
  const errors = optionsHaveErrors(o);
  if (parts.length === 0 && !errors) return null;
  const short = shortSummary(o);
  const label = (text: string) => `${text}. go to the options`;
  return (
    <div class="active-options" role="group" aria-label="Active options" data-testid="active-options">
      {parts.map((text, i) => (
        <button
          key={`${i}-${text}`}
          type="button"
          class="active-chip"
          data-testid="active-chip"
          title="Go to the options"
          onClick={revealOptions}
        >
          <span class="active-chip-full">{text}</span>
        </button>
      ))}
      {parts.length > 0 && short !== DEFAULTS_SUMMARY && (
        <button
          type="button"
          class="active-chip active-chip-short"
          data-testid="active-chip-short"
          aria-label={label(short)}
          onClick={revealOptions}
        >
          {short}
        </button>
      )}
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
  );
}
