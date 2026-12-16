// CodeMirror 6 editor (SPEC §15.1): line numbers and an error marker at the
// diagnostic position. Mounted in an open shadow root: there CodeMirror puts
// its styles in a constructable stylesheet (`adoptedStyleSheets`, CSSOM),
// which `style-src 'self'` allows, instead of a <style> element (SPEC §19).

import { defaultKeymap, history, historyKeymap } from '@codemirror/commands';
import { Compartment, EditorSelection, EditorState, StateEffect, StateField, type Text } from '@codemirror/state';
import { Decoration, EditorView, keymap, lineNumbers, type DecorationSet } from '@codemirror/view';
import { effect } from '@preact/signals';
import { useEffect, useRef } from 'preact/hooks';
import type { DocId } from '../worker/protocol';
import { firstError } from '../state/format';
import { EDITOR_MAX_BYTES, utf8Length } from '../state/limits';
import { app, docLabel } from '../state/store';
import { themeIsDark } from '../state/theme';

interface ErrorPos {
  line: number;
  col: number;
}

const setError = StateEffect.define<ErrorPos | null>();

/** Document position of a 1-based line and code-point column, clamped. */
export function posOf(doc: Text, line: number, col: number): number {
  const l = doc.line(Math.min(Math.max(1, line), doc.lines));
  let pos = l.from;
  let remaining = col - 1;
  for (const ch of l.text) {
    if (remaining <= 0) break;
    pos += ch.length;
    remaining -= 1;
  }
  return Math.min(pos, l.to);
}

const errorMark = Decoration.mark({ class: 'cm-jp-error' });
const errorLine = Decoration.line({ class: 'cm-jp-error-line' });
const errorEnd = Decoration.mark({ class: 'cm-jp-error cm-jp-error-end' });

function errorDecorations(doc: Text, at: ErrorPos | null): DecorationSet {
  if (!at) return Decoration.none;
  const pos = posOf(doc, at.line, at.col);
  const line = doc.lineAt(pos);
  const ranges = [errorLine.range(line.from)];
  if (pos < line.to) {
    const wide = (doc.sliceString(pos, pos + 2).codePointAt(0) ?? 0) > 0xffff;
    ranges.push(errorMark.range(pos, pos + (wide ? 2 : 1)));
  } else if (pos > line.from) ranges.push(errorEnd.range(pos - 1, pos));
  return Decoration.set(ranges, true);
}

const errorField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    let next = deco.map(tr.changes);
    for (const e of tr.effects) if (e.is(setError)) next = errorDecorations(tr.state.doc, e.value);
    // The marker refers to the parsed text; any edit makes it stale.
    if (tr.docChanged) next = Decoration.none;
    return next;
  },
  provide: (f) => EditorView.decorations.from(f),
});

const theme = EditorView.theme({
  '&': {
    height: '100%',
    color: 'var(--fg)',
    backgroundColor: 'var(--bg-input)',
    fontSize: '13px',
  },
  '&.cm-focused': { outline: '2px solid var(--focus)', outlineOffset: '-2px' },
  '.cm-scroller': { fontFamily: 'var(--mono)', lineHeight: '1.5', overflow: 'auto' },
  '.cm-content': { caretColor: 'var(--fg)' },
  '.cm-cursor': { borderLeftColor: 'var(--fg)' },
  '.cm-gutters': {
    backgroundColor: 'var(--bg-gutter)',
    color: 'var(--fg-muted)',
    borderRight: '1px solid var(--border)',
  },
  '&.cm-focused .cm-selectionBackground, .cm-selectionBackground, ::selection': {
    backgroundColor: 'var(--selection)',
  },
  '.cm-jp-error': {
    textDecoration: 'underline wavy var(--danger)',
    backgroundColor: 'var(--danger-bg)',
  },
  '.cm-jp-error-line': { backgroundColor: 'var(--danger-bg-soft)' },
});

/** Pastes over 5 MiB are not inserted: the panel shows a pasted-data card. */
function pasteHandler(doc: DocId) {
  return EditorView.domEventHandlers({
    paste(event) {
      const text = event.clipboardData?.getData('text/plain') ?? '';
      if (text.length * 3 <= EDITOR_MAX_BYTES || utf8Length(text) <= EDITOR_MAX_BYTES) return false;
      event.preventDefault();
      app.setPasted(doc, new TextEncoder().encode(text));
      return true;
    },
    // Dropped files go to the panel's drop handler (a file card), not into
    // the editor text.
    drop(event) {
      return (event.dataTransfer?.files.length ?? 0) > 0;
    },
  });
}

export function Editor({ doc }: { doc: DocId }) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const el = host.current;
    if (!el) return;
    const root = el.shadowRoot ?? el.attachShadow({ mode: 'open' });
    let silent = false;
    // CodeMirror's base theme (`&light` / `&dark`) follows the theme (SPEC §15.6).
    const darkTheme = new Compartment();
    const view = new EditorView({
      root,
      parent: root,
      state: EditorState.create({
        doc: '',
        extensions: [
          lineNumbers(),
          history(),
          keymap.of([...defaultKeymap, ...historyKeymap]),
          errorField,
          theme,
          darkTheme.of(EditorView.darkTheme.of(themeIsDark.peek())),
          pasteHandler(doc),
          EditorView.contentAttributes.of({
            'aria-label': `${docLabel(doc)} JSON`,
            'aria-multiline': 'true',
            role: 'textbox',
            spellcheck: 'false',
            autocorrect: 'off',
            autocapitalize: 'off',
          }),
          EditorView.updateListener.of((u) => {
            if (!u.docChanged || silent) return;
            const paste = u.transactions.some((t) => t.isUserEvent('input.paste') || t.isUserEvent('input.drop'));
            app.editorChanged(doc, paste);
          }),
        ],
      }),
    });

    app.editors[doc === 'A' ? 0 : 1] = {
      getText: () => view.state.doc.toString(),
      setText: (text) => {
        silent = true;
        try {
          view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text } });
        } finally {
          silent = false;
        }
      },
      focusAt: (line, col) => {
        const pos = posOf(view.state.doc, line, col);
        view.dispatch({ selection: EditorSelection.cursor(pos), scrollIntoView: true });
        view.focus();
      },
      focus: () => {
        view.focus();
      },
    };

    // The error marker follows the document's first error.
    const stop = effect(() => {
      const d = app.docs[doc === 'A' ? 0 : 1].value;
      const err = d.source === 'editor' && d.status === 'invalid' ? firstError(d.ready) : null;
      view.dispatch({ effects: setError.of(err ? { line: err.line, col: err.col } : null) });
    });

    const stopTheme = effect(() => {
      view.dispatch({ effects: darkTheme.reconfigure(EditorView.darkTheme.of(themeIsDark.value)) });
    });

    return () => {
      stop();
      stopTheme();
      view.destroy();
      app.editors[doc === 'A' ? 0 : 1] = null;
    };
  }, [doc]);

  return <div ref={host} class="editor-host" data-testid={`editor-${doc}`} />;
}
