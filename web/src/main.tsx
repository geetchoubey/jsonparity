// Page entry: browser feature check (SPEC §22), engine worker, UI, and
// the service worker for offline use (SPEC §15.7).

import { render } from 'preact';
import { afterLoad, registerServiceWorker, swAllowed } from './serviceWorker';
import { featuresOk, moduleWorkerOptions, moduleWorkersOk } from './state/features';
import { app } from './state/store';
import { startTheme } from './state/theme';
import { App } from './ui/App';

export const UNSUPPORTED = 'This browser is not supported. Use a recent Chrome, Edge, Firefox or Safari.';

function showUnsupported(root: HTMLElement): void {
  const p = document.createElement('p');
  p.className = 'unsupported';
  p.setAttribute('role', 'alert');
  p.textContent = UNSUPPORTED;
  root.replaceChildren(p);
}

function boot(): void {
  const root = document.getElementById('app');
  if (!root) return;
  if (!featuresOk()) {
    showUnsupported(root);
    return;
  }
  // Counted for the diagnostic report (SPEC §15.8): the directive only.
  document.addEventListener('securitypolicyviolation', (e) => {
    app.stats.csp(e.effectiveDirective);
  });
  // Module workers: browsers without them never read `type`.
  const workerOptions = moduleWorkerOptions();
  // The worker is bundled as an ES module (`worker.format`); the options
  // are dynamic for the probe, hence the ignore comment.
  app.start(
    () => new Worker(new URL('./worker/engine.worker.ts', import.meta.url), /* @vite-ignore */ workerOptions),
  );
  if (!moduleWorkersOk()) {
    showUnsupported(root);
    return;
  }
  // The app replaces the static markup of the route's HTML file.
  root.replaceChildren();
  startTheme(window);
  render(<App />, root);
  if ('serviceWorker' in navigator && swAllowed(location, import.meta.env.PROD)) {
    afterLoad(() => {
      registerServiceWorker(
        navigator.serviceWorker,
        (apply) => {
          app.offerUpdate(apply);
        },
        () => {
          location.reload();
        },
      );
    });
  }
}

boot();
