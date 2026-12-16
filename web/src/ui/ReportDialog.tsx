// The diagnostic report dialog (SPEC §15.8): shows the exact text that Copy
// puts on the clipboard. The text is built on the page from the session
// counters and a few browser facts; nothing is sent or stored.

import { useEffect, useState } from 'preact/hooks';
import { featureChecks } from '../state/features';
import { buildReport } from '../state/report';
import type { ReportEnvironment } from '../state/sessionStats';
import { app } from '../state/store';
import { themeChoice, themeIsDark } from '../state/theme';
import { Dialog } from './Dialog';

const CACHE_RE = /^jsonparity-[0-9a-f]{16}$/;

interface UaData {
  brands?: { brand: string; version: string }[];
  platform?: string;
}

/** The offline cache's name, read locally (no request). */
async function offlineCache(): Promise<string | null> {
  if (typeof caches === 'undefined') return null;
  try {
    return (await caches.keys()).find((k) => CACHE_RE.test(k)) ?? null;
  } catch {
    return null;
  }
}

/** The user agent, plus the low-entropy `userAgentData` where present. */
function userAgent(): string {
  const data = (navigator as { userAgentData?: UaData }).userAgentData;
  if (!data) return navigator.userAgent;
  const brands = (data.brands ?? []).map((b) => `${b.brand} ${b.version}`).join(', ');
  const extra = [brands, data.platform ?? ''].filter((s) => s !== '');
  return [navigator.userAgent, ...extra].join(' · ');
}

async function environment(): Promise<ReportEnvironment> {
  const [memoryBytes, cache] = await Promise.all([app.engineMemory(), offlineCache()]);
  const deviceMemory = (navigator as { deviceMemory?: number }).deviceMemory;
  return {
    build: __JP_BUILD__,
    offlineCache: cache,
    theme: { choice: themeChoice.peek(), dark: themeIsDark.peek() },
    userAgent: userAgent(),
    viewport: { width: window.innerWidth, height: window.innerHeight, dpr: window.devicePixelRatio },
    cores: navigator.hardwareConcurrency || null,
    deviceMemoryGb: typeof deviceMemory === 'number' ? deviceMemory : null,
    swControlling: 'serviceWorker' in navigator && navigator.serviceWorker.controller !== null,
    features: featureChecks(),
    memoryBytes,
  };
}

async function gatherReport(): Promise<string> {
  const env = await environment();
  return buildReport(app.stats.snapshot(env, app.options.peek(), app.diffState.peek()));
}

function close(): void {
  app.reportOpen.value = false;
}

export function ReportDialog() {
  const open = app.reportOpen.value;
  const [text, setText] = useState<string | null>(null);
  useEffect(() => {
    setText(null);
    if (!open) return undefined;
    let live = true;
    void gatherReport().then((t) => {
      if (live) setText(t);
    });
    return () => {
      live = false;
    };
  }, [open]);
  return (
    <Dialog open={open} label="Diagnostic report" testId="report" onClose={close}>
      <p class="report-note">
        Built on this page from counters and codes only: no document content, file names, paths or option text. Nothing
        is sent. Copy puts exactly this text on the clipboard, for a bug report.
      </p>
      <pre class="report-text" data-testid="report-text" tabIndex={0} aria-label="Report text" aria-busy={text === null}>
        {text ?? 'Collecting…'}
      </pre>
      <p class="dialog-actions">
        <button
          type="button"
          class="primary"
          disabled={text === null}
          onClick={() => {
            if (text !== null) app.copyReport(text);
          }}
        >
          Copy
        </button>
        <button type="button" onClick={close}>
          Close
        </button>
      </p>
    </Dialog>
  );
}
