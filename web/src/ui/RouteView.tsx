// A content route (SPEC §15.1, §19.1): its HTML from web/content/, the same
// markup the route's HTML file carries for crawlers and readers without
// JavaScript. Our own static markup, no user data.

import { ROUTE_CONTENT } from '../content';
import { route } from '../state/router';

export function RouteView() {
  const name = route.value.content;
  if (name === null) return null;
  return <main id="route-view" class="route-view" dangerouslySetInnerHTML={{ __html: ROUTE_CONTENT[name] }} />;
}
