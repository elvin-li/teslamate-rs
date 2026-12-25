import test from 'node:test';
import assert from 'node:assert/strict';

import {
  applyGrafanaTransformations,
  applyValueMappings,
  compareGrafanaCellValues,
  formatGrafanaValue,
  joinFramesByField,
  mapGrafanaColorName,
  resolveFieldConfig,
  resolveGrafanaThresholdColor,
  resolveSemanticThresholdColor,
} from '../src/lib/grafanaTransforms';
import { selectSeriesIndices, simplifyTrackPolyline } from '../src/lib/downsample';
import { gcj02ToWgs84, wgs84ToGcj02 } from '../src/lib/coords';
import {
  mapTimeFromToPresetKey,
  persistTimeRangeSelection,
  resolveDefaultRangeKey,
  resolveInitialTimeRange,
  type StorageLike,
} from '../src/lib/timeRangePrefs';
import type { ColumnarDataFrame } from '../src/lib/api';

function makeMemoryStorage(): StorageLike {
  const m = new Map<string, string>();
  return {
    getItem: (k) => (m.has(k) ? m.get(k)! : null),
    setItem: (k, v) => {
      m.set(k, v);
    },
  };
}

test('regex /g and /y flags never alternate across repeated matcher evaluations', () => {
  const mappings = [
    {
      type: 'regex',
      options: {
        pattern: '/^drive_(\\d+)$/g',
        result: { text: 'Drive #$1', color: 'green' },
      },
    },
  ];
  for (let i = 0; i < 8; i++) {
    const res = applyValueMappings(`drive_${i}`, mappings, false);
    assert.ok(res, `iteration ${i} must match without sticky lastIndex failure`);
    assert.equal(res.text, `Drive #${i}`);
  }

  const panel = {
    field_config: {
      defaults: {},
      overrides: [
        {
          matcher: { id: 'byRegexp', options: '/\\[psi\\]$/gy' },
          properties: [{ id: 'unit', value: 'pressurepsi' }],
        },
      ],
    },
  };
  for (const name of [
    'Front Left [psi]',
    'Front Right [psi]',
    'Rear Left [psi]',
    'Rear Right [psi]',
  ]) {
    const fc = resolveFieldConfig(panel, { name, kind: 'number' }, {}, undefined, {}, false);
    assert.equal(fc.unit, 'pressurepsi');
  }
});

test('unsorted threshold steps sort null base first and respect explicit theme', () => {
  const unsortedThresholds = {
    steps: [
      { value: 80, color: 'red' },
      { value: 40, color: 'yellow' },
      { value: null, color: 'green' },
    ],
  };

  assert.equal(
    resolveGrafanaThresholdColor(15, unsortedThresholds, false),
    mapGrafanaColorName('green', false)
  );
  assert.equal(
    resolveGrafanaThresholdColor(55, unsortedThresholds, false),
    mapGrafanaColorName('yellow', false)
  );
  assert.equal(
    resolveGrafanaThresholdColor(90, unsortedThresholds, true),
    mapGrafanaColorName('red', true)
  );
  assert.notEqual(
    mapGrafanaColorName('green', true),
    mapGrafanaColorName('green', false)
  );
  assert.equal(
    resolveSemanticThresholdColor(55, unsortedThresholds, true),
    mapGrafanaColorName('yellow', true)
  );
});

test('joinFramesByField isolates null keys from literal "null" and pre-allocates full width', () => {
  const f1: ColumnarDataFrame = {
    ref_id: 'A',
    columns: [
      { name: 'key', kind: 'string' },
      { name: 'v1', kind: 'number' },
    ],
    cols: [
      [null, 'null', '10'],
      [1, 2, 3],
    ],
    row_count: 3,
    elapsed_ms: 1,
    error: null,
  };
  const f2: ColumnarDataFrame = {
    ref_id: 'B',
    columns: [
      { name: 'key', kind: 'string' },
      { name: 'v2', kind: 'number' },
    ],
    cols: [
      [null, 'null', 10],
      [100, 200, 300],
    ],
    row_count: 3,
    elapsed_ms: 1,
    error: null,
  };

  const joined = joinFramesByField([f1, f2], 'key');
  assert.equal(joined.columns.length, 3);
  assert.equal(joined.rows.length, 4);
  for (const row of joined.rows) {
    assert.equal(row.length, 3);
  }
  const literalNullRow = joined.rows.find((r) => r[0] === 'null');
  assert.deepEqual(literalNullRow, ['null', 2, 200]);
  const tenRow = joined.rows.find((r) => String(r[0]) === '10');
  assert.deepEqual(tenRow, ['10', 3, 300]);
});

test('compareGrafanaCellValues and multi-column sortBy handle numeric strings and tie-breakers', () => {
  assert.ok(compareGrafanaCellValues('9.5', '100.2') < 0);
  assert.ok(compareGrafanaCellValues('-12.4', '-3.1') < 0);

  const frame: ColumnarDataFrame = {
    ref_id: 'A',
    columns: [
      { name: 'group', kind: 'string' },
      { name: 'score', kind: 'string' },
    ],
    cols: [
      ['B', 'A', 'A', 'A'],
      ['5', '100.5', '9.2', null],
    ],
    row_count: 4,
    elapsed_ms: 1,
    error: null,
  };
  const { table } = applyGrafanaTransformations(frame ? [frame] : [], [
    {
      id: 'sortBy',
      options: {
        sort: [
          { field: 'group', desc: false },
          { field: 'score', desc: false },
        ],
      },
    },
  ]);
  assert.deepEqual(table.rows, [
    ['A', '9.2'],
    ['A', '100.5'],
    ['A', null],
    ['B', '5'],
  ]);
});

test('formatGrafanaValue preserves sub-minute and negative durations cleanly', () => {
  assert.equal(formatGrafanaValue(0, 's', undefined, undefined, undefined, 'en'), '0s');
  assert.equal(formatGrafanaValue(25, 's', undefined, undefined, undefined, 'en'), '25s');
  assert.equal(formatGrafanaValue(25, 'dtdurations', undefined, undefined, undefined, 'zh'), '25秒');
  assert.equal(formatGrafanaValue(-45, 's', undefined, undefined, undefined, 'en'), '-45s');
  assert.equal(formatGrafanaValue(0.5, 'm', undefined, undefined, undefined, 'en'), '30 s');
  assert.equal(formatGrafanaValue(-125, 'clocks'), '-00:02:05');
});

test('selectSeriesIndices preserves endpoints and sharp extrema within pixelCap', () => {
  const n = 2400;
  const ys = Array.from({ length: n }, (_, i) => {
    if (i === 777) return 999.5;
    if (i === 1555) return -444.25;
    return Math.sin(i * 0.02) * 10;
  });
  const indices = selectSeriesIndices(n, (_ci, ri) => ys[ri], 1, 800);
  assert.ok(indices.length <= 800);
  assert.equal(indices[0], 0);
  assert.equal(indices[indices.length - 1], n - 1);
  assert.ok(indices.includes(777), 'global peak must be preserved');
  assert.ok(indices.includes(1555), 'global trough must be preserved');
});

test('WGS-84 <-> GCJ-02 round-trips Mainland China coords and leaves overseas coords untouched', () => {
  const [gLat, gLon] = wgs84ToGcj02(24.4798, 118.0894);
  assert.ok(Math.abs(gLat - 24.4798) > 0.001);
  const [wLat, wLon] = gcj02ToWgs84(gLat, gLon);
  assert.ok(Math.abs(wLat - 24.4798) < 1e-5);
  assert.ok(Math.abs(wLon - 118.0894) < 1e-5);

  const [usLat, usLon] = wgs84ToGcj02(33.6846, -117.8265);
  assert.equal(usLat, 33.6846);
  assert.equal(usLon, -117.8265);
});

test('timeRangePrefs defaults daily/record dashboards to 12h and remembers last selected options', () => {
  const store = makeMemoryStorage();

  assert.deepEqual(resolveInitialTimeRange('Y8upc6ZRk', undefined, store), { range: '12h' });
  assert.deepEqual(resolveInitialTimeRange('TSmNYvRRk', undefined, store), { range: '12h' });
  assert.equal(resolveDefaultRangeKey('Y8upc6ZRk', 'now-3M'), '12h');
  assert.equal(mapTimeFromToPresetKey('now-12h'), '12h');

  assert.deepEqual(resolveInitialTimeRange('IiC07mgWz', undefined, store), {});
  assert.equal(resolveDefaultRangeKey('IiC07mgWz', 'now-10y'), 'all');

  persistTimeRangeSelection('Y8upc6ZRk', { range: '7d', nonce: 1 }, store);
  assert.deepEqual(resolveInitialTimeRange('Y8upc6ZRk', undefined, store), { range: '7d' });
  assert.deepEqual(resolveInitialTimeRange('TSmNYvRRk', undefined, store), { range: '7d' });

  persistTimeRangeSelection('TSmNYvRRk', { range: '30d', nonce: 2 }, store);
  assert.deepEqual(resolveInitialTimeRange('Y8upc6ZRk', undefined, store), { range: '7d' });
  assert.deepEqual(resolveInitialTimeRange('TSmNYvRRk', undefined, store), { range: '30d' });

  persistTimeRangeSelection('IiC07mgWz', { range: 'all', nonce: 3 }, store);
  assert.deepEqual(resolveInitialTimeRange('IiC07mgWz', undefined, store), { range: 'all' });
  assert.deepEqual(resolveInitialTimeRange('SUBgwtigz', undefined, store), { range: '30d' });

  persistTimeRangeSelection(
    'Y8upc6ZRk',
    { from: '2026-12-24T08:00', to: '2026-12-24T20:00', nonce: 4 },
    store
  );
  assert.deepEqual(resolveInitialTimeRange('Y8upc6ZRk', undefined, store), {
    from: '2026-12-24T08:00',
    to: '2026-12-24T20:00',
  });
  assert.deepEqual(resolveInitialTimeRange('Y8upc6ZRk', { range: '90d' }, store), {
    range: '90d',
  });
});

test('simplifyTrackPolyline preserves sharp hairpin turn while compressing straight highway points', () => {
  const pts: [number, number][] = [];
  for (let i = 0; i < 100; i++) {
    pts.push([24.48, 118.08 + i * 0.0005]);
  }
  const apex: [number, number] = [24.49, 118.13];
  pts.push(apex);
  for (let i = 1; i <= 100; i++) {
    pts.push([24.48, 118.13 + i * 0.0005]);
  }

  const simplified = simplifyTrackPolyline(pts, 12);
  assert.equal(simplified.length, 12);
  assert.deepEqual(simplified[0], pts[0]);
  assert.deepEqual(simplified[simplified.length - 1], pts[pts.length - 1]);
  assert.ok(
    simplified.some((p) => p[0] === apex[0] && p[1] === apex[1]),
    'RDP simplifier must preserve sharp hairpin turn apex'
  );
});

test('simplifyTrackPolyline handles 20k collinear points in O(N log K) without quadratic stall and handles closed loops', () => {
  const collinear: [number, number][] = Array.from({ length: 20_000 }, (_, i) => [
    24.48,
    118.08 + i * 0.00001,
  ]);
  const t0 = performance.now();
  const outCollinear = simplifyTrackPolyline(collinear, 64);
  const elapsedMs = performance.now() - t0;
  assert.equal(outCollinear.length, 64);
  assert.deepEqual(outCollinear[0], collinear[0]);
  assert.deepEqual(outCollinear[63], collinear[19_999]);
  assert.ok(elapsedMs < 80, `20k collinear RDP took ${elapsedMs.toFixed(2)}ms (must be sub-80ms)`);

  // Closed round-trip loop (start == end) must still preserve the farthest turnaround vertex
  const turnaround: [number, number] = [24.62, 118.25];
  const loopPts: [number, number][] = [
    [24.48, 118.08],
    [24.52, 118.12],
    turnaround,
    [24.51, 118.11],
    [24.48, 118.08],
  ];
  const outLoop = simplifyTrackPolyline(loopPts, 3);
  assert.equal(outLoop.length, 3);
  assert.deepEqual(outLoop[1], turnaround);
});
