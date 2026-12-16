import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import L from 'leaflet';
import uPlot from 'uplot';
import {
  api,
  BatteryHealthReport,
  EfficiencyTempBin,
  fetchFootprint,
  fetchFrequentPlaces,
  fetchMonthlyReport,
  fmtLen,
  FootprintResponse,
  FrequentPlace,
  GlobalSettings,
  localTzOffsetMins,
  MonthlyReport,
  VampireDrainRow,
} from '../lib/api';
import { wgs84ToGcj02 } from '../lib/coords';
import { UPlotChart } from '../components/UPlotChart';

interface Props {
  carId: number;
  settings: GlobalSettings;
}

type SubTab = 'health' | 'report' | 'efficiency' | 'places';

const SUBTABS: [SubTab, string][] = [
  ['health', 'Battery Health'],
  ['report', 'Monthly Report'],
  ['efficiency', 'Efficiency & Vampire'],
  ['places', 'Frequent Places'],
];

function currentMonthStr(): string {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`;
}

function shiftMonthStr(month: string, delta: number): string {
  const [y, m] = month.split('-').map(Number);
  const dt = new Date(y || 2026, (m || 1) - 1 + delta, 1);
  return `${dt.getFullYear()}-${String(dt.getMonth() + 1).padStart(2, '0')}`;
}

function parseHalfMonthSec(period: string): number | null {
  const m = /^(\d{4})-(\d{2})(?:-H([12])|-(\d{2}))?/.exec(period);
  if (!m) {
    const parsed = Date.parse(period);
    return Number.isNaN(parsed) ? null : Math.round(parsed / 1000);
  }
  const yr = Number(m[1]);
  const mo = Number(m[2]) - 1;
  const day = m[3] ? (m[3] === '1' ? 8 : 23) : m[4] ? Number(m[4]) : 15;
  return Math.round(Date.UTC(yr, mo, day) / 1000);
}

function momBadge(cur: number, prev: number | null | undefined, invertGood = false) {
  if (prev == null || prev === 0) return null;
  const pct = ((cur - prev) / Math.abs(prev)) * 100;
  if (!Number.isFinite(pct)) return null;
  const sign = pct > 0 ? '+' : '';
  const good = invertGood ? pct <= 0 : pct >= 0;
  return (
    <span class={`text-[11px] font-medium tabular-nums ${good ? 'text-emerald-400' : 'text-amber-300'}`}>
      {sign}{pct.toFixed(1)}% 环比
    </span>
  );
}

const SPLIT_META: Record<string, { label: string; color: string }> = {
  home: { label: '家充 / 围栏', color: 'bg-emerald-500' },
  supercharger: { label: 'Tesla 超充', color: 'bg-amber-400' },
  other: { label: '第三方 / 其他', color: 'bg-sky-400' },
};

export function BatteryEfficiencyView({ carId, settings }: Props) {
  const [subTab, setSubTab] = useState<SubTab>('health');

  // Battery Health state
  const [health, setHealth] = useState<BatteryHealthReport | null>(null);
  const [capInput, setCapInput] = useState('');
  const [capSaving, setCapSaving] = useState(false);
  const [capMsg, setCapMsg] = useState<string | null>(null);

  // Efficiency & Vampire state
  const [eff, setEff] = useState<EfficiencyTempBin[]>([]);
  const [vampire, setVampire] = useState<VampireDrainRow[]>([]);

  // Monthly Report & Footprint state
  const [month, setMonth] = useState(currentMonthStr);
  const [report, setReport] = useState<MonthlyReport | null>(null);
  const [footprint, setFootprint] = useState<FootprintResponse | null>(null);
  const [gcj02, setGcj02] = useState(false);
  const fpMapHostRef = useRef<HTMLDivElement>(null);
  const fpMapRef = useRef<L.Map | null>(null);

  // Frequent Places state
  const [placeRange, setPlaceRange] = useState<'30d' | '1y' | 'all'>('all');
  const [places, setPlaces] = useState<FrequentPlace[]>([]);

  function reloadHealth() {
    api
      .batteryHealth(carId)
      .then((res) => {
        setHealth(res);
        setCapInput(
          res.usable_kwh_new_custom != null ? String(res.usable_kwh_new_custom) : ''
        );
      })
      .catch(() => setHealth(null));
  }

  useEffect(() => {
    setCapMsg(null);
    reloadHealth();
    api.efficiency(carId).then(setEff).catch(() => setEff([]));
    api.vampireDrain(carId).then(setVampire).catch(() => setVampire([]));
  }, [carId]);

  useEffect(() => {
    if (subTab !== 'report') return;
    let active = true;
    const tz = localTzOffsetMins();
    fetchMonthlyReport(carId, month, tz)
      .then((r) => active && setReport(r))
      .catch(() => active && setReport(null));
    fetchFootprint(carId, month, tz)
      .then((f) => active && setFootprint(f))
      .catch(() => active && setFootprint(null));
    return () => {
      active = false;
    };
  }, [carId, month, subTab]);

  useEffect(() => {
    if (subTab !== 'places') return;
    let active = true;
    fetchFrequentPlaces(carId, placeRange)
      .then((rows) => active && setPlaces(rows))
      .catch(() => active && setPlaces([]));
    return () => {
      active = false;
    };
  }, [carId, placeRange, subTab]);

  // Footprint Leaflet Canvas Map
  useEffect(() => {
    if (subTab !== 'report') return;
    const el = fpMapHostRef.current;
    if (!el) return;
    if (fpMapRef.current) {
      fpMapRef.current.remove();
      fpMapRef.current = null;
    }
    if (!footprint || footprint.segments.length === 0) return;

    const map = L.map(el, { preferCanvas: true, zoomControl: true });
    fpMapRef.current = map;

    const tileUrl = gcj02
      ? 'https://webrd0{s}.is.autonavi.com/appmaptile?lang=zh_cn&size=1&scale=1&style=8&x={x}&y={y}&z={z}'
      : 'https://{s}.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}{r}.png';
    L.tileLayer(tileUrl, {
      subdomains: gcj02 ? ['1', '2', '3', '4'] : ['a', 'b', 'c', 'd'],
      maxZoom: 19,
      attribution: gcj02 ? 'AutoNavi' : 'OSM/CARTO',
    }).addTo(map);

    const canvasRenderer = L.canvas({ padding: 0.25 });
    const allPts: L.LatLngExpression[] = [];
    for (const seg of footprint.segments) {
      if (seg.length === 0) continue;
      const pts: [number, number][] = seg.map(([la, lo]) =>
        gcj02 ? wgs84ToGcj02(la, lo) : [la, lo]
      );
      for (const p of pts) allPts.push(p);
      L.polyline(pts, {
        renderer: canvasRenderer,
        color: '#38bdf8',
        weight: 2.5,
        opacity: 0.72,
      }).addTo(map);
    }

    if (allPts.length > 0) {
      map.fitBounds(L.latLngBounds(allPts), { padding: [20, 20] });
    } else {
      map.setView([31.23, 121.47], 11);
    }

    return () => {
      map.remove();
      fpMapRef.current = null;
    };
  }, [footprint, gcj02, subTab]);

  async function saveCapOverride(val: number | null) {
    setCapSaving(true);
    setCapMsg(null);
    try {
      await api.updateCarSettings(carId, { usable_kwh_new: val });
      reloadHealth();
      setCapMsg(val == null ? '已恢复自动估算基准' : `已保存自定义新车容量 ${val} kWh`);
    } catch (e) {
      setCapMsg(e instanceof Error ? e.message : '保存失败');
    } finally {
      setCapSaving(false);
    }
  }

  // Merge raw points + half-month median + regression trend for uPlot
  const healthData = useMemo<uPlot.AlignedData>(() => {
    if (!health) return [[], [], [], []];
    const bySec = new Map<number, { raw?: number; median?: number }>();
    for (const p of health.points) {
      const s = Math.round(p.ts_ms / 1000);
      bySec.set(s, { ...(bySec.get(s) || {}), raw: p.usable_kwh });
    }
    for (const h of health.half_month_series || []) {
      const s = parseHalfMonthSec(h.period);
      if (s != null) {
        bySec.set(s, { ...(bySec.get(s) || {}), median: h.median_kwh });
      }
    }
    const xs = Array.from(bySec.keys()).sort((a, b) => a - b);
    if (xs.length === 0) return [[], [], [], []];

    const raws = xs.map((x) => bySec.get(x)?.raw ?? null);
    const meds = xs.map((x) => bySec.get(x)?.median ?? null);
    const t0Sec = health.points[0] ? health.points[0].ts_ms / 1000 : xs[0];
    const trend = xs.map((x) => {
      if (health.regression_slope_kwh_per_day != null && health.regression_intercept_kwh != null) {
        const days = (x - t0Sec) / 86400;
        return Number((health.regression_intercept_kwh + health.regression_slope_kwh_per_day * days).toFixed(2));
      }
      if (health.slope_per_year != null && health.intercept != null) {
        const yrs = (x - t0Sec) / (365.25 * 86400);
        return Number((health.intercept + health.slope_per_year * yrs).toFixed(2));
      }
      return null;
    });
    return [xs, raws, meds, trend];
  }, [health]);

  const healthOpts = useMemo<Omit<uPlot.Options, 'width' | 'height'>>(
    () => ({
      scales: { x: { time: true }, y: { auto: true } },
      axes: [
        { stroke: '#94a3b8', grid: { stroke: '#1e293b' } },
        { stroke: '#34d399', label: 'kWh', grid: { stroke: '#1e293b' } },
      ],
      series: [
        {},
        {
          label: '原始充电样本 (kWh)',
          stroke: '#34d399',
          width: 0,
          points: { show: true, size: 5, fill: '#34d399' },
        },
        {
          label: '半月中位线 (kWh)',
          stroke: '#38bdf8',
          width: 2.5,
          spanGaps: true,
        },
        {
          label: '线性衰减趋势',
          stroke: '#f59e0b',
          width: 2,
          dash: [6, 4],
          spanGaps: true,
        },
      ],
    }),
    []
  );

  const effData = useMemo<uPlot.AlignedData>(() => {
    if (eff.length === 0) return [[], []];
    return [
      eff.map((b) => (settings.unit_of_temperature === 'F' ? (b.temp_c * 9) / 5 + 32 : b.temp_c)),
      eff.map((b) => (settings.unit_of_length === 'mi' ? b.wh_per_km * 1.60934 : b.wh_per_km)),
    ];
  }, [eff, settings]);

  const effOpts = useMemo<Omit<uPlot.Options, 'width' | 'height'>>(
    () => ({
      scales: { x: { time: false }, y: { auto: true } },
      axes: [
        { stroke: '#94a3b8', label: `°${settings.unit_of_temperature}`, grid: { stroke: '#1e293b' } },
        { stroke: '#38bdf8', label: `Wh/${settings.unit_of_length}`, grid: { stroke: '#1e293b' } },
      ],
      series: [
        {},
        {
          label: `百公里能耗 (Wh/${settings.unit_of_length})`,
          stroke: '#38bdf8',
          width: 2,
          fill: 'rgba(56,189,248,0.12)',
        },
      ],
    }),
    [settings]
  );

  const isMi = settings.unit_of_length === 'mi';
  const trends12m = report?.trends_12m || [];
  const trendLabels = useMemo(() => trends12m.map((t) => t.month.slice(2)), [trends12m]);

  const trendData = useMemo<uPlot.AlignedData>(() => {
    if (trends12m.length === 0) return [[], [], [], []];
    return [
      trends12m.map((_, i) => i),
      trends12m.map((t) => (isMi ? t.distance_km / 1.60934 : t.distance_km)),
      trends12m.map((t) => t.energy_added_kwh),
      trends12m.map((t) => (isMi ? t.efficiency_wh_km * 1.60934 : t.efficiency_wh_km)),
    ];
  }, [trends12m, isMi]);

  const trendOpts = useMemo<Omit<uPlot.Options, 'width' | 'height'>>(
    () => ({
      scales: {
        x: { time: false },
        dist: { auto: true },
        kwh: { auto: true },
        eff: { auto: true },
      },
      axes: [
        {
          stroke: '#94a3b8',
          grid: { stroke: '#1e293b' },
          values: (_u, splits) => splits.map((v) => trendLabels[Math.round(v)] || ''),
        },
        { scale: 'dist', stroke: '#38bdf8', label: settings.unit_of_length, grid: { stroke: '#1e293b' } },
        { scale: 'eff', side: 1, stroke: '#f59e0b', label: `Wh/${settings.unit_of_length}`, grid: { show: false } },
        { scale: 'kwh', show: false },
      ],
      series: [
        {},
        { label: `里程 (${settings.unit_of_length})`, scale: 'dist', stroke: '#38bdf8', width: 2, fill: 'rgba(56,189,248,0.10)' },
        { label: '充入电量 (kWh)', scale: 'kwh', stroke: '#34d399', width: 1.5 },
        { label: `平均能耗 (Wh/${settings.unit_of_length})`, scale: 'eff', stroke: '#f59e0b', width: 2 },
      ],
    }),
    [trendLabels, settings.unit_of_length]
  );

  const curCap = health?.current_capacity_kwh ?? health?.latest_usable_kwh ?? null;
  const newCap = health?.usable_capacity_new_kwh ?? health?.original_usable_kwh ?? null;
  const healthPct =
    health?.health_pct ??
    (curCap != null && newCap != null && newCap > 0 ? (curCap / newCap) * 100 : null);

  return (
    <div class="space-y-4">
      {/* Subtab Switcher */}
      <div class="flex flex-wrap gap-1.5 border-b border-slate-800 pb-2.5" role="tablist" aria-label="电池与能耗子视图">
        {SUBTABS.map(([id, label]) => (
          <button
            key={id}
            type="button"
            role="tab"
            aria-selected={subTab === id}
            onClick={() => setSubTab(id)}
            class={`px-3 py-1.5 rounded-lg text-xs font-medium cursor-pointer transition-colors ${
              subTab === id
                ? 'bg-sky-500/20 text-sky-300 border border-sky-500/40'
                : 'bg-[#111622] text-slate-400 hover:text-slate-200 border border-slate-800'
            }`}
          >
            {label}
          </button>
        ))}
      </div>

      {/* 1. Battery Health */}
      {subTab === 'health' && (
        <div class="@container space-y-4">
          <div class="grid grid-cols-1 @sm:grid-cols-2 @lg:grid-cols-5 gap-3">
            <div class="rounded-xl border border-slate-800 bg-[#111622] p-3.5">
              <div class="text-xs text-slate-400">电池健康度 (SOH)</div>
              <div class="text-2xl font-bold tabular-nums text-emerald-400 mt-1">
                {healthPct != null ? `${healthPct.toFixed(1)}%` : '—'}
              </div>
              <div class="text-[11px] text-slate-500 mt-0.5 tabular-nums">
                累计衰减 {health?.degradation_pct != null ? `${health.degradation_pct.toFixed(2)}%` : '—'}
              </div>
            </div>

            <div class="rounded-xl border border-slate-800 bg-[#111622] p-3.5">
              <div class="text-xs text-slate-400">当前 / 新车可用容量</div>
              <div class="text-xl font-bold tabular-nums text-white mt-1">
                {curCap != null ? curCap.toFixed(2) : '—'} <span class="text-xs font-normal text-slate-400">/ {newCap != null ? newCap.toFixed(2) : '—'} kWh</span>
              </div>
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  const v = capInput.trim();
                  saveCapOverride(v ? Number(v) : null);
                }}
                class="mt-2 flex items-center gap-1 text-[11px]"
              >
                <input
                  type="number"
                  step="0.1"
                  min="10"
                  max="250"
                  placeholder="新车 kWh"
                  value={capInput}
                  onInput={(e) => setCapInput(e.currentTarget.value)}
                  class="w-20 rounded bg-slate-900 border border-slate-700 px-1.5 py-0.5 text-slate-100 tabular-nums"
                />
                <button
                  type="submit"
                  disabled={capSaving}
                  class="rounded bg-sky-500/20 border border-sky-500/40 text-sky-300 px-2 py-0.5 cursor-pointer"
                >
                  保存
                </button>
                {health?.usable_kwh_new_custom != null && (
                  <button
                    type="button"
                    disabled={capSaving}
                    onClick={() => saveCapOverride(null)}
                    class="rounded bg-slate-800 border border-slate-700 text-slate-300 px-1.5 py-0.5 cursor-pointer"
                  >
                    重置
                  </button>
                )}
              </form>
              {capMsg && <div class="text-[10px] text-sky-400 mt-1">{capMsg}</div>}
            </div>

            <div class="rounded-xl border border-slate-800 bg-[#111622] p-3.5">
              <div class="text-xs text-slate-400">估算等效充电循环</div>
              <div class="text-2xl font-bold tabular-nums text-sky-300 mt-1">
                {health?.charge_cycles != null ? health.charge_cycles.toFixed(1) : '—'}
              </div>
              <div class="text-[11px] text-slate-500 mt-0.5 tabular-nums">
                累计充入 {health?.total_energy_added_kwh != null ? `${health.total_energy_added_kwh.toFixed(0)} kWh` : '—'}
              </div>
            </div>

            <div class="rounded-xl border border-slate-800 bg-[#111622] p-3.5">
              <div class="text-xs text-slate-400">衰减速率</div>
              <div class="text-xl font-bold tabular-nums text-amber-300 mt-1">
                {health?.loss_pct_per_year != null ? `${health.loss_pct_per_year.toFixed(2)}%/年` : '—'}
              </div>
              <div class="text-[11px] text-slate-500 mt-0.5 tabular-nums">
                每万公里 {health?.loss_pct_per_10k_km != null ? `${health.loss_pct_per_10k_km.toFixed(2)}%` : '—'}
              </div>
            </div>

            <div class="rounded-xl border border-slate-800 bg-[#111622] p-3.5">
              <div class="text-xs text-slate-400">预计降至 80% 里程</div>
              <div class="text-xl font-bold tabular-nums text-slate-100 mt-1">
                {health?.projected_80pct_km != null
                  ? fmtLen(health.projected_80pct_km, settings.unit_of_length, 0)
                  : '—'}
              </div>
              <div class="text-[11px] text-slate-500 mt-0.5 tabular-nums">
                样本数 {health?.points.length ?? 0}
              </div>
            </div>
          </div>

          <div class="rounded-xl border border-slate-800 bg-[#111622] p-4">
            <h3 class="text-sm font-medium text-slate-300 mb-2">
              电池可用容量 · 半月中位线 · 线性衰减趋势
            </h3>
            {health && health.points.length > 0 ? (
              <UPlotChart options={healthOpts} data={healthData} height={280} />
            ) : (
              <div class="text-xs text-slate-500 py-12 text-center">
                暂无足够的大跨度充电数据估算电池健康趋势
              </div>
            )}
          </div>
        </div>
      )}

      {/* 2. Monthly Report */}
      {subTab === 'report' && (
        <div class="@container space-y-4">
          <div class="rounded-xl border border-slate-800 bg-[#111622] p-3 flex flex-wrap items-center justify-between gap-2">
            <span class="text-sm font-semibold text-white">月度行车与充电报告</span>
            <div class="flex items-center gap-1.5 text-xs">
              <button
                type="button"
                onClick={() => setMonth((m) => shiftMonthStr(m, -1))}
                class="rounded-md bg-slate-900 hover:bg-slate-800 border border-slate-700 px-2.5 py-1 text-slate-200 cursor-pointer"
              >
                ‹ 上月
              </button>
              <input
                type="month"
                aria-label="选择月份"
                value={month}
                onInput={(e) => {
                  if (e.currentTarget.value) setMonth(e.currentTarget.value);
                }}
                class="rounded-md bg-slate-900 border border-slate-700 px-2 py-1 text-slate-100 tabular-nums"
              />
              <button
                type="button"
                onClick={() => setMonth((m) => shiftMonthStr(m, 1))}
                class="rounded-md bg-slate-900 hover:bg-slate-800 border border-slate-700 px-2.5 py-1 text-slate-200 cursor-pointer"
              >
                下月 ›
              </button>
            </div>
          </div>

          {report ? (
            <>
              {/* Overview + MoM Delta Cards */}
              <div class="grid grid-cols-2 @md:grid-cols-3 @lg:grid-cols-5 gap-3">
                <div class="rounded-xl border border-slate-800 bg-[#111622] p-3.5">
                  <div class="text-xs text-slate-400">总行驶里程</div>
                  <div class="text-xl font-bold tabular-nums text-white mt-1">
                    {fmtLen(report.overview.distance_km, settings.unit_of_length, 1)}
                  </div>
                  <div class="mt-1 flex items-center justify-between text-[11px] text-slate-500">
                    <span>{report.overview.drive_count} 趟 · {Math.round(report.overview.drive_duration_min)}m</span>
                    {momBadge(report.overview.distance_km, report.previous?.distance_km)}
                  </div>
                </div>

                <div class="rounded-xl border border-slate-800 bg-[#111622] p-3.5">
                  <div class="text-xs text-slate-400">行驶耗电 / 充入</div>
                  <div class="text-xl font-bold tabular-nums text-emerald-400 mt-1">
                    {report.overview.energy_used_kwh.toFixed(1)} <span class="text-xs font-normal text-slate-400">/ {report.overview.energy_added_kwh.toFixed(1)} kWh</span>
                  </div>
                  <div class="mt-1 flex items-center justify-between text-[11px] text-slate-500">
                    <span>{report.overview.charge_count} 次充电</span>
                    {momBadge(report.overview.energy_added_kwh, report.previous?.energy_added_kwh)}
                  </div>
                </div>

                <div class="rounded-xl border border-slate-800 bg-[#111622] p-3.5">
                  <div class="text-xs text-slate-400">综合能耗</div>
                  <div class="text-xl font-bold tabular-nums text-sky-300 mt-1">
                    {Math.round(isMi ? report.overview.efficiency_wh_km * 1.60934 : report.overview.efficiency_wh_km)} <span class="text-xs font-normal text-slate-400">Wh/{settings.unit_of_length}</span>
                  </div>
                  <div class="mt-1 flex justify-end">
                    {momBadge(report.overview.efficiency_wh_km, report.previous?.efficiency_wh_km, true)}
                  </div>
                </div>

                <div class="rounded-xl border border-slate-800 bg-[#111622] p-3.5">
                  <div class="text-xs text-slate-400">本月总电费</div>
                  <div class="text-xl font-bold tabular-nums text-amber-300 mt-1">
                    ¥{report.overview.total_cost.toFixed(2)}
                  </div>
                  <div class="mt-1 flex items-center justify-between text-[11px] text-slate-500">
                    <span>均价 ¥{report.overview.cost_per_kwh.toFixed(2)}/kWh</span>
                    {momBadge(report.overview.total_cost, report.previous?.total_cost, true)}
                  </div>
                </div>

                <div class="rounded-xl border border-slate-800 bg-[#111622] p-3.5">
                  <div class="text-xs text-slate-400">每百{isMi ? '英里' : '公里'}电费</div>
                  <div class="text-xl font-bold tabular-nums text-slate-100 mt-1">
                    ¥{(isMi ? report.overview.cost_per_100km * 1.60934 : report.overview.cost_per_100km).toFixed(2)}
                  </div>
                  <div class="mt-1 flex justify-end">
                    {momBadge(report.overview.cost_per_100km, report.previous?.cost_per_100km, true)}
                  </div>
                </div>
              </div>

              {/* Home / Supercharger / Other Split Bar */}
              <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-3">
                <div class="flex items-center justify-between text-xs">
                  <span class="font-medium text-slate-300">充电渠道分布 (Home / Supercharger / Other)</span>
                  <span class="text-slate-400 tabular-nums">
                    合计 {report.split.reduce((s, b) => s + b.energy_kwh, 0).toFixed(1)} kWh
                  </span>
                </div>
                {(() => {
                  const totalE = report.split.reduce((s, b) => s + Math.max(0, b.energy_kwh), 0);
                  return (
                    <>
                      <div class="h-3.5 rounded-full bg-slate-900 overflow-hidden flex border border-slate-800">
                        {report.split.map((b) => {
                          const w = totalE > 0 ? (b.energy_kwh / totalE) * 100 : 0;
                          const meta = SPLIT_META[b.kind] || { label: b.kind, color: 'bg-indigo-400' };
                          return w > 0 ? (
                            <div
                              key={b.kind}
                              class={meta.color}
                              style={{ width: `${w}%` }}
                              title={`${meta.label}: ${b.energy_kwh.toFixed(1)} kWh (${w.toFixed(1)}%)`}
                            />
                          ) : null;
                        })}
                      </div>
                      <div class="grid grid-cols-1 @sm:grid-cols-3 gap-2 text-xs">
                        {report.split.map((b) => {
                          const meta = SPLIT_META[b.kind] || { label: b.kind, color: 'bg-indigo-400' };
                          const pct = totalE > 0 ? (b.energy_kwh / totalE) * 100 : 0;
                          return (
                            <div key={b.kind} class="rounded-lg bg-slate-900/60 border border-slate-800 px-3 py-2 flex items-center justify-between">
                              <span class="flex items-center gap-2 text-slate-300">
                                <span class={`h-2.5 w-2.5 rounded-full ${meta.color}`} />
                                {meta.label} ({b.count}次)
                              </span>
                              <span class="tabular-nums text-slate-100">
                                {b.energy_kwh.toFixed(1)} kWh · ¥{b.cost.toFixed(2)} ({pct.toFixed(0)}%)
                              </span>
                            </div>
                          );
                        })}
                      </div>
                    </>
                  );
                })()}
              </div>

              {/* 12-month Trend Chart + Monthly Highlights */}
              <div class="grid gap-4 lg:grid-cols-3">
                <div class="lg:col-span-2 rounded-xl border border-slate-800 bg-[#111622] p-4">
                  <h3 class="text-sm font-medium text-slate-300 mb-2">近 12 个月里程与能耗趋势</h3>
                  {trends12m.length > 0 ? (
                    <UPlotChart options={trendOpts} data={trendData} height={240} />
                  ) : (
                    <div class="text-xs text-slate-500 py-12 text-center">暂无近 12 个月趋势数据</div>
                  )}
                </div>

                <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-2.5 text-xs">
                  <h3 class="text-sm font-medium text-slate-300">本月极值亮点</h3>
                  <div class="rounded-lg bg-slate-900/70 border border-slate-800 p-3 flex justify-between">
                    <span class="text-slate-400">最长单程</span>
                    <span class="font-semibold tabular-nums text-white">
                      {report.records.longest_drive_km != null
                        ? `${fmtLen(report.records.longest_drive_km, settings.unit_of_length, 1)}${report.records.longest_drive_id ? ` (#${report.records.longest_drive_id})` : ''}`
                        : '—'}
                    </span>
                  </div>
                  <div class="rounded-lg bg-slate-900/70 border border-slate-800 p-3 flex justify-between">
                    <span class="text-slate-400">最高车速</span>
                    <span class="font-semibold tabular-nums text-sky-300">
                      {report.records.top_speed_kmh != null
                        ? `${Math.round(isMi ? report.records.top_speed_kmh / 1.60934 : report.records.top_speed_kmh)} ${settings.unit_of_length}/h`
                        : '—'}
                    </span>
                  </div>
                  <div class="rounded-lg bg-slate-900/70 border border-slate-800 p-3 flex justify-between">
                    <span class="text-slate-400">峰值充电功率</span>
                    <span class="font-semibold tabular-nums text-emerald-400">
                      {report.records.fastest_charge_kw != null ? `${report.records.fastest_charge_kw.toFixed(1)} kW` : '—'}
                    </span>
                  </div>
                  <div class="rounded-lg bg-slate-900/70 border border-slate-800 p-3 flex justify-between">
                    <span class="text-slate-400">单次最高电费</span>
                    <span class="font-semibold tabular-nums text-amber-300">
                      {report.records.most_expensive_charge_cost != null
                        ? `¥${report.records.most_expensive_charge_cost.toFixed(2)}`
                        : '—'}
                    </span>
                  </div>
                </div>
              </div>
            </>
          ) : (
            <div class="rounded-xl border border-slate-800 bg-[#111622] p-6 text-center text-xs text-slate-500">
              暂无 {month} 月度报告数据
            </div>
          )}

          {/* Monthly Footprint Leaflet Canvas Map */}
          <div class="rounded-xl border border-slate-800 bg-[#111622] p-3 space-y-2">
            <div class="flex flex-wrap items-center justify-between gap-2 text-xs">
              <div class="flex items-center gap-3">
                <span class="font-medium text-slate-300">月度足迹热力轨迹 (Canvas)</span>
                {footprint && (
                  <span class="text-slate-400 tabular-nums">
                    {footprint.drives_count} 趟行程 · {footprint.total_points.toLocaleString()} 个坐标点
                  </span>
                )}
              </div>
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
            {footprint && footprint.segments.length > 0 ? (
              <div ref={fpMapHostRef} class="h-80 rounded-lg overflow-hidden border border-slate-800" />
            ) : (
              <div class="h-48 rounded-lg border border-slate-800 bg-slate-900/50 flex items-center justify-center text-xs text-slate-500">
                该月暂无轨迹足迹数据
              </div>
            )}
          </div>
        </div>
      )}

      {/* 3. Efficiency & Vampire */}
      {subTab === 'efficiency' && (
        <div class="space-y-4">
          <div class="rounded-xl border border-slate-800 bg-[#111622] p-4">
            <h3 class="text-sm font-medium text-slate-300 mb-2">环境温度 vs 能耗效率曲线</h3>
            {eff.length > 0 ? (
              <UPlotChart options={effOpts} data={effData} height={260} />
            ) : (
              <div class="text-xs text-slate-500 py-12 text-center">暂无足够的行程数据绘制温度-能耗分布</div>
            )}
          </div>

          <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-2">
            <h3 class="text-sm font-medium text-slate-300">停放吸血掉电 (Vampire Drain) 排行</h3>
            <div class="table-wrap" tabindex={0} role="region" aria-label="吸血掉电记录">
              <table class="tm-resp-table w-full text-left text-xs">
                <thead class="bg-slate-900/90 text-slate-400">
                  <tr>
                    <th class="p-2.5">停放区间</th>
                    <th class="p-2.5">时长 (h)</th>
                    <th class="p-2.5">休眠率</th>
                    <th class="p-2.5">SOC 变化</th>
                    <th class="p-2.5">里程损失 ({settings.unit_of_length})</th>
                    <th class="p-2.5">损耗电量 (kWh)</th>
                    <th class="p-2.5">平均功率 (W)</th>
                  </tr>
                </thead>
                <tbody class="divide-y divide-slate-800/70">
                  {vampire.map((v, i) => (
                    <tr key={i}>
                      <td data-label="区间" class="p-2.5 whitespace-nowrap tabular-nums">
                        {v.start_date.slice(0, 16).replace('T', ' ')} → {v.end_date.slice(5, 16).replace('T', ' ')}
                      </td>
                      <td data-label="时长" class="p-2.5 tabular-nums">{(Number(v.duration) / 3600).toFixed(1)}</td>
                      <td data-label="休眠率" class="p-2.5 tabular-nums">{(Number(v.standby) * 100).toFixed(0)}%</td>
                      <td data-label="SOC" class="p-2.5 tabular-nums">{v.soc_diff ?? 0}%</td>
                      <td data-label="里程损失" class="p-2.5 tabular-nums">{v.range_diff != null ? Number(v.range_diff).toFixed(1) : '—'}</td>
                      <td data-label="耗电" class="p-2.5 tabular-nums">{v.consumption != null ? v.consumption.toFixed(2) : '—'}</td>
                      <td data-label="均功" class="p-2.5 tabular-nums">{v.avg_power != null ? Math.round(v.avg_power) : '—'}</td>
                    </tr>
                  ))}
                  {vampire.length === 0 && (
                    <tr><td colSpan={7} class="p-6 text-center text-slate-400">暂无符合条件的长停放吸血记录</td></tr>
                  )}
                </tbody>
              </table>
            </div>
          </div>
        </div>
      )}

      {/* 4. Frequent Places */}
      {subTab === 'places' && (
        <div class="rounded-xl border border-slate-800 bg-[#111622] p-4 space-y-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <h3 class="text-sm font-medium text-slate-300">常去目的地排行 (Frequent Places)</h3>
            <div class="flex gap-1 text-xs">
              {(['30d', '1y', 'all'] as const).map((r) => (
                <button
                  key={r}
                  type="button"
                  onClick={() => setPlaceRange(r)}
                  class={`rounded-md border px-2.5 py-1 cursor-pointer ${
                    placeRange === r
                      ? 'bg-sky-500/20 text-sky-300 border-sky-500/40 font-medium'
                      : 'bg-slate-900 text-slate-400 border-slate-700 hover:text-slate-200'
                  }`}
                >
                  {r}
                </button>
              ))}
            </div>
          </div>

          <div class="table-wrap" tabindex={0} role="region" aria-label="常去地点列表">
            <table class="tm-resp-table w-full text-left text-xs">
              <thead class="bg-slate-900/90 text-slate-400">
                <tr>
                  <th class="p-2.5">#</th>
                  <th class="p-2.5">地点</th>
                  <th class="p-2.5">到访次数</th>
                  <th class="p-2.5">累计停留 (h)</th>
                  <th class="p-2.5">充电次数</th>
                  <th class="p-2.5">充电量 (kWh)</th>
                  <th class="p-2.5">充电费用</th>
                  <th class="p-2.5">坐标</th>
                </tr>
              </thead>
              <tbody class="divide-y divide-slate-800/70">
                {places.map((p, idx) => (
                  <tr key={`${p.name}-${idx}`} class="hover:bg-slate-800/30">
                    <td data-label="排名" class="p-2.5 tabular-nums text-slate-400">{idx + 1}</td>
                    <td data-label="地点" class="p-2.5 font-medium text-slate-100">{p.name || '未命名地点'}</td>
                    <td data-label="到访" class="p-2.5 tabular-nums text-sky-300">{p.arrivals}</td>
                    <td data-label="停留" class="p-2.5 tabular-nums">{p.total_stay_hours.toFixed(1)} h</td>
                    <td data-label="充电次" class="p-2.5 tabular-nums">{p.charge_count}</td>
                    <td data-label="充电量" class="p-2.5 tabular-nums text-emerald-400">{p.charge_energy_kwh.toFixed(1)}</td>
                    <td data-label="费用" class="p-2.5 tabular-nums text-amber-300">¥{p.charge_cost.toFixed(2)}</td>
                    <td data-label="坐标" class="p-2.5 tabular-nums text-slate-400">
                      {p.latitude != null && p.longitude != null
                        ? `${p.latitude.toFixed(4)}, ${p.longitude.toFixed(4)}`
                        : '—'}
                    </td>
                  </tr>
                ))}
                {places.length === 0 && (
                  <tr><td colSpan={8} class="p-6 text-center text-slate-400">该时间范围内暂无常去地点记录</td></tr>
                )}
              </tbody>
            </table>
          </div>
        </div>
      )}
    </div>
  );
}
