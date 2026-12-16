# JSON Parity

**Compare and diff JSON privately in your browser.** https://jsonparity.com

JSON Parity compares two JSON documents by meaning, not by text, and shows
only the differences in the data. Key order doesn't matter, `100`, `1e2` and
`100.0` are the same number, and escaped strings like `"café"` equal
`"café"`. Large integers stay exact. It is free, needs no account, and
handles files of hundreds of megabytes.

- [How it works](https://jsonparity.com/how-it-works): what counts as a
  change, how arrays are matched, tolerance, export and limits
- [FAQ](https://jsonparity.com/faq)
- [Privacy](https://jsonparity.com/privacy)

## Privacy

Nothing leaves your browser. Your JSON is parsed and compared on your
device, in a WebAssembly engine running in a Web Worker. Nothing you type,
paste, open or drop is uploaded.

- **Enforced, not just promised:** the page's Content Security Policy sets
  `connect-src 'none'`, so the browser itself blocks any network request
  once the page has loaded. The engine is built into the page's worker
  script, so not even that is fetched separately.
- No backend, accounts, analytics, ads, cookies, third-party scripts or
  web fonts. Our host (Cloudflare) keeps standard aggregate traffic
  statistics.
- Your documents are never stored and never written to the URL. Only your
  diff options and UI preferences are saved, in this browser's
  `localStorage`.
- **Check it yourself:** open your browser's developer tools, go to the
  Network tab and compare two documents. No requests appear after the page
  has loaded (on a first visit or after an update, the service worker also
  downloads the app's own files once).

## How to use it

### Add your JSON

The left panel is **Original**, the right one **Modified**. For each side
you can:

- **Type or paste** into the editor. Pastes over 5 MiB aren't put in the
  editor; the panel shows a card for the pasted data instead.
- **Open file** from the panel's toolbar (`Ctrl/⌘ + O` opens into the
  focused panel, or Original if none is focused).
- **Drop a file** onto a panel. Drop two files at once anywhere on the page
  and they are sorted by name: the first goes to Original, the second to
  Modified.

Opened and dropped files are streamed and shown as a card (name, size,
progress) with **View** for a read-only formatted view and **Remove**.
Each panel also has **Format** (pretty-print, for editor content up to
5 MiB) and **Clear**, and the **⇄** button between the panels swaps the two
sides. The status line under each panel shows whether the document is
valid; for an error it gives the code, line and column, and clicking it
jumps there.

Not sure where to start? **Try it out** in the header loads one of three
example pairs, each with its own options: *Store settings*, *Inventory /
orders* and *Telemetry / sensor readings*.

### Live diff

When both documents are 1 MiB or smaller, the diff runs automatically as you
type or change an option. For larger documents a **Compare** button appears
(`Ctrl/⌘ + Enter` works anywhere).

If the documents are the same, you get an **Identical** banner. If every
difference is within your number tolerance, the result says **Equivalent
under current options**.

### Diff options

Options are saved on this device (settings only, never your documents).

- **Array keys:** by default, array items are matched by content, and items
  that changed position show as moves. For lists of records, add a rule: a
  path and the field that identifies an item, so items are paired by key
  wherever they are. Key types:
  - **Field**: one field, such as `id`.
  - **Composite**: 2 to 8 fields that identify an item together, such as
    `warehouse, sku`.
  - **FirstOf**: 2 to 8 fields, of which each item uses the first it has,
    such as `id, _id, uuid`.

  Paths are patterns: `$.items`, `$.data[*].children` (under every item of
  `data`) or `$..lineItems` (at any depth). The first matching rule wins.
  Items without the key, and scalars, fall back to matching by content.
  When most items of an array are objects with a unique `id`, `_id`, `uuid`
  or `key`, JSON Parity suggests a rule; it is never applied without your
  click.
- **Tolerance:** ignore floating-point noise. *Absolute*: equal when
  `|a − b| ≤ ε`. *Relative*: equal when `|a − b| ≤ ε × max(|a|, |b|)`, so
  ε = 0.001 is 0.1%. Tolerance only compares numbers that are already
  paired; it never changes how items are matched.
- **Sort keys A–Z:** lists object members alphabetically on both sides. It
  changes only the display, not the diff.

### Read the results

Both documents are pretty-printed in aligned rows that scroll together, with
unchanged parts folded. Every change has a symbol as well as a color:
`+` added, `−` removed, `~` changed, `⇄` replaced (the value changed type),
`↕` moved. An added or removed object counts as one change, not one per
value inside it.

- Click a kind's chip to show or hide it.
- Step through changes with the `‹` / `›` buttons or `n` / `p`.
- The list of changes shows each change's path and a preview such as
  `old → new`;
  click an item, or press `Enter` on it, to jump to it.

| Keys | Action |
|---|---|
| `n` / `p` | Next / previous change (not while typing) |
| `Ctrl/⌘ + Enter` | Compare (works anywhere) |
| `Ctrl/⌘ + O` | Open file into the focused panel, or Original if none is focused |
| `?` | Shortcuts help (not while typing) |
| `Esc` | Close dialogs / clear the row highlight |

### Export

The **Export** menu offers **Download JSON Patch** (RFC 6902: `add`,
`remove`, `replace` and `move` operations), **Copy JSON Patch** (up to
10 MiB) and **Copy summary** (plain-text counts and the first 100 paths).
With tolerance off, applying the patch to the original gives the modified
document; with tolerance on, it leaves out the differences within tolerance.

### Load documents from the URL

You can pass documents in the address hash:
`https://jsonparity.com/#left=<value>&right=<value>`. Either side may be
left out. Accepted values:

- `data:,<URL-encoded JSON>`
- `data:application/json;base64,<base64>`
- `data:text/plain;base64,<base64>`
- `data:base64,<base64>`

Standard base64 and base64url both work. Anything else is ignored with a
notice: JSON Parity never fetches a URL. Browsers never send the part after
`#` to a server.

### Offline and installing

After your first visit, a service worker keeps the app's own files (never
your inputs), so JSON Parity opens and compares without a connection.
Browsers that support it can install it as an app. When a new version is
published, a "New version available" notice appears, and it takes effect
only when you choose **Reload**.

Light and dark themes follow your system setting, and reduced motion is
respected.

## Limits

- **Input:** strict JSON (RFC 8259) in UTF-8 or UTF-16. Comments and
  trailing commas are errors, reported with line and column.
- **Duplicate keys:** the last occurrence wins, as in `JSON.parse`. Earlier
  ones are greyed out with a W002 warning and left out of the comparison.
- **Size:** the practical limit is your browser's memory. A warning appears
  when two files may exceed it (about 512 MiB combined).
- **Rules:** up to 64 array key rules.
- **Display:** strings over 2,000 characters are cut, with the full text a
  click away. The list shows the first 100,000 changes; the export always
  includes all of them.
- **Browsers:** Chrome and Edge 119+, Firefox 120+ and Safari 17+.

## Building from source

The engine is written in Rust and compiled to WebAssembly; the site uses
Vite, TypeScript and Preact. See [BUILDING.md](BUILDING.md) for the
toolchain, repository layout, tests, CI and deployment. Bug reports and
feedback are welcome as
[GitHub issues](https://github.com/geetchoubey/jsonparity/issues).

## Support

JSON Parity is free, with no ads, accounts or tracking. If it saves you
time and you would like to help keep it going, you can donate:

<p align="center">
  <a href="https://www.paypal.com/donate/?hosted_button_id=TFTUT4SSZ62NN">
    <img src="https://www.paypalobjects.com/en_US/i/btn/btn_donateCC_LG.gif" alt="Donate with PayPal" height="47">
  </a>
</p>

## License

MIT, see [LICENSE](LICENSE). `corpus/JSONTestSuite` is MIT-licensed by its
authors; see its LICENSE.
