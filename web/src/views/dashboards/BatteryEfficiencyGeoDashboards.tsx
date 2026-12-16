import { useEffect, useState } from 'preact/hooks';
import {
  api,
  BatteryHealthDashboard,
  dashboardsApi,
  DatabaseInfoDashboard,
  EfficiencyDashboard,
  fetchFootprint,
  fetchFrequentPlaces,
  fetchMonthlyReport,
  fmtLen,
  FootprintResponse,
  FrequentPlace,
  GlobalSettings,
  LocationsDashboard,
  MonthlyReport,
  TimeRangeQuery,
  UpdatesDashboard,
  VampireDrainRow,
  VisitedDashboard,
} from '../../lib/api';
import { EChart, useThemeColors } from '../../components/EChart';
import { BarGaugeList, GaugePanel, OsmMap, StatPanel } from '../../components/GrafanaWidgets';

interface CommonProps {
  carId: number;
  settings: GlobalSettings;
  timeRange: TimeRangeQuery;
}

const toTemp = (c: number | null | undefined, u: 'C' | 'F') =>
  c == null ? null : Number((u === 'F' ? (c * 9) / 5 + 32 : c).toFixed(1));

export function BatteryHealthDashboardView({ carId, settings }: { carId: number; settings: GlobalSettings }) {
  const [data, setData] = useState<BatteryHealthDashboard | null>(null);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;

  useEffect(() => {
    dashboardsApi.batteryHealth(carId).then(setData).catch(() => {});
  }, [carId]);

  if (!data) return <div class="tm-card p-6 text-center text-xs">Loading Battery Health…</div>;
  const r = data.report;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-6 gap-3">
        <GaugePanel title="Battery Health" value={r.health_pct ?? (r.degradation_pct != null ? 100 - r.degradation_pct : null)} max={100} unit="%" color="#73bf69" height={155} />
        <StatPanel title="Degradation" value={r.degradation_pct != null ? `${r.degradation_pct.toFixed(2)}%` : '—'} color="#ff9830" />
        <StatPanel title="Usable Capacity (Now)" value={r.latest_usable_kwh != null ? `${r.latest_usable_kwh.toFixed(1)} kWh` : '—'} sub={r.original_usable_kwh != null ? `New: ${r.original_usable_kwh.toFixed(1)} kWh` : undefined} color="#5794f2" />
        <StatPanel title="Estimated Cycles" value={r.charge_cycles != null ? r.charge_cycles.toFixed(1) : '—'} />
        <StatPanel title="Max Range (New)" value={fmtLen(data.max_range_new_km, uLen, 0)} sub={`Now SoC: ${data.current_soc ?? '—'}%`} />
        <StatPanel title="Projected 80% SoH" value={fmtLen(r.projected_80pct_km, uLen, 0)} sub={r.loss_pct_per_year != null ? `${r.loss_pct_per_year.toFixed(2)}% / yr` : undefined} />
      </div>

      <div class="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-6 gap-3">
        <StatPanel title="Current Stored" value={data.current_stored_kwh != null ? `${data.current_stored_kwh.toFixed(1)} kWh` : '—'} />
        <StatPanel title="Current Range" value={fmtLen(data.current_range_km, uLen, 0)} />
        <StatPanel title="Rated Efficiency" value={data.efficiency != null ? `${(data.efficiency * 1000).toFixed(0)} Wh/km` : '—'} />
        <StatPanel title="AC Energy Added" value={`${data.ac_energy_kwh.toFixed(0)} kWh`} color="#73bf69" />
        <StatPanel title="DC Energy Added" value={`${data.dc_energy_kwh.toFixed(0)} kWh`} color="#ff9830" />
        <StatPanel title="Logged Drives" value={`${data.total_drives.toLocaleString()}`} sub={fmtLen(data.logged_distance_km, uLen, 0)} />
      </div>

      <div class="grid lg:grid-cols-2 gap-4">
        <div class="gf-panel">
          <div class="gf-panel-title">Usable Capacity Samples &amp; Regression (kWh)</div>
          <EChart
            height={270}
            option={{
              tooltip: { trigger: 'axis' },
              grid: { left: 48, right: 16, top: 20, bottom: 26 },
              xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 10 } },
              yAxis: { type: 'value', scale: true, name: 'kWh', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
              series: [
                {
                  name: 'Usable kWh',
                  type: 'scatter',
                  symbolSize: 6,
                  itemStyle: { color: '#73bf69', opacity: 0.75 },
                  data: r.points.map((p) => [p.ts_ms, Number(p.usable_kwh.toFixed(2))]),
                },
              ],
            }}
          />
        </div>

        <div class="gf-panel">
          <div class="gf-panel-title">Half-Month Health &amp; Capacity Trend</div>
          <EChart
            height={270}
            option={{
              tooltip: { trigger: 'axis' },
              legend: { textStyle: { color: c.text }, top: 0 },
              grid: { left: 48, right: 48, top: 30, bottom: 26 },
              xAxis: { type: 'category', data: (r.half_month_series || []).map((p) => p.period), axisLabel: { color: c.muted, fontSize: 10 } },
              yAxis: [
                { type: 'value', scale: true, name: 'kWh', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
                { type: 'value', scale: true, name: '%', axisLabel: { color: c.muted }, splitLine: { show: false } },
              ],
              series: [
                { name: 'Median kWh', type: 'bar', itemStyle: { color: '#5794f2' }, data: (r.half_month_series || []).map((p) => Number(p.median_kwh.toFixed(2))) },
                { name: 'Health %', type: 'line', yAxisIndex: 1, lineStyle: { color: '#73bf69', width: 2 }, data: (r.half_month_series || []).map((p) => p.health_pct) },
              ],
            }}
          />
        </div>
      </div>
    </div>
  );
}

export function EfficiencyDashboardView({ carId, settings, timeRange }: CommonProps) {
  const [data, setData] = useState<EfficiencyDashboard | null>(null);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;
  const uTemp = settings.unit_of_temperature;

  useEffect(() => {
    dashboardsApi.efficiency(carId, timeRange).then(setData).catch(() => {});
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  if (!data) return <div class="tm-card p-6 text-center text-xs">Loading Efficiency…</div>;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-6 gap-3">
        <GaugePanel title="Charging Efficiency" value={data.car_efficiency != null ? Math.min(100, data.car_efficiency * 100) : null} max={100} unit="%" color="#73bf69" height={155} />
        <StatPanel title="Net Consumption" value={data.net_consumption_wh_km != null ? `${data.net_consumption_wh_km.toFixed(0)} Wh/km` : '—'} color="#5794f2" />
        <StatPanel title="Gross Consumption" value={data.gross_consumption_wh_km != null ? `${data.gross_consumption_wh_km.toFixed(0)} Wh/km` : '—'} />
        <StatPanel title="Logged Distance" value={fmtLen(data.logged_distance_km, uLen, 0)} />
        <StatPanel title="Charges" value={String(data.charges_count)} />
        <StatPanel title="Added / Used" value={`${data.energy_added_kwh.toFixed(0)} / ${data.energy_used_kwh.toFixed(0)} kWh`} />
      </div>

      <div class="grid lg:grid-cols-2 gap-4">
        <div class="gf-panel">
          <div class="gf-panel-title">Consumption by Temperature (°{uTemp})</div>
          <EChart
            height={260}
            option={{
              tooltip: { trigger: 'axis' },
              grid: { left: 48, right: 16, top: 20, bottom: 26 },
              xAxis: { type: 'category', data: data.by_temperature.map((b) => `${toTemp(b.temp_c, uTemp)}°`), axisLabel: { color: c.muted, fontSize: 10 } },
              yAxis: { type: 'value', name: 'Wh/km', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
              series: [
                { name: 'Wh/km', type: 'bar', itemStyle: { color: '#ff9830' }, data: data.by_temperature.map((b) => Number(b.wh_per_km.toFixed(0))) },
              ],
            }}
          />
        </div>

        <div class="gf-panel">
          <div class="gf-panel-title">Consumption by Speed ({uLen}/h)</div>
          <EChart
            height={260}
            option={{
              tooltip: { trigger: 'axis' },
              grid: { left: 48, right: 16, top: 20, bottom: 26 },
              xAxis: { type: 'category', data: data.by_speed.map((b) => `${uLen === 'mi' ? (b.speed_bucket_kmh / 1.60934).toFixed(0) : b.speed_bucket_kmh}`), axisLabel: { color: c.muted, fontSize: 10 } },
              yAxis: { type: 'value', name: 'Wh/km', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
              series: [
                { name: 'Wh/km', type: 'line', smooth: true, lineStyle: { color: '#5794f2', width: 2 }, data: data.by_speed.map((b) => Number(b.wh_per_km.toFixed(0))) },
              ],
            }}
          />
        </div>
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Monthly Consumption Trend (Wh/km)</div>
        <EChart
          height={240}
          option={{
            tooltip: { trigger: 'axis' },
            legend: { textStyle: { color: c.text }, top: 0 },
            grid: { left: 48, right: 48, top: 30, bottom: 26 },
            xAxis: { type: 'category', data: data.monthly_trend.map((m) => m.month), axisLabel: { color: c.muted, fontSize: 10 } },
            yAxis: [
              { type: 'value', name: 'Wh/km', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
              { type: 'value', name: uLen, axisLabel: { color: c.muted }, splitLine: { show: false } },
            ],
            series: [
              { name: 'Wh/km', type: 'line', lineStyle: { color: '#73bf69', width: 2 }, data: data.monthly_trend.map((m) => Number(m.wh_per_km.toFixed(0))) },
              { name: `Distance (${uLen})`, type: 'bar', yAxisIndex: 1, itemStyle: { color: 'rgba(87,148,242,0.35)' }, data: data.monthly_trend.map((m) => Number((uLen === 'mi' ? m.distance_km / 1.60934 : m.distance_km).toFixed(0))) },
            ],
          }}
        />
      </div>
    </div>
  );
}

export function VampireDrainDashboardView({ carId, settings }: { carId: number; settings: GlobalSettings }) {
  const [rows, setRows] = useState<VampireDrainRow[]>([]);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;

  useEffect(() => {
    api.vampireDrain(carId).then(setRows).catch(() => {});
  }, [carId]);

  const totalLostKwh = rows.reduce((a, b) => a + (b.consumption || 0), 0);
  const powers = rows.map((r) => r.avg_power).filter((v): v is number => v != null);
  const avgPowerW = powers.length ? (powers.reduce((a, b) => a + b, 0) / powers.length) * 1000 : null;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-4 gap-3">
        <StatPanel title="Standby Sessions" value={String(rows.length)} />
        <StatPanel title="Total Standby Energy Lost" value={`${totalLostKwh.toFixed(2)} kWh`} color="#ff9830" />
        <StatPanel title="Avg Vampire Power" value={avgPowerW != null ? `${avgPowerW.toFixed(0)} W` : '—'} color="#f2495c" />
        <StatPanel title="Avg Sleep Share" value={rows.length ? `${((rows.reduce((a, b) => a + b.standby, 0) / rows.length)).toFixed(0)}%` : '—'} color="#73bf69" />
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Standby Sessions Power Loss (W)</div>
        <EChart
          height={230}
          option={{
            tooltip: { trigger: 'axis' },
            grid: { left: 48, right: 16, top: 20, bottom: 26 },
            xAxis: { type: 'category', data: rows.slice(0, 40).reverse().map((r) => r.start_date.slice(5, 16)), axisLabel: { color: c.muted, fontSize: 10 } },
            yAxis: { type: 'value', name: 'W', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
            series: [
              {
                name: 'Avg Power (W)',
                type: 'bar',
                itemStyle: { color: '#f2495c' },
                data: rows.slice(0, 40).reverse().map((r) => (r.avg_power != null ? Math.round(r.avg_power * 1000) : 0)),
              },
            ],
          }}
        />
      </div>

      <div class="tm-card table-wrap">
        <table class="tm-table tm-resp-table text-xs">
          <thead>
            <tr>
              <th>Start → End</th>
              <th>Duration</th>
              <th>Asleep / Standby</th>
              <th>SoC Δ</th>
              <th>Range Lost</th>
              <th>Energy Lost</th>
              <th>Avg Power</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r, idx) => (
              <tr key={idx} class="is-hoverable">
                <td data-label="Period" class="font-mono">{r.start_date.slice(0, 16).replace('T', ' ')} → {r.end_date.slice(5, 16).replace('T', ' ')}</td>
                <td data-label="Duration">{Math.round(r.duration / 60)} min</td>
                <td data-label="Standby">{r.standby.toFixed(0)}%</td>
                <td data-label="SoC Δ" class="font-mono">{r.soc_diff != null ? `${r.soc_diff}%` : '—'}</td>
                <td data-label="Range" class="font-mono">{fmtLen(r.range_diff, uLen, 1)}</td>
                <td data-label="Energy" class="font-mono">{r.consumption != null ? `${r.consumption.toFixed(2)} kWh` : '—'}</td>
                <td data-label="Power" class="font-mono">{r.avg_power != null ? `${(r.avg_power * 1000).toFixed(0)} W` : '—'}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

export function LocationsDashboardView({ carId, timeRange }: CommonProps) {
  const [data, setData] = useState<LocationsDashboard | null>(null);

  useEffect(() => {
    dashboardsApi.locations(carId, timeRange).then(setData).catch(() => {});
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  if (!data) return <div class="tm-card p-6 text-center text-xs">Loading Locations…</div>;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-4 gap-3">
        <StatPanel title="Addresses" value={String(data.addresses_count)} color="#5794f2" />
        <StatPanel title="Cities" value={String(data.cities_count)} color="#73bf69" />
        <StatPanel title="States" value={String(data.states_count)} />
        <StatPanel title="Countries" value={String(data.countries_count)} color="#fade2a" />
      </div>

      <div class="grid lg:grid-cols-2 gap-4">
        <BarGaugeList title="Top Cities" items={data.top_cities.map((x) => ({ label: x.name, value: x.count }))} unit="visits" color="#5794f2" />
        <BarGaugeList title="Top States / Provinces" items={data.top_states.map((x) => ({ label: x.name, value: x.count }))} unit="visits" color="#73bf69" />
      </div>

      <div class="grid lg:grid-cols-2 gap-4">
        <div class="gf-panel table-wrap">
          <div class="gf-panel-title">Last Visited Locations</div>
          <table class="tm-table text-xs">
            <thead><tr><th>Address</th><th>City</th><th>Visited</th></tr></thead>
            <tbody>
              {data.last_visited.map((a) => (
                <tr key={a.id}><td class="truncate max-w-[200px]">{a.display_name || '—'}</td><td>{a.city || '—'}</td><td class="font-mono">{a.last_visited.slice(0, 16).replace('T', ' ')}</td></tr>
              ))}
            </tbody>
          </table>
        </div>
        <div class="gf-panel table-wrap">
          <div class="gf-panel-title">Most Visited Addresses</div>
          <table class="tm-table text-xs">
            <thead><tr><th>Address</th><th>City</th><th>Visits</th></tr></thead>
            <tbody>
              {data.top_addresses.map((a) => (
                <tr key={a.id}><td class="truncate max-w-[200px]">{a.display_name || '—'}</td><td>{a.city || '—'}</td><td class="font-mono">{a.visits}</td></tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}

export function VisitedDashboardView({ carId, timeRange }: CommonProps) {
  const [data, setData] = useState<VisitedDashboard | null>(null);
  const [city, setCity] = useState('');

  useEffect(() => {
    dashboardsApi.visited(carId, timeRange, city || undefined).then(setData).catch(() => {});
  }, [carId, timeRange.range, timeRange.from, timeRange.to, city]);

  if (!data) return <div class="tm-card p-6 text-center text-xs">Loading Visited…</div>;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-4 gap-3">
        <StatPanel title="Countries Visited" value={String(data.countries_count)} color="#fade2a" />
        <StatPanel title="States Visited" value={String(data.states_count)} color="#5794f2" />
        <StatPanel title="Cities Visited" value={String(data.cities_count)} color="#73bf69" />
        <div class="gf-panel justify-center">
          <div class="gf-panel-title">Filter City</div>
          <input
            type="text"
            class="tm-input text-xs"
            placeholder="All cities…"
            value={city}
            onInput={(e) => setCity((e.target as HTMLInputElement).value)}
          />
        </div>
      </div>

      <div class="tm-card overflow-hidden">
        <OsmMap
          pins={data.pins.map((p) => ({
            lat: p.latitude,
            lon: p.longitude,
            label: `${p.city || p.country || 'Pin'}: ${p.visits} visits`,
            color: '#5794f2',
            radiusPx: Math.min(14, 5 + Math.sqrt(p.visits)),
          }))}
          height={340}
          showGcjToggle
        />
      </div>

      <div class="grid lg:grid-cols-3 gap-4">
        <BarGaugeList title="Visits by Country" items={data.countries.map((x) => ({ label: x.name, value: x.count }))} unit="visits" color="#fade2a" />
        <BarGaugeList title="Visits by City" items={data.cities.map((x) => ({ label: x.name, value: x.count }))} unit="visits" color="#5794f2" />
        <BarGaugeList title="Unique Days per City" items={data.city_days.map((x) => ({ label: x.name, value: x.count }))} unit="days" color="#73bf69" />
      </div>
    </div>
  );
}

export function UpdatesDashboardView({ carId }: { carId: number }) {
  const [data, setData] = useState<UpdatesDashboard | null>(null);
  const c = useThemeColors();

  useEffect(() => {
    dashboardsApi.updates(carId).then(setData).catch(() => {});
  }, [carId]);

  if (!data) return <div class="tm-card p-6 text-center text-xs">Loading Firmware Updates…</div>;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-3 gap-3">
        <StatPanel title="Total Software Updates" value={String(data.total_updates)} color="#b877d9" />
        <StatPanel title="Median Days Between Updates" value={data.median_interval_days != null ? `${data.median_interval_days.toFixed(1)} days` : '—'} />
        <StatPanel title="Latest Installed" value={data.updates[0]?.version?.split(' ')[0] || '—'} color="#73bf69" />
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Days Since Previous Update</div>
        <EChart
          height={230}
          option={{
            tooltip: { trigger: 'axis' },
            grid: { left: 48, right: 16, top: 20, bottom: 28 },
            xAxis: { type: 'category', data: data.updates.slice().reverse().map((u) => u.version?.split(' ')[0] || String(u.id)), axisLabel: { color: c.muted, fontSize: 10 } },
            yAxis: { type: 'value', name: 'Days', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
            series: [
              {
                type: 'bar',
                itemStyle: { color: '#b877d9' },
                data: data.updates.slice().reverse().map((u) => u.since_prev_days ?? 0),
              },
            ],
          }}
        />
      </div>

      <div class="tm-card table-wrap">
        <table class="tm-table tm-resp-table text-xs">
          <thead><tr><th>Version</th><th>Start Date</th><th>Duration</th><th>Days Since Prev</th></tr></thead>
          <tbody>
            {data.updates.map((u) => (
              <tr key={u.id} class="is-hoverable">
                <td data-label="Version">
                  {u.version ? (
                    <a
                      class="tm-link font-mono"
                      href={`https://www.notateslaapp.com/software-updates/version/${encodeURIComponent(u.version.split(' ')[0])}/release-notes`}
                      target="_blank"
                      rel="noreferrer"
                    >
                      {u.version}
                    </a>
                  ) : '—'}
                </td>
                <td data-label="Date" class="font-mono">{u.start_date.slice(0, 16).replace('T', ' ')}</td>
                <td data-label="Duration">{u.duration_min != null ? `${u.duration_min} min` : '—'}</td>
                <td data-label="Interval" class="font-mono">{u.since_prev_days != null ? `${u.since_prev_days.toFixed(1)} d` : '—'}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

const fmtBytes = (b: number) =>
  b >= 1024 * 1024 * 1024
    ? `${(b / (1024 * 1024 * 1024)).toFixed(2)} GB`
    : b >= 1024 * 1024
    ? `${(b / (1024 * 1024)).toFixed(1)} MB`
    : `${(b / 1024).toFixed(1)} KB`;

export function DatabaseInfoDashboardView({ carId, settings }: { carId: number; settings: GlobalSettings }) {
  const [data, setData] = useState<DatabaseInfoDashboard | null>(null);
  const uLen = settings.unit_of_length;

  useEffect(() => {
    dashboardsApi.databaseInfo(carId).then(setData).catch(() => {});
  }, [carId]);

  if (!data) return <div class="tm-card p-6 text-center text-xs">Loading Database Information…</div>;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-5 gap-3">
        <StatPanel title="PostgreSQL Version" value={data.pg_version} />
        <StatPanel title="Database Size" value={fmtBytes(data.database_bytes)} color="#5794f2" />
        <StatPanel title="Shared Buffers" value={data.shared_buffers} />
        <StatPanel title="DB Timezone" value={data.timezone} />
        <StatPanel title="Odometer" value={fmtLen(data.current_odometer_km, uLen, 0)} />
        <StatPanel title="Total Drives" value={data.total_drives.toLocaleString()} />
        <StatPanel title="Incomplete Drives" value={String(data.incomplete_drives)} color={data.incomplete_drives > 0 ? '#f2495c' : '#73bf69'} />
        <StatPanel title="Total Charges" value={data.total_charges.toLocaleString()} />
        <StatPanel title="Incomplete Charges" value={String(data.incomplete_charges)} color={data.incomplete_charges > 0 ? '#f2495c' : '#73bf69'} />
        <StatPanel title="Total Updates" value={String(data.total_updates)} />
      </div>

      <div class="grid lg:grid-cols-2 gap-4">
        <div class="gf-panel table-wrap">
          <div class="gf-panel-title">Table Sizes &amp; Row Estimates</div>
          <table class="tm-table text-xs">
            <thead><tr><th>Table</th><th>Est. Rows</th><th>Size</th></tr></thead>
            <tbody>
              {data.tables.map((t) => (
                <tr key={t.table_name}>
                  <td class="font-mono">{t.table_name}</td>
                  <td class="font-mono">{t.row_estimate.toLocaleString()}</td>
                  <td class="font-mono">{fmtBytes(t.total_bytes)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>

        <div class="gf-panel table-wrap">
          <div class="gf-panel-title">Index Usage &amp; Sizes</div>
          <table class="tm-table text-xs">
            <thead><tr><th>Table · Index</th><th>Scans</th><th>Size</th></tr></thead>
            <tbody>
              {data.indexes.map((ix) => (
                <tr key={ix.index_name}>
                  <td class="font-mono truncate max-w-[220px]" title={`${ix.table_name}.${ix.index_name}`}>
                    {ix.table_name}.{ix.index_name}
                  </td>
                  <td class="font-mono">{ix.idx_scan.toLocaleString()}</td>
                  <td class="font-mono">{fmtBytes(ix.index_bytes)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}

export function MonthlyReportDashboardView({ carId, settings }: { carId: number; settings: GlobalSettings }) {
  const [month, setMonth] = useState(() => new Date().toISOString().slice(0, 7));
  const [rep, setRep] = useState<MonthlyReport | null>(null);
  const [fp, setFp] = useState<FootprintResponse | null>(null);
  const [places, setPlaces] = useState<FrequentPlace[]>([]);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;

  useEffect(() => {
    fetchMonthlyReport(carId, month).then(setRep).catch(() => {});
    fetchFootprint(carId, month).then(setFp).catch(() => {});
    fetchFrequentPlaces(carId, '30d').then(setPlaces).catch(() => {});
  }, [carId, month]);

  return (
    <div class="space-y-4">
      <div class="flex items-center justify-between gap-2">
        <div class="text-sm font-semibold" style={{ color: 'var(--tm-text-strong)' }}>
          Monthly Summary &amp; GPS Footprint
        </div>
        <input
          type="month"
          class="tm-input text-xs"
          value={month}
          onInput={(e) => setMonth((e.target as HTMLInputElement).value)}
        />
      </div>

      {rep && (
        <>
          <div class="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-6 gap-3">
            <StatPanel title="Distance" value={fmtLen(rep.overview.distance_km, uLen, 1)} color="#5794f2" />
            <StatPanel title="Drives / Dur" value={`${rep.overview.drive_count} (${Math.round(rep.overview.drive_duration_min / 60)}h)`} />
            <StatPanel title="Efficiency" value={`${rep.overview.efficiency_wh_km.toFixed(0)} Wh/km`} color="#73bf69" />
            <StatPanel title="Energy Added" value={`${rep.overview.energy_added_kwh.toFixed(1)} kWh`} />
            <StatPanel title="Charge Cost" value={rep.overview.total_cost.toFixed(2)} color="#fade2a" />
            <StatPanel title="Fastest Charge" value={rep.records.fastest_charge_kw != null ? `${rep.records.fastest_charge_kw} kW` : '—'} />
          </div>

          <div class="grid lg:grid-cols-2 gap-4">
            <div class="gf-panel">
              <div class="gf-panel-title">Daily Distance &amp; Charging ({month})</div>
              <EChart
                height={240}
                option={{
                  tooltip: { trigger: 'axis' },
                  legend: { textStyle: { color: c.text }, top: 0 },
                  grid: { left: 46, right: 46, top: 30, bottom: 26 },
                  xAxis: { type: 'category', data: rep.daily.map((d) => d.date.slice(8)), axisLabel: { color: c.muted, fontSize: 10 } },
                  yAxis: [
                    { type: 'value', name: uLen, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
                    { type: 'value', name: 'kWh', axisLabel: { color: c.muted }, splitLine: { show: false } },
                  ],
                  series: [
                    { name: `Dist (${uLen})`, type: 'bar', itemStyle: { color: '#5794f2' }, data: rep.daily.map((d) => Number((uLen === 'mi' ? d.distance_km / 1.60934 : d.distance_km).toFixed(1))) },
                    { name: 'Added kWh', type: 'line', yAxisIndex: 1, lineStyle: { color: '#73bf69' }, data: rep.daily.map((d) => Number(d.energy_added_kwh.toFixed(1))) },
                  ],
                }}
              />
            </div>

            <div class="gf-panel">
              <div class="gf-panel-title">12-Month Trend</div>
              <EChart
                height={240}
                option={{
                  tooltip: { trigger: 'axis' },
                  legend: { textStyle: { color: c.text }, top: 0 },
                  grid: { left: 46, right: 46, top: 30, bottom: 26 },
                  xAxis: { type: 'category', data: rep.trends_12m.map((m) => m.month), axisLabel: { color: c.muted, fontSize: 10 } },
                  yAxis: [
                    { type: 'value', name: uLen, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
                    { type: 'value', name: 'Wh/km', axisLabel: { color: c.muted }, splitLine: { show: false } },
                  ],
                  series: [
                    { name: `Dist (${uLen})`, type: 'bar', itemStyle: { color: '#5794f2' }, data: rep.trends_12m.map((m) => Number((uLen === 'mi' ? m.distance_km / 1.60934 : m.distance_km).toFixed(0))) },
                    { name: 'Wh/km', type: 'line', yAxisIndex: 1, lineStyle: { color: '#ff9830' }, data: rep.trends_12m.map((m) => Number(m.efficiency_wh_km.toFixed(0))) },
                  ],
                }}
              />
            </div>
          </div>
        </>
      )}

      {fp && (
        <div class="tm-card overflow-hidden">
          <div class="px-4 py-2 text-xs border-b flex justify-between" style={{ borderColor: 'var(--tm-border)' }}>
            <span class="font-semibold">Month Trajectory Footprint ({fp.drives_count} drives · {fp.total_points.toLocaleString()} pts)</span>
          </div>
          <OsmMap polylines={fp.segments} height={320} showGcjToggle />
        </div>
      )}

      {places.length > 0 && (
        <div class="gf-panel table-wrap">
          <div class="gf-panel-title">Frequent Places (30d)</div>
          <table class="tm-table text-xs">
            <thead><tr><th>Place</th><th>Arrivals</th><th>Total Stay</th><th>Charges</th><th>Energy</th></tr></thead>
            <tbody>
              {places.slice(0, 12).map((p, i) => (
                <tr key={i}>
                  <td class="font-medium">{p.name}</td>
                  <td>{p.arrivals}</td>
                  <td class="font-mono">{p.total_stay_hours.toFixed(1)} h</td>
                  <td>{p.charge_count}</td>
                  <td class="font-mono">{p.charge_energy_kwh.toFixed(1)} kWh</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
