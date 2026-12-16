// Routes (SPEC §15.1, §19.1): lookup, the build's route head and the FAQ
// JSON-LD derived from the FAQ content.

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { faqJsonLd, routeHead } from '../vite.config';
import { canonical, ROUTES, routeFor } from './routes';

describe('routes', () => {
  it('finds a route by its pretty URL or its .html file, nothing else', () => {
    expect(routeFor('/')?.file).toBe('index.html');
    expect(routeFor('/index.html')?.path).toBe('/');
    expect(routeFor('/faq')?.content).toBe('faq');
    expect(routeFor('/faq.html')?.path).toBe('/faq');
    expect(routeFor('/faq/')).toBeNull();
    expect(routeFor('/no-such-page')).toBeNull();
  });

  it('gives every route a unique title and description', () => {
    expect(new Set(ROUTES.map((r) => r.title)).size).toBe(ROUTES.length);
    expect(new Set(ROUTES.map((r) => r.description)).size).toBe(ROUTES.length);
  });

  it('writes the route head with escaped values and absolute URLs', () => {
    const faq = routeFor('/faq')!;
    const head = routeHead(faq);
    expect(head).toContain(`<link rel="canonical" href="${canonical(faq)}" />`);
    expect(head).toContain('<meta property="og:type" content="article" />');
    expect(head).toContain(`<title>${faq.title}</title>`);
    expect(routeHead({ ...faq, title: 'a "b" & <c>' })).toContain('content="a &quot;b&quot; &amp; &lt;c>"');
  });

  it('derives the FAQPage JSON-LD from the <details> of the FAQ content', () => {
    const html = readFileSync(join(import.meta.dirname, '..', 'content', 'faq.html'), 'utf8');
    const block = faqJsonLd(html);
    const json = /<script type="application\/ld\+json">\n([\s\S]*)\n<\/script>/.exec(block)?.[1] ?? '';
    const data = JSON.parse(json) as { '@type': string; mainEntity: { name: string; acceptedAnswer: { text: string } }[] };
    expect(data['@type']).toBe('FAQPage');
    expect(data.mainEntity).toHaveLength((html.match(/<details>\s*<summary>/g) ?? []).length);
    expect(data.mainEntity[0]?.name).toBe('Is my JSON uploaded anywhere?');
    expect(data.mainEntity[0]?.acceptedAnswer.text).toMatch(/^No\. .* See Privacy for details\.$/);
    expect(json).not.toContain('</');
    expect(() => faqJsonLd('<p>none</p>')).toThrow(/no questions/);
  });
});
