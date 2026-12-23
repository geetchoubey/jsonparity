// Page layout (SPEC §15.1): header with the navbar, the tool (input
// panels, options bar, Compare, results) and the content routes; dialogs,
// toasts, global keyboard shortcuts and drop handling.

import { useEffect } from 'preact/hooks';
import { navigate, route, routeChange, startRouter } from '../state/router';
import { deepActive, isEditable, shortcutFor } from '../state/shortcuts';
import { app, docLabel } from '../state/store';
import { setTheme, THEME_CHOICES, themeChoice } from '../state/theme';
import { Dialog } from './Dialog';
import { ActiveOptions } from './ActiveOptions';
import { OptionsBar } from './OptionsBar';
import { Panel } from './Panel';
import { JumpToResults } from './JumpToResults';
import { Results } from './Results';
import { RouteView } from './RouteView';
import { SampleMenu } from './SampleMenu';
import { Menu } from './Menu';
import { PaneView } from './rows';
import { ReportDialog } from './ReportDialog';

const SOURCE_URL = 'https://github.com/geetchoubey/jsonparity';

/** The logo (public/icons/jsonparity.svg), inline so its colours follow
 *  the theme: app.css styles its parts (`.logo .brace`, …), as an inline
 *  <style> would break `style-src 'self'`. Decorative: the wordmark text
 *  names the link. */
function Logo() {
  return (
    <svg class="logo" viewBox="0 0 128 128" width={28} height={28} aria-hidden="true" focusable="false">
      <rect class="background" width="128" height="128" rx="27" />
      <g fill="none" stroke-linecap="round" stroke-linejoin="round">
        <g class="brace" stroke-width="8">
          <path d="M40 30 C29 30 29 39 29 48 V51 C29 59 25 64 19 64 C25 64 29 69 29 77 V80 C29 89 29 98 40 98" />
          <path d="M88 30 C99 30 99 39 99 48 V51 C99 59 103 64 109 64 C103 64 99 69 99 77 V80 C99 89 99 98 88 98" />
        </g>
        <g stroke-width="9">
          <path class="added" d="M52 45 H76" />
          <path class="changed" d="M52 64 H76" />
          <path class="removed" d="M52 83 H76" />
        </g>
      </g>
    </svg>
  );
}

/** The theme choice (SPEC §15.6): a menu like "Try it out", its items
 *  single-choice (`menuitemradio`). */
function ThemeMenu() {
  const label = THEME_CHOICES.find((c) => c.value === themeChoice.value)?.label ?? "System";
  return (
    <Menu
      id="theme-menu"
      class="theme-menu"
      label={label}
      ariaLabel={`Theme: ${label}`}
      menuLabel="Theme"
      items={THEME_CHOICES.map((c) => ({
        key: c.value,
        content: c.label,
        checked: c.value === themeChoice.value,
        onSelect: () => {
          setTheme(c.value);
        },
      }))}
    />
  );
}

/** The wordmark links to the tool (in place, keeping the inputs; SPEC
 *  §15.1). On `/` it is also the page's h1; on a content route the route's
 *  own heading is the h1. Its name stays "JSON Parity"; the title says
 *  where it leads. */
function Wordmark({ onTool }: { onTool: boolean }) {
  if (onTool) {
    return (
      <h1 class="wordmark" tabIndex={-1}>
        <a class="home-link" href="/" aria-current="page" title="Back to compare">
          <Logo />
          JSON Parity
        </a>
      </h1>
    );
  }
  return (
    <a class="wordmark home-link" href="/" title="Back to compare">
      <Logo />
      JSON Parity
    </a>
  );
}

function Header() {
  const current = route.value;
  return (
    <header class="site-header app-header">
      <Wordmark onTool={current.content === null} />
      {/* The /privacy route (SPEC §15.1), followed in place: the tool stays
          mounted, so the inputs are kept. */}
      <a class="privacy-badge" href="/privacy">
        <svg class="icon" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
          <path d="M4 7V5a4 4 0 0 1 8 0v2h1v8H3V7h1zm2 0h4V5a2 2 0 0 0-4 0v2z" />
        </svg>
        {/* The tail hides visually where the header is tight; the link's name
            keeps it. */}
        <span>
          Runs locally<span class="badge-more"> — nothing is uploaded</span>
        </span>
      </a>
      <ThemeMenu />
      <nav class="site-nav" aria-label="Site">
        <a href="/how-it-works" aria-current={current.path === '/how-it-works' ? 'page' : undefined}>
          How it works
        </a>
        <SampleMenu />
        <button
          type="button"
          class="link"
          aria-label="Keyboard shortcuts (?)"
          aria-keyshortcuts="?"
          onClick={() => {
            app.helpOpen.value = true;
          }}
        >
          Shortcuts
        </button>
        <a href={SOURCE_URL} target="_blank" rel="noopener noreferrer">
          Source
        </a>
      </nav>
    </header>
  );
}

const SHORTCUTS: [string, string][] = [
  ['n / p', 'Next / previous change (not while typing)'],
  ['Ctrl/⌘ + Enter', 'Compare (works anywhere)'],
  ['Ctrl/⌘ + O', 'Open file into the focused panel, or Original if none is focused'],
  ['?', 'Shortcuts help (not while typing)'],
  ['Esc', 'Close dialogs / clear the row highlight'],
];

/** Opens the diagnostic report (SPEC §15.8) in place of the shortcuts. */
function openReport(): void {
  app.helpOpen.value = false;
  app.reportOpen.value = true;
}

function Help() {
  return (
    <Dialog
      open={app.helpOpen.value}
      label="Keyboard shortcuts"
      testId="help"
      onClose={() => {
        app.helpOpen.value = false;
      }}
    >
      <table class="shortcuts">
        <tbody>
          {SHORTCUTS.map(([k, v]) => (
            <tr key={k}>
              <th scope="row">
                <kbd>{k}</kbd>
              </th>
              <td>{v}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p class="dialog-actions">
        <button type="button" onClick={openReport}>
          Copy diagnostic report…
        </button>
      </p>
    </Dialog>
  );
}

function ConfirmDialog() {
  const req = app.confirm.value;
  return (
    <Dialog
      open={req !== null}
      label={req?.title ?? 'Confirm'}
      testId="confirm"
      onClose={() => {
        app.answerConfirm(false);
      }}
    >
      <p class="confirm-message">{req?.message}</p>
      <p class="dialog-actions">
        <button type="button" onClick={() => { app.answerConfirm(false); }}>
          Cancel
        </button>
        <button type="button" class="primary" data-testid="confirm-yes" onClick={() => { app.answerConfirm(true); }}>
          {req?.confirmLabel}
        </button>
      </p>
    </Dialog>
  );
}

function Pane() {
  const doc = app.paneDoc.value;
  return (
    <Dialog
      open={doc !== null}
      wide
      label={doc ? `${docLabel(doc)}: ${app.doc(doc).name ?? ''}` : 'Document'}
      testId="pane-dialog"
      onClose={() => {
        app.paneDoc.value = null;
      }}
    >
      {doc && <PaneView doc={doc} cache={app.paneRows} />}
    </Dialog>
  );
}

function Toasts() {
  return (
    <div class="toasts" role="status" aria-live="polite" data-testid="toasts">
      {app.toasts.value.map((t) => (
        <div key={t.id} class="toast">
          <span>{t.text}</span>
          {t.action && (
            <button type="button" class="toast-action" onClick={t.action.run}>
              {t.action.label}
            </button>
          )}
          <button type="button" aria-label="Dismiss" onClick={() => { app.dismissToast(t.id); }}>
            ×
          </button>
        </div>
      ))}
    </div>
  );
}

function Fatal() {
  if (!app.fatal.value) return null;
  return (
    <div class="fatal" role="alert">
      Internal engine error (E900). The engine failed twice and was stopped.{' '}
      <button type="button" onClick={() => { location.reload(); }}>
        Reload page
      </button>{' '}
      <button type="button" onClick={openReport}>
        Copy diagnostic report…
      </button>
    </div>
  );
}

function CompareBar() {
  const live = app.liveDiff.value;
  const blocker = app.compareBlocker.value;
  return (
    <div class="compare-bar">
      {!live && (
        <span class="compare-wrap" title={blocker ?? 'Compare (Ctrl/⌘ + Enter)'}>
          <button
            type="button"
            class="primary"
            disabled={blocker !== null}
            aria-describedby={blocker ? 'compare-why' : undefined}
            onClick={() => { app.compare(); }}
          >
            Compare
          </button>
          {blocker && (
            <span id="compare-why" class="visually-hidden">
              {blocker}
            </span>
          )}
        </span>
      )}
      {app.memoryWarning.value && (
        <span class="warning" role="status">
          These files may exceed browser memory.
        </span>
      )}
    </div>
  );
}

function runShortcut(e: KeyboardEvent): void {
  const active = deepActive(document.activeElement);
  const action = shortcutFor(e, isEditable(active));
  if (!action) return;
  // Dialogs and the content routes take only Esc.
  const blocked =
    app.helpOpen.value ||
    app.reportOpen.value ||
    app.confirm.value !== null ||
    app.paneDoc.value !== null || route.value.content !== null;
  if (blocked && action !== 'escape') return;
  switch (action) {
    case 'next':
    case 'prev':
      e.preventDefault();
      app.step(action === 'next' ? 1 : -1);
      return;
    case 'compare':
      // Captured before the editor sees it (CodeMirror binds Mod-Enter).
      e.preventDefault();
      e.stopPropagation();
      app.compare();
      return;
    case 'open':
      e.preventDefault();
      e.stopPropagation();
      app.openFile(app.focusedPanel() ?? 'A');
      return;
    case 'help':
      e.preventDefault();
      app.helpOpen.value = true;
      return;
    case 'escape':
      app.setHighlight(null);
      return;
  }
}

/** Files dropped anywhere go to the tool, which comes into view. */
function onWindowDrop(e: DragEvent): void {
  const files = Array.from(e.dataTransfer?.files ?? []);
  e.preventDefault();
  if (files.length === 0) return;
  navigate('/');
  app.dropFiles(files, null);
}

function onWindowDragOver(e: DragEvent): void {
  if (Array.from(e.dataTransfer?.types ?? []).includes('Files')) e.preventDefault();
}

/** After an in-app route change: the top of the page (or the linked
 *  fragment), and focus on the route's heading (SPEC §15.1). */
function useRouteFocus(): void {
  const change = routeChange.value;
  useEffect(() => {
    if (change.n === 0) return;
    const heading = document.querySelector<HTMLElement>('#route-view h1, .site-header h1');
    heading?.setAttribute('tabindex', '-1');
    heading?.focus({ preventScroll: true });
    const target = change.hash.length > 1 ? document.getElementById(decodeURIComponent(change.hash.slice(1))) : null;
    if (target) target.scrollIntoView();
    else window.scrollTo(0, 0);
  }, [change]);
}

export function App() {
  useEffect(() => {
    const stopRouter = startRouter();
    window.addEventListener('keydown', runShortcut, true);
    window.addEventListener('drop', onWindowDrop);
    window.addEventListener('dragover', onWindowDragOver);
    if (route.value.content === null && location.hash.length > 1) app.loadHash(location.hash);
    return () => {
      stopRouter();
      window.removeEventListener('keydown', runShortcut, true);
      window.removeEventListener('drop', onWindowDrop);
      window.removeEventListener('dragover', onWindowDragOver);
    };
  }, []);
  useRouteFocus();
  const onTool = route.value.content === null;

  return (
    <>
      {onTool && (
        <a class="skip-link" href="#results">
          Skip to results
        </a>
      )}
      <Header />
      <Fatal />
      {!onTool && <RouteView />}
      {/* The tool stays mounted on every route, hidden on content routes,
          so editors, worker and results survive navigation. */}
      <main id="tool" hidden={!onTool}>
        <div class="inputs">
          <Panel doc="A" />
          <div class="swap">
            <button
              type="button"
              aria-label="Swap Original and Modified"
              title="Swap A ⇄ B"
              onClick={() => { app.swap(); }}
            >
              ⇄
            </button>
          </div>
          <Panel doc="B" />
        </div>
        <OptionsBar />
        <CompareBar />
        <div id="results">
          <ActiveOptions />
          <Results />
        </div>
      </main>
      <Help />
      <ConfirmDialog />
      <ReportDialog />
      <Pane />
      <Toasts />
      {onTool && <JumpToResults />}
    </>
  );
}
