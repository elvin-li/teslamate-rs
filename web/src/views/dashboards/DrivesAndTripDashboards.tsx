import { useEffect, useMemo, useState } from 'preact/hooks';
import type uPlot from 'uplot';
import {
  api,
  ColumnarDriveTelemetry,
  dashboardsApi,
  dataApi,
  DriveRow,
  DriveSpeedBandsResponse,
  DriveStatsDashboard,
  fetchDriveSpeedBands,
  fmtLen,
  fmtPress,
  fmtTemp,
  Geofence,
  GlobalSettings,
  IncompleteItem,
  TimelineEventRow,
  TimeRangeQuery,
  TripDashboard,
} from '../../lib/api';
import { EChart, useThemeColors } from '../../components/EChart';
import { UPlotChart } from '../../components/UPlotChart';
import {
  BarGaugeList,
  OsmMap,
  StateTimelinePanel,
  StatPanel,
} from '../../components/GrafanaWidgets';

interface CommonProps {
  carId: number;
  settings: GlobalSettings;
  timeRange: TimeRangeQuery;
}

const toLen = (km: number | null | undefined, u: 'km' | 'mi') =>
  km == null ? null : Number((u === 'mi' ? km / 1.60934 : km).toFixed(2));

const toTemp = (c: number | null | undefined, u: 'C' | 'F') =>
  c == null ? null : Number((u === 'F' ? (c * 9) / 5 + 32 : c).toFixed(1));

export function DriveDetailPanel({
  driveId,
  settings,
  onClose,
}: {
  driveId: number;
  settings: GlobalSettings;
  onClose?: () => void;
}) {
  const [detail, setDetail] = useState<ColumnarDriveTelemetry | null>(null);
  const [bands, setBands] = useState<DriveSpeedBandsResponse | null>(null);
  const [cursorIdx, setCursorIdx] = useState<number | null>(null);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;
  const uTemp = settings.unit_of_temperature;
  const uPress = settings.unit_of_pressure;

  useEffect(() => {
    setDetail(null);
    setCursorIdx(null);
    api.driveDetail(driveId).then(setDetail).catch(() => {});
    fetchDriveSpeedBands(driveId).then(setBands).catch(() => {});
  }, [driveId]);

  const uplotData = useMemo<uPlot.AlignedData>(() => {
    if (!detail) return [[], [], [], [], []];
    const x = detail.ts.map((t) => Math.floor(t / 1000));
    const spd = detail.speed.map((s) => (s == null ? null : uLen === 'mi' ? s / 1.60934 : s));
    const pwr = detail.power.map((p) => (p == null ? null : p));
    const soc = detail.soc.map((s) => (s == null ? null : s));
    const elev = detail.elev.map((e) => (e == null ? null : e));
    return [x, spd, pwr, soc, elev];
  }, [detail, uLen]);

  const uplotOpts = useMemo<Omit<uPlot.Options, 'width' | 'height'>>(
    () => ({
      scales: {
        x: { time: true },
        spd: { auto: true },
        pwr: { auto: true },
        soc: { auto: true },
        elev: { auto: true },
      },
      axes: [
        { stroke: c.muted, grid: { stroke: c.grid } },
        { scale: 'spd', label: `${uLen}/h`, stroke: '#5794f2', grid: { stroke: c.grid } },
        { scale: 'pwr', side: 1, label: 'kW', stroke: '#ff9830', grid: { show: false } },
      ],
      series: [
        {},
        { label: `Speed (${uLen}/h)`, scale: 'spd', stroke: '#5794f2', width: 2 },
        { label: 'Power (kW)', scale: 'pwr', stroke: '#ff9830', width: 1.5 },
        { label: 'SoC (%)', scale: 'soc', stroke: '#73bf69', width: 1.5 },
        { label: 'Elevation (m)', scale: 'elev', stroke: '#b877d9', width: 1.2 },
      ],
    }),
    [c.muted, c.grid, uLen]
  );

  if (!detail) {
    return <div class="tm-card p-6 text-center text-xs">Loading Drive #{driveId} telemetry…</div>;
  }

  const poly = detail.lat
    .map((la, i) => [la, detail.lon[i]] as [number, number])
    .filter(([la, lo]) => Number.isFinite(la) && Number.isFinite(lo));

  const hoverIdx =
    cursorIdx != null && cursorIdx >= 0 && cursorIdx < poly.length ? cursorIdx : null;

  return (
    <div class="space-y-4">
      <div class="tm-card p-4 flex flex-wrap items-center justify-between gap-2">
        <div>
          <div class="text-base font-semibold" style={{ color: 'var(--tm-text-strong)' }}>
            Drive Details #{detail.drive_id}
          </div>
          <div class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>
            {detail.ts.length.toLocaleString()} telemetry points
            {detail.start_km != null && detail.end_km != null
              ? ` · Odometer ${fmtLen(detail.start_km, uLen, 0)} → ${fmtLen(detail.end_km, uLen, 0)}`
              : ''}
          </div>
        </div>
        {onClose && (
          <button type="button" class="tm-btn text-xs" onClick={onClose}>
            ← Back to Drives List
          </button>
        )}
      </div>

      {/* Top 15-panel KPIs */}
      <div class="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-8 gap-2.5">
        <StatPanel title="Distance" value={fmtLen(detail.distance_km, uLen, 2)} color="#5794f2" />
        <StatPanel title="Duration" value={detail.duration_min != null ? `${detail.duration_min} min` : '—'} />
        <StatPanel title="Avg Speed" value={detail.avg_speed_kmh != null ? `${toLen(detail.avg_speed_kmh, uLen)} ${uLen}/h` : '—'} />
        <StatPanel title="Max Speed" value={detail.speed_max != null ? `${toLen(detail.speed_max, uLen)} ${uLen}/h` : '—'} color="#ff9830" />
        <StatPanel title="Power Peak / Regen" value={`${detail.power_max ?? '—'} / ${detail.power_min ?? '—'} kW`} />
        <StatPanel title="Ascent / Descent" value={`↑${detail.ascent ?? 0}m / ↓${detail.descent ?? 0}m`} />
        <StatPanel title="Consumed" value={detail.energy_consumed_kwh != null ? `${detail.energy_consumed_kwh.toFixed(2)} kWh` : '—'} color="#f2495c" />
        <StatPanel title="Recovered" value={detail.energy_recovered_kwh != null ? `${detail.energy_recovered_kwh.toFixed(2)} kWh` : '—'} color="#73bf69" />
      </div>

      {/* Synced Cursor Readout */}
      {hoverIdx != null && (
        <div
          class="tm-card px-4 py-2 text-xs flex flex-wrap gap-4 font-mono"
          style={{ borderColor: 'var(--tm-link)' }}
        >
          <span>{new Date(detail.ts[hoverIdx]).toLocaleTimeString()}</span>
          <span>Speed: {toLen(detail.speed[hoverIdx], uLen) ?? '—'} {uLen}/h</span>
          <span>Power: {detail.power[hoverIdx] ?? '—'} kW</span>
          <span>SoC: {detail.soc[hoverIdx] ?? '—'}%</span>
          <span>Elev: {detail.elev[hoverIdx] ?? '—'} m</span>
          <span>Outside: {fmtTemp(detail.outside_temp[hoverIdx], uTemp)}</span>
        </div>
      )}

      {/* Map + 50k+ pt uPlot */}
      <div class="grid lg:grid-cols-12 gap-4">
        <div class="lg:col-span-5 tm-card overflow-hidden">
          <OsmMap
            center={poly[0]}
            polyline={poly}
            cursorCoord={hoverIdx != null ? poly[hoverIdx] : null}
            height={330}
            showGcjToggle
          />
        </div>
        <div class="lg:col-span-7 gf-panel">
          <div class="gf-panel-title">Speed, Power, SoC &amp; Elevation (uPlot · Hover to track on map)</div>
          <UPlotChart options={uplotOpts} data={uplotData} height={285} onCursorIdx={setCursorIdx} />
        </div>
      </div>

      {/* Temperatures + TPMS + Speed Bands */}
      <div class="grid lg:grid-cols-3 gap-4">
        <div class="gf-panel">
          <div class="gf-panel-title">Outside &amp; Inside Temp (°{uTemp})</div>
          <EChart
            height={210}
            option={{
              tooltip: { trigger: 'axis' },
              legend: { textStyle: { color: c.text }, top: 0 },
              grid: { left: 42, right: 16, top: 30, bottom: 26 },
              xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 10 } },
              yAxis: { type: 'value', scale: true, axisLabel: { color: c.muted, fontSize: 10 }, splitLine: { lineStyle: { color: c.grid } } },
              series: [
                { name: 'Outside', type: 'line', showSymbol: false, lineStyle: { color: '#fade2a' }, data: detail.ts.map((t, i) => [t, toTemp(detail.outside_temp[i], uTemp)]) },
                { name: 'Inside', type: 'line', showSymbol: false, lineStyle: { color: '#ff9830' }, data: detail.ts.map((t, i) => [t, toTemp(detail.inside_temp[i], uTemp)]) },
              ],
            }}
          />
        </div>

        <div class="gf-panel">
          <div class="gf-panel-title">Tire Pressures ({uPress})</div>
          <EChart
            height={210}
            option={{
              tooltip: { trigger: 'axis' },
              legend: { textStyle: { color: c.text }, top: 0 },
              grid: { left: 46, right: 16, top: 30, bottom: 26 },
              xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 10 } },
              yAxis: { type: 'value', scale: true, axisLabel: { color: c.muted, fontSize: 10 }, splitLine: { lineStyle: { color: c.grid } } },
              series: (['fl', 'fr', 'rl', 'rr'] as const).map((pos, idx) => ({
                name: pos.toUpperCase(),
                type: 'line',
                showSymbol: false,
                lineStyle: { color: ['#5794f2', '#73bf69', '#fade2a', '#ff9830'][idx] },
                data: detail.ts.map((t, i) => {
                  const bar = (detail as any)[`tpms_${pos}`][i];
                  return [t, bar == null ? null : Number((uPress === 'psi' ? bar * 14.50377 : bar).toFixed(2))];
                }),
              })),
            }}
          />
        </div>

        <div class="gf-panel table-wrap">
          <div class="gf-panel-title">Speed Bands &amp; Consumption</div>
          {!bands || bands.bands.length === 0 ? (
            <div class="text-xs text-center py-6" style={{ color: 'var(--tm-text-muted)' }}>
              No speed band telemetry
            </div>
          ) : (
            <table class="tm-table text-xs">
              <thead>
                <tr>
                  <th>Band</th>
                  <th>Dist</th>
                  <th>Energy</th>
                  <th>Wh/km</th>
                </tr>
              </thead>
              <tbody>
                {bands.bands.map((b) => (
                  <tr key={b.band}>
                    <td class="font-medium">{b.band} km/h</td>
                    <td class="font-mono">{fmtLen(b.distance_km, uLen, 1)} ({b.distance_pct.toFixed(0)}%)</td>
                    <td class="font-mono">{b.energy_kwh.toFixed(2)} kWh</td>
                    <td class="font-mono">{b.wh_per_km != null ? b.wh_per_km.toFixed(0) : '—'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Latest TPMS Summary</div>
        <div class="flex flex-wrap gap-6 justify-center text-xs font-mono py-1">
          <span>FL: {fmtPress(detail.tpms_fl.filter((v): v is number => v != null).pop(), uPress)}</span>
          <span>FR: {fmtPress(detail.tpms_fr.filter((v): v is number => v != null).pop(), uPress)}</span>
          <span>RL: {fmtPress(detail.tpms_rl.filter((v): v is number => v != null).pop(), uPress)}</span>
          <span>RR: {fmtPress(detail.tpms_rr.filter((v): v is number => v != null).pop(), uPress)}</span>
        </div>
      </div>
    </div>
  );
}

export function DrivesDashboardView({
  carId,
  settings,
  timeRange,
  geofences,
  initialDriveId,
}: CommonProps & { geofences: Geofence[]; initialDriveId?: number | null }) {
  const [rows, setRows] = useState<DriveRow[]>([]);
  const [incomplete, setIncomplete] = useState<IncompleteItem[]>([]);
  const [q, setQ] = useState('');
  const [geofenceId, setGeofenceId] = useState('');
  const [selectedDrive, setSelectedDrive] = useState<number | null>(initialDriveId ?? null);
  const [checked, setChecked] = useState<number[]>([]);
  const [msg, setMsg] = useState<string | null>(null);
  const uLen = settings.unit_of_length;
  const uTemp = settings.unit_of_temperature;

  function loadDrives() {
    api
      .drives(carId, {
        from: timeRange.from,
        to: timeRange.to,
        range: timeRange.range,
        geofence_id: geofenceId || undefined,
        q: q || undefined,
      })
      .then(setRows)
      .catch(() => {});
    dashboardsApi.incomplete(carId).then((r) => setIncomplete(r.drives)).catch(() => {});
  }

  useEffect(() => {
    loadDrives();
  }, [carId, timeRange.range, timeRange.from, timeRange.to, geofenceId, q]);

  if (selectedDrive != null) {
    return (
      <DriveDetailPanel
        driveId={selectedDrive}
        settings={settings}
        onClose={() => setSelectedDrive(null)}
      />
    );
  }

  async function doMerge() {
    if (checked.length < 2) return;
    if (!confirm(`Merge ${checked.length} selected drives into chronological continuous drive?`)) return;
    const res = await dataApi.mergeDrives(checked);
    setMsg(`Merged ${res.merged_count} drives -> Drive #${res.kept_drive_id}`);
    setChecked([]);
    loadDrives();
  }

  async function doDelete() {
    if (!checked.length) return;
    if (!confirm(`Delete ${checked.length} selected drives? Positions are preserved as orphans unless purged.`)) return;
    const res = await dataApi.deleteDrives(checked);
    setMsg(`Deleted ${res.deleted} drives.`);
    setChecked([]);
    loadDrives();
  }

  return (
    <div class="space-y-4">
      {incomplete.length > 0 && (
        <div class="tm-card px-4 py-2 text-xs flex flex-wrap items-center justify-between gap-2" style={{ borderColor: 'var(--tm-yellow)' }}>
          <span>
            <strong style={{ color: 'var(--tm-yellow)' }}>{incomplete.length} Incomplete Drives:</strong>{' '}
            {incomplete.slice(0, 5).map((d) => `#${d.id} (${d.count} pts)`).join(', ')}
          </span>
          <button
            type="button"
            class="tm-btn py-1 px-2 text-xs"
            onClick={async () => {
              const res = await dataApi.repairOrphanDrives(incomplete.map((i) => i.id));
              setMsg(`Repaired drives: ${res.closed} closed, ${res.deleted} empty removed`);
              loadDrives();
            }}
          >
            Auto-Close / Repair Incomplete
          </button>
        </div>
      )}

      {msg && (
        <div class="tm-card px-4 py-2 text-xs" style={{ borderColor: 'var(--tm-link)' }}>
          {msg}
        </div>
      )}

      <div class="tm-card p-3 flex flex-wrap items-center justify-between gap-2">
        <div class="flex flex-wrap items-center gap-2">
          <input
            type="text"
            class="tm-input text-xs w-56"
            placeholder="Filter address / street…"
            value={q}
            onInput={(e) => setQ((e.target as HTMLInputElement).value)}
          />
          <select
            class="tm-select text-xs"
            value={geofenceId}
            onChange={(e) => setGeofenceId((e.target as HTMLSelectElement).value)}
          >
            <option value="">All Geo-Fences</option>
            {geofences.map((g) => (
              <option key={g.id} value={String(g.id)}>{g.name}</option>
            ))}
          </select>
        </div>

        <div class="flex items-center gap-2">
          {checked.length >= 2 && (
            <button type="button" class="tm-btn tm-btn-primary text-xs py-1 px-2.5" onClick={doMerge}>
              Merge {checked.length} Selected
            </button>
          )}
          {checked.length >= 1 && (
            <button type="button" class="tm-btn tm-btn-danger text-xs py-1 px-2.5" onClick={doDelete}>
              Delete {checked.length}
            </button>
          )}
          <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>
            {rows.length} drives shown
          </span>
        </div>
      </div>

      <div class="tm-card table-wrap">
        <table class="tm-table tm-resp-table text-xs">
          <thead>
            <tr>
              <th class="w-7" />
              <th>Date</th>
              <th>Start → End Address</th>
              <th>Duration</th>
              <th>Distance</th>
              <th>SoC</th>
              <th>Efficiency</th>
              <th>Max Speed</th>
              <th>Temp</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => {
              const isChecked = checked.includes(r.drive_id);
              return (
                <tr key={r.drive_id} class="is-hoverable">
                  <td data-label="Select">
                    <input
                      type="checkbox"
                      checked={isChecked}
                      onChange={(e) => {
                        const on = (e.target as HTMLInputElement).checked;
                        setChecked((prev) =>
                          on ? [...prev, r.drive_id] : prev.filter((id) => id !== r.drive_id)
                        );
                      }}
                    />
                  </td>
                  <td data-label="Date">
                    <button
                      type="button"
                      class="tm-link font-mono cursor-pointer bg-transparent border-0 p-0 text-xs text-left"
                      onClick={() => setSelectedDrive(r.drive_id)}
                    >
                      {r.start_date.slice(0, 16).replace('T', ' ')}
                    </button>
                  </td>
                  <td data-label="Route" class="max-w-xs truncate" title={`${r.start_address || ''} → ${r.end_address || ''}`}>
                    {r.start_address || '—'} → {r.end_address || '—'}
                  </td>
                  <td data-label="Duration">{r.duration_str || (r.duration_min != null ? `${r.duration_min}m` : '—')}</td>
                  <td data-label="Distance" class="font-mono font-medium">{fmtLen(r.distance, uLen, 1)}</td>
                  <td data-label="SoC" class="font-mono">
                    {r.start_battery_level ?? '?'}% → {r.end_battery_level ?? '?'}%
                  </td>
                  <td data-label="Efficiency" class="font-mono">
                    {r.consumption_wh_per_distance != null ? `${r.consumption_wh_per_distance.toFixed(0)} Wh/${uLen}` : '—'}
                  </td>
                  <td data-label="Max Speed" class="font-mono">{fmtLen(r.speed_max, uLen, 0)}/h</td>
                  <td data-label="Temp">{fmtTemp(r.outside_temp, uTemp)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </div>
  );
}

export function DriveStatsDashboardView({ carId, settings, timeRange }: CommonProps) {
  const [data, setData] = useState<DriveStatsDashboard | null>(null);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;

  useEffect(() => {
    dashboardsApi.driveStats(carId, timeRange).then(setData).catch(() => {});
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  if (!data) return <div class="tm-card p-6 text-center text-xs">Loading Drive Stats…</div>;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-5 gap-3">
        <StatPanel title="Total Drives" value={data.drive_count.toLocaleString()} color="#5794f2" />
        <StatPanel title="Total Distance" value={fmtLen(data.total_distance_km, uLen, 1)} color="#73bf69" />
        <StatPanel title="Total Energy Used" value={`${data.total_energy_kwh.toFixed(1)} kWh`} />
        <StatPanel title="Median Distance" value={fmtLen(data.median_distance_km, uLen, 1)} />
        <StatPanel title="Max Speed" value={`${toLen(data.max_speed_kmh, uLen) ?? '—'} ${uLen}/h`} color="#ff9830" />
        <StatPanel title="Avg Distance / Day" value={fmtLen(data.avg_distance_per_day_km, uLen, 1)} />
        <StatPanel title="Avg Energy / Day" value={`${data.avg_energy_per_day_kwh.toFixed(1)} kWh`} />
        <StatPanel title="Longest Drive" value={fmtLen(data.longest_drive_km, uLen, 1)} sub={data.longest_drive_duration_min != null ? `${data.longest_drive_duration_min} min` : undefined} />
        <StatPanel title="Extrapolated Monthly" value={fmtLen(data.extrapolated_monthly_km, uLen, 0)} />
        <StatPanel title="Extrapolated Annual" value={fmtLen(data.extrapolated_annual_km, uLen, 0)} color="var(--tm-link)" />
      </div>

      <div class="grid lg:grid-cols-2 gap-4">
        <div class="gf-panel">
          <div class="gf-panel-title">Speed Histogram ({uLen}/h)</div>
          <EChart
            height={280}
            option={{
              tooltip: { trigger: 'axis' },
              grid: { left: 50, right: 16, top: 20, bottom: 28 },
              xAxis: {
                type: 'category',
                data: data.speed_histogram.map((b) => `${toLen(b.speed_bucket_kmh, uLen)}`),
                axisLabel: { color: c.muted, fontSize: 10 },
              },
              yAxis: { type: 'value', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
              series: [
                {
                  name: 'Samples',
                  type: 'bar',
                  itemStyle: { color: '#5794f2' },
                  data: data.speed_histogram.map((b) => b.sample_count),
                },
              ],
            }}
          />
        </div>

        <BarGaugeList
          title="Most Visited Destinations"
          items={data.top_destinations.map((d) => ({
            label: d.destination,
            value: d.visit_count,
            sub: fmtLen(d.total_distance_km, uLen, 0),
          }))}
          unit="visits"
          color="#73bf69"
        />
      </div>
    </div>
  );
}

export function TripDashboardView({ carId, settings, timeRange }: CommonProps) {
  const [data, setData] = useState<TripDashboard | null>(null);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;

  useEffect(() => {
    dashboardsApi.trip(carId, timeRange).then(setData).catch(() => {});
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  if (!data) return <div class="tm-card p-6 text-center text-xs">Loading Trip Summary…</div>;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-6 gap-3">
        <StatPanel title="Total Distance" value={fmtLen(data.distance_km, uLen, 1)} color="#5794f2" />
        <StatPanel title="Drives / Charges" value={`${data.drive_count} / ${data.charge_count}`} />
        <StatPanel title="Energy Used / Added" value={`${data.energy_used_kwh.toFixed(1)} / ${data.energy_added_kwh.toFixed(1)} kWh`} />
        <StatPanel title="Charging Cost" value={data.total_cost.toFixed(2)} color="#fade2a" />
        <StatPanel title="Max Speed" value={`${toLen(data.max_speed_kmh, uLen) ?? '—'} ${uLen}/h`} />
        <StatPanel title="Ascent / Descent" value={`↑${data.ascent_m}m / ↓${data.descent_m}m`} />
      </div>

      <div class="grid lg:grid-cols-12 gap-4">
        <div class="lg:col-span-6 tm-card overflow-hidden">
          <OsmMap
            polylines={data.route_segments}
            pins={data.charges
              .filter((ch) => ch.latitude != null && ch.longitude != null)
              .map((ch) => ({
                lat: ch.latitude!,
                lon: ch.longitude!,
                label: `${ch.location || 'Charge'} (+${(ch.charge_energy_added || 0).toFixed(1)} kWh)`,
                color: '#f2495c',
              }))}
            height={320}
            showGcjToggle
          />
        </div>

        <div class="lg:col-span-6 gf-panel">
          <div class="gf-panel-title">Trip Battery %, Range &amp; Elevation</div>
          <EChart
            height={280}
            option={{
              tooltip: { trigger: 'axis' },
              legend: { textStyle: { color: c.text }, top: 0 },
              grid: { left: 48, right: 48, top: 32, bottom: 26 },
              xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 10 } },
              yAxis: [
                { type: 'value', name: '%', min: 0, max: 100, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
                { type: 'value', name: `${uLen} / m`, axisLabel: { color: c.muted }, splitLine: { show: false } },
              ],
              series: [
                { name: 'SoC %', type: 'line', showSymbol: false, lineStyle: { color: '#73bf69' }, data: data.series.map((p) => [p.ts_ms, p.battery_level]) },
                { name: `Range (${uLen})`, type: 'line', yAxisIndex: 1, showSymbol: false, lineStyle: { color: '#5794f2' }, data: data.series.map((p) => [p.ts_ms, toLen(p.range_km, uLen)]) },
                { name: 'Elev (m)', type: 'line', yAxisIndex: 1, showSymbol: false, lineStyle: { color: '#b877d9', width: 1.2 }, data: data.series.map((p) => [p.ts_ms, p.elevation]) },
              ],
            }}
          />
        </div>
      </div>

      <StateTimelinePanel title={`Time Breakdown · Drive ${data.driving_min}m · Charge ${data.charging_min}m · Park ${data.parked_min}m`} spans={data.state_spans} />

      <div class="grid lg:grid-cols-2 gap-4">
        <div class="gf-panel table-wrap">
          <div class="gf-panel-title">Trip Drives ({data.drives.length})</div>
          <table class="tm-table text-xs">
            <thead>
              <tr><th>Start</th><th>Route</th><th>Dist</th><th>Dur</th></tr>
            </thead>
            <tbody>
              {data.drives.map((d) => (
                <tr key={d.id}>
                  <td class="font-mono">{d.start_date.slice(0, 16).replace('T', ' ')}</td>
                  <td class="truncate max-w-[200px]">{d.start_address || '—'} → {d.end_address || '—'}</td>
                  <td class="font-mono">{fmtLen(d.distance_km, uLen, 1)}</td>
                  <td>{d.duration_min ?? '—'}m</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>

        <div class="gf-panel table-wrap">
          <div class="gf-panel-title">Trip Charges ({data.charges.length})</div>
          <table class="tm-table text-xs">
            <thead>
              <tr><th>Start</th><th>Location</th><th>Added</th><th>Cost</th></tr>
            </thead>
            <tbody>
              {data.charges.map((ch) => (
                <tr key={ch.id}>
                  <td class="font-mono">{ch.start_date.slice(0, 16).replace('T', ' ')}</td>
                  <td class="truncate max-w-[180px]">{ch.location || '—'}</td>
                  <td class="font-mono">{ch.charge_energy_added?.toFixed(2) ?? '—'} kWh</td>
                  <td class="font-mono">{ch.cost?.toFixed(2) ?? '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}

export function TimelineDashboardView({
  carId,
  settings,
  timeRange,
  onOpenDrive,
  onOpenCharge,
}: CommonProps & {
  onOpenDrive: (id: number) => void;
  onOpenCharge: (id: number) => void;
}) {
  const [rows, setRows] = useState<TimelineEventRow[]>([]);
  const uLen = settings.unit_of_length;

  useEffect(() => {
    dashboardsApi.timeline(carId, timeRange).then(setRows).catch(() => {});
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  return (
    <div class="tm-card table-wrap">
      <table class="tm-table tm-resp-table text-xs">
        <thead>
          <tr>
            <th>Event</th>
            <th>Start</th>
            <th>Details</th>
            <th>Duration</th>
            <th>SoC Δ</th>
            <th>Distance / Energy</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((ev, i) => (
            <tr key={`${ev.kind}-${ev.ref_id}-${i}`} class="is-hoverable">
              <td data-label="Event">
                {ev.kind === 'drive' ? (
                  <button
                    type="button"
                    class="tm-link cursor-pointer bg-transparent border-0 p-0 text-xs font-semibold"
                    onClick={() => onOpenDrive(ev.ref_id)}
                  >
                    Drive #{ev.ref_id}
                  </button>
                ) : ev.kind === 'charge' ? (
                  <button
                    type="button"
                    class="tm-link cursor-pointer bg-transparent border-0 p-0 text-xs font-semibold"
                    style={{ color: 'var(--tm-green)' }}
                    onClick={() => onOpenCharge(ev.ref_id)}
                  >
                    Charge #{ev.ref_id}
                  </button>
                ) : (
                  <span style={{ color: 'var(--tm-purple)' }}>Update #{ev.ref_id}</span>
                )}
              </td>
              <td data-label="Start" class="font-mono">{ev.start_date.slice(0, 16).replace('T', ' ')}</td>
              <td data-label="Details" class="max-w-sm truncate">
                {ev.kind === 'drive'
                  ? `${ev.origin || '—'} → ${ev.destination || '—'}`
                  : ev.origin || '—'}
              </td>
              <td data-label="Duration">{ev.duration_min != null ? `${ev.duration_min} min` : '—'}</td>
              <td data-label="SoC" class="font-mono">
                {ev.start_soc != null ? `${ev.start_soc}% → ${ev.end_soc ?? '?'}%` : '—'}
              </td>
              <td data-label="Metric" class="font-mono">
                {ev.kind === 'drive'
                  ? fmtLen(ev.distance_km, uLen, 1)
                  : ev.energy_kwh != null
                  ? `+${ev.energy_kwh.toFixed(2)} kWh`
                  : '—'}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
