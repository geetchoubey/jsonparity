// Built-in sample pairs (SPEC §15.4), embedded in the bundle. Each one
// pre-fills its own options: loading it replaces both editors and the
// options. Their diffs are checked against the real engine in
// sample.test.ts.

import type { UiOptions } from './options';

export type SampleId = 'store' | 'inventory' | 'telemetry';

export interface Sample {
  id: SampleId;
  /** Menu label. */
  label: string;
  /** One line under the label: what the sample shows. */
  detail: string;
  a: string;
  b: string;
  options: UiOptions;
}

/** Keyed users, a move, a type replace, a number within tolerance and a
 *  shadowed duplicate key. */
const STORE: Sample = {
  id: 'store',
  label: 'Store settings',
  detail: 'Keyed by id, a move, a replace, a shadowed key · Abs 0.001',
  a: `{
  "store": "Parity Books",
  "version": 3,
  "currency": "EUR",
  "currency": "USD",
  "rating": 4.5,
  "tags": ["books", "music"],
  "users": [
    { "id": 1, "name": "Ann", "role": "admin" },
    { "id": 2, "name": "Bob", "role": "editor" },
    { "id": 3, "name": "Cy", "role": "viewer" }
  ],
  "settings": {
    "theme": "dark",
    "pageSize": 20,
    "features": { "search": true, "export": true, "beta": false }
  }
}
`,
  b: `{
  "store": "Parity Books",
  "version": "3.1",
  "currency": "USD",
  "rating": 4.5001,
  "tags": ["books", "music", "games"],
  "users": [
    { "id": 3, "name": "Cy", "role": "viewer" },
    { "id": 1, "name": "Ann", "role": "owner" },
    { "id": 2, "name": "Bob", "role": "editor" },
    { "id": 4, "name": "Dee", "role": "viewer" }
  ],
  "settings": {
    "theme": "dark",
    "pageSize": 20,
    "features": { "search": true, "export": true, "beta": false }
  }
}
`,
  options: {
    rules: [{ path: '$.users', type: 'field', fields: 'id' }],
    tolerance: { mode: 'abs', epsilon: '0.001' },
    sortKeys: false,
    ignore: [],
  },
};

/** Stock keyed by warehouse + SKU (Composite), customers by whichever id
 *  field they carry (FirstOf), orders by orderId and every `lineItems`
 *  array by SKU (`$..lineItems`). Relative tolerance 0.1%: a cost and an
 *  order total within it are equal, a price and a quantity outside it are
 *  not. */
const INVENTORY: Sample = {
  id: 'inventory',
  label: 'Inventory / orders',
  detail: 'Composite, FirstOf and $..lineItems keys · Rel 0.001 (0.1%)',
  a: `{
  "snapshot": "2026-12-01",
  "stock": [
    { "warehouse": "AMS", "sku": "KB-101", "qty": 42, "unitCost": 19.99 },
    { "warehouse": "AMS", "sku": "MS-220", "qty": 130, "unitCost": 8.5 },
    { "warehouse": "BER", "sku": "KB-101", "qty": 17, "unitCost": 19.99 },
    { "warehouse": "BER", "sku": "HD-310", "qty": 8, "unitCost": 54 }
  ],
  "customers": [
    { "id": "c-1001", "name": "Northwind Traders", "tier": "gold" },
    { "_id": "6f1e2a", "name": "Contoso Ltd", "tier": "silver" },
    { "uuid": "9b2c-4e77", "name": "Fabrikam", "tier": "bronze" }
  ],
  "orders": [
    {
      "orderId": "SO-5001",
      "customer": "c-1001",
      "status": "shipped",
      "total": 1249.5,
      "shipping": { "carrier": "DHL", "eta": "2026-12-04" },
      "lineItems": [
        { "sku": "KB-101", "qty": 10, "price": 19.99 },
        { "sku": "MS-220", "qty": 50, "price": 8.5 },
        { "sku": "HD-310", "qty": 3, "price": 54 }
      ]
    },
    {
      "orderId": "SO-5002",
      "customer": "6f1e2a",
      "status": "pending",
      "total": 432,
      "shipping": null,
      "lineItems": [{ "sku": "HD-310", "qty": 8, "price": 54 }]
    }
  ]
}
`,
  b: `{
  "snapshot": "2026-12-02",
  "stock": [
    { "warehouse": "BER", "sku": "KB-101", "qty": 17, "unitCost": 19.99 },
    { "warehouse": "AMS", "sku": "KB-101", "qty": 40, "unitCost": 19.999 },
    { "warehouse": "AMS", "sku": "MS-220", "qty": 130, "unitCost": 8.5 },
    { "warehouse": "BER", "sku": "MS-220", "qty": 60, "unitCost": 8.5 }
  ],
  "customers": [
    { "id": "c-1001", "name": "Northwind Traders", "tier": "gold" },
    { "_id": "6f1e2a", "name": "Contoso Ltd", "tier": "gold" },
    { "uuid": "9b2c-4e77", "name": "Fabrikam", "tier": "bronze" },
    { "id": "c-1002", "name": "Tailspin Toys", "tier": "bronze" }
  ],
  "orders": [
    {
      "orderId": "SO-5002",
      "customer": "6f1e2a",
      "status": "pending",
      "total": 432,
      "shipping": { "carrier": "UPS", "eta": "2026-12-06" },
      "lineItems": [{ "sku": "HD-310", "qty": 8, "price": 54 }]
    },
    {
      "orderId": "SO-5001",
      "customer": "c-1001",
      "status": "delivered",
      "total": 1249.9,
      "shipping": { "carrier": "DHL", "eta": "2026-12-04" },
      "lineItems": [
        { "sku": "MS-220", "qty": 50, "price": 8.55 },
        { "sku": "KB-101", "qty": 10, "price": 19.99 }
      ]
    }
  ]
}
`,
  options: {
    rules: [
      { path: '$.stock', type: 'composite', fields: 'warehouse, sku' },
      { path: '$.customers', type: 'firstOf', fields: 'id, _id, uuid' },
      { path: '$.orders', type: 'field', fields: 'orderId' },
      { path: '$..lineItems', type: 'field', fields: 'sku' },
    ],
    tolerance: { mode: 'rel', epsilon: '0.001' },
    sortKeys: false,
    ignore: [],
  },
};

/** Sensor readings keyed by id, float noise within an absolute tolerance
 *  of 0.05, a few real changes and an unkeyed mixed array. Sort keys is
 *  on, so both sides list their keys alphabetically. */
const TELEMETRY: Sample = {
  id: 'telemetry',
  label: 'Telemetry / sensor readings',
  detail: 'Keyed by id, float noise, a mixed array · Abs 0.05, sort keys',
  a: `{
  "device": "greenhouse-gw-07",
  "firmware": "2.4.1",
  "sampledAt": "2026-12-09T08:00:00Z",
  "battery": 3.71,
  "sensors": [
    { "id": "t-01", "type": "temperature", "unit": "°C", "value": 21.43 },
    { "id": "t-02", "type": "temperature", "unit": "°C", "value": 19.87 },
    { "id": "h-01", "type": "humidity", "unit": "%", "value": 64.2 },
    { "id": "co2-01", "type": "co2", "unit": "ppm", "value": 612 },
    { "id": "l-01", "type": "light", "unit": "lux", "value": 15230 }
  ],
  "calibration": { "offset": 0.1, "gain": 1.0002 },
  "events": ["boot", 3, { "code": "W12", "msg": "fan slow" }, null, ["retry", 2]]
}
`,
  b: `{
  "sampledAt": "2026-12-09T08:05:00Z",
  "device": "greenhouse-gw-07",
  "firmware": "2.5.0",
  "battery": 3.69,
  "sensors": [
    { "id": "h-01", "type": "humidity", "unit": "%", "value": 66.0 },
    { "id": "t-01", "type": "temperature", "unit": "°C", "value": 21.46 },
    { "id": "t-02", "type": "temperature", "unit": "°C", "value": 19.84 },
    { "id": "co2-01", "type": "co2", "unit": "ppm", "value": 618 },
    { "id": "p-01", "type": "pressure", "unit": "hPa", "value": 1013.2 }
  ],
  "calibration": { "gain": 1.0, "offset": 0.12 },
  "events": ["boot", 4, { "msg": "fan slow", "code": "W12" }, ["retry", 2], "ok"]
}
`,
  options: {
    rules: [{ path: '$.sensors', type: 'field', fields: 'id' }],
    tolerance: { mode: 'abs', epsilon: '0.05' },
    sortKeys: true,
    ignore: [],
  },
};

export const SAMPLES: readonly Sample[] = [STORE, INVENTORY, TELEMETRY];

export function sampleById(id: SampleId): Sample {
  return SAMPLES.find((s) => s.id === id) ?? STORE;
}
