// An input panel (SPEC §15.1): toolbar, editor or file/pasted-data card,
// status line. The whole panel is a drop target.

import { useRef, useState } from 'preact/hooks';
import type { DocId } from '../worker/protocol';
import { firstError, formatBytes, statusText, warningCount } from '../state/format';
import { FORMAT_MAX_BYTES } from '../state/limits';
import { app, docLabel, type DocView } from '../state/store';
import { Editor } from './Editor';

function filesOf(e: DragEvent): File[] {
  return Array.from(e.dataTransfer?.files ?? []);
}

const hasFiles = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes('Files');

function FileCard({ doc, view }: { doc: DocId; view: DocView }) {
  const pct = Math.round(Math.min(1, view.progress) * 100);
  return (
    <div class="card" role="group" aria-label={`${docLabel(doc)} ${view.source === 'file' ? 'file' : 'pasted data'}`}>
      <div class="card-name" title={view.name ?? ''}>
        {view.name}
      </div>
      <div class="card-size">{formatBytes(view.size)}</div>
      <progress
        class="card-progress"
        max={100}
        value={view.status === 'parsing' ? pct : 100}
        aria-label={`${docLabel(doc)} parse progress`}
      />
      <div class="card-status">{statusText(view)}</div>
      <div class="card-actions">
        <button
          type="button"
          disabled={view.status !== 'ready'}
          onClick={() => {
            app.openPane(doc);
          }}
        >
          View
        </button>
        <button
          type="button"
          onClick={() => {
            app.clear(doc);
          }}
        >
          Remove
        </button>
      </div>
    </div>
  );
}

function StatusLine({ doc, view }: { doc: DocId; view: DocView }) {
  const err = view.status === 'invalid' ? firstError(view.ready) : null;
  const text = statusText(view);
  const cls = `status status-${view.status}`;
  const warnings = warningCount(view.ready);
  const title = view.ready?.diagnostics
    .filter((d) => d.severity === 'warning')
    .slice(0, 10)
    .map((d) => `${d.code} at ${d.line}:${d.col} — ${d.message}`)
    .join('\n');
  if (err && view.source === 'editor') {
    return (
      <button
        type="button"
        class={`${cls} status-jump`}
        data-testid={`status-${doc}`}
        title={err.hint ?? 'Jump to the error'}
        onClick={() => app.editors[doc === 'A' ? 0 : 1]?.focusAt(err.line, err.col)}
      >
        {text}
      </button>
    );
  }
  return (
    <div class={cls} data-testid={`status-${doc}`} role="status" title={warnings > 0 ? title : (err?.hint ?? undefined)}>
      {text}
    </div>
  );
}

export function Panel({ doc }: { doc: DocId }) {
  const view = app.docs[doc === 'A' ? 0 : 1].value;
  const [over, setOver] = useState(0);
  const fileInput = useRef<HTMLInputElement>(null);
  const label = docLabel(doc);
  const card = view.source === 'file' || view.source === 'pasted';
  const canFormat = view.source === 'editor' && view.status === 'ready' && view.size <= FORMAT_MAX_BYTES;

  return (
    <section
      class={`panel${over > 0 ? ' drag-over' : ''}`}
      aria-label={label}
      data-testid={`panel-${doc}`}
      ref={(el) => {
        app.panels[doc === 'A' ? 0 : 1] = el;
      }}
      onDragEnter={(e) => {
        if (!hasFiles(e)) return;
        e.preventDefault();
        setOver((n) => n + 1);
      }}
      onDragOver={(e) => {
        if (!hasFiles(e)) return;
        e.preventDefault();
        if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
      }}
      onDragLeave={() => {
        setOver((n) => Math.max(0, n - 1));
      }}
      onDrop={(e) => {
        setOver(0);
        const files = filesOf(e);
        if (files.length === 0) return;
        e.preventDefault();
        e.stopPropagation();
        app.dropFiles(files, doc);
      }}
    >
      <header class="panel-head">
        <h2>{label}</h2>
        <div class="toolbar" role="toolbar" aria-label={`${label} actions`}>
          <button type="button" onClick={() => fileInput.current?.click()}>
            Open file
          </button>
          <button
            type="button"
            disabled={!canFormat}
            title={canFormat ? 'Pretty-print the editor content' : 'Available for valid editor content up to 5 MiB'}
            onClick={() => {
              app.format(doc);
            }}
          >
            Format
          </button>
          <button
            type="button"
            disabled={view.source === 'empty'}
            onClick={() => {
              app.clear(doc);
            }}
          >
            Clear
          </button>
        </div>
        <input
          ref={(el) => {
            fileInput.current = el;
            app.fileInputs[doc === 'A' ? 0 : 1] = el;
          }}
          type="file"
          // The dialog lists JSON files by default; nothing else is checked
          // here (the parser reports anything that isn't JSON, SPEC §6.1).
          accept=".json,application/json"
          class="visually-hidden"
          tabIndex={-1}
          aria-label={`Open a file as ${label}`}
          data-testid={`file-${doc}`}
          onChange={(e) => {
            const input = e.currentTarget;
            const file = input.files?.[0];
            if (file) app.setFile(doc, file);
            input.value = '';
          }}
        />
      </header>
      <div class="panel-body">
        <div class={card ? 'editor-wrap hidden' : 'editor-wrap'}>
          <Editor doc={doc} />
        </div>
        {card && <FileCard doc={doc} view={view} />}
      </div>
      <StatusLine doc={doc} view={view} />
    </section>
  );
}
