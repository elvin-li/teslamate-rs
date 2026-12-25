import { useCallback, useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { LazyEChart } from '../../components/LazyEChart';
import {
  api,
  apiUrl,
  ColumnarChargeTelemetry,
  ColumnarDriveTelemetry,
  DEFAULT_FEATURE_PREFS,
  DriveSpeedBandsResponse,
  FeaturePrefs,
  fetchDriveSpeedBands,
  fetchFootprint,
  fetchMonthlyReport,
  fmtLen,
  fmtPress,
  fmtTemp,
  FootprintResponse,
  FrequentPlace,
  GlobalSettings,
  isAbortError,
  MonthlyReport,
  placesApi,
  weatherApi,
  WeatherPoint,
} from '../../lib/api';
import { findNearestTimestampIndex, simplifyTrackPolyline } from '../../lib/downsample';
import { useThemeColors } from '../../lib/themeStore';
import { OsmMap, StatPanel } from '../../components/GrafanaWidgets';
import { ShareCardModal } from '../../components/ShareCardModal';
import { ShareCardData } from '../../lib/shareCard';
import { TpmsChassisWidget } from '../../components/TeslaIcons';
import { Lang, t } from '../../lib/i18n';

const toLen = (km: number | null | undefined, u: 'km' | 'mi') =>
  km == null ? null : Number((u === 'mi' ? km / 1.609344 : km).toFixed(2));

const toTemp = (c: number | null | undefined, u: 'C' | 'F') =>
  c == null ? null : Number((u === 'F' ? (c * 9) / 5 + 32 : c).toFixed(1));

function formatSpeedBandLabel(band: string, uLen: 'km' | 'mi'): string {
  if (uLen !== 'mi') return band;
  const rangeMatch = /^(\d+)\s*[-–]\s*(\d+)/.exec(band.trim());
  if (rangeMatch) {
    const lo = Math.round(Number(rangeMatch[1]) / 1.609344);
    const hi = Math.round(Number(rangeMatch[2]) / 1.609344);
    return `${lo}-${hi} mph`;
  }
  const plusMatch = /^(?:>=?)?\s*(\d+)\s*\+?/.exec(band.trim());
  if (plusMatch && (band.includes('+') || band.includes('>') || band.includes('≥'))) {
    const lo = Math.round(Number(plusMatch[1]) / 1.609344);
    return `${lo}+ mph`;
  }
  return band.replace(/km\/h/gi, 'mph');
}


export function DriveDetailPanel({
  driveId,
  settings,
  prefs = DEFAULT_FEATURE_PREFS,
  carName = '',
  lang = 'en',
  onClose,
}: {
  driveId: number;
  settings: GlobalSettings;
  prefs?: FeaturePrefs;
  carName?: string;
  lang?: Lang;
  onClose?: () => void;
}) {
  const [detail, setDetail] = useState<ColumnarDriveTelemetry | null>(null);
  const [bands, setBands] = useState<DriveSpeedBandsResponse | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [bandsErr, setBandsErr] = useState<string | null>(null);
  const [retryNonce, setRetryNonce] = useState(0);
  const [cursorTsMs, setCursorTsMs] = useState<number | null>(null);
  const [weather, setWeather] = useState<WeatherPoint | null>(null);
  const [shareOpen, setShareOpen] = useState(false);
  const hoverRafRef = useRef<number | null>(null);
  const pendingTsRef = useRef<number | null>(null);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;
  const uTemp = settings.unit_of_temperature;
  const uPress = settings.unit_of_pressure;

  useEffect(() => {
    const ac = new AbortController();
    setDetail(null);
    setBands(null);
    setErr(null);
    setBandsErr(null);
    setCursorTsMs(null);
    api
      .driveDetail(driveId, ac.signal)
      .then((res) => {
        if (!ac.signal.aborted) setDetail(res);
      })
      .catch((e) => {
        if (ac.signal.aborted || isAbortError(e)) return;
        setErr(e?.message || String(e));
      });
    fetchDriveSpeedBands(driveId, ac.signal)
      .then((res) => {
        if (!ac.signal.aborted) setBands(res);
      })
      .catch((e) => {
        if (ac.signal.aborted || isAbortError(e)) return;
        setBandsErr(e?.message || String(e));
      });
    setWeather(null);
    return () => {
      ac.abort();
    };
  }, [driveId, retryNonce]);

  useEffect(() => {
    if (!detail || !prefs.weather_enabled || !detail.ts.length || !detail.lat.length) return;
    const la = detail.lat.find((x) => Number.isFinite(x));
    const lo = detail.lon.find((x) => Number.isFinite(x));
    if (la == null || lo == null) return;
    const ac = new AbortController();
    weatherApi
      .lookup(la, lo, detail.ts[0], ac.signal)
      .then((w) => {
        if (!ac.signal.aborted) setWeather(w);
      })
      .catch(() => {});
    return () => ac.abort();
  }, [detail, prefs.weather_enabled]);

  useEffect(() => {
    return () => {
      if (hoverRafRef.current != null) {
        cancelAnimationFrame(hoverRafRef.current);
        hoverRafRef.current = null;
      }
    };
  }, []);

  const handleHoverTimeMs = useCallback((tsMs: number | null) => {
    pendingTsRef.current = tsMs;
    if (hoverRafRef.current != null) return;
    hoverRafRef.current = requestAnimationFrame(() => {
      hoverRafRef.current = null;
      setCursorTsMs(pendingTsRef.current);
    });
  }, []);

  const polyData = useMemo(() => {
    if (!detail) {
      return {
        poly: [] as [number, number][],
        displayPoly: [] as [number, number][],
        tsIdxToPolyIdx: [] as number[],
      };
    }
    const poly: [number, number][] = [];
    const tsIdxToPolyIdx: number[] = new Array(detail.lat.length);
    for (let i = 0; i < detail.lat.length; i++) {
      const la = detail.lat[i];
      const lo = detail.lon[i];
      if (Number.isFinite(la) && Number.isFinite(lo)) {
        tsIdxToPolyIdx[i] = poly.length;
        poly.push([la, lo]);
      } else {
        tsIdxToPolyIdx[i] = -1;
      }
    }
    const displayPoly = poly.length > 3000 ? simplifyTrackPolyline(poly, 3000) : poly;
    return { poly, displayPoly, tsIdxToPolyIdx };
  }, [detail]);

  const mainChartOption = useMemo(() => {
    if (!detail) return {};
    return {
      tooltip: { trigger: 'axis', axisPointer: { type: 'line' } },
      axisPointer: { link: [{ xAxisIndex: 'all' }] },
      legend: { textStyle: { color: c.text, fontSize: 11 }, top: 0 },
      grid: [
        { left: 48, right: 44, top: 32, height: '38%' },
        { left: 48, right: 44, top: '51%', height: '18%' },
        { left: 48, right: 44, top: '75%', height: '18%' },
      ],
      xAxis: [
        { type: 'time', gridIndex: 0, axisLabel: { show: false }, axisTick: { show: false } },
        { type: 'time', gridIndex: 1, axisLabel: { show: false }, axisTick: { show: false } },
        { type: 'time', gridIndex: 2, axisLabel: { color: c.muted, fontSize: 10, hideOverlap: true } },
      ],
      yAxis: [
        {
          type: 'value',
          gridIndex: 0,
          name: `${uLen}/h`,
          min: 0,
          nameTextStyle: { color: c.muted, fontSize: 10 },
          axisLabel: { color: c.muted, fontSize: 10 },
          splitLine: { lineStyle: { color: c.grid } },
        },
        {
          type: 'value',
          gridIndex: 0,
          name: 'kW',
          position: 'right',
          nameTextStyle: { color: c.muted, fontSize: 10 },
          axisLabel: { color: c.muted, fontSize: 10 },
          splitLine: { show: false },
        },
        {
          type: 'value',
          gridIndex: 1,
          name: '%',
          min: 0,
          max: 100,
          nameTextStyle: { color: c.muted, fontSize: 10 },
          axisLabel: { color: c.muted, fontSize: 10 },
          splitLine: { lineStyle: { color: c.grid } },
        },
        {
          type: 'value',
          gridIndex: 2,
          name: uLen === 'mi' ? 'ft' : 'm',
          scale: true,
          nameTextStyle: { color: c.muted, fontSize: 10 },
          axisLabel: { color: c.muted, fontSize: 10 },
          splitLine: { lineStyle: { color: c.grid } },
        },
      ],
      series: [
        {
          name: lang === 'zh' ? `车速 (${uLen}/h)` : `Speed (${uLen}/h)`,
          type: 'line',
          xAxisIndex: 0,
          yAxisIndex: 0,
          showSymbol: false,
          lineStyle: { color: c.palette[0], width: 2 },
          data: detail.ts.map((ts, i) => [ts, toLen(detail.speed[i], uLen)]),
        },
        {
          name: lang === 'zh' ? '功率 (kW)' : 'Power (kW)',
          type: 'line',
          xAxisIndex: 0,
          yAxisIndex: 1,
          showSymbol: false,
          lineStyle: { color: c.palette[4], width: 1.5 },
          data: detail.ts.map((ts, i) => [ts, detail.power[i] ?? null]),
        },
        {
          name: lang === 'zh' ? '电量 (%)' : 'SoC (%)',
          type: 'line',
          xAxisIndex: 1,
          yAxisIndex: 2,
          showSymbol: false,
          lineStyle: { color: c.palette[1], width: 1.6 },
          data: detail.ts.map((ts, i) => [ts, detail.soc[i] ?? null]),
        },
        {
          name:
            lang === 'zh'
              ? `海拔 (${uLen === 'mi' ? 'ft' : 'm'})`
              : `Elevation (${uLen === 'mi' ? 'ft' : 'm'})`,
          type: 'line',
          xAxisIndex: 2,
          yAxisIndex: 3,
          showSymbol: false,
          lineStyle: { color: c.palette[3], width: 1.4 },
          data: detail.ts.map((ts, i) => [
            ts,
            detail.elev[i] != null
              ? uLen === 'mi'
                ? Math.round(detail.elev[i]! * 3.28084)
                : detail.elev[i]
              : null,
          ]),
        },
      ],
    };
  }, [detail, c.text, c.muted, c.grid, c.palette, uLen, lang]);

  const tempChartOption = useMemo(() => {
    if (!detail) return {};
    return {
      tooltip: { trigger: 'axis' },
      legend: { textStyle: { color: c.text }, top: 0 },
      grid: { left: 10, right: 12, top: 28, bottom: 16, containLabel: true },
      xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 10 } },
      yAxis: {
        type: 'value',
        scale: true,
        axisLabel: { color: c.muted, fontSize: 10 },
        splitLine: { lineStyle: { color: c.grid } },
      },
      series: [
        {
          name: lang === 'zh' ? '车外' : 'Outside',
          type: 'line',
          connectNulls: true,
          showSymbol: false,
          lineStyle: { color: c.palette[0] },
          data: detail.ts.map((ts, i) => [ts, toTemp(detail.outside_temp[i], uTemp)]),
        },
        {
          name: lang === 'zh' ? '车内' : 'Inside',
          type: 'line',
          connectNulls: true,
          showSymbol: false,
          lineStyle: { color: c.palette[4] },
          data: detail.ts.map((ts, i) => [ts, toTemp(detail.inside_temp[i], uTemp)]),
        },
      ],
    };
  }, [detail, c.text, c.muted, c.grid, c.palette, uTemp, lang]);

  const tpmsChartOption = useMemo(() => {
    if (!detail) return {};
    return {
      tooltip: { trigger: 'axis' },
      legend: { textStyle: { color: c.text }, top: 0 },
      grid: { left: 10, right: 12, top: 28, bottom: 16, containLabel: true },
      xAxis: { type: 'time', axisLabel: { color: c.muted, fontSize: 10 } },
      yAxis: {
        type: 'value',
        scale: true,
        axisLabel: { color: c.muted, fontSize: 10 },
        splitLine: { lineStyle: { color: c.grid } },
      },
      series: (['fl', 'fr', 'rl', 'rr'] as const).map((pos, idx) => ({
        name:
          lang === 'zh'
            ? { fl: '左前', fr: '右前', rl: '左后', rr: '右后' }[pos]
            : pos.toUpperCase(),
        type: 'line',
        connectNulls: true,
        showSymbol: true,
        symbolSize: 4,
        lineStyle: { color: c.palette[idx % c.palette.length] },
        data: detail.ts.map((ts, i) => {
          const bar = (detail as any)[`tpms_${pos}`][i];
          return [
            ts,
            bar == null ? null : Number((uPress === 'psi' ? bar * 14.50377 : bar).toFixed(2)),
          ];
        }),
      })),
    };
  }, [detail, c.text, c.muted, c.grid, c.palette, uPress, lang]);

  if (err && !detail) {
    return (
      <div class="box py-5 px-4 has-text-centered is-size-7">
        <p class="has-text-danger mb-3">{t(lang, 'common.load_failed')}: {err}</p>
        <div class="is-flex is-justify-content-center" style={{ gap: '0.5rem' }}>
          <button
            type="button"
            class="button is-small is-link"
            onClick={() => setRetryNonce((n) => n + 1)}
          >
            {t(lang, 'common.retry')}
          </button>
          {onClose && (
            <button type="button" class="button is-small" onClick={onClose}>
              {t(lang, 'detail.back')}
            </button>
          )}
        </div>
      </div>
    );
  }

  if (!detail) {
    return (
      <div class="box has-text-centered py-6 is-size-7 has-text-grey">
        {t(lang, 'detail.loading_drive', { id: driveId })}
      </div>
    );
  }

  const rawHoverIdx = cursorTsMs != null ? findNearestTimestampIndex(detail.ts, cursorTsMs) : -1;
  const hoverIdx = rawHoverIdx >= 0 ? rawHoverIdx : null;
  const polyIdx = hoverIdx != null ? polyData.tsIdxToPolyIdx[hoverIdx] : -1;
  const cursorCoord = polyIdx >= 0 ? polyData.poly[polyIdx] : null;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1rem' }}>
      <div class="box py-3 px-4 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-0" style={{ gap: '0.5rem' }}>
        <div>
          <h2 class="title is-5 mb-1">{t(lang, 'detail.drive_title', { id: detail.drive_id })}</h2>
          <p class="is-size-7 has-text-grey">
            {detail.sampled && detail.total_points && detail.total_points > detail.ts.length
              ? lang === 'zh'
                ? `已抽样显示 ${detail.ts.length.toLocaleString()} / ${detail.total_points.toLocaleString()} 个点（GPX 导出含全部）`
                : `Showing ${detail.ts.length.toLocaleString()} sampled of ${detail.total_points.toLocaleString()} points (GPX exports all)`
              : `${detail.ts.length.toLocaleString()} ${lang === 'zh' ? '个轨迹采样点' : 'telemetry points'}`}
            {detail.start_km != null && detail.end_km != null
              ? ` · ${fmtLen(detail.start_km, uLen, 0)} → ${fmtLen(detail.end_km, uLen, 0)}`
              : ''}
          </p>
        </div>
        <div class="is-flex is-align-items-center is-flex-wrap-wrap" style={{ gap: '0.4rem' }}>
          {weather?.temp_c != null && (
            <span class="tm-weather-pill is-tabular">
              {fmtTemp(weather.temp_c, uTemp)} · {weather.condition}
              {weather.wind_kmh != null
                ? uLen === 'mi'
                  ? ` · ${Math.round(weather.wind_kmh / 1.609344)} mph`
                  : ` · ${Math.round(weather.wind_kmh)} km/h`
                : ''}
            </span>
          )}
          {prefs.share_cards_enabled && (
            <button type="button" class="button is-small is-light" onClick={() => setShareOpen(true)}>
              {t(lang, 'share.btn')}
            </button>
          )}
          <a
            class="button is-small"
            href={apiUrl(`/api/drives/${detail.drive_id}/gpx`)}
            download={`teslamate-drive-${detail.drive_id}.gpx`}
            title={lang === 'zh' ? '导出本次行程 GPX 轨迹 (WGS-84)' : 'Export this drive as GPX track (WGS-84)'}
            style={{ gap: '0.25rem' }}
          >
            <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M8 2v8M4.5 7.5 8 11l3.5-3.5M3 13.5h10" />
            </svg>
            <span>GPX</span>
          </a>
          {onClose && (
            <button type="button" class="button is-small" onClick={onClose}>
              {t(lang, 'detail.back')}
            </button>
          )}
        </div>
      </div>

      <div class="columns is-mobile is-multiline mb-0">
        <div class="column is-3-desktop is-6-mobile"><StatPanel title={t(lang, 'report.distance')} value={fmtLen(detail.distance_km, uLen, 2)} color={c.palette[0]} /></div>
        <div class="column is-3-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '耗时' : 'Duration'} value={detail.duration_min != null ? `${detail.duration_min} min` : '—'} /></div>
        <div class="column is-3-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '均速 / 极速' : 'Avg / Max Speed'} value={`${detail.avg_speed_kmh != null ? toLen(detail.avg_speed_kmh, uLen) : '—'} / ${detail.speed_max != null ? toLen(detail.speed_max, uLen) : '—'} ${uLen}/h`} color={c.palette[4]} /></div>
        <div class="column is-3-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '消耗 / 动能回收' : 'Consumed / Regen'} value={`${detail.energy_consumed_kwh?.toFixed(2) ?? '—'} / ${detail.energy_recovered_kwh?.toFixed(2) ?? '—'} kWh`} color={c.palette[1]} /></div>
      </div>

      {hoverIdx != null && (
        <div class="notification is-link is-light py-2 px-3 is-size-7 is-tabular mb-0">
          {new Date(detail.ts[hoverIdx]).toLocaleTimeString()} · {lang === 'zh' ? '车速' : 'Speed'}:{' '}
          {toLen(detail.speed[hoverIdx], uLen) ?? '—'} {uLen}/h · {lang === 'zh' ? '功率' : 'Power'}:{' '}
          {detail.power[hoverIdx] ?? '—'} kW · {lang === 'zh' ? '电量' : 'SoC'}: {detail.soc[hoverIdx] ?? '—'}% ·{' '}
          {lang === 'zh' ? '海拔' : 'Elev'}:{' '}
          {detail.elev[hoverIdx] != null
            ? uLen === 'mi'
              ? `${Math.round(detail.elev[hoverIdx]! * 3.28084)} ft`
              : `${detail.elev[hoverIdx]} m`
            : '—'}{' '}
          · {lang === 'zh' ? '车外' : 'Outside'}:{' '}
          {fmtTemp(detail.outside_temp[hoverIdx], uTemp)}
        </div>
      )}

      <div class="columns mb-0">
        <div class="column is-5">
          <div class="box p-0" style={{ overflow: 'hidden' }}>
            <OsmMap
              center={polyData.poly[0]}
              polyline={polyData.displayPoly}
              cursorCoord={cursorCoord}
              height={445}
              showGcjToggle
            />
          </div>
        </div>
        <div class="column is-7">
          <div class="gf-panel" style={{ height: '100%' }}>
            <div class="gf-panel-title">{t(lang, 'detail.chart_title')}</div>
            <LazyEChart option={mainChartOption} height={400} lang={lang} onHoverTimeMs={handleHoverTimeMs} />
          </div>
        </div>
      </div>

      <div class="columns mb-0">
        <div class="column is-4">
          <div class="gf-panel" style={{ height: '100%' }}>
            <div class="gf-panel-title">
              {lang === 'zh' ? `车内外温度 (°${uTemp})` : `Outside & Inside Temp (°${uTemp})`}
            </div>
            <LazyEChart height={200} lang={lang} option={tempChartOption} />
          </div>
        </div>

        <div class="column is-4">
          <div class="gf-panel" style={{ height: '100%' }}>
            <div class="gf-panel-title">
              {lang === 'zh' ? `四轮胎压 (${uPress})` : `TPMS Tire Pressure (${uPress})`}
            </div>
            <LazyEChart height={200} lang={lang} option={tpmsChartOption} />
          </div>
        </div>

        <div class="column is-4">
          <div class="gf-panel gf-table-wrap" style={{ height: '100%' }}>
            <div class="gf-panel-title">
              {lang === 'zh' ? '分速度区间能耗分布' : 'Speed Bands & Consumption'}
            </div>
            {bandsErr ? (
              <div class="is-size-7 has-text-danger has-text-centered py-5">
                {t(lang, 'common.load_failed')}: {bandsErr}
              </div>
            ) : !bands || bands.bands.length === 0 ? (
              <div class="is-size-7 has-text-grey has-text-centered py-5">{t(lang, 'common.no_data')}</div>
            ) : (
              <table class="table is-narrow is-fullwidth is-size-7">
                <thead>
                  <tr>
                    <th>{lang === 'zh' ? '速度区间' : 'Band'}</th>
                    <th>{lang === 'zh' ? '里程' : 'Dist'}</th>
                    <th>{`Wh/${uLen}`}</th>
                  </tr>
                </thead>
                <tbody>
                  {bands.bands.map((b) => (
                    <tr key={b.band}>
                      <td>{formatSpeedBandLabel(b.band, uLen)}</td>
                      <td class="is-tabular">{fmtLen(b.distance_km, uLen, 1)} ({b.distance_pct.toFixed(0)}%)</td>
                      <td class="is-tabular">
                        {b.wh_per_km != null
                          ? (uLen === 'mi' ? b.wh_per_km * 1.609344 : b.wh_per_km).toFixed(0)
                          : '—'}
                      </td>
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
          {lang === 'zh' ? '累计爬升 / 下降' : 'Elevation'}:{' '}
          {uLen === 'mi'
            ? `↑${Math.round((detail.ascent ?? 0) * 3.28084)}ft ↓${Math.round((detail.descent ?? 0) * 3.28084)}ft`
            : `↑${detail.ascent ?? 0}m ↓${detail.descent ?? 0}m`}
        </div>
      </div>

      {shareOpen && (
        <ShareCardModal
          data={{
            eyebrow: lang === 'zh' ? `行程战报 #${detail.drive_id}` : `Drive #${detail.drive_id}`,
            title: carName || `Car #${detail.drive_id}`,
            subtitle:
              detail.start_km != null && detail.end_km != null
                ? `${fmtLen(detail.start_km, uLen, 0)} → ${fmtLen(detail.end_km, uLen, 0)}`
                : undefined,
            badge: weather?.temp_c != null ? fmtTemp(weather.temp_c, uTemp) : undefined,
            routeSegments: polyData.poly.length >= 2 ? [polyData.poly] : undefined,
            stats: [
              { label: t(lang, 'report.distance'), value: fmtLen(detail.distance_km, uLen, 1), accent: true },
              { label: lang === 'zh' ? '时长' : 'Duration', value: detail.duration_min != null ? `${detail.duration_min} min` : '—' },
              { label: lang === 'zh' ? '耗电量' : 'Consumed', value: detail.energy_consumed_kwh != null ? `${detail.energy_consumed_kwh.toFixed(2)} kWh` : '—' },
              { label: lang === 'zh' ? '均速' : 'Avg Speed', value: detail.avg_speed_kmh != null ? `${fmtLen(detail.avg_speed_kmh, uLen, 0)}/h` : '—' },
              { label: lang === 'zh' ? '极速' : 'Max Speed', value: detail.speed_max != null ? `${fmtLen(detail.speed_max, uLen, 0)}/h` : '—' },
              { label: lang === 'zh' ? '回收电量' : 'Regen', value: detail.energy_recovered_kwh != null ? `${detail.energy_recovered_kwh.toFixed(2)} kWh` : '—' },
            ],
            footerLeft: 'TeslaMate-RS',
            footerRight: detail.ts[0] ? new Date(detail.ts[0]).toISOString().slice(0, 10) : '',
          }}
          filename={`drive-${detail.drive_id}.png`}
          lang={lang}
          onClose={() => setShareOpen(false)}
        />
      )}
    </div>
  );
}

export function ChargeDetailPanel({
  chargeId,
  settings,
  lang = 'en',
  onClose,
  onCostSaved,
}: {
  chargeId: number;
  settings: GlobalSettings;
  lang?: Lang;
  onClose?: () => void;
  onCostSaved?: () => void;
}) {
  const [curve, setCurve] = useState<ColumnarChargeTelemetry | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [retryNonce, setRetryNonce] = useState(0);
  const [costMode, setCostMode] = useState<'total' | 'per_kwh'>('total');
  const [totalDraft, setTotalDraft] = useState('');
  const [rateDraft, setRateDraft] = useState('');
  const [saving, setSaving] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const [msgIsErr, setMsgIsErr] = useState(false);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;
  const uTemp = settings.unit_of_temperature;

  useEffect(() => {
    const ac = new AbortController();
    setCurve(null);
    setErr(null);
    setMsg(null);
    setMsgIsErr(false);
    setSaving(false);
    setCostMode('total');
    setTotalDraft('');
    setRateDraft('');
    api
      .chargeCurve(chargeId, ac.signal)
      .then((res) => {
        if (ac.signal.aborted) return;
        setCurve(res);
        const energy =
          res.charge_energy_used && res.charge_energy_used > 0
            ? res.charge_energy_used
            : res.charge_energy_added && res.charge_energy_added > 0
            ? res.charge_energy_added
            : null;
        setTotalDraft(res.cost != null ? String(res.cost) : '');
        setRateDraft(
          res.cost != null && energy != null
            ? (res.cost / energy).toFixed(4).replace(/\.?0+$/, '')
            : ''
        );
      })
      .catch((e) => {
        if (ac.signal.aborted || isAbortError(e)) return;
        setErr(e?.message || String(e));
      });
    return () => {
      ac.abort();
    };
  }, [chargeId, retryNonce]);

  const chargePins = useMemo(() => {
    if (!curve || curve.latitude == null || curve.longitude == null) return [];
    return [
      {
        lat: curve.latitude,
        lon: curve.longitude,
        label: curve.location || `Charge #${curve.charge_id}`,
        color: c.palette[1],
      },
    ];
  }, [curve?.latitude, curve?.longitude, curve?.location, curve?.charge_id, c.palette]);

  const chargeChartOption = useMemo(() => {
    if (!curve) return {};
    return {
      tooltip: { trigger: 'axis', axisPointer: { type: 'line' } },
      axisPointer: { link: [{ xAxisIndex: 'all' }] },
      legend: { textStyle: { color: c.text, fontSize: 11 }, top: 0 },
      grid: [
        { left: 46, right: 46, top: 34, height: '42%' },
        { left: 46, right: 46, top: '56%', height: '33%' },
      ],
      xAxis: [
        { type: 'time', gridIndex: 0, axisLabel: { show: false }, axisTick: { show: false } },
        { type: 'time', gridIndex: 1, axisLabel: { color: c.muted, fontSize: 10, hideOverlap: true } },
      ],
      yAxis: [
        {
          type: 'value',
          gridIndex: 0,
          name: 'kW',
          min: 0,
          nameTextStyle: { color: c.muted, fontSize: 10 },
          axisLabel: { color: c.muted, fontSize: 10 },
          splitLine: { lineStyle: { color: c.grid } },
        },
        {
          type: 'value',
          gridIndex: 0,
          name: 'A',
          min: 0,
          position: 'right',
          nameTextStyle: { color: c.muted, fontSize: 10 },
          axisLabel: { color: c.muted, fontSize: 10 },
          splitLine: { show: false },
        },
        {
          type: 'value',
          gridIndex: 1,
          name: '%',
          min: 0,
          max: 100,
          nameTextStyle: { color: c.muted, fontSize: 10 },
          axisLabel: { color: c.muted, fontSize: 10 },
          splitLine: { lineStyle: { color: c.grid } },
        },
        {
          type: 'value',
          gridIndex: 1,
          name: 'V',
          scale: true,
          position: 'right',
          nameTextStyle: { color: c.muted, fontSize: 10 },
          axisLabel: { color: c.muted, fontSize: 10 },
          splitLine: { show: false },
        },
      ],
      series: [
        {
          name: lang === 'zh' ? '功率 (kW)' : 'Power (kW)',
          type: 'line',
          xAxisIndex: 0,
          yAxisIndex: 0,
          showSymbol: false,
          lineStyle: { color: c.palette[1], width: 2 },
          areaStyle: { color: c.palette[1], opacity: 0.12 },
          data: curve.ts.map((ts, i) => [ts, curve.power[i]]),
        },
        {
          name: lang === 'zh' ? '电流 (A)' : 'Current (A)',
          type: 'line',
          xAxisIndex: 0,
          yAxisIndex: 1,
          showSymbol: false,
          lineStyle: { color: c.palette[4], width: 1.5 },
          data: curve.ts.map((ts, i) => [ts, curve.current[i]]),
        },
        {
          name: lang === 'zh' ? '电量 (%)' : 'SoC %',
          type: 'line',
          xAxisIndex: 1,
          yAxisIndex: 2,
          showSymbol: false,
          lineStyle: { color: c.palette[0], width: 1.6 },
          data: curve.ts.map((ts, i) => [ts, curve.soc[i]]),
        },
        {
          name: lang === 'zh' ? '电压 (V)' : 'Voltage (V)',
          type: 'line',
          xAxisIndex: 1,
          yAxisIndex: 3,
          showSymbol: false,
          lineStyle: { color: c.palette[3], width: 1.3 },
          data: curve.ts.map((ts, i) => [ts, curve.voltage[i]]),
        },
      ],
    };
  }, [curve, c.text, c.muted, c.grid, c.palette, lang]);

  if (err && !curve) {
    return (
      <div class="box py-5 px-4 has-text-centered is-size-7">
        <p class="has-text-danger mb-3">{t(lang, 'common.load_failed')}: {err}</p>
        <div class="is-flex is-justify-content-center" style={{ gap: '0.5rem' }}>
          <button
            type="button"
            class="button is-small is-link"
            onClick={() => setRetryNonce((n) => n + 1)}
          >
            {t(lang, 'common.retry')}
          </button>
          {onClose && (
            <button type="button" class="button is-small" onClick={onClose}>
              {t(lang, 'detail.back')}
            </button>
          )}
        </div>
      </div>
    );
  }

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

  const billingEnergy =
    curve.charge_energy_used && curve.charge_energy_used > 0
      ? curve.charge_energy_used
      : curve.charge_energy_added && curve.charge_energy_added > 0
      ? curve.charge_energy_added
      : null;
  const activeDraft = costMode === 'total' ? totalDraft : rateDraft;
  const trimmedDraft = activeDraft.replace(/[。，]/g, '.').trim();
  const isStrictDecimal = /^(?:\d+(?:\.\d+)?|\.\d+)$/.test(trimmedDraft);
  const parsedDraft = isStrictDecimal ? Number(trimmedDraft) : NaN;
  const draftValidationErr =
    trimmedDraft === ''
      ? lang === 'zh'
        ? '未填写（免费请明确输入 0）'
        : 'Empty — enter 0 explicitly for free'
      : !isStrictDecimal || !Number.isFinite(parsedDraft) || parsedDraft < 0
      ? lang === 'zh'
        ? '金额必须为非负十进制数字（例如 0 或 12.50）'
        : 'Value must be a non-negative decimal (e.g. 0 or 12.50)'
      : costMode === 'per_kwh' && billingEnergy == null
      ? lang === 'zh'
        ? '缺少有效电量，无法按度电单价计算'
        : 'No positive energy to calculate per-kWh total'
      : null;
  const isDraftValid = draftValidationErr == null;
  const previewTotal = isDraftValid
    ? costMode === 'total'
      ? parsedDraft
      : parsedDraft * billingEnergy!
    : null;

  async function saveCost(e: Event) {
    e.preventDefault();
    if (!isDraftValid) {
      setMsgIsErr(true);
      setMsg(draftValidationErr);
      return;
    }
    const num = parsedDraft;
    setSaving(true);
    setMsg(null);
    setMsgIsErr(false);
    try {
      const res = await api.patchChargeCost(
        chargeId,
        costMode === 'total' ? { cost: num } : { cost_per_kwh: num }
      );
      const savedCost = res.cost == null ? NaN : Number(res.cost);
      if (!Number.isFinite(savedCost)) {
        throw new Error(lang === 'zh' ? '服务端返回的电费无效' : 'Invalid cost returned by server');
      }
      setCurve((prev) => (prev ? { ...prev, cost: savedCost } : prev));
      setTotalDraft(String(savedCost));
      if (billingEnergy != null) {
        setRateDraft((savedCost / billingEnergy).toFixed(4).replace(/\.?0+$/, ''));
      }
      setMsgIsErr(false);
      setMsg(
        lang === 'zh'
          ? `已保存电费：${savedCost.toFixed(2)}`
          : `Saved cost: ${savedCost.toFixed(2)}`
      );
      onCostSaved?.();
    } catch (er: any) {
      setMsgIsErr(true);
      setMsg(er?.message || String(er));
    } finally {
      setSaving(false);
    }
  }

  async function clearManualCost() {
    setSaving(true);
    setMsg(null);
    setMsgIsErr(false);
    try {
      await api.patchChargeCost(chargeId, { clear: true });
      setCurve((prev) => (prev ? { ...prev, cost: null } : prev));
      setTotalDraft('');
      setRateDraft('');
      setMsgIsErr(false);
      setMsg(t(lang, 'detail.cost_cleared'));
      onCostSaved?.();
    } catch (er: any) {
      setMsgIsErr(true);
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
            {curve.sampled && curve.total_points && curve.total_points > curve.ts.length
              ? lang === 'zh'
                ? `已抽样显示 ${curve.ts.length.toLocaleString()} / ${curve.total_points.toLocaleString()} 个采样点`
                : `Showing ${curve.ts.length.toLocaleString()} sampled of ${curve.total_points.toLocaleString()} samples`
              : `${curve.ts.length.toLocaleString()} ${lang === 'zh' ? '个采样点' : 'samples'}`}{' '}
            · {fmtTemp(curve.outside_temp_avg, uTemp)}
          </p>
        </div>
        {onClose && (
          <button type="button" class="button is-small" onClick={onClose}>
            {t(lang, 'detail.back')}
          </button>
        )}
      </div>

      <div class="columns is-mobile is-multiline mb-0">
        <div class="column is-2-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '充电时长' : 'Duration'} value={curve.duration_min != null ? `${curve.duration_min} min` : '—'} /></div>
        <div class="column is-2-desktop is-6-mobile"><StatPanel title={t(lang, 'report.added')} value={curve.charge_energy_added != null ? `${curve.charge_energy_added.toFixed(2)} kWh` : '—'} color={c.palette[1]} /></div>
        <div class="column is-2-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '消耗电量' : 'Used'} value={curve.charge_energy_used != null ? `${curve.charge_energy_used.toFixed(2)} kWh` : '—'} /></div>
        <div class="column is-2-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '充电效率' : 'Efficiency'} value={effPct != null ? `${effPct.toFixed(1)}%` : '—'} color={c.palette[0]} /></div>
        <div class="column is-2-desktop is-6-mobile"><StatPanel title="SoC" value={`${curve.start_battery_level ?? '?'}% → ${curve.end_battery_level ?? '?'}%`} sub={curve.avg_power_kw != null ? `${lang === 'zh' ? '均值' : 'Avg'} ${curve.avg_power_kw.toFixed(1)} kW` : undefined} /></div>
        <div class="column is-2-desktop is-6-mobile"><StatPanel title={lang === 'zh' ? '续航增量' : 'Range Δ'} value={settings.preferred_range === 'rated' ? `${fmtLen(curve.start_rated_range_km, uLen, 0)} → ${fmtLen(curve.end_rated_range_km, uLen, 0)}` : `${fmtLen(curve.start_ideal_range_km, uLen, 0)} → ${fmtLen(curve.end_ideal_range_km, uLen, 0)}`} /></div>
      </div>

      <div class="columns mb-0">
        <div class="column is-5">
          <form class="box" onSubmit={saveCost}>
            <h3 class="title is-6 mb-2">
              {t(lang, 'detail.edit_cost')} ({curve.cost != null ? curve.cost.toFixed(2) : '—'})
            </h3>
            <div class="is-flex is-flex-wrap-wrap is-align-items-center mb-2" style={{ gap: '0.45rem' }}>
              <div class="select is-small">
                <select
                  aria-label={lang === 'zh' ? '计费模式' : 'Cost mode'}
                  value={costMode}
                  onChange={(e) => {
                    setMsg(null);
                    setMsgIsErr(false);
                    setCostMode((e.target as HTMLSelectElement).value as 'total' | 'per_kwh');
                  }}
                >
                  <option value="total">{t(lang, 'detail.cost_total')}</option>
                  <option value="per_kwh">{lang === 'zh' ? '度电单价' : 'Per kWh Rate'}</option>
                </select>
              </div>
              <input
                type="text"
                inputMode="decimal"
                class="input is-small is-tabular"
                style={{ flex: '1 1 110px', minWidth: '0' }}
                placeholder={costMode === 'total' ? '0.00' : '0.0000'}
                aria-label={costMode === 'total' ? t(lang, 'detail.cost_total') : lang === 'zh' ? '度电单价' : 'Per kWh Rate'}
                value={activeDraft}
                onInput={(e) => {
                  const v = (e.target as HTMLInputElement).value.replace(/[。，]/g, '.');
                  if (costMode === 'total') {
                    setTotalDraft(v);
                  } else {
                    setRateDraft(v);
                  }
                }}
              />
              <button type="submit" disabled={saving || !isDraftValid} class="button is-small is-link mb-0">
                {t(lang, 'detail.save_cost')}
              </button>
              {curve.cost != null && (
                <button
                  type="button"
                  disabled={saving}
                  class="button is-small is-light mb-0"
                  onClick={clearManualCost}
                >
                  {t(lang, 'detail.clear_cost')}
                </button>
              )}
            </div>
            <p class="is-size-7 has-text-grey mt-1">
              {previewTotal != null
                ? costMode === 'per_kwh' && billingEnergy != null
                  ? lang === 'zh'
                    ? `预计提交总价：${previewTotal.toFixed(2)}（${parsedDraft} × ${billingEnergy.toFixed(2)} kWh）`
                    : `Will submit total: ${previewTotal.toFixed(2)} (${parsedDraft} × ${billingEnergy.toFixed(2)} kWh)`
                  : lang === 'zh'
                  ? `将提交总价：${previewTotal.toFixed(2)}`
                  : `Will submit total: ${previewTotal.toFixed(2)}`
                : draftValidationErr}
            </p>
            {msg && <p class={`is-size-7 mt-1 ${msgIsErr ? 'has-text-danger' : 'has-text-success'}`}>{msg}</p>}
          </form>

          {curve.latitude != null && curve.longitude != null && (
            <div class="box p-0" style={{ overflow: 'hidden' }}>
              <OsmMap
                center={[curve.latitude, curve.longitude]}
                zoom={15}
                height={220}
                pins={chargePins}
                showGcjToggle
              />
            </div>
          )}
        </div>

        <div class="column is-7">
          <div class="gf-panel" style={{ height: '100%' }}>
            <div class="gf-panel-title">{t(lang, 'detail.charge_curve_title')}</div>
            <LazyEChart height={340} lang={lang} option={chargeChartOption} />
          </div>
        </div>
      </div>
    </div>
  );
}

export function MonthlyReportDashboardView({
  carId,
  carName = '',
  settings,
  prefs = DEFAULT_FEATURE_PREFS,
  lang = 'en',
}: {
  carId: number;
  carName?: string;
  settings: GlobalSettings;
  prefs?: FeaturePrefs;
  lang?: Lang;
}) {
  const [month, setMonth] = useState(() => {
    const now = new Date();
    return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}`;
  });
  const [rep, setRep] = useState<MonthlyReport | null>(null);
  const [fp, setFp] = useState<FootprintResponse | null>(null);
  const [places, setPlaces] = useState<FrequentPlace[]>([]);
  const [placesLoaded, setPlacesLoaded] = useState(false);
  const [showHiddenPlaces, setShowHiddenPlaces] = useState(false);
  const [editingPlace, setEditingPlace] = useState<FrequentPlace | null>(null);
  const [placeAlias, setPlaceAlias] = useState('');
  const [placeCat, setPlaceCat] = useState<'auto' | 'home' | 'supercharger' | 'other'>('auto');
  const [shareOpen, setShareOpen] = useState(false);
  const [loading, setLoading] = useState({ rep: true, fp: true, places: true });
  const [errs, setErrs] = useState<{ rep: string | null; fp: string | null; places: string | null }>({
    rep: null,
    fp: null,
    places: null,
  });
  const [retryNonce, setRetryNonce] = useState(0);
  const reqSeqRef = useRef(0);
  const c = useThemeColors();
  const uLen = settings.unit_of_length;
  const validMonth = /^\d{4}-\d{2}$/.test(month.trim());

  useEffect(() => {
    const seq = ++reqSeqRef.current;
    const ac = new AbortController();
    setRep(null);
    setFp(null);
    setPlaces([]);
    setPlacesLoaded(false);
    setErrs({ rep: null, fp: null, places: null });

    if (!validMonth) {
      setLoading({ rep: false, fp: false, places: false });
      return () => ac.abort();
    }

    setLoading({ rep: true, fp: true, places: true });

    fetchMonthlyReport(carId, month, undefined, ac.signal)
      .then((res) => {
        if (ac.signal.aborted || reqSeqRef.current !== seq) return;
        setRep(res);
      })
      .catch((e) => {
        if (ac.signal.aborted || reqSeqRef.current !== seq || isAbortError(e)) return;
        setErrs((prev) => ({ ...prev, rep: e?.message || String(e) }));
      })
      .finally(() => {
        if (!ac.signal.aborted && reqSeqRef.current === seq) {
          setLoading((prev) => ({ ...prev, rep: false }));
        }
      });

    fetchFootprint(carId, month, undefined, ac.signal)
      .then((res) => {
        if (ac.signal.aborted || reqSeqRef.current !== seq) return;
        setFp(res);
      })
      .catch((e) => {
        if (ac.signal.aborted || reqSeqRef.current !== seq || isAbortError(e)) return;
        setErrs((prev) => ({ ...prev, fp: e?.message || String(e) }));
      })
      .finally(() => {
        if (!ac.signal.aborted && reqSeqRef.current === seq) {
          setLoading((prev) => ({ ...prev, fp: false }));
        }
      });

    placesApi
      .list(carId, { range: '30d', month, includeHidden: showHiddenPlaces }, ac.signal)
      .then((res) => {
        if (ac.signal.aborted || reqSeqRef.current !== seq) return;
        setPlaces(res);
        setPlacesLoaded(true);
      })
      .catch((e) => {
        if (ac.signal.aborted || reqSeqRef.current !== seq || isAbortError(e)) return;
        setErrs((prev) => ({ ...prev, places: e?.message || String(e) }));
      })
      .finally(() => {
        if (!ac.signal.aborted && reqSeqRef.current === seq) {
          setLoading((prev) => ({ ...prev, places: false }));
        }
      });

    return () => {
      ac.abort();
    };
  }, [carId, month, validMonth, retryNonce, showHiddenPlaces]);

  const dailyChartOption = useMemo(() => {
    if (!rep) return {};
    return {
      tooltip: { trigger: 'axis' },
      legend: { textStyle: { color: c.text }, top: 0 },
      grid: { left: 10, right: 10, top: 28, bottom: 18, containLabel: true },
      xAxis: { type: 'category', data: rep.daily.map((d) => d.date.slice(8)), axisLabel: { color: c.muted, fontSize: 10 } },
      yAxis: [
        { type: 'value', name: uLen, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
        { type: 'value', name: 'kWh', axisLabel: { color: c.muted }, splitLine: { show: false } },
      ],
      series: [
        { name: lang === 'zh' ? `里程 (${uLen})` : `Dist (${uLen})`, type: 'bar', itemStyle: { color: c.palette[0], borderRadius: [3, 3, 0, 0] }, data: rep.daily.map((d) => Number((uLen === 'mi' ? d.distance_km / 1.60934 : d.distance_km).toFixed(1))) },
        { name: lang === 'zh' ? '充入 kWh' : 'Added kWh', type: 'line', yAxisIndex: 1, lineStyle: { color: c.palette[1] }, data: rep.daily.map((d) => Number(d.energy_added_kwh.toFixed(1))) },
      ],
    };
  }, [rep, c.text, c.muted, c.grid, c.palette, uLen, lang]);

  const trendChartOption = useMemo(() => {
    if (!rep) return {};
    return {
      tooltip: { trigger: 'axis' },
      legend: { textStyle: { color: c.text }, top: 0 },
      grid: { left: 10, right: 10, top: 28, bottom: 18, containLabel: true },
      xAxis: { type: 'category', data: rep.trends_12m.map((m) => m.month), axisLabel: { color: c.muted, fontSize: 10 } },
      yAxis: [
        { type: 'value', name: uLen, axisLabel: { color: c.muted }, splitLine: { lineStyle: { color: c.grid } } },
        { type: 'value', name: `Wh/${uLen}`, axisLabel: { color: c.muted }, splitLine: { show: false } },
      ],
      series: [
        { name: lang === 'zh' ? `里程 (${uLen})` : `Dist (${uLen})`, type: 'bar', itemStyle: { color: c.palette[0], borderRadius: [3, 3, 0, 0] }, data: rep.trends_12m.map((m) => Number((uLen === 'mi' ? m.distance_km / 1.60934 : m.distance_km).toFixed(0))) },
        { name: `Wh/${uLen}`, type: 'line', yAxisIndex: 1, lineStyle: { color: c.palette[4] }, data: rep.trends_12m.map((m) => Number((uLen === 'mi' ? m.efficiency_wh_km * 1.60934 : m.efficiency_wh_km).toFixed(0))) },
      ],
    };
  }, [rep, c.text, c.muted, c.grid, c.palette, uLen, lang]);

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: '1rem', maxWidth: '100%', overflowX: 'hidden' }}>
      <div class="box py-2 px-4 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-0" style={{ gap: '0.5rem' }}>
        <span class="has-text-weight-semibold">{t(lang, 'report.title')}</span>
        <div class="is-flex is-align-items-center" style={{ gap: '0.5rem' }}>
          <input
            type="month"
            class="input is-small"
            style={{ width: '160px' }}
            value={month}
            onInput={(e) => setMonth((e.target as HTMLInputElement).value)}
          />
          {prefs.share_cards_enabled && rep && (
            <button type="button" class="button is-small is-light" onClick={() => setShareOpen(true)}>
              {t(lang, 'share.btn')}
            </button>
          )}
        </div>
      </div>

      {!validMonth ? (
        <div class="notification is-info is-light is-size-7 py-3 mb-0">
          {lang === 'zh' ? '请选择月份以查看月报与足迹。' : 'Please select a month to view the report and footprint.'}
        </div>
      ) : (
        <>
          {loading.rep ? (
            <div class="box has-text-centered py-5 is-size-7 has-text-grey mb-0">
              {t(lang, 'common.loading')}
            </div>
          ) : errs.rep ? (
            <div class="notification is-warning is-light is-size-7 py-2 px-3 mb-0 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center" style={{ gap: '0.5rem' }}>
              <span>{t(lang, 'common.load_failed')}: {errs.rep}</span>
              <button
                type="button"
                class="button is-small is-warning"
                onClick={() => setRetryNonce((n) => n + 1)}
              >
                {t(lang, 'common.retry')}
              </button>
            </div>
          ) : rep ? (
            <>
              <div class="columns is-mobile is-multiline mb-0" style={{ marginLeft: 0, marginRight: 0 }}>
                <div class="column is-2-desktop is-6-mobile" style={{ minWidth: 0 }}><StatPanel title={t(lang, 'report.distance')} value={fmtLen(rep.overview.distance_km, uLen, 1)} color={c.palette[0]} /></div>
                <div class="column is-2-desktop is-6-mobile" style={{ minWidth: 0 }}><StatPanel title={t(lang, 'report.drives')} value={`${rep.overview.drive_count}`} sub={lang === 'zh' ? `累计 ${Math.round(rep.overview.drive_duration_min / 60)} 小时` : `${Math.round(rep.overview.drive_duration_min / 60)} h`} /></div>
                <div class="column is-2-desktop is-6-mobile" style={{ minWidth: 0 }}><StatPanel title={t(lang, 'report.energy')} value={`${(uLen === 'mi' ? rep.overview.efficiency_wh_km * 1.60934 : rep.overview.efficiency_wh_km).toFixed(0)} Wh/${uLen}`} color={c.palette[1]} /></div>
                <div class="column is-2-desktop is-6-mobile" style={{ minWidth: 0 }}><StatPanel title={t(lang, 'report.added')} value={`${rep.overview.energy_added_kwh.toFixed(1)} kWh`} sub={`${rep.overview.charge_count}×`} /></div>
                <div class="column is-2-desktop is-6-mobile" style={{ minWidth: 0 }}><StatPanel title={t(lang, 'report.cost')} value={rep.overview.total_cost.toFixed(2)} color={c.palette[4]} /></div>
                <div class="column is-2-desktop is-6-mobile" style={{ minWidth: 0 }}><StatPanel title={lang === 'zh' ? '最快超充峰值' : 'Fastest Charge'} value={rep.records.fastest_charge_kw != null ? `${rep.records.fastest_charge_kw} kW` : '—'} /></div>
              </div>

              <div class="columns mb-0" style={{ marginLeft: 0, marginRight: 0 }}>
                <div class="column is-6" style={{ minWidth: 0 }}>
                  <div class="gf-panel" style={{ height: '100%' }}>
                    <div class="gf-panel-title">
                      {lang === 'zh' ? `每日里程与充入电量 (${month})` : `Daily Distance & Charging (${month})`}
                    </div>
                    <LazyEChart height={230} lang={lang} option={dailyChartOption} />
                  </div>
                </div>
                <div class="column is-6" style={{ minWidth: 0 }}>
                  <div class="gf-panel" style={{ height: '100%' }}>
                    <div class="gf-panel-title">{lang === 'zh' ? '近 12 个月趋势' : '12-Month Trend'}</div>
                    <LazyEChart height={230} lang={lang} option={trendChartOption} />
                  </div>
                </div>
              </div>
            </>
          ) : null}

          {loading.fp ? (
            <div class="box has-text-centered py-5 is-size-7 has-text-grey mb-0">
              {t(lang, 'common.loading')}
            </div>
          ) : errs.fp ? (
            <div class="notification is-warning is-light is-size-7 py-2 px-3 mb-0 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center" style={{ gap: '0.5rem' }}>
              <span>{t(lang, 'common.load_failed')}: {errs.fp}</span>
              <button
                type="button"
                class="button is-small is-warning"
                onClick={() => setRetryNonce((n) => n + 1)}
              >
                {t(lang, 'common.retry')}
              </button>
            </div>
          ) : fp ? (
            <div class="box p-0" style={{ overflow: 'hidden' }}>
              <div class="px-4 py-2 is-size-7 has-text-weight-semibold">
                {lang === 'zh'
                  ? `本月出行足迹（${fp.drives_count} 次行程 · ${fp.total_points.toLocaleString()} 个坐标点）`
                  : `Month GPS Footprint (${fp.drives_count} drives · ${fp.total_points.toLocaleString()} pts)`}
              </div>
              <OsmMap polylines={fp.segments} height={320} showGcjToggle />
            </div>
          ) : null}

          {loading.places ? (
            <div class="box has-text-centered py-4 is-size-7 has-text-grey mb-0">
              {t(lang, 'common.loading')}
            </div>
          ) : errs.places ? (
            <div class="notification is-warning is-light is-size-7 py-2 px-3 mb-0 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center" style={{ gap: '0.5rem' }}>
              <span>{t(lang, 'common.load_failed')}: {errs.places}</span>
              <button
                type="button"
                class="button is-small is-warning"
                onClick={() => setRetryNonce((n) => n + 1)}
              >
                {t(lang, 'common.retry')}
              </button>
            </div>
          ) : placesLoaded && places.length === 0 ? (
            <div class="box has-text-centered py-4 is-size-7 has-text-grey mb-0">
              {t(lang, 'common.no_data')}
            </div>
          ) : places.length > 0 ? (
            <div class="box gf-table-wrap">
              <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-2" style={{ gap: '0.5rem' }}>
                <h3 class="title is-6 mb-0">{t(lang, 'report.freq_places')}</h3>
                {prefs.places_custom_enabled && (
                  <label class="checkbox is-size-7 is-flex is-align-items-center" style={{ gap: '0.35rem' }}>
                    <input
                      type="checkbox"
                      checked={showHiddenPlaces}
                      onChange={(e) => setShowHiddenPlaces((e.target as HTMLInputElement).checked)}
                    />
                    {t(lang, 'place.show_hidden')}
                  </label>
                )}
              </div>
              <table class="table is-narrow is-striped is-fullwidth is-size-7 tm-resp-table">
                <thead>
                  <tr>
                    <th>{lang === 'zh' ? '地点' : 'Place'}</th>
                    <th>{lang === 'zh' ? '到达次数' : 'Arrivals'}</th>
                    <th>{lang === 'zh' ? '累计停留' : 'Total Stay'}</th>
                    <th>{lang === 'zh' ? '充电次数' : 'Charges'}</th>
                    <th>{lang === 'zh' ? '累计充入' : 'Energy'}</th>
                    {prefs.places_custom_enabled && <th class="has-text-right">{lang === 'zh' ? '操作' : 'Actions'}</th>}
                  </tr>
                </thead>
                <tbody>
                  {places.slice(0, 16).map((p, i) => (
                    <tr key={p.loc_key || i} style={{ opacity: p.hidden ? 0.55 : 1 }}>
                      <td data-label={lang === 'zh' ? '地点' : 'Place'}>
                        {p.pinned_home && (
                          <span class="tag is-link is-light is-small mr-1">{t(lang, 'place.home_badge')}</span>
                        )}
                        {p.charge_category && p.charge_category !== 'auto' && (
                          <span class="tag is-info is-light is-small mr-1">{p.charge_category}</span>
                        )}
                        {p.name}
                      </td>
                      <td data-label={lang === 'zh' ? '到达次数' : 'Arrivals'}>{p.arrivals}</td>
                      <td data-label={lang === 'zh' ? '累计停留' : 'Total Stay'} class="is-tabular">{p.total_stay_hours.toFixed(1)} h</td>
                      <td data-label={lang === 'zh' ? '充电次数' : 'Charges'}>{p.charge_count}</td>
                      <td data-label={lang === 'zh' ? '累计充入' : 'Energy'} class="is-tabular">{p.charge_energy_kwh.toFixed(1)} kWh</td>
                      {prefs.places_custom_enabled && p.loc_key && (
                        <td data-label={lang === 'zh' ? '操作' : 'Actions'} class="has-text-right" style={{ whiteSpace: 'nowrap' }}>
                          <button
                            type="button"
                            class="button is-small is-light mr-1"
                            onClick={async () => {
                              try {
                                await placesApi.saveOverride({
                                  loc_key: p.loc_key!,
                                  custom_name: p.custom_name ?? null,
                                  pinned_home: !p.pinned_home,
                                  hidden: Boolean(p.hidden),
                                  charge_category: (p.charge_category as any) || 'auto',
                                });
                                setRetryNonce((n) => n + 1);
                              } catch (e: any) {
                                setErrs((prev) => ({ ...prev, places: e?.message || String(e) }));
                              }
                            }}
                          >
                            {p.pinned_home ? t(lang, 'place.unpin_home') : t(lang, 'place.pin_home')}
                          </button>
                          <button
                            type="button"
                            class="button is-small is-light mr-1"
                            onClick={() => {
                              setEditingPlace(p);
                              setPlaceAlias(p.custom_name || '');
                              setPlaceCat(((p.charge_category as any) || 'auto'));
                            }}
                          >
                            {t(lang, 'common.edit')}
                          </button>
                          <button
                            type="button"
                            class="button is-small is-light"
                            onClick={async () => {
                              try {
                                await placesApi.saveOverride({
                                  loc_key: p.loc_key!,
                                  custom_name: p.custom_name ?? null,
                                  pinned_home: Boolean(p.pinned_home),
                                  hidden: !p.hidden,
                                  charge_category: (p.charge_category as any) || 'auto',
                                });
                                setRetryNonce((n) => n + 1);
                              } catch (e: any) {
                                setErrs((prev) => ({ ...prev, places: e?.message || String(e) }));
                              }
                            }}
                          >
                            {p.hidden ? t(lang, 'place.unhide') : t(lang, 'place.hide')}
                          </button>
                        </td>
                      )}
                    </tr>
                  ))}
                </tbody>
              </table>
              {editingPlace?.loc_key && (
                <div class="modal is-active">
                  <div class="modal-background" onClick={() => setEditingPlace(null)} />
                  <div class="modal-card" style={{ maxWidth: '420px' }}>
                    <header class="modal-card-head py-3">
                      <p class="modal-card-title is-size-6">{editingPlace.name}</p>
                      <button type="button" class="delete" onClick={() => setEditingPlace(null)} />
                    </header>
                    <section class="modal-card-body">
                      <div class="field">
                        <label class="label is-small">{t(lang, 'place.alias_ph')}</label>
                        <input
                          type="text"
                          class="input is-small"
                          placeholder={t(lang, 'place.alias_ph')}
                          value={placeAlias}
                          onInput={(e) => setPlaceAlias((e.target as HTMLInputElement).value)}
                        />
                      </div>
                      <div class="field">
                        <label class="label is-small">{lang === 'zh' ? '充电分类覆盖' : 'Charge Category'}</label>
                        <div class="select is-small is-fullwidth">
                          <select value={placeCat} onChange={(e) => setPlaceCat((e.target as HTMLSelectElement).value as any)}>
                            <option value="auto">auto</option>
                            <option value="home">home</option>
                            <option value="supercharger">supercharger</option>
                            <option value="other">other</option>
                          </select>
                        </div>
                      </div>
                    </section>
                    <footer class="modal-card-foot py-2 is-justify-content-flex-end" style={{ gap: '0.5rem' }}>
                      <button type="button" class="button is-small" onClick={() => setEditingPlace(null)}>
                        {t(lang, 'common.cancel')}
                      </button>
                      <button
                        type="button"
                        class="button is-small is-link"
                        onClick={async () => {
                          try {
                            await placesApi.saveOverride({
                              loc_key: editingPlace.loc_key!,
                              custom_name: placeAlias.trim() || null,
                              pinned_home: Boolean(editingPlace.pinned_home),
                              hidden: Boolean(editingPlace.hidden),
                              charge_category: placeCat,
                            });
                            setEditingPlace(null);
                            setRetryNonce((n) => n + 1);
                          } catch (e: any) {
                            setErrs((prev) => ({ ...prev, places: e?.message || String(e) }));
                          }
                        }}
                      >
                        {t(lang, 'common.save')}
                      </button>
                    </footer>
                  </div>
                </div>
              )}
            </div>
          ) : null}
          {shareOpen && rep && (
            <ShareCardModal
              data={{
                eyebrow: lang === 'zh' ? `${month} 月度报告` : `${month} Monthly Recap`,
                title: carName || `Car #${carId}`,
                subtitle: `${rep.overview.drive_count} ${lang === 'zh' ? '次行程' : 'drives'} · ${rep.overview.charge_count} ${lang === 'zh' ? '次充电' : 'charges'}`,
                badge: month,
                routeSegments: fp?.segments,
                bars: rep.daily.map((d) => ({
                  label: d.date.slice(8),
                  value: uLen === 'mi' ? d.distance_km / 1.609344 : d.distance_km,
                })),
                stats: [
                  { label: t(lang, 'report.distance'), value: fmtLen(rep.overview.distance_km, uLen, 0), accent: true },
                  { label: t(lang, 'report.energy'), value: `${(uLen === 'mi' ? rep.overview.efficiency_wh_km * 1.609344 : rep.overview.efficiency_wh_km).toFixed(0)} Wh/${uLen}` },
                  { label: t(lang, 'report.added'), value: `${rep.overview.energy_added_kwh.toFixed(1)} kWh` },
                  { label: t(lang, 'report.cost'), value: rep.overview.total_cost.toFixed(2) },
                ],
                footerLeft: 'TeslaMate-RS',
                footerRight: month,
              }}
              filename={`report-${month}.png`}
              lang={lang}
              onClose={() => setShareOpen(false)}
            />
          )}
        </>
      )}
    </div>
  );
}
