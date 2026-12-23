// A centered down-arrow that tells the user a compare or sample load changed
// the results below the fold (issue #9). It never scrolls on its own: it
// shows when the results arrive out of view, scrolls and focuses on click,
// and hides as soon as the results come into view.

import { useEffect, useState } from 'preact/hooks';
import { app } from '../state/store';

const RESULTS_ID = 'results-panel';

/** Smooth unless the user asked for reduced motion. */
export function scrollBehavior(): ScrollBehavior {
  return window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth';
}

/** Whether the arrow shows after an observer report. The first report says
 *  whether the results arrived in view; a later one can only hide it. */
export function jumpShown(first: boolean, intersecting: boolean, prev: boolean): boolean {
  return first ? !intersecting : prev && !intersecting;
}

export function JumpToResults() {
  const arrived = app.resultsArrived.value;
  const [shown, setShown] = useState(false);
  // The arrow only stands for results that exist: both inputs complete and
  // error free, and the results current. Clearing or breaking an input drops it.
  const live = app.summary.value !== null && app.bothReady.value && !app.stale.value;

  // Only a new arrival (not a re-render) decides whether to show.
  useEffect(() => {
    if (arrived === 0) return;
    const el = document.getElementById(RESULTS_ID);
    if (!el || typeof IntersectionObserver === 'undefined') return;
    let first = true;
    let shownNow = false;
    const observer = new IntersectionObserver((entries) => {
      const visible = entries[entries.length - 1]?.isIntersecting ?? false;
      shownNow = jumpShown(first, visible, shownNow);
      first = false;
      setShown(shownNow);
      if (!shownNow) observer.disconnect();
    });
    observer.observe(el);
    return () => {
      observer.disconnect();
      setShown(false);
    };
  }, [arrived]);

  const jump = () => {
    const el = document.getElementById(RESULTS_ID);
    if (!el) return;
    el.scrollIntoView({ behavior: scrollBehavior(), block: 'start' });
    el.focus({ preventScroll: true });
  };

  return (
    <>
      <div class="visually-hidden" role="status" aria-live="polite" data-testid="jump-status">
        {shown && live ? 'Results updated below.' : ''}
      </div>
      {shown && live && (
        <button
          type="button"
          class="jump-to-results"
          aria-label="Jump to results"
          title="Jump to results"
          data-testid="jump-to-results"
          onClick={jump}
        >
          <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true" focusable="false">
            <path d="M12 4v15M5 12l7 7 7-7" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" />
          </svg>
        </button>
      )}
    </>
  );
}
