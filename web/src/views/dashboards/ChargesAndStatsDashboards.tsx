import { useEffect, useState } from 'preact/hooks';
import {
  api,
  ChargeListRow,
  ChargesSummary,
  ChargingStatsDashboard,
  ColumnarChargeTelemetry,
  dashboardsApi,
  dataApi,
  fmtLen,
  fmtTemp,
  GlobalSettings,
  IncompleteItem,
  StatisticsRow,
  TimeRangeQuery,
} from '../../lib/api';
import { EChart, useThemeColors } from '../../components/EChart';
import { OsmMap, StatPanel } from '../../components/GrafanaWidgets';

interface CommonProps {
  carId: number;
  settings: GlobalSettings;
  timeRange: TimeRangeQuery;
}

const toLen = (km: number | null | undefined, u: 'km' | 'mi') =>
  km == null ? null : Number((u === 'mi' ? km / 1.60934 : km).toFixed(2));

const toTemp = (c: number | null | undefined, u: 'C' | 'F') =>
  c == null ? null : Number((u === 'F' ? (c * 9) / 5 + 32 : c).toFixed(1));

export function ChargeDetailPanel({
  chargeId,
  settings,
  onClose,
  onCostUpdated,
}: {
  chargeId: number;
  settings: GlobalSettings;
  onClose?: () => void;
  onCostUpdated?: () => void;
}) {
  const [curve, setCurve] = useState<ColumnarChargeTelemetry | null>(null);
  const [costMode, setCostMode] = useState<'total' | 'per_kwh'>('total');
  const [costVal, setCostVal] = useState('');
  const [saving, setSaving] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;
  const uTemp = settings.unit_of_temperature;

  useEffect(() => {
    setCurve(null);
    api.chargeCurve(chargeId).then((res) => {
      setCurve(res);
      setCostVal(res.cost != null ? String(res.cost) : '');
    }).catch(() => {});
  }, [chargeId]);

  if (!curve) return <div class="tm-card p-6 text-center text-xs">Loading Charge #{chargeId}…</div>;

  const effPct =
    curve.charge_energy_added && curve.charge_energy_used && curve.charge_energy_used > 0
      ? (curve.charge_energy_added / curve.charge_energy_used) * 100
      : null;

  async function saveCost(e: Event) {
    e.preventDefault();
    const num = Number(costVal);
    if (Number.isNaN(num)) return;
    setSaving(true);
    setMsg(null);
    try {
      const payload = costMode === 'total' ? { cost: num } : { cost_per_kwh: num };
      const res = await api.patchChargeCost(chargeId, payload);
      setCurve((prev) => (prev ? { ...prev, cost: res.cost } : prev));
      setMsg(`Saved cost: ${res.cost.toFixed(2)}`);
      onCostUpdated?.();
    } catch (er: any) {
      setMsg(er?.message || String(er));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div class="space-y-4">
      <div class="tm-card p-4 flex flex-wrap items-center justify-between gap-2">
        <div>
          <div class="text-base font-semibold" style={{ color: 'var(--tm-text-strong)' }}>
            Charge Details #{curve.charge_id} {curve.location ? `· ${curve.location}` : ''}
          </div>
          <div class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>
            {curve.ts.length} samples · Outside avg {fmtTemp(curve.outside_temp_avg, uTemp)}
          </div>
        </div>
        {onClose && (
          <button type="button" class="tm-btn text-xs" onClick={onClose}>
            ← Back to Charges List
          </button>
        )}
      </div>

      {/* 11-Panel KPIs */}
      <div class="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-6 gap-2.5">
        <StatPanel title="Duration" value={curve.duration_min != null ? `${curve.duration_min} min` : '—'} />
        <StatPanel title="Energy Added" value={curve.charge_energy_added != null ? `${curve.charge_energy_added.toFixed(2)} kWh` : '—'} color="#73bf69" />
        <StatPanel title="Energy Used" value={curve.charge_energy_used != null ? `${curve.charge_energy_used.toFixed(2)} kWh` : '—'} />
        <StatPanel title="Efficiency" value={effPct != null ? `${effPct.toFixed(1)}%` : '—'} color="#5794f2" />
        <StatPanel
          title="SoC / Avg Power"
          value={`${curve.start_battery_level ?? '?'}% → ${curve.end_battery_level ?? '?'}%`}
          sub={curve.avg_power_kw != null ? `Avg ${curve.avg_power_kw.toFixed(1)} kW` : undefined}
        />
        <StatPanel
          title={`Range (${settings.preferred_range})`}
          value={
            settings.preferred_range === 'rated'
              ? `${fmtLen(curve.start_rated_range_km, uLen, 0)} → ${fmtLen(curve.end_rated_range_km, uLen, 0)}`
              : `${fmtLen(curve.start_ideal_range_km, uLen, 0)} → ${fmtLen(curve.end_ideal_range_km, uLen, 0)}`
          }
        />
      </div>

      {/* Inline Cost Editor + Map */}
      <div class="grid lg:grid-cols-12 gap-4">
        <div class="lg:col-span-5 space-y-4">
          <form class="tm-card p-4 space-y-2 text-xs" onSubmit={saveCost}>
            <div class="font-semibold" style={{ color: 'var(--tm-text-strong)' }}>
              Edit Charge Cost (Current: {curve.cost != null ? curve.cost.toFixed(2) : '—'})
            </div>
            <div class="flex gap-2">
              <select
                class="tm-select text-xs"
                value={costMode}
                onChange={(e) => setCostMode((e.target as HTMLSelectElement).value as 'total' | 'per_kwh')}
              >
                <option value="total">Total Cost</option>
                <option value="per_kwh">Per kWh Rate</option>
              </select>
              <input
                type="number"
                step="any"
                class="tm-input flex-1 font-mono text-xs"
                value={costVal}
                onInput={(e) => setCostVal((e.target as HTMLInputElement).value)}
              />
              <button type="submit" disabled={saving} class="tm-btn tm-btn-primary text-xs">
                Save
              </button>
            </div>
            {msg && <div style={{ color: 'var(--tm-green)' }}>{msg}</div>}
          </form>

          {curve.latitude != null && curve.longitude != null && (
            <div class="tm-card overflow-hidden">
              <OsmMap
                center={[curve.latitude, curve.longitude]}
                zoom={15}
                height={200}
                pins={[{ lat: curve.latitude, lon: curve.longitude, label: curve.location || `Charge #${curve.charge_id}`, color: '#73bf69' }]}
                showGcjToggle
              />
            </div>
          )}
        </div>

        <div class="lg:col-span-7 gf-panel">
          <div class="gf-panel-title">Charging Curve (Power kW / Voltage V / Current A / SoC %)</div>
          <EChart
            height={285}
            option={{
              tooltip: { trigger: 'axis' },
              legend: { textStyle: { color: c.text }, top: 0 },
              grid: { left: 48, right: 54, top: 34, bottom: 26 },
              xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 10 } },
              yAxis: [
                { type: 'value', name: 'kW / A / %', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
                { type: 'value', name: 'V', axisLabel: { color: c.muted }, splitLine: { show: false } },
              ],
              series: [
                { name: 'Power (kW)', type: 'line', showSymbol: false, lineStyle: { color: '#73bf69', width: 2 }, areaStyle: { color: 'rgba(115,191,105,0.12)' }, data: curve.ts.map((t, i) => [t, curve.power[i]]) },
                { name: 'Current (A)', type: 'line', showSymbol: false, lineStyle: { color: '#ff9830', width: 1.5 }, data: curve.ts.map((t, i) => [t, curve.current[i]]) },
                { name: 'SoC %', type: 'line', showSymbol: false, lineStyle: { color: '#5794f2', width: 1.5 }, data: curve.ts.map((t, i) => [t, curve.soc[i]]) },
                { name: 'Voltage (V)', type: 'line', yAxisIndex: 1, showSymbol: false, lineStyle: { color: '#fade2a', width: 1.2 }, data: curve.ts.map((t, i) => [t, curve.voltage[i]]) },
              ],
            }}
          />
        </div>
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Energy Added (kWh) &amp; Outside Temp (°{uTemp})</div>
        <EChart
          height={210}
          option={{
            tooltip: { trigger: 'axis' },
            legend: { textStyle: { color: c.text }, top: 0 },
            grid: { left: 48, right: 48, top: 30, bottom: 26 },
            xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 10 } },
            yAxis: [
              { type: 'value', name: 'kWh', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
              { type: 'value', name: `°${uTemp}`, axisLabel: { color: c.muted }, splitLine: { show: false } },
            ],
            series: [
              { name: 'Added (kWh)', type: 'line', showSymbol: false, lineStyle: { color: '#73bf69', width: 2 }, data: curve.ts.map((t, i) => [t, curve.energy_added[i]]) },
              { name: `Outside (°${uTemp})`, type: 'line', yAxisIndex: 1, showSymbol: false, lineStyle: { color: '#fade2a', width: 1.5 }, data: curve.ts.map((t, i) => [t, toTemp(curve.outside_temp[i], uTemp)]) },
            ],
          }}
        />
      </div>
    </div>
  );
}

export function ChargesDashboardView({
  carId,
  settings,
  timeRange,
  initialChargeId,
}: CommonProps & { initialChargeId?: number | null }) {
  const [items, setItems] = useState<ChargeListRow[]>([]);
  const [summary, setSummary] = useState<ChargesSummary | null>(null);
  const [incomplete, setIncomplete] = useState<IncompleteItem[]>([]);
  const [selectedCharge, setSelectedCharge] = useState<number | null>(initialChargeId ?? null);
  const [checked, setChecked] = useState<number[]>([]);
  const [msg, setMsg] = useState<string | null>(null);
  const c = useThemeColors();
  const uTemp = settings.unit_of_temperature;

  function loadCharges() {
    api.charges(carId, timeRange.from, timeRange.to, timeRange.range).then((res) => {
      setItems(res.items);
      setSummary(res.summary);
    }).catch(() => {});
    dashboardsApi.incomplete(carId).then((r) => setIncomplete(r.charges)).catch(() => {});
  }

  useEffect(() => {
    loadCharges();
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  if (selectedCharge != null) {
    return (
      <ChargeDetailPanel
        chargeId={selectedCharge}
        settings={settings}
        onClose={() => setSelectedCharge(null)}
        onCostUpdated={loadCharges}
      />
    );
  }

  return (
    <div class="space-y-4">
      {incomplete.length > 0 && (
        <div class="tm-card px-4 py-2 text-xs flex flex-wrap items-center justify-between gap-2" style={{ borderColor: 'var(--tm-yellow)' }}>
          <span>
            <strong style={{ color: 'var(--tm-yellow)' }}>{incomplete.length} Incomplete Charges:</strong>{' '}
            {incomplete.slice(0, 5).map((ch) => `#${ch.id} (${ch.count} pts)`).join(', ')}
          </span>
          <button
            type="button"
            class="tm-btn py-1 px-2 text-xs"
            onClick={async () => {
              const res = await dataApi.repairOrphanCharges(incomplete.map((i) => i.id));
              setMsg(`Repaired charges: ${res.completed} completed, ${res.deleted} empty removed`);
              loadCharges();
            }}
          >
            Auto-Complete / Repair Incomplete
          </button>
        </div>
      )}

      {msg && (
        <div class="tm-card px-4 py-2 text-xs" style={{ borderColor: 'var(--tm-link)' }}>
          {msg}
        </div>
      )}

      {summary && (
        <>
          <div class="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-6 gap-3">
            <StatPanel title="Total Added" value={`${summary.total_added_kwh.toFixed(1)} kWh`} color="#73bf69" />
            <StatPanel title="Total Used" value={`${summary.total_used_kwh.toFixed(1)} kWh`} />
            <StatPanel title="Total Cost" value={summary.total_cost.toFixed(2)} color="#fade2a" />
            <StatPanel title="Home Charging" value={`${summary.home_kwh.toFixed(1)} kWh`} color="#5794f2" />
            <StatPanel title="Supercharger" value={`${summary.supercharger_kwh.toFixed(1)} kWh`} color="#f2495c" />
            <StatPanel title="Other AC / DC" value={`${(summary.ac_other_kwh + summary.dc_other_kwh).toFixed(1)} kWh`} />
          </div>

          <div class="gf-panel">
            <div class="gf-panel-title">Monthly Charging Energy (kWh) &amp; Cost</div>
            <EChart
              height={220}
              option={{
                tooltip: { trigger: 'axis' },
                legend: { textStyle: { color: c.text }, top: 0 },
                grid: { left: 48, right: 48, top: 30, bottom: 26 },
                xAxis: { type: 'category', data: summary.monthly.map((m) => m.month), axisLabel: { color: c.muted, fontSize: 10 } },
                yAxis: [
                  { type: 'value', name: 'kWh', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
                  { type: 'value', name: 'Cost', axisLabel: { color: c.muted }, splitLine: { show: false } },
                ],
                series: [
                  { name: 'Added (kWh)', type: 'bar', itemStyle: { color: '#73bf69' }, data: summary.monthly.map((m) => Number(m.energy_kwh.toFixed(1))) },
                  { name: 'Cost', type: 'line', yAxisIndex: 1, lineStyle: { color: '#fade2a', width: 2 }, data: summary.monthly.map((m) => Number(m.cost.toFixed(2))) },
                ],
              }}
            />
          </div>
        </>
      )}

      <div class="tm-card p-3 flex flex-wrap items-center justify-between gap-2">
        <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>
          {items.length} charges · Select 2+ to merge split sessions
        </span>
        <div class="flex gap-2">
          {checked.length >= 2 && (
            <button
              type="button"
              class="tm-btn tm-btn-primary text-xs py-1 px-2.5"
              onClick={async () => {
                if (!confirm(`Merge ${checked.length} selected charges?`)) return;
                const res = await dataApi.mergeCharges(checked);
                setMsg(`Merged ${res.merged_count} charges -> #${res.kept_charge_id}`);
                setChecked([]);
                loadCharges();
              }}
            >
              Merge {checked.length} Selected
            </button>
          )}
          {checked.length >= 1 && (
            <button
              type="button"
              class="tm-btn tm-btn-danger text-xs py-1 px-2.5"
              onClick={async () => {
                if (!confirm(`Delete ${checked.length} selected charges?`)) return;
                const res = await dataApi.deleteCharges(checked);
                setMsg(`Deleted ${res.deleted} charges.`);
                setChecked([]);
                loadCharges();
              }}
            >
              Delete {checked.length}
            </button>
          )}
        </div>
      </div>

      <div class="tm-card table-wrap">
        <table class="tm-table tm-resp-table text-xs">
          <thead>
            <tr>
              <th class="w-7" />
              <th>Date</th>
              <th>Location</th>
              <th>Type</th>
              <th>Duration</th>
              <th>SoC</th>
              <th>Added / Used</th>
              <th>Cost</th>
              <th>Temp</th>
            </tr>
          </thead>
          <tbody>
            {items.map((r) => {
              const on = checked.includes(r.id);
              return (
                <tr key={r.id} class="is-hoverable">
                  <td data-label="Select">
                    <input
                      type="checkbox"
                      checked={on}
                      onChange={(e) => {
                        const ck = (e.target as HTMLInputElement).checked;
                        setChecked((p) => (ck ? [...p, r.id] : p.filter((x) => x !== r.id)));
                      }}
                    />
                  </td>
                  <td data-label="Date">
                    <button
                      type="button"
                      class="tm-link font-mono cursor-pointer bg-transparent border-0 p-0 text-xs text-left"
                      onClick={() => setSelectedCharge(r.id)}
                    >
                      {r.start_date.slice(0, 16).replace('T', ' ')}
                    </button>
                  </td>
                  <td data-label="Location" class="max-w-xs truncate">{r.location || '—'}</td>
                  <td data-label="Type">{r.charger_type}</td>
                  <td data-label="Duration">{r.duration_min != null ? `${r.duration_min}m` : '—'}</td>
                  <td data-label="SoC" class="font-mono">{r.start_battery_level ?? '?'}% → {r.end_battery_level ?? '?'}%</td>
                  <td data-label="Energy" class="font-mono">
                    {r.charge_energy_added?.toFixed(2) ?? '—'} / {r.charge_energy_used?.toFixed(2) ?? '—'} kWh
                  </td>
                  <td data-label="Cost" class="font-mono">{r.cost != null ? r.cost.toFixed(2) : '—'}</td>
                  <td data-label="Temp">{fmtTemp(r.outside_temp_avg, uTemp)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}

export function ChargingStatsDashboardView({ carId, settings, timeRange }: CommonProps) {
  const [data, setData] = useState<ChargingStatsDashboard | null>(null);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;

  useEffect(() => {
    dashboardsApi.chargingStats(carId, timeRange).then(setData).catch(() => {});
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  if (!data) return <div class="tm-card p-6 text-center text-xs">Loading Charging Stats…</div>;

  const days = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
  const hours = Array.from({ length: 24 }, (_, i) => `${i}h`);
  const maxHeat = Math.max(1, ...data.heatmap.map((h) => h.energy_added_kwh));

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-5 gap-3">
        <StatPanel title="Charges" value={String(data.total_charges)} color="#5794f2" />
        <StatPanel title="Energy Added" value={`${data.total_energy_added_kwh.toFixed(1)} kWh`} color="#73bf69" />
        <StatPanel title="Energy Used" value={`${data.total_energy_used_kwh.toFixed(1)} kWh`} />
        <StatPanel title="Total Cost" value={data.total_cost.toFixed(2)} sub={`SuC: ${data.suc_cost.toFixed(2)}`} color="#fade2a" />
        <StatPanel title={`Cost / 100 ${uLen}`} value={data.cost_per_100km != null ? (uLen === 'mi' ? data.cost_per_100km * 1.60934 : data.cost_per_100km).toFixed(2) : '—'} />
        <StatPanel title="Cost / kWh (Total)" value={data.cost_per_kwh != null ? data.cost_per_kwh.toFixed(3) : '—'} />
        <StatPanel title="Cost / kWh (DC)" value={data.cost_per_kwh_dc != null ? data.cost_per_kwh_dc.toFixed(3) : '—'} color="#ff9830" />
        <StatPanel title="Cost / kWh (AC)" value={data.cost_per_kwh_ac != null ? data.cost_per_kwh_ac.toFixed(3) : '—'} color="#73bf69" />
      </div>

      {/* 7x24 Heatmap + AC/DC Breakdown */}
      <div class="grid lg:grid-cols-12 gap-4">
        <div class="lg:col-span-7 gf-panel">
          <div class="gf-panel-title">Charging Heatmap by Weekday &amp; Hour (kWh Added)</div>
          <EChart
            height={250}
            option={{
              tooltip: { position: 'top' },
              grid: { left: 42, right: 20, top: 16, bottom: 28 },
              xAxis: { type: 'category', data: hours, axisLabel: { color: c.muted, fontSize: 10 } },
              yAxis: { type: 'category', data: days, axisLabel: { color: c.muted, fontSize: 10 } },
              visualMap: { min: 0, max: maxHeat, show: false, inRange: { color: [c.grid, '#3274d9', '#73bf69', '#fade2a'] } },
              series: [
                {
                  type: 'heatmap',
                  data: data.heatmap.map((h) => [h.hour, h.weekday, Number(h.energy_added_kwh.toFixed(1))]),
                },
              ],
            }}
          />
        </div>

        <div class="lg:col-span-5 gf-panel">
          <div class="gf-panel-title">AC vs DC Breakdown</div>
          <EChart
            height={250}
            option={{
              tooltip: { trigger: 'item', formatter: '{b}: {c} kWh ({d}%)' },
              legend: { bottom: 0, textStyle: { color: c.text } },
              series: [
                {
                  type: 'pie',
                  radius: ['42%', '72%'],
                  center: ['50%', '45%'],
                  data: data.ac_dc_breakdown.map((b) => ({
                    name: b.charge_type,
                    value: Number(b.energy_added_kwh.toFixed(1)),
                  })),
                },
              ],
            }}
          />
        </div>
      </div>

      {/* DC Curve + Charge Deltas */}
      <div class="grid lg:grid-cols-2 gap-4">
        <div class="gf-panel">
          <div class="gf-panel-title">DC Fast Charging Curve (SoC % vs Avg &amp; Max Power kW)</div>
          <EChart
            height={250}
            option={{
              tooltip: { trigger: 'axis' },
              legend: { textStyle: { color: c.text }, top: 0 },
              grid: { left: 46, right: 16, top: 30, bottom: 26 },
              xAxis: { type: 'category', data: data.dc_curve.map((b) => `${b.soc}%`), axisLabel: { color: c.muted, fontSize: 10 } },
              yAxis: { type: 'value', name: 'kW', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
              series: [
                { name: 'Avg Power', type: 'line', showSymbol: false, lineStyle: { color: '#5794f2', width: 2 }, data: data.dc_curve.map((b) => b.avg_power_kw) },
                { name: 'Max Power', type: 'line', showSymbol: false, lineStyle: { color: '#ff9830', width: 1.5 }, data: data.dc_curve.map((b) => b.max_power_kw) },
              ],
            }}
          />
        </div>

        <div class="gf-panel">
          <div class="gf-panel-title">Charge Session Energy &amp; SoC Deltas</div>
          <EChart
            height={250}
            option={{
              tooltip: { trigger: 'item' },
              grid: { left: 46, right: 16, top: 20, bottom: 26 },
              xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 10 } },
              yAxis: { type: 'value', name: 'SoC Δ %', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
              series: [
                {
                  type: 'scatter',
                  symbolSize: 7,
                  data: data.deltas.map((d) => ({
                    value: [d.ts_ms, d.soc_delta],
                    itemStyle: { color: d.charge_type === 'DC' ? '#ff9830' : '#73bf69' },
                  })),
                },
              ],
            }}
          />
        </div>
      </div>

      {/* Stations Map & Tables */}
      <div class="grid lg:grid-cols-12 gap-4">
        <div class="lg:col-span-5 tm-card overflow-hidden">
          <OsmMap
            pins={data.stations_map.map((s) => ({
              lat: s.latitude,
              lon: s.longitude,
              label: `${s.location}: ${s.charge_count} charges, ${s.energy_added_kwh.toFixed(0)} kWh`,
              color: '#73bf69',
              radiusPx: Math.min(14, 5 + Math.sqrt(s.charge_count)),
            }))}
            height={290}
            showGcjToggle
          />
        </div>
        <div class="lg:col-span-7 grid sm:grid-cols-2 gap-4">
          <div class="gf-panel table-wrap">
            <div class="gf-panel-title">Top Stations by Energy</div>
            <table class="tm-table text-xs">
              <thead><tr><th>Station</th><th>#</th><th>kWh</th></tr></thead>
              <tbody>
                {data.top_stations_energy.map((s, i) => (
                  <tr key={i}><td class="truncate max-w-[140px]">{s.location}</td><td>{s.charge_count}</td><td class="font-mono">{s.energy_added_kwh.toFixed(1)}</td></tr>
                ))}
              </tbody>
            </table>
          </div>
          <div class="gf-panel table-wrap">
            <div class="gf-panel-title">Top Stations by Cost</div>
            <table class="tm-table text-xs">
              <thead><tr><th>Station</th><th>#</th><th>Cost</th></tr></thead>
              <tbody>
                {data.top_stations_cost.map((s, i) => (
                  <tr key={i}><td class="truncate max-w-[140px]">{s.location}</td><td>{s.charge_count}</td><td class="font-mono">{s.total_cost.toFixed(2)}</td></tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      </div>
    </div>
  );
}

export function StatisticsDashboardView({ carId, settings }: { carId: number; settings: GlobalSettings }) {
  const [period, setPeriod] = useState<'day' | 'week' | 'month' | 'year'>('month');
  const [rows, setRows] = useState<StatisticsRow[]>([]);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;

  useEffect(() => {
    dashboardsApi.statistics(carId, period).then(setRows).catch(() => {});
  }, [carId, period]);

  const ordered = [...rows].reverse();

  return (
    <div class="space-y-4">
      <div class="flex items-center gap-2">
        {(['day', 'week', 'month', 'year'] as const).map((p) => (
          <button
            key={p}
            type="button"
            class={`tm-btn text-xs capitalize ${period === p ? 'tm-btn-primary' : ''}`}
            onClick={() => setPeriod(p)}
          >
            By {p}
          </button>
        ))}
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Distance ({uLen}), Charged kWh &amp; Cost by {period}</div>
        <EChart
          height={260}
          option={{
            tooltip: { trigger: 'axis' },
            legend: { textStyle: { color: c.text }, top: 0 },
            grid: { left: 52, right: 52, top: 32, bottom: 26 },
            xAxis: { type: 'category', data: ordered.map((r) => r.period), axisLabel: { color: c.muted, fontSize: 10 } },
            yAxis: [
              { type: 'value', name: uLen, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
              { type: 'value', name: 'kWh / Cost', axisLabel: { color: c.muted }, splitLine: { show: false } },
            ],
            series: [
              { name: `Distance (${uLen})`, type: 'bar', itemStyle: { color: '#5794f2' }, data: ordered.map((r) => toLen(r.distance_km, uLen)) },
              { name: 'Added kWh', type: 'line', yAxisIndex: 1, lineStyle: { color: '#73bf69', width: 2 }, data: ordered.map((r) => Number(r.energy_added_kwh.toFixed(1))) },
              { name: 'Cost', type: 'line', yAxisIndex: 1, lineStyle: { color: '#fade2a', width: 1.5 }, data: ordered.map((r) => Number(r.charge_cost.toFixed(2))) },
            ],
          }}
        />
      </div>

      <div class="tm-card table-wrap">
        <table class="tm-table tm-resp-table text-xs">
          <thead>
            <tr>
              <th>Period</th>
              <th>Drives</th>
              <th>Distance</th>
              <th>Drive Energy</th>
              <th>Efficiency</th>
              <th>Charges</th>
              <th>Energy Added</th>
              <th>Charge Cost</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.period} class="is-hoverable">
                <td data-label="Period" class="font-mono font-medium">{r.period}</td>
                <td data-label="Drives">{r.drives_count}</td>
                <td data-label="Distance" class="font-mono">{fmtLen(r.distance_km, uLen, 1)}</td>
                <td data-label="Drive Energy" class="font-mono">{r.drive_energy_kwh.toFixed(1)} kWh</td>
                <td data-label="Efficiency" class="font-mono">{r.efficiency_wh_km != null ? `${r.efficiency_wh_km.toFixed(0)} Wh/km` : '—'}</td>
                <td data-label="Charges">{r.charges_count}</td>
                <td data-label="Added" class="font-mono">{r.energy_added_kwh.toFixed(1)} kWh</td>
                <td data-label="Cost" class="font-mono">{r.charge_cost.toFixed(2)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
