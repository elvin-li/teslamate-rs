import { useEffect, useMemo, useState } from 'preact/hooks';
import type uPlot from 'uplot';
import {
  api,
  ColumnarChargeTelemetry,
  ColumnarDriveTelemetry,
  DriveSpeedBandsResponse,
  fetchDriveSpeedBands,
  fetchFootprint,
  fetchFrequentPlaces,
  fetchMonthlyReport,
  fmtLen,
  fmtPress,
  fmtTemp,
  FootprintResponse,
  FrequentPlace,
  GlobalSettings,
  MonthlyReport,
} from '../../lib/api';
import { UPlotChart } from '../../components/UPlotChart';
import { OsmMap, StatPanel } from '../../components/GrafanaWidgets';
import { TpmsChassisWidget } from '../../components/TeslaIcons';
import { Lang, t } from '../../lib/i18n';

function useThemeColors() {
  const readDark = () =>
    typeof document === 'undefined' ||
    document.documentElement.getAttribute('data-theme') !== 'light';
  const [isDark, setIsDark] = useState(readDark);
  useEffect(() => {
    const obs = new MutationObserver(() => setIsDark(readDark()));
    obs.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ['data-theme', 'data-style-theme'],
    });
    return () => obs.disconnect();
  }, []);
  return {
    isDark,
    text: isDark ? '#ccccdc' : '#24292e',
    muted: isDark ? '#9295a6' : '#6b7280',
    grid: isDark ? 'rgba(204,204,220,0.12)' : 'rgba(36,41,46,0.1)',
  };
}

const toLen = (km: number | null | undefined, u: 'km' | 'mi') =>
  km == null ? null : Number((u === 'mi' ? km / 1.60934 : km).toFixed(2));

const toTemp = (c: number | null | undefined, u: 'C' | 'F') =>
  c == null ? null : Number((u === 'F' ? (c * 9) / 5 + 32 : c).toFixed(1));

function LazyEChartBlock({ option, height }: { option: any; height: number }) {
  const [Mod, setMod] = useState<any>(null);
  useEffect(() => {
    let alive = true;
    import('../../components/EChart').then((m) => {
      if (alive) setMod(() => m.EChart);
    });
    return () => {
      alive = false;
    };
  }, []);
  if (!Mod) {
    return (
      <div style={{ height: `${height}px` }} class="is-size-7 has-text-grey has-text-centered py-5">
        …
      </div>
    );
  }
  return <Mod option={option} height={height} />;
}

export function DriveDetailPanel({
  driveId,
  settings,
  lang = 'en',
  onClose,
}: {
  driveId: number;
  settings: GlobalSettings;
  lang?: Lang;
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
        { label: lang === 'zh' ? `车速 (${uLen}/h)` : `Speed (${uLen}/h)`, scale: 'spd', stroke: '#5794f2', width: 2 },
        { label: lang === 'zh' ? '功率 (kW)' : 'Power (kW)', scale: 'pwr', stroke: '#ff9830', width: 1.5 },
        { label: lang === 'zh' ? '电量 (%)' : 'SoC (%)', scale: 'soc', stroke: '#73bf69', width: 1.5 },
        { label: lang === 'zh' ? '海拔 (m)' : 'Elevation (m)', scale: 'elev', stroke: '#b877d9', width: 1.2 },
      ],
    }),
    [c.muted, c.grid, uLen]
  );

  if (!detail) {
    return (
      <div class="box has-text-centered py-6 is-size-7 has-text-grey">
        {t(lang, 'detail.loading_drive', { id: driveId })}
      </div>
    );
  }

  const poly = detail.lat
    .map((la, i) => [la, detail.lon[i]] as [number, number])
    .filter(([la, lo]) => Number.isFinite(la) && Number.isFinite(lo));

  const hoverIdx =
    cursorIdx != null && cursorIdx >= 0 && cursorIdx < poly.length ? cursorIdx : null;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1rem' }}>
      <div class="box py-3 px-4 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-0" style={{ gap: '0.5rem' }}>
        <div>
          <h2 class="title is-5 mb-1">{t(lang, 'detail.drive_title', { id: detail.drive_id })}</h2>
          <p class="is-size-7 has-text-grey">
            {detail.ts.length.toLocaleString()} {lang === 'zh' ? '个轨迹采样点' : 'telemetry points'}
            {detail.start_km != null && detail.end_km != null
              ? ` · ${fmtLen(detail.start_km, uLen, 0)} → ${fmtLen(detail.end_km, uLen, 0)}`
              : ''}
          </p>
        </div>
        {onClose && (
          <button type="button" class="button is-small" onClick={onClose}>
            {t(lang, 'detail.back')}
          </button>
        )}
      </div>

      <div class="columns is-multiline mb-0">
        <div class="column is-3-desktop is-6-mobile"><StatPanel title={t(lang, 'report.distance')} value={fmtLen(detail.distance_km, uLen, 2)} color="#5794f2" /></div>
        <div class="column is-3-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '耗时' : 'Duration'} value={detail.duration_min != null ? `${detail.duration_min} min` : '—'} /></div>
        <div class="column is-3-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '均速 / 极速' : 'Avg / Max Speed'} value={`${detail.avg_speed_kmh != null ? toLen(detail.avg_speed_kmh, uLen) : '—'} / ${detail.speed_max != null ? toLen(detail.speed_max, uLen) : '—'} ${uLen}/h`} color="#ff9830" /></div>
        <div class="column is-3-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '消耗 / 动能回收' : 'Consumed / Regen'} value={`${detail.energy_consumed_kwh?.toFixed(2) ?? '—'} / ${detail.energy_recovered_kwh?.toFixed(2) ?? '—'} kWh`} color="#73bf69" /></div>
      </div>

      {hoverIdx != null && (
        <div class="notification is-link is-light py-2 px-3 is-size-7 is-tabular mb-0">
          {new Date(detail.ts[hoverIdx]).toLocaleTimeString()} · {lang === 'zh' ? '车速' : 'Speed'}:{' '}
          {toLen(detail.speed[hoverIdx], uLen) ?? '—'} {uLen}/h · {lang === 'zh' ? '功率' : 'Power'}:{' '}
          {detail.power[hoverIdx] ?? '—'} kW · {lang === 'zh' ? '电量' : 'SoC'}: {detail.soc[hoverIdx] ?? '—'}% ·{' '}
          {lang === 'zh' ? '海拔' : 'Elev'}: {detail.elev[hoverIdx] ?? '—'} m · {lang === 'zh' ? '车外' : 'Outside'}:{' '}
          {fmtTemp(detail.outside_temp[hoverIdx], uTemp)}
        </div>
      )}

      <div class="columns mb-0">
        <div class="column is-5">
          <div class="box p-0" style={{ overflow: 'hidden' }}>
            <OsmMap
              center={poly[0]}
              polyline={poly}
              cursorCoord={hoverIdx != null ? poly[hoverIdx] : null}
              height={325}
              showGcjToggle
            />
          </div>
        </div>
        <div class="column is-7">
          <div class="gf-panel">
            <div class="gf-panel-title">{t(lang, 'detail.chart_title')}</div>
            <UPlotChart options={uplotOpts} data={uplotData} height={280} onCursorIdx={setCursorIdx} />
          </div>
        </div>
      </div>

      <div class="columns mb-0">
        <div class="column is-4">
          <div class="gf-panel">
            <div class="gf-panel-title">
              {lang === 'zh' ? `车内外温度 (°${uTemp})` : `Outside & Inside Temp (°${uTemp})`}
            </div>
            <LazyEChartBlock
              height={200}
              option={{
                tooltip: { trigger: 'axis' },
                legend: { textStyle: { color: c.text }, top: 0 },
                grid: { left: 40, right: 16, top: 28, bottom: 26 },
                xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 10 } },
                yAxis: { type: 'value', scale: true, axisLabel: { color: c.muted, fontSize: 10 }, splitLine: { lineStyle: { color: c.grid } } },
                series: [
                  { name: lang === 'zh' ? '车外' : 'Outside', type: 'line', connectNulls: true, showSymbol: false, lineStyle: { color: '#fade2a' }, data: detail.ts.map((t, i) => [t, toTemp(detail.outside_temp[i], uTemp)]) },
                  { name: lang === 'zh' ? '车内' : 'Inside', type: 'line', connectNulls: true, showSymbol: false, lineStyle: { color: '#ff9830' }, data: detail.ts.map((t, i) => [t, toTemp(detail.inside_temp[i], uTemp)]) },
                ],
              }}
            />
          </div>
        </div>

        <div class="column is-4">
          <div class="gf-panel">
            <div class="gf-panel-title">
              {lang === 'zh' ? `四轮胎压 (${uPress})` : `TPMS Tire Pressure (${uPress})`}
            </div>
            <LazyEChartBlock
              height={200}
              option={{
                tooltip: { trigger: 'axis' },
                legend: { textStyle: { color: c.text }, top: 0 },
                grid: { left: 42, right: 16, top: 28, bottom: 26 },
                xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 10 } },
                yAxis: { type: 'value', scale: true, axisLabel: { color: c.muted, fontSize: 10 }, splitLine: { lineStyle: { color: c.grid } } },
                series: (['fl', 'fr', 'rl', 'rr'] as const).map((pos, idx) => ({
                  name: pos.toUpperCase(),
                  type: 'line',
                  connectNulls: true,
                  showSymbol: true,
                  symbolSize: 4,
                  lineStyle: { color: ['#5794f2', '#73bf69', '#fade2a', '#ff9830'][idx] },
                  data: detail.ts.map((t, i) => {
                    const bar = (detail as any)[`tpms_${pos}`][i];
                    return [t, bar == null ? null : Number((uPress === 'psi' ? bar * 14.50377 : bar).toFixed(2))];
                  }),
                })),
              }}
            />
          </div>
        </div>

        <div class="column is-4">
          <div class="gf-panel gf-table-wrap">
            <div class="gf-panel-title">
              {lang === 'zh' ? '分速度区间能耗分布' : 'Speed Bands & Consumption'}
            </div>
            {!bands || bands.bands.length === 0 ? (
              <div class="is-size-7 has-text-grey has-text-centered py-5">{t(lang, 'common.no_data')}</div>
            ) : (
              <table class="table is-narrow is-fullwidth is-size-7">
                <thead>
                  <tr>
                    <th>{lang === 'zh' ? '速度区间' : 'Band'}</th>
                    <th>{lang === 'zh' ? '里程' : 'Dist'}</th>
                    <th>Wh/km</th>
                  </tr>
                </thead>
                <tbody>
                  {bands.bands.map((b) => (
                    <tr key={b.band}>
                      <td>{b.band}</td>
                      <td class="is-tabular">{fmtLen(b.distance_km, uLen, 1)} ({b.distance_pct.toFixed(0)}%)</td>
                      <td class="is-tabular">{b.wh_per_km != null ? b.wh_per_km.toFixed(0) : '—'}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
        </div>
      </div>

      <div class="box py-3 px-4 is-flex is-flex-wrap-wrap is-align-items-center is-justify-content-space-between is-size-7 is-tabular" style={{ gap: '0.75rem' }}>
        <div class="is-flex is-align-items-center" style={{ gap: '0.75rem' }}>
          <span class="has-text-weight-semibold">{t(lang, 'home.tire_pressure')}</span>
          <TpmsChassisWidget
            fl={detail.tpms_fl.filter((v): v is number => v != null).pop()}
            fr={detail.tpms_fr.filter((v): v is number => v != null).pop()}
            rl={detail.tpms_rl.filter((v): v is number => v != null).pop()}
            rr={detail.tpms_rr.filter((v): v is number => v != null).pop()}
            unit={uPress}
            lang={lang}
            compact
          />
        </div>
        <div class="has-text-grey">
          {lang === 'zh' ? '峰值功率 / 动能回收' : 'Peak / Regen'}: {detail.power_max ?? '—'}/{detail.power_min ?? '—'} kW ·{' '}
          {lang === 'zh' ? '累计爬升 / 下降' : 'Elevation'}: ↑{detail.ascent ?? 0}m ↓{detail.descent ?? 0}m
        </div>
      </div>
    </div>
  );
}

export function ChargeDetailPanel({
  chargeId,
  settings,
  lang = 'en',
  onClose,
}: {
  chargeId: number;
  settings: GlobalSettings;
  lang?: Lang;
  onClose?: () => void;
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
    api
      .chargeCurve(chargeId)
      .then((res) => {
        setCurve(res);
        setCostVal(res.cost != null ? String(res.cost) : '');
      })
      .catch(() => {});
  }, [chargeId]);

  if (!curve) {
    return (
      <div class="box has-text-centered py-6 is-size-7 has-text-grey">
        {t(lang, 'detail.loading_charge', { id: chargeId })}
      </div>
    );
  }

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
      const res = await api.patchChargeCost(
        chargeId,
        costMode === 'total' ? { cost: num } : { cost_per_kwh: num }
      );
      setCurve((prev) => (prev ? { ...prev, cost: res.cost } : prev));
      setMsg(`Saved cost: ${res.cost.toFixed(2)}`);
    } catch (er: any) {
      setMsg(er?.message || String(er));
    } finally {
      setSaving(false);
    }
  }

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1rem' }}>
      <div class="box py-3 px-4 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-0" style={{ gap: '0.5rem' }}>
        <div>
          <h2 class="title is-5 mb-1">
            {t(lang, 'detail.charge_title', { id: curve.charge_id })} {curve.location ? `· ${curve.location}` : ''}
          </h2>
          <p class="is-size-7 has-text-grey">
            {curve.ts.length} {lang === 'zh' ? '个采样点' : 'samples'} · {fmtTemp(curve.outside_temp_avg, uTemp)}
          </p>
        </div>
        {onClose && (
          <button type="button" class="button is-small" onClick={onClose}>
            {t(lang, 'detail.back')}
          </button>
        )}
      </div>

      <div class="columns is-multiline mb-0">
        <div class="column is-2-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '充电时长' : 'Duration'} value={curve.duration_min != null ? `${curve.duration_min} min` : '—'} /></div>
        <div class="column is-2-desktop is-6-mobile"><StatPanel title={t(lang, 'report.added')} value={curve.charge_energy_added != null ? `${curve.charge_energy_added.toFixed(2)} kWh` : '—'} color="#73bf69" /></div>
        <div class="column is-2-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '消耗电量' : 'Used'} value={curve.charge_energy_used != null ? `${curve.charge_energy_used.toFixed(2)} kWh` : '—'} /></div>
        <div class="column is-2-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '充电效率' : 'Efficiency'} value={effPct != null ? `${effPct.toFixed(1)}%` : '—'} color="#5794f2" /></div>
        <div class="column is-2-desktop is-6-mobile"><StatPanel title="SoC" value={`${curve.start_battery_level ?? '?'}% → ${curve.end_battery_level ?? '?'}%`} sub={curve.avg_power_kw != null ? `${lang === 'zh' ? '均值' : 'Avg'} ${curve.avg_power_kw.toFixed(1)} kW` : undefined} /></div>
        <div class="column is-2-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '续航增量' : 'Range Δ'} value={settings.preferred_range === 'rated' ? `${fmtLen(curve.start_rated_range_km, uLen, 0)} → ${fmtLen(curve.end_rated_range_km, uLen, 0)}` : `${fmtLen(curve.start_ideal_range_km, uLen, 0)} → ${fmtLen(curve.end_ideal_range_km, uLen, 0)}`} /></div>
      </div>

      <div class="columns mb-0">
        <div class="column is-5">
          <form class="box" onSubmit={saveCost}>
            <h3 class="title is-6 mb-2">
              {t(lang, 'detail.edit_cost')} ({curve.cost != null ? curve.cost.toFixed(2) : '—'})
            </h3>
            <div class="field has-addons mb-2">
              <div class="control">
                <div class="select is-small">
                  <select
                    value={costMode}
                    onChange={(e) => setCostMode((e.target as HTMLSelectElement).value as 'total' | 'per_kwh')}
                  >
                    <option value="total">{t(lang, 'detail.cost_total')}</option>
                    <option value="per_kwh">{lang === 'zh' ? '度电单价' : 'Per kWh Rate'}</option>
                  </select>
                </div>
              </div>
              <div class="control is-expanded">
                <input
                  type="number"
                  step="any"
                  class="input is-small is-tabular"
                  value={costVal}
                  onInput={(e) => setCostVal((e.target as HTMLInputElement).value)}
                />
              </div>
              <div class="control">
                <button type="submit" disabled={saving} class="button is-small is-link">
                  {t(lang, 'detail.save_cost')}
                </button>
              </div>
            </div>
            {msg && <p class="is-size-7 has-text-success">{msg}</p>}
          </form>

          {curve.latitude != null && curve.longitude != null && (
            <div class="box p-0" style={{ overflow: 'hidden' }}>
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

        <div class="column is-7">
          <div class="gf-panel">
            <div class="gf-panel-title">{t(lang, 'detail.charge_curve_title')}</div>
            <LazyEChartBlock
              height={280}
              option={{
                tooltip: { trigger: 'axis' },
                legend: { textStyle: { color: c.text }, top: 0 },
                grid: { left: 46, right: 48, top: 32, bottom: 26 },
                xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 10 } },
                yAxis: [
                  { type: 'value', name: 'kW / A / %', axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
                  { type: 'value', name: 'V', axisLabel: { color: c.muted }, splitLine: { show: false } },
                ],
                series: [
                  { name: lang === 'zh' ? '功率 (kW)' : 'Power (kW)', type: 'line', showSymbol: false, lineStyle: { color: '#73bf69', width: 2 }, areaStyle: { color: 'rgba(115,191,105,0.12)' }, data: curve.ts.map((t, i) => [t, curve.power[i]]) },
                  { name: lang === 'zh' ? '电流 (A)' : 'Current (A)', type: 'line', showSymbol: false, lineStyle: { color: '#ff9830', width: 1.5 }, data: curve.ts.map((t, i) => [t, curve.current[i]]) },
                  { name: lang === 'zh' ? '电量 (%)' : 'SoC %', type: 'line', showSymbol: false, lineStyle: { color: '#5794f2', width: 1.5 }, data: curve.ts.map((t, i) => [t, curve.soc[i]]) },
                  { name: lang === 'zh' ? '电压 (V)' : 'Voltage (V)', type: 'line', yAxisIndex: 1, showSymbol: false, lineStyle: { color: '#fade2a', width: 1.2 }, data: curve.ts.map((t, i) => [t, curve.voltage[i]]) },
                ],
              }}
            />
          </div>
        </div>
      </div>
    </div>
  );
}

export function MonthlyReportDashboardView({ carId, settings, lang = 'en' }: { carId: number; settings: GlobalSettings; lang?: Lang }) {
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
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1rem', maxWidth: '100%', overflowX: 'hidden' }}>
      <div class="box py-2 px-4 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-0" style={{ gap: '0.5rem' }}>
        <span class="has-text-weight-semibold">{t(lang, 'report.title')}</span>
        <input
          type="month"
          class="input is-small"
          style={{ width: '160px' }}
          value={month}
          onInput={(e) => setMonth((e.target as HTMLInputElement).value)}
        />
      </div>

      {rep && (
        <>
          <div class="columns is-multiline mb-0" style={{ marginLeft: 0, marginRight: 0 }}>
            <div class="column is-2-desktop is-6-mobile" style={{ minWidth: 0 }}><StatPanel title={t(lang, 'report.distance')} value={fmtLen(rep.overview.distance_km, uLen, 1)} color="#5794f2" /></div>
            <div class="column is-2-desktop is-6-mobile" style={{ minWidth: 0 }}><StatPanel title={t(lang, 'report.drives')} value={`${rep.overview.drive_count} (${Math.round(rep.overview.drive_duration_min / 60)}h)`} /></div>
            <div class="column is-2-desktop is-6-mobile" style={{ minWidth: 0 }}><StatPanel title={t(lang, 'report.energy')} value={`${rep.overview.efficiency_wh_km.toFixed(0)} Wh/km`} color="#73bf69" /></div>
            <div class="column is-2-desktop is-6-mobile" style={{ minWidth: 0 }}><StatPanel title={t(lang, 'report.added')} value={`${rep.overview.energy_added_kwh.toFixed(1)} kWh`} /></div>
            <div class="column is-2-desktop is-6-mobile" style={{ minWidth: 0 }}><StatPanel title={t(lang, 'report.cost')} value={rep.overview.total_cost.toFixed(2)} color="#fade2a" /></div>
            <div class="column is-2-desktop is-6-mobile" style={{ minWidth: 0 }}><StatPanel title={lang === 'zh' ? '最快超充峰值' : 'Fastest Charge'} value={rep.records.fastest_charge_kw != null ? `${rep.records.fastest_charge_kw} kW` : '—'} /></div>
          </div>

          <div class="columns mb-0" style={{ marginLeft: 0, marginRight: 0 }}>
            <div class="column is-6" style={{ minWidth: 0 }}>
              <div class="gf-panel">
                <div class="gf-panel-title">
                  {lang === 'zh' ? `每日里程与充入电量 (${month})` : `Daily Distance & Charging (${month})`}
                </div>
                <LazyEChartBlock
                  height={230}
                  option={{
                    tooltip: { trigger: 'axis' },
                    legend: { textStyle: { color: c.text }, top: 0 },
                    grid: { left: 44, right: 44, top: 28, bottom: 24 },
                    xAxis: { type: 'category', data: rep.daily.map((d) => d.date.slice(8)), axisLabel: { color: c.muted, fontSize: 10 } },
                    yAxis: [
                      { type: 'value', name: uLen, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
                      { type: 'value', name: 'kWh', axisLabel: { color: c.muted }, splitLine: { show: false } },
                    ],
                    series: [
                      { name: lang === 'zh' ? `里程 (${uLen})` : `Dist (${uLen})`, type: 'bar', itemStyle: { color: '#5794f2' }, data: rep.daily.map((d) => Number((uLen === 'mi' ? d.distance_km / 1.60934 : d.distance_km).toFixed(1))) },
                      { name: lang === 'zh' ? '充入 kWh' : 'Added kWh', type: 'line', yAxisIndex: 1, lineStyle: { color: '#73bf69' }, data: rep.daily.map((d) => Number(d.energy_added_kwh.toFixed(1))) },
                    ],
                  }}
                />
              </div>
            </div>
            <div class="column is-6" style={{ minWidth: 0 }}>
              <div class="gf-panel">
                <div class="gf-panel-title">{lang === 'zh' ? '近 12 个月趋势' : '12-Month Trend'}</div>
                <LazyEChartBlock
                  height={230}
                  option={{
                    tooltip: { trigger: 'axis' },
                    legend: { textStyle: { color: c.text }, top: 0 },
                    grid: { left: 44, right: 44, top: 28, bottom: 24 },
                    xAxis: { type: 'category', data: rep.trends_12m.map((m) => m.month), axisLabel: { color: c.muted, fontSize: 10 } },
                    yAxis: [
                      { type: 'value', name: uLen, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
                      { type: 'value', name: 'Wh/km', axisLabel: { color: c.muted }, splitLine: { show: false } },
                    ],
                    series: [
                      { name: lang === 'zh' ? `里程 (${uLen})` : `Dist (${uLen})`, type: 'bar', itemStyle: { color: '#5794f2' }, data: rep.trends_12m.map((m) => Number((uLen === 'mi' ? m.distance_km / 1.60934 : m.distance_km).toFixed(0))) },
                      { name: 'Wh/km', type: 'line', yAxisIndex: 1, lineStyle: { color: '#ff9830' }, data: rep.trends_12m.map((m) => Number(m.efficiency_wh_km.toFixed(0))) },
                    ],
                  }}
                />
              </div>
            </div>
          </div>
        </>
      )}

      {fp && (
        <div class="box p-0" style={{ overflow: 'hidden' }}>
          <div class="px-4 py-2 is-size-7 has-text-weight-semibold">
            {lang === 'zh'
              ? `本月出行足迹（${fp.drives_count} 次行程 · ${fp.total_points.toLocaleString()} 个坐标点）`
              : `Month GPS Footprint (${fp.drives_count} drives · ${fp.total_points.toLocaleString()} pts)`}
          </div>
          <OsmMap polylines={fp.segments} height={320} showGcjToggle />
        </div>
      )}

      {places.length > 0 && (
        <div class="box gf-table-wrap">
          <h3 class="title is-6 mb-2">{t(lang, 'report.freq_places')}</h3>
          <table class="table is-narrow is-striped is-fullwidth is-size-7 tm-resp-table">
            <thead>
              <tr>
                <th>{lang === 'zh' ? '地点' : 'Place'}</th>
                <th>{lang === 'zh' ? '到达次数' : 'Arrivals'}</th>
                <th>{lang === 'zh' ? '累计停留' : 'Total Stay'}</th>
                <th>{lang === 'zh' ? '充电次数' : 'Charges'}</th>
                <th>{lang === 'zh' ? '累计充入' : 'Energy'}</th>
              </tr>
            </thead>
            <tbody>
              {places.slice(0, 12).map((p, i) => (
                <tr key={i}>
                  <td>{p.name}</td>
                  <td>{p.arrivals}</td>
                  <td class="is-tabular">{p.total_stay_hours.toFixed(1)} h</td>
                  <td>{p.charge_count}</td>
                  <td class="is-tabular">{p.charge_energy_kwh.toFixed(1)} kWh</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
