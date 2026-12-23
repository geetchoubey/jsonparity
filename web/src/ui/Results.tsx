// Results area (SPEC §14.5, §14.6, §15.1): states, summary chips,
// navigation, fold buttons, export menu, the aligned view and the list of
// changes.

import type { ComponentChildren } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import type { DocId, Summary } from '../worker/protocol';
import { errorText, formatInt } from '../state/format';
import { app, docLabel, KIND_LABEL, KIND_ORDER, KIND_SYMBOL, track } from '../state/store';
import { ChangesList } from './ChangesList';
import { narrow, viewMode } from '../state/viewMode';
import { DiffView, switchViewMode } from './rows';

function Message({ children, testId }: { children: ComponentChildren; testId?: string }) {
  return (
    <div class="results-message" data-testid={testId ?? 'results-message'}>
      {children}
    </div>
  );
}

function Spinner({ units }: { units: number }) {
  return (
    <div class="running" role="status" data-testid="running">
      <span class="spinner" aria-hidden="true" />
      Comparing… {formatInt(Math.round(units))} units
    </div>
  );
}

function Diagnostics({ docs }: { docs: DocId[] }) {
  return (
    <div class="results-message diagnostics" role="alert" data-testid="results-invalid">
      {docs.map((doc) => {
        const d = app.doc(doc);
        const errors = d.ready?.diagnostics.filter((x) => x.severity === 'error') ?? [];
        return (
          <div key={doc}>
            <strong>{docLabel(doc)}</strong>
            <ul>
              {errors.map((e) => (
                <li key={`${e.code}${e.offset}`}>
                  {errorText(e)}
                  {e.hint && <span class="hint"> ({e.hint})</span>}
                </li>
              ))}
            </ul>
          </div>
        );
      })}
    </div>
  );
}

function KindChips({ summary }: { summary: Summary }) {
  const hidden = app.hidden.value;
  return (
    <>
      {KIND_ORDER.map((k) => (
        <button
          key={k}
          type="button"
          class={`chip k-${k}`}
          aria-pressed={!hidden.has(k)}
          data-testid={`chip-${k}`}
          title={`${hidden.has(k) ? 'Show' : 'Hide'} ${KIND_LABEL[k]}`}
          onClick={() => {
            app.toggleKind(k);
          }}
        >
          <span aria-hidden="true">{KIND_SYMBOL[k]}</span> {KIND_LABEL[k]} ({formatInt(summary.counts[k])})
        </button>
      ))}
    </>
  );
}

/** The kind filters: inline chips, or on a small screen a "Filters (n)"
 *  dropdown, n being how many kinds are hidden. */
function Chips({ summary }: { summary: Summary }) {
  const small = narrow.value;
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent) {
        if (e.key !== 'Escape') return;
        wrap.current?.querySelector<HTMLElement>('.filters-button')?.focus();
      } else if (wrap.current?.contains(e.target as Node)) return;
      setOpen(false);
    };
    document.addEventListener('pointerdown', close);
    document.addEventListener('keydown', close);
    return () => {
      document.removeEventListener('pointerdown', close);
      document.removeEventListener('keydown', close);
    };
  }, [open]);
  if (!small) {
    return (
      <div class="chips" role="group" aria-label="Show or hide change kinds">
        <KindChips summary={summary} />
      </div>
    );
  }
  return (
    <div class="filters" ref={wrap}>
      <button
        type="button"
        class="filters-button"
        aria-haspopup="true"
        aria-expanded={open}
        data-testid="filters-button"
        onClick={() => {
          setOpen(!open);
        }}
      >
        Filters ({formatInt(app.hidden.value.size)}) ▾
      </button>
      {open && (
        <div class="filters-items" role="group" aria-label="Show or hide change kinds">
          <KindChips summary={summary} />
        </div>
      )}
    </div>
  );
}

/** "N members ignored" when ignore rules removed members (SPEC §14.6). */
function IgnoredNote({ summary }: { summary: Summary }) {
  const ignored = summary.ignored.A + summary.ignored.B;
  if (ignored === 0) return null;
  const tip =
    `Ignore rules left out ${formatInt(summary.ignored.A)} member(s) of ${docLabel('A')} and ` +
    `${formatInt(summary.ignored.B)} of ${docLabel('B')}; they show greyed out with ⊘.`;
  return (
    <span class="ignored-note" title={tip} data-testid="ignored-note">
      ⊘ {formatInt(ignored)} {ignored === 1 ? 'member' : 'members'} ignored
    </span>
  );
}

function Navigation({ disabled }: { disabled: boolean }) {
  const n = app.visibleOps.value.length;
  track(app.current.value);
  const pos = app.currentPos();
  return (
    <div class="nav" role="group" aria-label="Change navigation">
      <button
        type="button"
        aria-label="Previous change (p)"
        disabled={disabled || n === 0}
        onClick={() => {
          app.step(-1);
        }}
      >
        ‹
      </button>
      <span class="nav-count" data-testid="nav-count" aria-live="polite">
        {pos < 0 ? '–' : formatInt(pos + 1)} of {formatInt(n)}
      </span>
      <button
        type="button"
        aria-label="Next change (n)"
        disabled={disabled || n === 0}
        onClick={() => {
          app.step(1);
        }}
      >
        ›
      </button>
    </div>
  );
}

/** Unified | Split: how the results show (issue #8). */
function ViewToggle() {
  const mode = viewMode.value;
  return (
    <div class="view-toggle" role="group" aria-label="Diff view">
      {(['unified', 'split'] as const).map((m) => (
        <button
          key={m}
          type="button"
          aria-pressed={mode === m}
          data-testid={`view-${m}`}
          onClick={() => {
            switchViewMode(m);
          }}
        >
          {m === 'unified' ? 'Unified' : 'Split'}
        </button>
      ))}
    </div>
  );
}

function ExportMenu({ disabled }: { disabled: boolean }) {
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent && e.key !== 'Escape') return;
      if (e.type === 'pointerdown' && wrap.current?.contains(e.target as Node)) return;
      setOpen(false);
    };
    document.addEventListener('pointerdown', close);
    document.addEventListener('keydown', close);
    return () => {
      document.removeEventListener('pointerdown', close);
      document.removeEventListener('keydown', close);
    };
  }, [open]);
  const item = (label: string, action: () => void) => (
    <button
      type="button"
      role="menuitem"
      onClick={() => {
        setOpen(false);
        action();
      }}
    >
      {label}
    </button>
  );
  return (
    <div class="menu" ref={wrap}>
      <button
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        disabled={disabled}
        onClick={() => {
          setOpen(!open);
        }}
      >
        Export{app.exporting.value ? '…' : ''} ▾
      </button>
      {open && (
        <div class="menu-items" role="menu" aria-label="Export">
          {item('Download JSON Patch', () => {
            app.downloadPatch();
          })}
          {item('Copy JSON Patch (≤ 10 MiB)', () => {
            app.copyPatch();
          })}
          {item('Copy summary', () => {
            app.copySummary();
          })}
        </div>
      )}
    </div>
  );
}

function ResultView({ summary }: { summary: Summary }) {
  const stale = app.stale.value;
  const running = app.running.value;
  const dimmed = stale || running !== null;
  const equivalent = summary.total === 0 || summary.equivalent;
  return (
    <div class="result">
      {running && <Spinner units={running.units} />}
      {stale && !running && (
        <div class="stale-note" role="status" data-testid="stale">
          Inputs changed —{' '}
          <button
            type="button"
            class="link"
            disabled={app.compareBlocker.value !== null}
            onClick={() => {
              app.compare();
            }}
          >
            Compare again
          </button>
        </div>
      )}
      {equivalent ? (
        <div class={dimmed ? 'banner equivalent dimmed' : 'banner equivalent'} data-testid="banner-equivalent">
          Equivalent under current options
        </div>
      ) : (
        <>
          <div class="result-toolbar">
            <Chips summary={summary} />
            <IgnoredNote summary={summary} />
            <Navigation disabled={dimmed} />
            <ViewToggle />
            <div class="fold-buttons">
              <button type="button" disabled={dimmed} onClick={() => { app.expand('all'); }}>
                Expand all
              </button>
              <button type="button" disabled={dimmed} onClick={() => { app.collapse('unchanged'); }}>
                Collapse unchanged
              </button>
            </div>
            <ExportMenu disabled={dimmed} />
          </div>
          {summary.truncated && (
            <div class="note">The list of changes shows the first 100,000; the export includes all.</div>
          )}
          <div class="result-body">
            <DiffView dimmed={dimmed} />
            <ChangesList dimmed={dimmed} />
          </div>
        </>
      )}
    </div>
  );
}

export function Results() {
  const a = app.docs[0].value;
  const b = app.docs[1].value;
  const summary = app.summary.value;
  const running = app.running.value;
  let body: ComponentChildren;
  const invalid = (['A', 'B'] as const).filter((d) => app.doc(d).status === 'invalid');
  if (a.status === 'empty' || b.status === 'empty') {
    body = <Message testId="results-empty">Add JSON on both sides to compare.</Message>;
  } else if (invalid.length > 0) {
    body = <Diagnostics docs={invalid} />;
  } else if (app.identical.value?.equal === true) {
    body = (
      <div class="banner identical" data-testid="banner-identical">
        {app.identical.value.exceptIgnored ? 'Identical except ignored paths' : 'Identical'}
      </div>
    );
  } else if (summary) {
    body = <ResultView summary={summary} />;
  } else if (running) {
    body = <Spinner units={running.units} />;
  } else if (!app.bothReady.value) {
    body = <Message>Parsing…</Message>;
  } else {
    body = (
      <Message>{app.liveDiff.value ? 'Comparing…' : 'Press Compare (Ctrl/⌘ + Enter) to see the differences.'}</Message>
    );
  }
  return (
    <section class="results" aria-label="Results" data-testid="results" id="results-panel" tabIndex={-1}>
      {body}
    </section>
  );
}
