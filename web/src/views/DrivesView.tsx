import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import L from 'leaflet';
import uPlot from 'uplot';
import {
  api,
  ColumnarDriveTelemetry,
  dataApi,
  DriveRow,
  DriveSpeedBandsResponse,
  fetchDriveSpeedBands,
  Geofence,
  GlobalSettings,
} from '../lib/api';
import { wgs84ToGcj02 } from '../lib/coords';
import { UPlotChart } from '../components/UPlotChart';

interface Props {
  carId: number;
  settings: GlobalSettings;
  geofences: Geofence[];
}

function heatColor(ratio: number, mode: 'speed' | 'power'): string {
  const r = Math.max(0, Math.min(1, ratio));
  if (mode === 'power') {
    // regen green -> neutral blue -> high draw amber/red
    if (r < 0.45) return `rgb(16, ${Math.round(185 + r * 70)}, 129)`;
    const h = Math.round((1 - r) * 200);
    return `hsl(${h}, 90%, 55%)`;
  }
  const hue = Math.round(210 - r * 195);
  return `hsl(${hue}, 90%, 55%)`;
}

export function DrivesView({ carId, settings, geofences }: Props) {
  const [drives, setDrives] = useState<DriveRow[]>([]);
  const [from, setFrom] = useState('');
  const [to, setTo] = useState('');
  const [gfFilter, setGfFilter] = useState('');
  const [query, setQuery] = useState('');
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [telemetry, setTelemetry] = useState<ColumnarDriveTelemetry | null>(null);
  const [speedBands, setSpeedBands] = useState<DriveSpeedBandsResponse | null>(null);
  const [gcj02, setGcj02] = useState(false);
  const [colorMode, setColorMode] = useState<'speed' | 'power'>('speed');
  const [manageMode, setManageMode] = useState(false);
  const [checkedIds, setCheckedIds] = useState<number[]>([]);
  const [batchMsg, setBatchMsg] = useState<string | null>(null);
  const [confirmOp, setConfirmOp] = useState<'merge' | 'delete' | null>(null);
  const dlgRef = useRef<HTMLDialogElement>(null);

  const mapHostRef = useRef<HTMLDivElement>(null);
  const mapRef = useRef<L.Map | null>(null);
  const markerRef = useRef<L.CircleMarker | null>(null);
  const coordsCacheRef = useRef<[number, number][]>([]);

  async function loadDrives() {
    const rows = await api.drives(carId, {
      from: from || undefined,
      to: to || undefined,
      geofence_id: gfFilter || undefined,
      q: query || undefined,
    });
    setDrives(rows);
    if (rows.length > 0 && !selectedId) {
      setSelectedId(rows[0].drive_id);
    }
  }

  useEffect(() => {
    setSelectedId(null);
    setTelemetry(null);
    setSpeedBands(null);
    setCheckedIds([]);
    setBatchMsg(null);
    loadDrives();
  }, [carId]);

  function toggleChecked(id: number) {
    setCheckedIds((prev) => (prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id]));
  }

  async function runBatchOp() {
    if (!confirmOp) return;
    dlgRef.current?.close();
    const ids = [...checkedIds];
    setConfirmOp(null);
    try {
      if (confirmOp === 'merge') {
        const res = await dataApi.mergeDrives(ids);
        setBatchMsg(`已合并 ${res.merged_count} 条行程 → #${res.kept_drive_id}`);
        setSelectedId(res.kept_drive_id);
      } else {
        const res = await dataApi.deleteDrives(ids);
        setBatchMsg(`已删除 ${res.deleted} 条行程外壳（定位点已保留）`);
      }
      setCheckedIds([]);
      await loadDrives();
    } catch (e) {
      setBatchMsg(`操作失败: ${(e as Error).message}`);
    }
  }

  useEffect(() => {
    if (!selectedId) return;
    api.driveDetail(selectedId).then(setTelemetry).catch(() => setTelemetry(null));
    fetchDriveSpeedBands(selectedId).then(setSpeedBands).catch(() => setSpeedBands(null));
  }, [selectedId]);

  // Build / redraw Leaflet Canvas map + single <canvas> 50k+ pt HeatTrackLayer
  useEffect(() => {
    const el = mapHostRef.current;
    if (!el || !telemetry || telemetry.lat.length === 0) return;

    if (mapRef.current) {
      mapRef.current.remove();
      mapRef.current = null;
    }

    const pts: [number, number][] = new Array(telemetry.lat.length);
    for (let i = 0; i < telemetry.lat.length; i++) {
      pts[i] = gcj02
        ? wgs84ToGcj02(telemetry.lat[i], telemetry.lon[i])
        : [telemetry.lat[i], telemetry.lon[i]];
    }
    coordsCacheRef.current = pts;

    const map = L.map(el, { preferCanvas: true, zoomControl: true });
    mapRef.current = map;

    const tileUrl = gcj02
      ? 'https://webrd0{s}.is.autonavi.com/appmaptile?lang=zh_cn&size=1&scale=1&style=8&x={x}&y={y}&z={z}'
      : 'https://{s}.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}{r}.png';
    L.tileLayer(tileUrl, {
      subdomains: gcj02 ? ['1', '2', '3', '4'] : ['a', 'b', 'c', 'd'],
      maxZoom: 19,
      attribution: gcj02 ? 'AutoNavi' : 'OSM/CARTO',
    }).addTo(map);

    const bounds = L.latLngBounds(pts.map(([a, b]) => L.latLng(a, b)));
    map.fitBounds(bounds, { padding: [24, 24] });

    // Custom single-canvas HeatTrackLayer for 50,000+ pts at 60fps
    const vals = colorMode === 'speed' ? telemetry.speed : telemetry.power;
    let minV = Infinity;
    let maxV = -Infinity;
    for (let i = 0; i < vals.length; i++) {
      const v = vals[i];
      if (v != null) {
        if (v < minV) minV = v;
        if (v > maxV) maxV = v;
      }
    }
    const span = maxV > minV ? maxV - minV : 1;

    const HeatCanvas = L.Layer.extend({
      onAdd(m: L.Map) {
        const canvas = L.DomUtil.create('canvas', 'leaflet-layer pointer-events-none') as HTMLCanvasElement;
        this._canvas = canvas;
        m.getPanes().overlayPane.appendChild(canvas);
        m.on('moveend zoomend resize', this._redraw, this);
        this._redraw();
      },
      onRemove(m: L.Map) {
        m.off('moveend zoomend resize', this._redraw, this);
        this._canvas?.remove();
      },
      _redraw() {
        const canvas = this._canvas as HTMLCanvasElement;
        const size = map.getSize();
        const topLeft = map.containerPointToLayerPoint([0, 0]);
        L.DomUtil.setPosition(canvas, topLeft);
        const dpr = Math.min(window.devicePixelRatio || 1, 2);
        canvas.width = size.x * dpr;
        canvas.height = size.y * dpr;
        canvas.style.width = `${size.x}px`;
        canvas.style.height = `${size.y}px`;
        const ctx = canvas.getContext('2d');
        if (!ctx) return;
        ctx.scale(dpr, dpr);
        ctx.lineWidth = 3.5;
        ctx.lineCap = 'round';

        // Decimate pixel-identical consecutive points when zoomed out so 50k+ pts render in <4ms
        let prevX = -9999;
        let prevY = -9999;
        let prevColor = '';
        ctx.beginPath();
        for (let i = 0; i < pts.length; i++) {
          const p = map.latLngToContainerPoint(pts[i]);
          if (i > 0 && Math.abs(p.x - prevX) < 1.2 && Math.abs(p.y - prevY) < 1.2) {
            continue;
          }
          const v = vals[i] ?? minV;
          const color = heatColor((v - minV) / span, colorMode);
          if (i === 0) {
            ctx.moveTo(p.x, p.y);
          } else {
            if (color !== prevColor) {
              ctx.strokeStyle = prevColor || color;
              ctx.stroke();
              ctx.beginPath();
              ctx.moveTo(prevX, prevY);
            }
            ctx.lineTo(p.x, p.y);
          }
          prevX = p.x;
          prevY = p.y;
          prevColor = color;
        }
        if (prevColor) {
          ctx.strokeStyle = prevColor;
          ctx.stroke();
        }
      },
    });

    new (HeatCanvas as unknown as { new (): L.Layer })().addTo(map);

    const marker = L.circleMarker(pts[0], {
      radius: 7,
      color: '#ffffff',
      weight: 2,
      fillColor: '#38bdf8',
      fillOpacity: 1,
    }).addTo(map);
    markerRef.current = marker;

    return () => {
      map.remove();
      mapRef.current = null;
      markerRef.current = null;
    };
  }, [telemetry, gcj02, colorMode]);

  const uplotData = useMemo<uPlot.AlignedData>(() => {
    if (!telemetry) return [[], [], [], [], []];
    const tsSec = telemetry.ts.map((ms) => ms / 1000);
    const spd =
      settings.unit_of_length === 'mi'
        ? telemetry.speed.map((v) => (v == null ? null : Math.round(v / 1.60934)))
        : telemetry.speed;
    return [tsSec, spd, telemetry.power, telemetry.elev, telemetry.soc];
  }, [telemetry, settings.unit_of_length]);

  const uplotOpts = useMemo<Omit<uPlot.Options, 'width' | 'height'>>(
    () => ({
      scales: {
        x: { time: true },
        spd: { auto: true },
        pwr: { auto: true },
        elv: { auto: true },
        soc: { range: [0, 100] },
      },
      axes: [
        { stroke: '#94a3b8', grid: { stroke: '#1e293b' } },
        { scale: 'spd', stroke: '#38bdf8', label: settings.unit_of_length + '/h', grid: { stroke: '#1e293b' } },
        { scale: 'pwr', side: 1, stroke: '#f59e0b', label: 'kW', grid: { show: false } },
        { scale: 'elv', side: 0, stroke: '#94a3b8', show: false },
        { scale: 'soc', side: 1, stroke: '#34d399', show: false },
      ],
      series: [
        {},
        { label: '车速', scale: 'spd', stroke: '#38bdf8', width: 2 },
        { label: '功率(kW)', scale: 'pwr', stroke: '#f59e0b', width: 1.5 },
        { label: '海拔(m)', scale: 'elv', stroke: '#94a3b8', width: 1.2 },
        { label: '电量(%)', scale: 'soc', stroke: '#34d399', width: 1.5 },
      ],
    }),
    [settings.unit_of_length]
  );

  function handleCursorIdx(idx: number | null) {
    if (idx == null || !markerRef.current) return;
    const pt = coordsCacheRef.current[idx];
    if (pt) {
      markerRef.current.setLatLng(pt);
    }
  }

  return (
    <div class="space-y-4">
      {/* Filter Bar */}
      <div class="rounded-xl border border-slate-800 bg-[#111622] p-3 flex flex-wrap gap-2 items-end">
        <label class="text-xs text-slate-400">
          开始日期
          <input type="date" value={from} onInput={(e) => setFrom(e.currentTarget.value)} class="mt-1 block rounded bg-slate-900 border border-slate-700 px-2 py-1 text-slate-100" />
        </label>
        <label class="text-xs text-slate-400">
          结束日期
          <input type="date" value={to} onInput={(e) => setTo(e.currentTarget.value)} class="mt-1 block rounded bg-slate-900 border border-slate-700 px-2 py-1 text-slate-100" />
        </label>
        <label class="text-xs text-slate-400">
          起止围栏
          <select value={gfFilter} onChange={(e) => setGfFilter(e.currentTarget.value)} class="mt-1 block rounded bg-slate-900 border border-slate-700 px-2 py-1 text-slate-100">
            <option value="">全部围栏</option>
            {geofences.map((g) => (
              <option key={g.id} value={g.id}>{g.name}</option>
            ))}
          </select>
        </label>
        <label class="text-xs text-slate-400 flex-1 min-w-[140px]">
          地址搜索
          <input type="search" placeholder="输入街道或地点…" value={query} onInput={(e) => setQuery(e.currentTarget.value)} class="mt-1 block w-full rounded bg-slate-900 border border-slate-700 px-2 py-1 text-slate-100" />
        </label>
        <button type="button" onClick={loadDrives} class="rounded-lg bg-sky-500 hover:bg-sky-400 text-slate-950 font-medium px-3 py-1.5 text-xs cursor-pointer">
          筛选
        </button>
      </div>

      {/* Linked Map + uPlot Detail */}
      {selectedId && telemetry && (
        <div class="rounded-xl border border-slate-800 bg-[#111622] p-3 space-y-3">
          <div class="relative h-72 md:h-80 rounded-lg overflow-hidden border border-slate-800">
            <div ref={mapHostRef} class="h-full w-full" />
            <div class="absolute top-2 right-2 z-[400] flex gap-1.5">
              <button
                type="button"
                onClick={() => setColorMode((m) => (m === 'speed' ? 'power' : 'speed'))}
                class="rounded-md bg-slate-950/85 border border-slate-700 px-2.5 py-1 text-xs text-slate-200 cursor-pointer"
              >
                热力: {colorMode === 'speed' ? '车速' : '功率'}
              </button>
              <button
                type="button"
                onClick={() => setGcj02((v) => !v)}
                class={`rounded-md border px-2.5 py-1 text-xs cursor-pointer ${
                  gcj02
                    ? 'bg-sky-500/90 text-slate-950 border-sky-400 font-medium'
                    : 'bg-slate-950/85 text-slate-200 border-slate-700'
                }`}
              >
                {gcj02 ? 'GCJ-02 已纠偏' : 'WGS-84 → GCJ-02'}
              </button>
            </div>
          </div>
          <div class="text-xs text-slate-400 flex justify-between">
            <span>轨迹点数: {telemetry.ts.length.toLocaleString()}</span>
            <span>移动下方图表游标，地图定位点实时同步</span>
          </div>
          <UPlotChart options={uplotOpts} data={uplotData} height={240} onCursorIdx={handleCursorIdx} />

          {/* Speed-Band Efficiency Panel */}
          {speedBands && speedBands.bands.length > 0 && (
            <div class="@container border-t border-slate-800/80 pt-3 space-y-2">
              <div class="flex items-center justify-between text-xs">
                <span class="font-medium text-slate-300">速度区间能耗 (Speed-Band Efficiency)</span>
                <span class="text-slate-400">里程占比 · 耗电 · 能耗效率</span>
              </div>
              <div class="space-y-1.5">
                {speedBands.bands.map((b, idx) => {
                  const isMi = settings.unit_of_length === 'mi';
                  const eff = b.wh_per_km != null ? Math.round(isMi ? b.wh_per_km * 1.60934 : b.wh_per_km) : null;
                  const pct = Math.max(0, Math.min(100, b.distance_pct));
                  const barColors = [
                    'bg-emerald-400',
                    'bg-sky-400',
                    'bg-cyan-400',
                    'bg-amber-400',
                    'bg-rose-400',
                  ];
                  return (
                    <div
                      key={b.band}
                      class="grid grid-cols-1 @sm:grid-cols-[92px_1fr_auto] items-center gap-2 text-xs rounded-lg bg-slate-900/60 px-2.5 py-1.5"
                    >
                      <span class="font-medium tabular-nums text-slate-200">{b.band} km/h</span>
                      <div class="h-2 rounded-full bg-slate-800 overflow-hidden">
                        <div
                          class={`h-full rounded-full ${barColors[idx % barColors.length]}`}
                          style={{ width: `${Math.max(pct, pct > 0 ? 2 : 0)}%` }}
                        />
                      </div>
                      <div class="flex items-center gap-3 tabular-nums text-[11px] justify-end">
                        <span class="text-slate-300 w-11 text-right">{pct.toFixed(1)}%</span>
                        <span class="text-amber-300 w-16 text-right">{b.energy_kwh.toFixed(2)} kWh</span>
                        <span class="text-sky-300 w-20 text-right">
                          {eff != null ? `${eff} Wh/${settings.unit_of_length}` : '—'}
                        </span>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}
        </div>
      )}

      {/* Drives Batch Toolbar */}
      <div class="flex flex-wrap items-center justify-between gap-2 text-xs">
        <div class="flex items-center gap-2">
          <button
            type="button"
            onClick={() => {
              setManageMode((v) => !v);
              setCheckedIds([]);
            }}
            class={`rounded-lg border px-3 py-1.5 cursor-pointer ${
              manageMode
                ? 'border-sky-500/50 bg-sky-500/15 text-sky-300'
                : 'border-slate-700 bg-slate-900 text-slate-300'
            }`}
          >
            {manageMode ? '退出批量管理' : '批量管理 / 合并行程'}
          </button>
          {batchMsg && <span class="text-sky-300">{batchMsg}</span>}
        </div>
        {manageMode && (
          <div class="flex items-center gap-2">
            <span class="text-slate-400">已选 {checkedIds.length} 条</span>
            <button
              type="button"
              disabled={checkedIds.length < 2}
              onClick={() => {
                setConfirmOp('merge');
                dlgRef.current?.showModal();
              }}
              class="rounded bg-sky-500 disabled:bg-slate-700 disabled:text-slate-400 text-slate-950 font-medium px-2.5 py-1 cursor-pointer"
            >
              合并所选行程
            </button>
            <button
              type="button"
              disabled={checkedIds.length === 0}
              onClick={() => {
                setConfirmOp('delete');
                dlgRef.current?.showModal();
              }}
              class="rounded bg-rose-500 disabled:bg-slate-700 disabled:text-slate-400 text-white px-2.5 py-1 cursor-pointer"
            >
              删除所选
            </button>
          </div>
        )}
      </div>

      {/* Drives Responsive Table */}
      <div class="table-wrap rounded-xl border border-slate-800 bg-[#111622]" tabindex={0} role="region" aria-label="行程列表">
        <table class="tm-resp-table w-full text-left text-xs">
          <thead class="bg-slate-900/90 text-slate-400">
            <tr>
              {manageMode && <th class="p-3 w-8">选</th>}
              <th class="p-3">出发时间</th>
              <th class="p-3">起点 → 终点</th>
              <th class="p-3">距离</th>
              <th class="p-3">耗时</th>
              <th class="p-3">SOC</th>
              <th class="p-3">能耗 ({settings.unit_of_length === 'mi' ? 'Wh/mi' : 'Wh/km'})</th>
              <th class="p-3">极速</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-slate-800/70">
            {drives.map((d) => (
              <tr
                key={d.drive_id}
                onClick={() => (manageMode ? toggleChecked(d.drive_id) : setSelectedId(d.drive_id))}
                class={`cursor-pointer hover:bg-slate-800/40 ${
                  selectedId === d.drive_id ? 'bg-sky-500/10' : ''
                }`}
              >
                {manageMode && (
                  <td class="p-3" onClick={(e) => e.stopPropagation()}>
                    <input
                      type="checkbox"
                      checked={checkedIds.includes(d.drive_id)}
                      onChange={() => toggleChecked(d.drive_id)}
                    />
                  </td>
                )}
                <td data-label="时间" class="p-3 whitespace-nowrap tabular-nums">{d.start_date.slice(0, 16).replace('T', ' ')}</td>
                <td data-label="起止" class="p-3">{d.start_address || '—'} → {d.end_address || '—'}</td>
                <td data-label="距离" class="p-3 tabular-nums">{d.distance != null ? `${Number(d.distance).toFixed(1)} ${settings.unit_of_length}` : '—'}</td>
                <td data-label="耗时" class="p-3 tabular-nums">{d.duration_str || `${d.duration_min ?? 0}m`}</td>
                <td data-label="SOC" class="p-3 tabular-nums">{d.start_battery_level ?? '—'}% → {d.end_battery_level ?? '—'}%</td>
                <td data-label="能耗" class="p-3 tabular-nums">{d.consumption_wh_per_distance != null ? Math.round(d.consumption_wh_per_distance) : '—'}</td>
                <td data-label="极速" class="p-3 tabular-nums">{d.speed_max != null ? `${Math.round(Number(d.speed_max))}` : '—'}</td>
              </tr>
            ))}
            {drives.length === 0 && (
              <tr><td colSpan={manageMode ? 8 : 7} class="p-6 text-center text-slate-400">暂无符合条件的行程记录</td></tr>
            )}
          </tbody>
        </table>
      </div>

      <dialog ref={dlgRef} class="rounded-xl border border-slate-700 bg-[#111622] text-slate-100 p-5 max-w-md w-[90vw] backdrop:bg-black/70 m-auto">
        <div class="space-y-3">
          <h3 class="text-sm font-semibold text-white">
            {confirmOp === 'merge' ? '合并所选行程' : '删除所选行程'}
          </h3>
          <p class="text-xs text-slate-300">
            {confirmOp === 'merge'
              ? `确认将选中的 ${checkedIds.length} 条行程合并为一条并重算距离、耗时与高程？`
              : `确认删除选中的 ${checkedIds.length} 条行程外壳？（原始 positions 轨迹点保留）`}
          </p>
          <div class="flex justify-end gap-2 text-xs pt-1">
            <button type="button" onClick={() => dlgRef.current?.close()} class="rounded border border-slate-700 px-3 py-1.5 text-slate-300 cursor-pointer">
              取消
            </button>
            <button type="button" onClick={runBatchOp} class="rounded bg-sky-500 text-slate-950 font-medium px-3 py-1.5 cursor-pointer">
              确认
            </button>
          </div>
        </div>
      </dialog>
    </div>
  );
}
