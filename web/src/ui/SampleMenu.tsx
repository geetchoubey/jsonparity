// The header's "Try it out" menu (SPEC §15.4): a menu button listing the
// built-in samples (keyboard behaviour in ./Menu).

import { SAMPLES } from '../state/sample';
import { navigate } from '../state/router';
import { app } from '../state/store';
import { Menu } from './Menu';

export function SampleMenu() {
  return (
    <Menu
      id="sample-menu"
      class="sample-menu"
      label="Try it out"
      menuLabel="Samples"
      items={SAMPLES.map((s) => ({
        key: s.id,
        describedBy: `sample-detail-${s.id}`,
        content: (
          <>
            <span class="sample-label">{s.label}</span>
            <span id={`sample-detail-${s.id}`} class="sample-detail" aria-hidden="true">
              {s.detail}
            </span>
          </>
        ),
        onSelect: () => {
          app.requestSample(s.id);
          // From a content route, the tool comes into view.
          navigate('/');
        },
      }))}
    />
  );
}
