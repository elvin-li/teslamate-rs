import { useEffect, useState } from 'preact/hooks';
import {
  dashboardsApi,
  DayTimeline,
  fetchTimeline,
  fmtLen,
  fmtTemp,
  GlobalSettings,
  MileagePoint,
  OverviewDashboard,
  OverviewPoint,
  ProjectedRangePoint,
  StatesDashboard,
  TemperaturesDashboard,
  TimeRangeQuery,
} from '../../lib/api';
import { EChart, useThemeColors } from '../../components/EChart';
import { GaugePanel, StateTimelinePanel, StatPanel } from '../../components/GrafanaWidgets';

interface CommonProps {
  carId: number;
  settings: GlobalSettings;
  timeRange: TimeRangeQuery;
}

const toLen = (km: number | null | undefined, u: 'km' | 'mi') =>
  km == null ? null : Number((u === 'mi' ? km / 1.60934 : km).toFixed(1));

const toTemp = (c: number | null | undefined, u: 'C' | 'F') =>
  c == null ? null : Number((u === 'F' ? (c * 9) / 5 + 32 : c).toFixed(1));

export function OverviewDashboardView({ carId, settings, timeRange }: CommonProps) {
  const [data, setData] = useState<OverviewDashboard | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const c = useThemeColors();

  useEffect(() => {
    setErr(null);
    dashboardsApi.overview(carId, timeRange).then(setData).catch((e) => setErr(String(e)));
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  if (err) return <div class="tm-card p-4 text-xs text-red-400">{err}</div>;
  if (!data) return <div class="tm-card p-6 text-center text-xs">Loading Overview…</div>;

  const uLen = settings.unit_of_length;
  const uTemp = settings.unit_of_temperature;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-3 lg:grid-cols-6 gap-3">
        <GaugePanel title="State of Charge" value={data.battery_level} max={100} unit="%" color="#73bf69" height={155} />
        <StatPanel
          title="Usable Battery Level"
          value={data.usable_battery_level != null ? `${data.usable_battery_level}%` : '—'}
          color="#73bf69"
        />
        <StatPanel title={`Range (${settings.preferred_range})`} value={fmtLen(data.range_km, uLen, 1)} />
        <StatPanel title="Est. Range" value={fmtLen(data.est_range_km, uLen, 1)} />
        <StatPanel title="Odometer" value={fmtLen(data.odometer_km, uLen, 0)} />
        <StatPanel title="Firmware" value={data.firmware?.split(' ')[0] || '—'} color="var(--tm-link)" />
      </div>

      <div class="grid grid-cols-2 sm:grid-cols-4 lg:grid-cols-7 gap-3">
        <StatPanel title="Outside Temp" value={fmtTemp(data.outside_temp, uTemp)} color="#fade2a" />
        <StatPanel title="Inside Temp" value={fmtTemp(data.inside_temp, uTemp)} color="#ff9830" />
        <StatPanel title="Climate Setting" value={fmtTemp(data.driver_temp_setting, uTemp)} />
        <StatPanel title="Distance (Range)" value={fmtLen(data.total_distance_km, uLen, 1)} color="#5794f2" />
        <StatPanel
          title="Consumption (Net)"
          value={data.consumption_net_wh_km != null ? `${data.consumption_net_wh_km.toFixed(0)} Wh/km` : '—'}
        />
        <StatPanel
          title="Consumption (Gross)"
          value={data.consumption_gross_wh_km != null ? `${data.consumption_gross_wh_km.toFixed(0)} Wh/km` : '—'}
        />
        <StatPanel
          title="Latest Charger"
          value={data.charger_power != null ? `${data.charger_power} kW` : '—'}
          sub={data.ac_voltage != null ? `${data.ac_voltage} V` : undefined}
        />
      </div>

      <StateTimelinePanel title="Vehicle States Timeline" spans={data.state_spans} />

      <div class="gf-panel">
        <div class="gf-panel-title">Charge Level, Range &amp; Temperatures</div>
        <EChart
          height={290}
          option={{
            tooltip: { trigger: 'axis' },
            legend: { textStyle: { color: c.text }, top: 0 },
            grid: { left: 48, right: 56, top: 34, bottom: 28 },
            xAxis: {
              type: 'time',
              axisLabel: { color: c.muted, fontSize: 11 },
              splitLine: { lineStyle: { color: c.grid } },
            },
            yAxis: [
              {
                type: 'value',
                name: 'SoC %',
                min: 0,
                max: 100,
                axisLabel: { color: c.muted, fontSize: 11 },
                splitLine: { lineStyle: { color: c.grid } },
              },
              {
                type: 'value',
                name: `${uLen} / °${uTemp}`,
                axisLabel: { color: c.muted, fontSize: 11 },
                splitLine: { show: false },
              },
            ],
            series: [
              {
                name: 'Battery %',
                type: 'line',
                showSymbol: false,
                smooth: false,
                lineStyle: { color: '#73bf69', width: 2 },
                data: data.charge_level_series.map((p) => [p.ts_ms, p.battery_level]),
              },
              {
                name: 'Usable %',
                type: 'line',
                showSymbol: false,
                lineStyle: { color: '#37872d', width: 1.5, type: 'dashed' },
                data: data.charge_level_series.map((p) => [p.ts_ms, p.usable_battery_level]),
              },
              {
                name: `Range (${uLen})`,
                type: 'line',
                yAxisIndex: 1,
                showSymbol: false,
                lineStyle: { color: '#5794f2', width: 2 },
                data: data.charge_level_series.map((p) => [p.ts_ms, toLen(p.range_km, uLen)]),
              },
              {
                name: `Outside (°${uTemp})`,
                type: 'line',
                yAxisIndex: 1,
                showSymbol: false,
                lineStyle: { color: '#fade2a', width: 1.5 },
                data: data.charge_level_series.map((p) => [p.ts_ms, toTemp(p.outside_temp, uTemp)]),
              },
              {
                name: `Inside (°${uTemp})`,
                type: 'line',
                yAxisIndex: 1,
                showSymbol: false,
                lineStyle: { color: '#ff9830', width: 1.5 },
                data: data.charge_level_series.map((p) => [p.ts_ms, toTemp(p.inside_temp, uTemp)]),
              },
            ],
          }}
        />
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Charging Details (Power / Voltage / Current)</div>
        <EChart
          height={250}
          option={{
            tooltip: { trigger: 'axis' },
            legend: { textStyle: { color: c.text }, top: 0 },
            grid: { left: 48, right: 56, top: 34, bottom: 28 },
            xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 11 } },
            yAxis: [
              { type: 'value', name: 'kW / A', axisLabel: { color: c.muted, fontSize: 11 }, splitLine: { lineStyle: { color: c.grid } } },
              { type: 'value', name: 'V', axisLabel: { color: c.muted, fontSize: 11 }, splitLine: { show: false } },
            ],
            series: [
              {
                name: 'Power (kW)',
                type: 'line',
                showSymbol: false,
                lineStyle: { color: '#73bf69', width: 2 },
                areaStyle: { color: 'rgba(115,191,105,0.12)' },
                data: data.charging_details_series.map((p) => [p.ts_ms, p.charger_power]),
              },
              {
                name: 'Current (A)',
                type: 'line',
                showSymbol: false,
                lineStyle: { color: '#ff9830', width: 1.5 },
                data: data.charging_details_series.map((p) => [p.ts_ms, p.charger_actual_current]),
              },
              {
                name: 'Voltage (V)',
                type: 'line',
                yAxisIndex: 1,
                showSymbol: false,
                lineStyle: { color: '#5794f2', width: 1.5 },
                data: data.charging_details_series.map((p) => [p.ts_ms, p.charger_voltage]),
              },
            ],
          }}
        />
      </div>
    </div>
  );
}

export function StatesDashboardView({ carId, timeRange }: CommonProps) {
  const [data, setData] = useState<StatesDashboard | null>(null);
  const [dayDate, setDayDate] = useState(() => new Date().toISOString().slice(0, 10));
  const [dayTl, setDayTl] = useState<DayTimeline | null>(null);
  const c = useThemeColors();

  useEffect(() => {
    dashboardsApi.states(carId, timeRange).then(setData).catch(() => {});
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  useEffect(() => {
    fetchTimeline(carId, dayDate).then(setDayTl).catch(() => {});
  }, [carId, dayDate]);

  if (!data) return <div class="tm-card p-6 text-center text-xs">Loading States…</div>;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-4 gap-3">
        <StatPanel title="Current State" value={data.current_state || '—'} color="var(--tm-green)" />
        <StatPanel title="Last State Change" value={data.last_change ? data.last_change.slice(0, 19).replace('T', ' ') : '—'} />
        <StatPanel title="Parked / Asleep Share" value={`${data.parked_pct.toFixed(1)}%`} color="#5794f2" />
        <StatPanel title="Wakeups on Selected Day" value={dayTl ? String(dayTl.wakeup_count) : '—'} color="#fade2a" />
      </div>

      <StateTimelinePanel title="States Timeline" spans={data.spans} />

      <div class="grid lg:grid-cols-2 gap-4">
        <div class="gf-panel">
          <div class="gf-panel-title">State Duration Breakdown</div>
          <EChart
            height={260}
            option={{
              tooltip: { trigger: 'item', formatter: '{b}: {c} min ({d}%)' },
              legend: { orient: 'vertical', left: 4, top: 'center', textStyle: { color: c.text, fontSize: 11 } },
              series: [
                {
                  type: 'pie',
                  radius: ['42%', '74%'],
                  center: ['64%', '50%'],
                  label: { show: false },
                  data: data.breakdown.map((b) => ({ name: b.state, value: Number(b.duration_min.toFixed(1)) })),
                },
              ],
            }}
          />
        </div>

        <div class="gf-panel table-wrap">
          <div class="gf-panel-title">Total Time in State</div>
          <table class="tm-table text-xs">
            <thead>
              <tr>
                <th>State</th>
                <th>Duration</th>
                <th class="text-right">Share</th>
              </tr>
            </thead>
            <tbody>
              {data.breakdown.map((b) => (
                <tr key={b.state} class="is-hoverable">
                  <td class="font-medium capitalize">{b.state}</td>
                  <td class="font-mono">{(b.duration_min / 60).toFixed(1)} h ({b.duration_min.toFixed(0)} m)</td>
                  <td class="text-right font-mono">{b.pct.toFixed(1)}%</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>

      <div class="gf-panel space-y-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <span class="gf-panel-title m-0">24h Day Wakeup &amp; Activity Ribbon</span>
          <input
            type="date"
            class="tm-input py-1 px-2 text-xs"
            value={dayDate}
            onInput={(e) => setDayDate((e.target as HTMLInputElement).value)}
          />
        </div>
        {dayTl && (
          <>
            <div class="w-full h-7 rounded overflow-hidden flex border" style={{ borderColor: 'var(--tm-border)' }}>
              {dayTl.segments.map((seg, idx) => (
                <div
                  key={idx}
                  style={{
                    width: `${Math.max(0.2, (seg.duration_min / 1440) * 100)}%`,
                    background:
                      seg.kind === 'driving'
                        ? '#ff9830'
                        : seg.kind === 'charging'
                        ? '#f2495c'
                        : seg.kind === 'asleep'
                        ? '#3274d9'
                        : seg.kind === 'online'
                        ? '#73bf69'
                        : '#8e8e9e',
                  }}
                  title={`${seg.kind}: ${seg.duration_min} min${seg.detail ? ` (${seg.detail})` : ''}`}
                />
              ))}
            </div>
            <div class="flex flex-wrap gap-4 text-xs" style={{ color: 'var(--tm-text-muted)' }}>
              <span>Driving: {dayTl.totals_min.driving}m</span>
              <span>Charging: {dayTl.totals_min.charging}m</span>
              <span>Online: {dayTl.totals_min.online}m</span>
              <span>Asleep: {dayTl.totals_min.asleep}m</span>
              <span>Offline: {dayTl.totals_min.offline}m</span>
              <span>Wakeups: {dayTl.wakeup_count}</span>
            </div>
          </>
        )}
      </div>
    </div>
  );
}

export function ChargeLevelDashboardView({ carId, settings, timeRange }: CommonProps) {
  const [pts, setPts] = useState<OverviewPoint[] | null>(null);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;
  const uTemp = settings.unit_of_temperature;

  useEffect(() => {
    dashboardsApi.chargeLevel(carId, timeRange).then(setPts).catch(() => {});
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  if (!pts) return <div class="tm-card p-6 text-center text-xs">Loading Charge Level…</div>;

  const latest = pts[pts.length - 1];
  const socVals = pts.map((p) => p.battery_level).filter((v): v is number => v != null);
  const minSoc = socVals.length ? Math.min(...socVals) : null;
  const maxSoc = socVals.length ? Math.max(...socVals) : null;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-4 gap-3">
        <StatPanel title="Latest SoC" value={latest?.battery_level != null ? `${latest.battery_level}%` : '—'} color="#73bf69" />
        <StatPanel title="Min SoC (Period)" value={minSoc != null ? `${minSoc}%` : '—'} />
        <StatPanel title="Max SoC (Period)" value={maxSoc != null ? `${maxSoc}%` : '—'} />
        <StatPanel title={`Latest Range (${settings.preferred_range})`} value={fmtLen(latest?.range_km, uLen, 1)} color="#5794f2" />
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Charge Level &amp; Rated/Ideal Range Over Time</div>
        <EChart
          height={320}
          option={{
            tooltip: { trigger: 'axis' },
            legend: { textStyle: { color: c.text }, top: 0 },
            grid: { left: 48, right: 56, top: 34, bottom: 28 },
            xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 11 } },
            yAxis: [
              { type: 'value', name: '%', min: 0, max: 100, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
              { type: 'value', name: uLen, axisLabel: { color: c.muted }, splitLine: { show: false } },
            ],
            series: [
              { name: 'Battery %', type: 'line', showSymbol: false, lineStyle: { color: '#73bf69', width: 2 }, data: pts.map((p) => [p.ts_ms, p.battery_level]) },
              { name: 'Usable %', type: 'line', showSymbol: false, lineStyle: { color: '#37872d', width: 1.5, type: 'dashed' }, data: pts.map((p) => [p.ts_ms, p.usable_battery_level]) },
              { name: `Range (${uLen})`, type: 'line', yAxisIndex: 1, showSymbol: false, lineStyle: { color: '#5794f2', width: 2 }, data: pts.map((p) => [p.ts_ms, toLen(p.range_km, uLen)]) },
            ],
          }}
        />
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Outside &amp; Inside Temperature During Period (°{uTemp})</div>
        <EChart
          height={220}
          option={{
            tooltip: { trigger: 'axis' },
            legend: { textStyle: { color: c.text }, top: 0 },
            grid: { left: 48, right: 20, top: 30, bottom: 28 },
            xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 11 } },
            yAxis: { type: 'value', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
            series: [
              { name: 'Outside', type: 'line', showSymbol: false, lineStyle: { color: '#fade2a', width: 1.5 }, data: pts.map((p) => [p.ts_ms, toTemp(p.outside_temp, uTemp)]) },
              { name: 'Inside', type: 'line', showSymbol: false, lineStyle: { color: '#ff9830', width: 1.5 }, data: pts.map((p) => [p.ts_ms, toTemp(p.inside_temp, uTemp)]) },
            ],
          }}
        />
      </div>
    </div>
  );
}

export function MileageDashboardView({ carId, settings, timeRange }: CommonProps) {
  const [pts, setPts] = useState<MileagePoint[] | null>(null);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;

  useEffect(() => {
    dashboardsApi.mileage(carId, timeRange).then(setPts).catch(() => {});
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  if (!pts) return <div class="tm-card p-6 text-center text-xs">Loading Mileage…</div>;
  const first = pts[0]?.odometer_km;
  const last = pts[pts.length - 1]?.odometer_km;
  const delta = first != null && last != null ? Math.max(0, last - first) : null;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-3 gap-3">
        <StatPanel title="Current Odometer" value={fmtLen(last, uLen, 0)} color="#5794f2" />
        <StatPanel title="Period Start Odometer" value={fmtLen(first, uLen, 0)} />
        <StatPanel title="Period Distance Driven" value={fmtLen(delta, uLen, 1)} color="#73bf69" />
      </div>
      <div class="gf-panel">
        <div class="gf-panel-title">Odometer Growth ({uLen})</div>
        <EChart
          height={340}
          option={{
            tooltip: { trigger: 'axis' },
            grid: { left: 64, right: 20, top: 20, bottom: 30 },
            xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 11 } },
            yAxis: { type: 'value', scale: true, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
            series: [
              {
                name: 'Odometer',
                type: 'line',
                showSymbol: false,
                lineStyle: { color: '#5794f2', width: 2 },
                areaStyle: { color: 'rgba(87,148,242,0.12)' },
                data: pts.map((p) => [p.ts_ms, toLen(p.odometer_km, uLen)]),
              },
            ],
          }}
        />
      </div>
    </div>
  );
}

export function ProjectedRangeDashboardView({ carId, settings, timeRange }: CommonProps) {
  const [pts, setPts] = useState<ProjectedRangePoint[] | null>(null);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;

  useEffect(() => {
    dashboardsApi.projectedRange(carId, timeRange).then(setPts).catch(() => {});
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  if (!pts) return <div class="tm-card p-6 text-center text-xs">Loading Projected Range…</div>;
  const valid = pts.filter((p) => p.projected_100_km != null);
  const latest = valid[valid.length - 1];
  const avg = valid.length ? valid.reduce((a, b) => a + (b.projected_100_km || 0), 0) / valid.length : null;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-3 gap-3">
        <StatPanel title="Latest Projected Range (100%)" value={fmtLen(latest?.projected_100_km, uLen, 1)} color="#73bf69" />
        <StatPanel title="Average Projected Range (100%)" value={fmtLen(avg, uLen, 1)} color="#5794f2" />
        <StatPanel title="Samples Collected" value={String(valid.length)} />
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Projected 100% Range Over Time ({uLen})</div>
        <EChart
          height={280}
          option={{
            tooltip: { trigger: 'axis' },
            grid: { left: 56, right: 20, top: 20, bottom: 28 },
            xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 11 } },
            yAxis: { type: 'value', scale: true, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
            series: [
              {
                name: 'Projected 100%',
                type: 'line',
                showSymbol: false,
                lineStyle: { color: '#73bf69', width: 2 },
                data: valid.map((p) => [p.ts_ms, toLen(p.projected_100_km, uLen)]),
              },
            ],
          }}
        />
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Projected 100% Range vs Odometer ({uLen})</div>
        <EChart
          height={260}
          option={{
            tooltip: {
              trigger: 'item',
              formatter: (p: any) =>
                `Odo: ${p.data[0]} ${uLen}<br/>100% Range: ${p.data[1]} ${uLen}`,
            },
            grid: { left: 56, right: 20, top: 20, bottom: 28 },
            xAxis: { type: 'value', scale: true, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
            yAxis: { type: 'value', scale: true, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
            series: [
              {
                type: 'scatter',
                symbolSize: 6,
                itemStyle: { color: '#5794f2', opacity: 0.75 },
                data: valid
                  .filter((p) => p.odometer_km != null)
                  .map((p) => [toLen(p.odometer_km, uLen), toLen(p.projected_100_km, uLen)]),
              },
            ],
          }}
        />
      </div>
    </div>
  );
}

export function TemperaturesDashboardView({ carId, settings, timeRange }: CommonProps) {
  const [data, setData] = useState<TemperaturesDashboard | null>(null);
  const c = useThemeColors();
  const uTemp = settings.unit_of_temperature;

  useEffect(() => {
    dashboardsApi.temperatures(carId, timeRange).then(setData).catch(() => {});
  }, [carId, timeRange.range, timeRange.from, timeRange.to]);

  if (!data) return <div class="tm-card p-6 text-center text-xs">Loading Temperatures…</div>;

  return (
    <div class="space-y-4">
      <div class="grid grid-cols-2 sm:grid-cols-4 gap-3">
        <StatPanel title="Min Outside Temp" value={fmtTemp(data.outside_min, uTemp)} color="#5794f2" />
        <StatPanel title="Max Outside Temp" value={fmtTemp(data.outside_max, uTemp)} color="#fade2a" />
        <StatPanel title="Min Inside Temp" value={fmtTemp(data.inside_min, uTemp)} color="#73bf69" />
        <StatPanel title="Max Inside Temp" value={fmtTemp(data.inside_max, uTemp)} color="#ff9830" />
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Outside &amp; Inside Temperature History (°{uTemp})</div>
        <EChart
          height={270}
          option={{
            tooltip: { trigger: 'axis' },
            legend: { textStyle: { color: c.text }, top: 0 },
            grid: { left: 48, right: 20, top: 32, bottom: 28 },
            xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 11 } },
            yAxis: { type: 'value', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
            series: [
              { name: 'Outside', type: 'line', showSymbol: false, lineStyle: { color: '#fade2a', width: 1.5 }, data: data.series.map((p) => [p.ts_ms, toTemp(p.outside_temp, uTemp)]) },
              { name: 'Inside', type: 'line', showSymbol: false, lineStyle: { color: '#ff9830', width: 1.5 }, data: data.series.map((p) => [p.ts_ms, toTemp(p.inside_temp, uTemp)]) },
              { name: 'Charging Outside', type: 'scatter', symbolSize: 5, itemStyle: { color: '#73bf69' }, data: data.charging_outside.map((p) => [p.ts_ms, toTemp(p.outside_temp, uTemp)]) },
            ],
          }}
        />
      </div>

      <div class="gf-panel">
        <div class="gf-panel-title">Daily Outside Temperature Spread (Min / P15 / Median / P85 / Max)</div>
        <EChart
          height={280}
          option={{
            tooltip: { trigger: 'axis' },
            legend: { textStyle: { color: c.text }, top: 0 },
            grid: { left: 48, right: 20, top: 32, bottom: 28 },
            xAxis: {
              type: 'category',
              data: data.daily_candlestick.map((d) => d.day),
              axisLabel: { color: c.muted, fontSize: 10 },
            },
            yAxis: { type: 'value', scale: true, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
            series: [
              {
                name: 'P15-P85 / Min-Max',
                type: 'candlestick',
                itemStyle: { color: '#5794f2', color0: '#5794f2', borderColor: '#fade2a', borderColor0: '#fade2a' },
                data: data.daily_candlestick.map((d) => [
                  toTemp(d.p15_c, uTemp),
                  toTemp(d.p85_c, uTemp),
                  toTemp(d.min_c, uTemp),
                  toTemp(d.max_c, uTemp),
                ]),
              },
              {
                name: 'Median',
                type: 'line',
                showSymbol: false,
                lineStyle: { color: '#ff9830', width: 2 },
                data: data.daily_candlestick.map((d) => toTemp(d.median_c, uTemp)),
              },
            ],
          }}
        />
      </div>
    </div>
  );
}
