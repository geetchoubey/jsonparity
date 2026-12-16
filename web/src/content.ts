// The content routes' HTML (SPEC §19.1): the same files the build includes
// into each route's HTML (vite.config.ts), bundled so that in-app
// navigation needs no request (`connect-src 'none'`). Our own static
// markup, no user data.

import faq from '../content/faq.html?raw';
import howItWorks from '../content/how-it-works.html?raw';
import privacy from '../content/privacy.html?raw';
import type { ContentName } from './routes';

const strip = (html: string): string => html.replace(/<!--[\s\S]*?-->\s*/g, '').trim();

export const ROUTE_CONTENT: Record<ContentName, string> = {
  'how-it-works': strip(howItWorks),
  faq: strip(faq),
  privacy: strip(privacy),
};
