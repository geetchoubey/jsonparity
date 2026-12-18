// Options bar (SPEC §15.1): array key rules with live validation, number
// tolerance, Sort keys, ignore paths; plus key-rule suggestion chips
// (§15.3). Four labelled groups in a grid (heading, helper line, field labels, controls
// aligned across groups), each with info tooltips.

import type { ComponentChildren } from 'preact';
import type { Suggestion } from '../worker/protocol';
import {
  MAX_IGNORE,
  MAX_RULES,
  O005_MESSAGE,
  ignoreError,
  fieldsError,
  isBlankRule,
  pathError,
  toleranceError,
  type KeyType,
  type RuleOption,
  type ToleranceMode,
  type UiOptions,
} from '../state/options';
import {
  EMPTY_IGNORE_TEXT,
  EMPTY_RULES_TEXT,
  FIELDS_PLACEHOLDER,
  HELP,
  KEY_TYPE_LABEL,
  KEY_TYPES,
  TIP,
  TOLERANCE_HINT,
  TOLERANCE_LABEL,
  TOLERANCE_MODES,
  ignorePlaceholder,
  pathPlaceholder,
} from '../state/optionsHelp';
import { DEFAULT_OPTIONS, optionsEqual } from '../state/options';
import {
  ERRORS_SUMMARY,
  NARROW_QUERY,
  optionsHaveErrors,
  readOptionsOpen,
  saveOptionsOpen,
  shortSummary,
  summarizeOptions,
} from '../state/optionsSummary';
import { signal } from '@preact/signals';
import { app, track } from '../state/store';
import { ruleFor, visibleSuggestions } from '../state/suggestions';
import { InfoTip, Tip, TipLabel } from './Tooltip';

function storage(): Storage | null {
  try {
    return globalThis.localStorage;
  } catch {
    return null;
  }
}

function isNarrow(): boolean {
  return typeof matchMedia === 'function' && matchMedia(NARROW_QUERY).matches;
}

/** Whether the panel is open: the stored choice, else open on wide screens. */
const optionsOpen = signal(readOptionsOpen(storage(), isNarrow()));

function toggleOpen(): void {
  optionsOpen.value = !optionsOpen.value;
  saveOptionsOpen(storage(), optionsOpen.value);
}

/** Opens the panel, scrolls it into view and focuses its toggle. Not stored as
 *  a choice: it is a jump, not a preference. */
export function revealOptions(): void {
  optionsOpen.value = true;
  saveOptionsOpen(storage(), true);
  requestAnimationFrame(() => {
    const toggle = document.querySelector<HTMLElement>('#options-title .options-toggle');
    toggle?.scrollIntoView({ block: 'start' });
    toggle?.focus({ preventScroll: true });
  });
}

function update(change: (o: UiOptions) => UiOptions): void {
  app.setOptions(change(structuredClone(app.options.value)));
}

function setRule(index: number, patch: Partial<RuleOption>): void {
  update((o) => {
    const rule = o.rules[index];
    if (rule) o.rules[index] = { ...rule, ...patch };
    return o;
  });
}

/** Joins the ids of an element's descriptions, leaving out absent ones. */
function describedBy(...ids: (string | false | null | undefined)[]): string | undefined {
  const list = ids.filter((x): x is string => typeof x === 'string' && x !== '');
  return list.length > 0 ? list.join(' ') : undefined;
}

function FieldError(props: { id: string; code: string; field: string; message: string }) {
  return (
    <div class="field-error" id={props.id} role="alert">
      <span class="field-error-code">{props.code}</span> {props.field}: {props.message}
    </div>
  );
}

function RuleRow({ rule, index }: { rule: RuleOption; index: number }) {
  const blank = isBlankRule(rule);
  const pErr = blank ? null : pathError(rule);
  const fErr = blank ? null : fieldsError(rule);
  const n = index + 1;
  const pid = `rule-${index}-path-err`;
  const fid = `rule-${index}-fields-err`;
  return (
    <li class="rule" data-testid={`rule-${index}`}>
      <span class="rule-mini rule-mini-path" aria-hidden="true">
        Array path
      </span>
      <span class="rule-mini rule-mini-type" aria-hidden="true">
        Match by
      </span>
      <span class="rule-mini rule-mini-fields" aria-hidden="true">
        Key field(s)
      </span>
      <input
        type="text"
        class={pErr ? 'rule-path invalid' : 'rule-path'}
        value={rule.path}
        placeholder={pathPlaceholder(index)}
        spellcheck={false}
        autocomplete="off"
        aria-label={`Rule ${n} array path`}
        aria-invalid={pErr ? 'true' : 'false'}
        aria-describedby={describedBy(pErr && pid, 'tip-rule-path')}
        onInput={(e) => {
          setRule(index, { path: e.currentTarget.value });
        }}
      />
      <select
        class="rule-type"
        value={rule.type}
        aria-label={`Rule ${n} key type`}
        aria-describedby="tip-rule-type"
        onChange={(e) => {
          setRule(index, { type: e.currentTarget.value as KeyType });
        }}
      >
        {KEY_TYPES.map((t) => (
          <option key={t} value={t}>
            {KEY_TYPE_LABEL[t]}
          </option>
        ))}
      </select>
      <input
        type="text"
        class={fErr ? 'rule-fields invalid' : 'rule-fields'}
        value={rule.fields}
        placeholder={FIELDS_PLACEHOLDER[rule.type]}
        spellcheck={false}
        autocomplete="off"
        aria-label={`Rule ${n} key fields (comma-separated)`}
        aria-invalid={fErr ? 'true' : 'false'}
        aria-describedby={describedBy(fErr && fid, 'tip-rule-fields')}
        onInput={(e) => {
          setRule(index, { fields: e.currentTarget.value });
        }}
      />
      <Tip text={TIP.removeRule}>
        {(tipId) => (
          <button
            type="button"
            class="icon-button"
            aria-label={`Remove rule ${n}`}
            aria-describedby={tipId}
            onClick={() => {
              update((o) => {
                o.rules.splice(index, 1);
                return o;
              });
            }}
          >
            <span aria-hidden="true">×</span>
          </button>
        )}
      </Tip>
      {pErr && <FieldError id={pid} code="O001" field="Array path" message={pErr} />}
      {fErr && <FieldError id={fid} code="O002" field="Key fields" message={fErr} />}
    </li>
  );
}

/** One group: heading with info tooltip, helper line, field labels row
 *  and controls (four rows, aligned across groups via subgrid). */
function Group(props: {
  id: string;
  title: string;
  help: string;
  tip: string;
  labels: ComponentChildren;
  children: ComponentChildren;
}) {
  return (
    <div
      class={`opt-card opt-${props.id}`}
      role="group"
      aria-labelledby={`opt-${props.id}-title`}
      aria-describedby={`opt-${props.id}-help`}
      data-testid={`opt-${props.id}`}
    >
      <div class="opt-head">
        <h3 id={`opt-${props.id}-title`}>{props.title}</h3>
        <InfoTip label={`About ${props.title}`} text={props.tip} id={`tip-${props.id}`} />
      </div>
      <p class="opt-help" id={`opt-${props.id}-help`}>
        {props.help}
      </p>
      <div class="opt-labels">{props.labels}</div>
      <div class="opt-body">{props.children}</div>
    </div>
  );
}

function ArrayKeys() {
  const rules = app.options.value.rules;
  const full = rules.length >= MAX_RULES;
  const labels =
    rules.length === 0 ? null : (
      <div class="rule-labels">
        <TipLabel text="Array path" tipLabel="About Array path" tip={TIP.path} tipId="tip-rule-path" />
        <TipLabel text="Match by" tipLabel="About Match by" tip={TIP.keyType} tipId="tip-rule-type" />
        <TipLabel text="Key field(s)" tipLabel="About Key fields" tip={TIP.fields} tipId="tip-rule-fields" />
      </div>
    );
  return (
    <Group id="keys" title="Array keys" help={HELP.arrayKeys} tip={TIP.arrayKeys} labels={labels}>
      {rules.length === 0 ? (
        <p class="rules-empty" data-testid="rules-empty">
          {EMPTY_RULES_TEXT}
        </p>
      ) : (
        <ul class="rules" aria-label="Array key rules">
          {rules.map((r, i) => (
            <RuleRow key={i} rule={r} index={i} />
          ))}
        </ul>
      )}
      <Tip text={full ? TIP.addRuleFull : TIP.addRule} class="add-rule">
        {(tipId) => (
          <button
            type="button"
            disabled={full}
            aria-describedby={tipId}
            onClick={() => {
              update((x) => {
                x.rules.push({ path: '', type: 'field', fields: '' });
                return x;
              });
            }}
          >
            <span aria-hidden="true">+ </span>Add rule
          </button>
        )}
      </Tip>
    </Group>
  );
}

function Tolerance() {
  const t = app.options.value.tolerance;
  const off = t.mode === 'off';
  const err = toleranceError(t);
  const labels = (
    <div class="tol-labels">
      <TipLabel for="tol-mode" text="Mode" tipLabel="About Mode" tip={TIP.mode} tipId="tip-tol-mode" />
      <TipLabel
        for="tol-epsilon"
        text="ε (epsilon)"
        tipLabel="About epsilon"
        tip={TIP.epsilon}
        tipId="tip-tol-epsilon"
      />
    </div>
  );
  return (
    <Group id="tol" title="Tolerance" help={HELP.tolerance} tip={TIP.tolerance} labels={labels}>
      <div class="tol-controls">
        <select
          id="tol-mode"
          value={t.mode}
          aria-label="Tolerance mode"
          aria-describedby="tip-tol-mode"
          onChange={(e) => {
            const mode = e.currentTarget.value as ToleranceMode;
            update((o) => ({ ...o, tolerance: { ...o.tolerance, mode } }));
          }}
        >
          {TOLERANCE_MODES.map((m) => (
            <option key={m} value={m}>
              {TOLERANCE_LABEL[m]}
            </option>
          ))}
        </select>
        <input
          id="tol-epsilon"
          type="text"
          inputMode="decimal"
          class={err ? 'epsilon invalid' : 'epsilon'}
          value={t.epsilon}
          disabled={off}
          spellcheck={false}
          autocomplete="off"
          placeholder={t.mode === 'rel' ? '0.01' : '1e-9'}
          aria-label="Tolerance epsilon"
          aria-invalid={err ? 'true' : 'false'}
          aria-describedby={describedBy(err && 'tol-err', 'tol-hint', 'tip-tol-epsilon')}
          onInput={(e) => {
            const epsilon = e.currentTarget.value;
            update((o) => ({ ...o, tolerance: { ...o.tolerance, epsilon } }));
          }}
        />
      </div>
      <p class="opt-hint" id="tol-hint" data-testid="tol-hint">
        {TOLERANCE_HINT[t.mode]}
      </p>
      {err && <FieldError id="tol-err" code="O003" field="ε" message={err} />}
    </Group>
  );
}

function SortKeys() {
  const on = app.options.value.sortKeys;
  return (
    <Group id="sort" title="Sort keys" help={HELP.sortKeys} tip={TIP.sortKeys} labels={null}>
      <label class="check">
        <input
          type="checkbox"
          checked={on}
          aria-describedby="opt-sort-help sort-hint tip-sort"
          onChange={(e) => {
            const sortKeys = e.currentTarget.checked;
            update((x) => ({ ...x, sortKeys }));
          }}
        />
        <span>Sort keys A–Z</span>
      </label>
      <p class="opt-hint" id="sort-hint">Display only — the diff is unchanged.</p>
    </Group>
  );
}

function Suggestions() {
  track(app.dismissTick.value);
  const lists = app.docs.map((d) => d.value.ready?.suggestions ?? []);
  const shown = visibleSuggestions(lists, app.options.value.rules, app.dismissals);
  if (shown.length === 0) return null;
  const accept = (s: Suggestion) => {
    update((o) => {
      if (o.rules.length < MAX_RULES) o.rules.push(ruleFor(s));
      return o;
    });
  };
  return (
    <ul class="suggestions" aria-label="Key rule suggestions">
      {shown.slice(0, 5).map((s) => (
        <li key={s.path} class="suggestion" data-testid="suggestion">
          <span>
            <code>{s.path}</code> looks keyed by <code>{s.field}</code> — Match by it?
          </span>
          <button
            type="button"
            onClick={() => {
              accept(s);
            }}
          >
            Match
          </button>
          <button
            type="button"
            aria-label={`Dismiss the suggestion for ${s.path}`}
            onClick={() => {
              app.dismissSuggestion(s.path);
            }}
          >
            ×
          </button>
        </li>
      ))}
    </ul>
  );
}

function setIgnore(index: number, value: string): void {
  update((o) => {
    o.ignore[index] = value;
    return o;
  });
}

function IgnoreRow({ pattern, index }: { pattern: string; index: number }) {
  const err = ignoreError(pattern);
  const n = index + 1;
  const eid = `ignore-${index}-err`;
  return (
    <li class="ignore-row" data-testid={`ignore-${index}`}>
      <input
        type="text"
        class={err ? 'ignore-path invalid' : 'ignore-path'}
        value={pattern}
        placeholder={ignorePlaceholder(index)}
        spellcheck={false}
        autocomplete="off"
        aria-label={`Ignore pattern ${n}`}
        aria-invalid={err ? 'true' : 'false'}
        aria-describedby={describedBy(err && eid, 'tip-ignore-path')}
        onInput={(e) => {
          setIgnore(index, e.currentTarget.value);
        }}
      />
      <Tip text={TIP.removeIgnore}>
        {(tipId) => (
          <button
            type="button"
            class="icon-button"
            aria-label={`Remove ignore pattern ${n}`}
            aria-describedby={tipId}
            onClick={() => {
              update((o) => {
                o.ignore.splice(index, 1);
                return o;
              });
            }}
          >
            <span aria-hidden="true">×</span>
          </button>
        )}
      </Tip>
      {err && <FieldError id={eid} code="O001" field="Ignore path" message={err} />}
    </li>
  );
}

function IgnorePaths() {
  const list = app.options.value.ignore;
  const full = list.length >= MAX_IGNORE;
  const labels =
    list.length === 0 ? null : (
      <TipLabel text="Path" tipLabel="About ignore paths" tip={TIP.ignorePattern} tipId="tip-ignore-path" />
    );
  return (
    <Group id="ignore" title="Ignore paths" help={HELP.ignore} tip={TIP.ignore} labels={labels}>
      {list.length === 0 ? (
        <p class="rules-empty" data-testid="ignore-empty">
          {EMPTY_IGNORE_TEXT}
        </p>
      ) : (
        <ul class="ignore-list" aria-label="Ignore patterns">
          {list.map((p, i) => (
            <IgnoreRow key={i} pattern={p} index={i} />
          ))}
        </ul>
      )}
      <Tip text={full ? TIP.addIgnoreFull : TIP.addIgnore} class="add-rule">
        {(tipId) => (
          <button
            type="button"
            disabled={full}
            aria-describedby={tipId}
            onClick={() => {
              update((x) => {
                x.ignore.push('');
                return x;
              });
            }}
          >
            <span aria-hidden="true">+ </span>Add path
          </button>
        )}
      </Tip>
      {full && <FieldError id="ignore-full" code="O005" field="Ignore paths" message={O005_MESSAGE} />}
    </Group>
  );
}

export function OptionsBar() {
  const open = optionsOpen.value;
  const summary = summarizeOptions(app.options.value);
  const short = shortSummary(app.options.value);
  const errors = optionsHaveErrors(app.options.value);
  return (
    <section class="options" aria-labelledby="options-title">
      <div class="options-head">
        <h2 id="options-title">
          <button
            type="button"
            class="options-toggle"
            aria-expanded={open}
            aria-controls="options-body"
            onClick={toggleOpen}
          >
            <span class="options-chevron" aria-hidden="true">
              {open ? '▾' : '▸'}
            </span>
            Diff options
          </button>
        </h2>
        <InfoTip label="About saving" text="Saved on this device (settings only, never your documents)." />
        {!open && (
          <p class="options-summary" data-testid="options-summary">
            <span class="options-summary-full">{summary}</span>
            <span class="options-summary-short">{short}</span>
            {errors && (
              <span class="options-summary-errors" data-testid="options-summary-errors">
                {ERRORS_SUMMARY}
              </span>
            )}
          </p>
        )}
        <button
          type="button"
          class="options-reset"
          disabled={optionsEqual(app.options.value, DEFAULT_OPTIONS)}
          onClick={() => {
            app.requestReset();
          }}
        >
          Reset
        </button>
      </div>
      <div id="options-body" hidden={!open}>
        <div class="options-grid">
          <ArrayKeys />
          <Tolerance />
          <SortKeys />
          <IgnorePaths />
        </div>
      </div>
      {app.optionsError.value && (
        <div class="field-error" role="alert">
          {app.optionsError.value}
        </div>
      )}
      <Suggestions />
    </section>
  );
}
