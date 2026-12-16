// In-app routing (SPEC §15.1) with the History API: `/` (the tool) and the
// content routes. The tool stays mounted while hidden, so moving between
// routes never loses inputs, options or results. Links to a route are
// followed in place; back and forward work through `popstate`.

import { signal } from '@preact/signals';
import { canonical, ROUTES, routeFor, type RouteMeta } from '../routes';

const HOME = ROUTES[0] as RouteMeta;

export const route = signal<RouteMeta>(HOME);
/** Bumped on every in-app route change (not on the first load), with the
 *  fragment to scroll to, if any. */
export const routeChange = signal<{ n: number; hash: string }>({ n: 0, hash: '' });

const setAttr = (selector: string, attr: string, value: string): void => {
  document.head.querySelector(selector)?.setAttribute(attr, value);
};

/** The document title and the head metadata of a route (SPEC §19.1). */
export function applyHead(r: RouteMeta): void {
  document.title = r.title;
  setAttr('meta[name="description"]', 'content', r.description);
  setAttr('link[rel="canonical"]', 'href', canonical(r));
  setAttr('meta[property="og:title"]', 'content', r.title);
  setAttr('meta[property="og:description"]', 'content', r.social);
  setAttr('meta[property="og:url"]', 'content', canonical(r));
  setAttr('meta[name="twitter:title"]', 'content', r.title);
  setAttr('meta[name="twitter:description"]', 'content', r.social);
}

function show(r: RouteMeta, hash: string): void {
  if (r !== route.value) applyHead(r);
  route.value = r;
  routeChange.value = { n: routeChange.value.n + 1, hash };
}

/** Goes to an in-app route, adding a history entry. */
export function navigate(path: string, hash = ''): void {
  const r = routeFor(path);
  if (!r) return;
  // Already there: nothing to do (loading a sample keeps the scroll).
  if (r === route.value && hash === '') return;
  history.pushState(null, '', r.path + hash);
  show(r, hash);
}

/** Follows a click on a same-origin link to a route in place. Leaves alone
 *  modified clicks, other targets, downloads and links within the page. */
function onClick(e: MouseEvent): void {
  if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
  const a = e.target instanceof Element ? e.target.closest('a[href]') : null;
  if (!(a instanceof HTMLAnchorElement) || (a.target && a.target !== '_self') || a.hasAttribute('download')) return;
  const url = new URL(a.href);
  if (url.origin !== location.origin) return;
  const r = routeFor(url.pathname);
  if (!r) return;
  // A fragment link within the current route scrolls natively.
  if (r === route.value && url.hash !== '') return;
  e.preventDefault();
  navigate(r.path, url.hash);
}

function onPopState(): void {
  const r = routeFor(location.pathname);
  if (r && r !== route.value) show(r, location.hash);
}

/** Starts routing from the current URL; returns the cleanup. */
export function startRouter(): () => void {
  const r = routeFor(location.pathname) ?? HOME;
  route.value = r;
  // `/faq.html` and the like show their pretty URL.
  if (location.pathname !== r.path) history.replaceState(null, '', r.path + location.search + location.hash);
  document.addEventListener('click', onClick);
  window.addEventListener('popstate', onPopState);
  return () => {
    document.removeEventListener('click', onClick);
    window.removeEventListener('popstate', onPopState);
  };
}
