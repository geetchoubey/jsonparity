// Deployment helpers: per-path `_headers` rules (SPEC §19), the service
// worker's precache list and build (SPEC §15.7), and its registration and
// update flow with fake browser objects.

import { describe, expect, it, vi } from 'vitest';
import { headersFor, META_CSP, parseRules, pathMatches, SITE_HEADERS, SITE_RULES } from '../site-headers.ts';
import { buildHash, compileServiceWorker, pageRoutes, pageUrl, precacheList } from '../sw-plugin.ts';
import { registerServiceWorker, swAllowed } from './serviceWorker';
import { app, UPDATE_TOAST } from './state/store';

describe('_headers rules', () => {
  const rules = parseRules(
    [
      '# comment',
      '/*',
      '  A: one',
      '  B: two',
      '/x/*',
      '  B: three',
      '/sw.js',
      '  ! a',
      '  A: own',
      '/:name/page',
      '  C: placeholder',
    ].join('\n'),
  );

  it('matches splats and placeholders', () => {
    expect(pathMatches('/*', '/')).toBe(true);
    expect(pathMatches('/assets/*', '/assets/a.js')).toBe(true);
    expect(pathMatches('/assets/*', '/privacy')).toBe(false);
    expect(pathMatches('/sw.js', '/swxjs')).toBe(false);
    expect(pathMatches('/:name/page', '/a/page')).toBe(true);
    expect(pathMatches('/:name/page', '/a/b/page')).toBe(false);
  });

  it('joins repeated headers with a comma and detaches with `!`', () => {
    expect(headersFor(rules, '/')).toEqual({ A: 'one', B: 'two' });
    expect(headersFor(rules, '/x/y')).toEqual({ A: 'one', B: 'two, three' });
    expect(headersFor(rules, '/sw.js')).toEqual({ B: 'two', A: 'own' });
    expect(headersFor(rules, '/q/page')).toEqual({ A: 'one', B: 'two', C: 'placeholder' });
  });

  it('public/_headers: pages, the service worker and the social card', () => {
    expect(SITE_HEADERS['Content-Security-Policy']).toContain("manifest-src 'self'");
    expect(SITE_HEADERS['Cross-Origin-Opener-Policy']).toBe('same-origin');
    expect(SITE_HEADERS['Cross-Origin-Resource-Policy']).toBe('same-origin');
    expect(META_CSP).not.toContain('frame-ancestors');
    const sw = headersFor(SITE_RULES, '/sw.js');
    expect(sw['Content-Security-Policy']).toBe("default-src 'none'; connect-src 'self'");
    expect(sw['Cache-Control']).toBe('no-cache');
    expect(headersFor(SITE_RULES, '/og.png')['Cross-Origin-Resource-Policy']).toBe('cross-origin');
    // No header is ever joined with a comma (two rules attaching it).
    for (const path of ['/', '/privacy', '/sw.js', '/og.png', '/assets/a.js', '/manifest.webmanifest']) {
      const h = headersFor(SITE_RULES, path);
      expect(h['Content-Security-Policy'], path).not.toMatch(/,/);
      expect(h['Cross-Origin-Resource-Policy'], path).not.toMatch(/,/);
    }
  });
});

describe('service worker build', () => {
  const outputs = ['index.html', 'privacy.html', 'faq.html', '404.html', 'assets/a.js', 'assets/b.css', 'og.png'];

  it('pages are served at pretty URLs', () => {
    expect(pageUrl('index.html')).toBe('/');
    expect(pageUrl('privacy.html')).toBe('/privacy');
    expect(pageUrl('docs/index.html')).toBe('/docs/');
  });

  it('precaches every page but 404.html, the assets and the public files, nothing else', () => {
    expect(precacheList(outputs, ['icons/i.png', 'manifest.webmanifest'])).toEqual([
      '/',
      '/faq',
      '/privacy',
      '/assets/a.js',
      '/assets/b.css',
      '/icons/i.png',
      '/manifest.webmanifest',
    ]);
    expect(() => precacheList(['privacy.html'], [])).toThrow(/index\.html/);
    expect(pageRoutes(outputs)).toEqual({
      '/': '/',
      '/index.html': '/',
      '/faq': '/faq',
      '/faq.html': '/faq',
      '/privacy': '/privacy',
      '/privacy.html': '/privacy',
    });
  });

  it('the build hash depends on names and contents, not order', () => {
    const a = buildHash(new Map([['x', '1'], ['y', '2']]));
    expect(buildHash(new Map([['y', '2'], ['x', '1']]))).toBe(a);
    expect(buildHash(new Map([['x', '1'], ['y', '3']]))).not.toBe(a);
    expect(a).toMatch(/^[0-9a-f]{16}$/);
  });

  it('compiles to a small classic script with the values baked in', async () => {
    const code = await compileServiceWorker('abc123', ['/', '/assets/a.js'], { '/': '/' });
    expect(code).toContain('jsonparity-abc123');
    expect(code).toContain('/assets/a.js');
    expect(code).not.toMatch(/\bimport\b|\bexport\b|__SW_/);
    expect(code).toContain('skipWaiting');
    expect(code.length).toBeLessThan(3_000);
  });
});

class FakeTarget {
  readonly listeners = new Map<string, (() => void)[]>();
  addEventListener(type: string, fn: () => void): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), fn]);
  }
  emit(type: string): void {
    for (const fn of this.listeners.get(type) ?? []) fn();
  }
}

class FakeWorker extends FakeTarget {
  state = 'installing';
  readonly postMessage = vi.fn();
}

class FakeRegistration extends FakeTarget {
  waiting: FakeWorker | null = null;
  installing: FakeWorker | null = null;
}

class FakeContainer extends FakeTarget {
  controller: object | null = null;
  readonly reg = new FakeRegistration();
  readonly register = vi.fn(() => Promise.resolve(this.reg));
}

async function setup(controlled: boolean) {
  const container = new FakeContainer();
  container.controller = controlled ? {} : null;
  const offers: (() => void)[] = [];
  const reload = vi.fn();
  registerServiceWorker(container as unknown as ServiceWorkerContainer, (apply) => offers.push(apply), reload);
  await Promise.resolve();
  return { container, offers, reload };
}

describe('service worker registration', () => {
  it('only in production builds over HTTPS or on localhost', () => {
    expect(swAllowed({ protocol: 'https:', hostname: 'jsonparity.com' }, true)).toBe(true);
    expect(swAllowed({ protocol: 'http:', hostname: 'localhost' }, true)).toBe(true);
    expect(swAllowed({ protocol: 'http:', hostname: 'example.com' }, true)).toBe(false);
    expect(swAllowed({ protocol: 'https:', hostname: 'jsonparity.com' }, false)).toBe(false);
  });

  it('registers /sw.js for the whole site, bypassing the HTTP cache', async () => {
    const { container } = await setup(false);
    expect(container.register).toHaveBeenCalledWith('/sw.js', { scope: '/', updateViaCache: 'none' });
  });

  it('the first install offers nothing and never reloads', async () => {
    const { container, offers, reload } = await setup(false);
    const worker = new FakeWorker();
    container.reg.installing = worker;
    container.reg.emit('updatefound');
    worker.state = 'installed';
    worker.emit('statechange');
    container.emit('controllerchange');
    expect(offers).toEqual([]);
    expect(reload).not.toHaveBeenCalled();
  });

  it('a waiting update is offered; it is activated and the page reloaded only on request', async () => {
    const { container, offers, reload } = await setup(true);
    const worker = new FakeWorker();
    container.reg.installing = worker;
    container.reg.emit('updatefound');
    worker.state = 'installed';
    worker.emit('statechange');
    expect(offers).toHaveLength(1);
    expect(worker.postMessage).not.toHaveBeenCalled();
    offers[0]?.();
    expect(worker.postMessage).toHaveBeenCalledWith({ type: 'skipWaiting' });
    expect(reload).not.toHaveBeenCalled();
    container.emit('controllerchange');
    expect(reload).toHaveBeenCalledOnce();
  });

  it('the update toast stays until used, once', () => {
    const apply = vi.fn();
    app.offerUpdate(apply);
    app.offerUpdate(apply);
    const toasts = app.toasts.value.filter((t) => t.text === UPDATE_TOAST);
    expect(toasts).toHaveLength(1);
    expect(toasts[0]?.action?.label).toBe('Reload');
    toasts[0]?.action?.run();
    expect(apply).toHaveBeenCalledOnce();
    expect(app.toasts.value.some((t) => t.text === UPDATE_TOAST)).toBe(false);
  });
});
