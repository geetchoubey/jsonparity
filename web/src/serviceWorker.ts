// Service worker registration and the update flow (SPEC §15.7). The worker
// is registered after the page has loaded, in production builds over HTTPS
// or on localhost. A new version waits until the user chooses "Reload" in
// the update toast; it is never activated automatically, and the page
// never asks the browser to look for updates (the browser checks /sw.js
// itself when a page of the site is opened).

export const SW_URL = '/sw.js';

/** Whether this page may register the service worker. */
export function swAllowed(loc: Pick<Location, 'protocol' | 'hostname'>, prod: boolean): boolean {
  if (!prod) return false;
  return loc.protocol === 'https:' || loc.hostname === 'localhost' || loc.hostname === '127.0.0.1';
}

/** Registers `/sw.js`; `offer` is called when a new version is waiting
 *  and the page is controlled by an older one, with the function that
 *  activates it and then reloads the page. */
export function registerServiceWorker(
  container: ServiceWorkerContainer,
  offer: (apply: () => void) => void,
  reload: () => void,
): void {
  let reloading = false;
  container.addEventListener('controllerchange', () => {
    if (reloading) reload();
  });
  const offerFor = (worker: ServiceWorker): void => {
    // The first install replaces nothing.
    if (!container.controller) return;
    offer(() => {
      reloading = true;
      worker.postMessage({ type: 'skipWaiting' });
    });
  };
  container.register(SW_URL, { scope: '/', updateViaCache: 'none' }).then(
    (reg) => {
      const watch = (worker: ServiceWorker | null): void => {
        worker?.addEventListener('statechange', () => {
          if (worker.state === 'installed') offerFor(worker);
        });
      };
      if (reg.waiting) offerFor(reg.waiting);
      // An update the browser started before this page registered.
      watch(reg.installing);
      reg.addEventListener('updatefound', () => {
        watch(reg.installing);
      });
    },
    () => {
      // Blocked or unavailable (private mode, policy): the app works without it.
    },
  );
}

/** Runs `fn` once the page has loaded. */
export function afterLoad(fn: () => void): void {
  if (document.readyState === 'complete') fn();
  else window.addEventListener('load', fn, { once: true });
}
