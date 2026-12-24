import { useEffect, useState } from 'preact/hooks';
import {
  api,
  BootstrapData,
  CarInfo,
  dashboardsApi,
  DEFAULT_FEATURE_PREFS,
  EfficiencyTempBin,
  featureApi,
  FeaturePrefs,
  fmtLen,
  fmtPress,
  fmtTemp,
  GlobalSettings,
  IncompleteResponse,
  isAbortError,
  TimeRangeQuery,
} from '../lib/api';
import { useLiveCarSummary } from '../lib/liveStore';
import { CarStatusIcons, OsmMap } from '../components/GrafanaWidgets';
import { useThemeColors } from '../lib/themeStore';
import { LazyEChart } from '../components/LazyEChart';
import { DayTimelineDrawer } from '../components/DayTimelineDrawer';
import { formatTeslaModelLabel, NavIcon, TeslaVehicleSvg, TpmsChassisWidget } from '../components/TeslaIcons';
import { Lang, t, translateVehicleState } from '../lib/i18n';

interface Props {
  bootstrap: BootstrapData;
  carId?: number;
  lang: Lang;
  onRefreshBootstrap: () => Promise<void>;
  onOpenDashboard: (
    uid: string,
    carId: number,
    opts?: { vars?: Record<string, string>; timeRange?: TimeRangeQuery }
  ) => void;
}

function fmtStateDuration(sinceMs: number, lang: Lang): string {
  if (!sinceMs) return '';
  const sec = Math.max(0, Math.floor((Date.now() - sinceMs) / 1000));
  const d = Math.floor(sec / 86400);
  const h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60);
  if (lang === 'zh') {
    if (d > 0) return `${d}天 ${h}小时`;
    if (h > 0) return `${h}小时 ${m}分钟`;
    return `${m}分钟`;
  }
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

function fmtDurationHours(hours: number | null, lang: Lang): string {
  if (hours == null || Number.isNaN(hours) || hours <= 0) return '—';
  const totalMin = Math.round(hours * 60);
  const h = Math.floor(totalMin / 60);
  const m = totalMin % 60;
  if (lang === 'zh') return h > 0 ? `${h}小时 ${m}分钟` : `${m}分钟`;
  return h > 0 ? `${h}h ${m}m` : `${m}m`;
}

function hexAlpha(color: string, alpha: number): string {
  const m = /^#([0-9a-f]{6})$/i.exec((color || '').trim());
  if (!m) return color;
  const n = parseInt(m[1], 16);
  return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${alpha})`;
}

interface CarCardProps {
  info: CarInfo;
  settings: GlobalSettings;
  prefs: FeaturePrefs;
  lang: Lang;
  busy: boolean;
  onSleep: (id: number) => void;
  onResume: (id: number) => void;
  onOpenTimeline: (id: number, name: string) => void;
  onOpenDashboard: Props['onOpenDashboard'];
}

function CarCard({
  info,
  settings,
  prefs,
  lang,
  busy,
  onSleep,
  onResume,
  onOpenTimeline,
  onOpenDashboard,
}: CarCardProps) {
  const id = info.car.id;
  const summary = useLiveCarSummary(id);
  const carName =
    summary?.display_name ||
    info.car.name ||
    `Model ${info.car.model || ''} (${info.car.vin.slice(-6)})`;
  const st = translateVehicleState(lang, summary?.state || 'offline');

  const rawRangeKm =
    settings.preferred_range === 'rated'
      ? (summary?.rated_battery_range_km ?? summary?.ideal_battery_range_km ?? null)
      : (summary?.ideal_battery_range_km ?? summary?.rated_battery_range_km ?? null);

  const soc = summary?.battery_level ?? null;
  const projected100Km =
    rawRangeKm != null && soc != null && soc >= 5 ? (rawRangeKm / soc) * 100 : null;

  const hasTpms =
    summary &&
    (summary.tpms_pressure_fl != null ||
      summary.tpms_pressure_fr != null ||
      summary.tpms_pressure_rl != null ||
      summary.tpms_pressure_rr != null);

  const lowTpmsWheels =
    prefs.home_tpms_alert_enabled && summary
      ? (
          [
            ['FL', summary.tpms_pressure_fl],
            ['FR', summary.tpms_pressure_fr],
            ['RL', summary.tpms_pressure_rl],
            ['RR', summary.tpms_pressure_rr],
          ] as const
        ).filter(([, p]) => p != null && p > 0 && p < prefs.home_tpms_low_bar)
      : [];

  const canSleep =
    summary?.state === 'online' &&
    summary?.charging_state !== 'Charging' &&
    (summary?.speed ?? 0) === 0;
  const canCancelSleep = summary?.state === 'suspended';

  return (
    <div class="car card">
      <div class="card-image">
        <div class="tm-car-map-slot">
          {summary?.latitude != null && summary?.longitude != null ? (
            <OsmMap
              center={[summary.latitude, summary.longitude]}
              zoom={14}
              height={240}
              fillParent
              heading={summary.heading}
              showGcjToggle
            />
          ) : (
            <div
              class="is-flex is-align-items-center is-justify-content-center is-size-7 has-text-grey"
              style={{ height: '100%', minHeight: '240px' }}
            >
              {t(lang, 'home.waiting_gps')}
            </div>
          )}
        </div>
      </div>

      <div class="card-content">
        <div class="media mb-3" style={{ alignItems: 'center', gap: '0.75rem' }}>
          <TeslaVehicleSvg
            model={info.car.model}
            exteriorColor={info.car.exterior_color}
            vin={info.car.vin}
            marketingName={info.car.marketing_name}
            wheelType={info.car.wheel_type}
            state={summary?.state}
            width={116}
          />
          <div class="media-content">
            <div class="tm-car-title-row mb-1">
              <p class="title is-5 mb-0" title={info.car.vin}>
                {carName}
              </p>
              {info.car.vin && (
                <span class="tm-vin-pill" title={info.car.vin}>
                  ••{info.car.vin.slice(-6)}
                </span>
              )}
            </div>
            <p class="subtitle is-6 has-text-weight-normal has-text-grey mb-0" style={{ fontSize: '0.82rem' }}>
              {formatTeslaModelLabel(info.car)}
              {!info.settings.enabled && t(lang, 'home.logging_disabled')}
            </p>
          </div>
          {summary && <CarStatusIcons car={summary} lang={lang} />}
        </div>

        <div class="content">
          {!summary ? (
            <p class="is-size-7 has-text-grey">{t(lang, 'home.connecting')}</p>
          ) : (
            <div class="tm-car-body-grid mb-3">
            <table class="table is-narrow is-fullwidth mb-0">
              <tbody>
                <tr>
                  <th>{t(lang, 'home.status')}</th>
                  <td>
                    <div class="tm-status-cell">
                      {prefs.home_day_timeline_enabled ? (
                        <button
                          type="button"
                          class={`tm-state-badge is-${st.tone}`}
                          style={{ cursor: 'pointer', border: 'none' }}
                          title={t(lang, 'tl.title')}
                          onClick={() => onOpenTimeline(id, carName)}
                        >
                          <span class={`tm-state-dot is-${st.tone}`} aria-hidden="true" />
                          <span>{st.label}</span>
                          <span class="tm-status-24h">24h</span>
                        </button>
                      ) : (
                        <span class={`tm-state-badge is-${st.tone}`}>
                          <span class={`tm-state-dot is-${st.tone}`} aria-hidden="true" />
                          <span>{st.label}</span>
                        </span>
                      )}
                      {lowTpmsWheels.length > 0 && (
                        <span
                          class="tm-tpms-alert-badge"
                          title={lowTpmsWheels
                            .map(([w, p]) => `${w}: ${fmtPress(p, settings.unit_of_pressure)}`)
                            .join(' · ')}
                        >
                          ⚠ {t(lang, 'home.tpms_low_alert')} ({lowTpmsWheels.map(([w]) => w).join('/')})
                        </span>
                      )}
                      {summary.since_unix_ms > 0 && (
                        <span class="is-size-7 has-text-grey tm-status-dur">
                          {t(lang, 'home.for_duration')} {fmtStateDuration(summary.since_unix_ms, lang)}
                        </span>
                      )}
                      {summary.state === 'driving' && summary.speed != null && (
                        <span class="is-tabular is-size-7 tm-status-dur">
                          {fmtLen(summary.speed, settings.unit_of_length, 0)}/h
                          {summary.power != null ? ` · ${summary.power} kW` : ''}
                        </span>
                      )}
                    </div>
                  </td>
                </tr>

                <tr>
                  <th>
                    {t(lang, 'home.range', {
                      kind:
                        settings.preferred_range === 'ideal'
                          ? t(lang, 'home.ideal_range')
                          : t(lang, 'home.rated_range'),
                    })}
                  </th>
                  <td class="is-tabular">
                    <span
                      style={{ whiteSpace: 'nowrap' }}
                      title={
                        projected100Km != null
                          ? `≈ ${fmtLen(projected100Km, settings.unit_of_length, 0)} ${t(lang, 'home.at_100')}`
                          : undefined
                      }
                    >
                      {fmtLen(rawRangeKm, settings.unit_of_length, 1)}
                    </span>
                    {projected100Km != null && (
                      <span class="ml-2 is-size-7 has-text-grey" style={{ whiteSpace: 'nowrap' }}>
                        ({t(lang, 'home.est_full')} {fmtLen(projected100Km, settings.unit_of_length, 0)})
                      </span>
                    )}
                  </td>
                </tr>

                      {summary.est_battery_range_km != null && (
                        <tr>
                          <th>{t(lang, 'home.est_range')}</th>
                          <td class="is-tabular">{fmtLen(summary.est_battery_range_km, settings.unit_of_length, 0)}</td>
                        </tr>
                      )}

                      <tr>
                        <th>{t(lang, 'home.soc')}</th>
                        <td>
                          <div class="tm-soc-wrap">
                            <strong class="is-tabular">{soc != null ? `${soc}%` : '—'}</strong>
                            {summary.usable_battery_level != null &&
                              summary.usable_battery_level !== soc && (
                                <span class="is-size-7 has-text-grey is-tabular">
                                  ({summary.usable_battery_level}% {t(lang, 'home.usable')})
                                </span>
                              )}
                            {soc != null && (() => {
                              const usable = summary.usable_battery_level;
                              const effFill =
                                usable != null && usable < soc ? Math.max(0, usable) : soc;
                              const coldSpan =
                                usable != null && usable < soc
                                  ? Math.max(0, Math.min(100 - effFill, soc - usable))
                                  : 0;
                              const isChg =
                                summary.state === 'charging' ||
                                summary.charging_state === 'Charging';
                              const fillTone = isChg
                                ? 'is-charging'
                                : soc <= 10
                                ? 'is-critical'
                                : soc <= 20
                                ? 'is-low'
                                : '';
                              const limitSoc =
                                summary.charge_limit_soc != null &&
                                summary.charge_limit_soc > 0 &&
                                summary.charge_limit_soc <= 100
                                  ? summary.charge_limit_soc
                                  : null;
                              return (
                                <div
                                  class="tm-soc-meter"
                                  role="progressbar"
                                  aria-valuenow={soc}
                                  aria-valuemin={0}
                                  aria-valuemax={100}
                                >
                                  <div class="tm-soc-track">
                                    <div
                                      class={`tm-soc-fill ${fillTone}`}
                                      style={{ width: `${Math.max(2, Math.min(100, effFill))}%` }}
                                    />
                                    {coldSpan > 0 && (
                                      <div
                                        class="tm-soc-cold-lock"
                                        style={{
                                          left: `${Math.min(100, effFill)}%`,
                                          width: `${coldSpan}%`,
                                        }}
                                      />
                                    )}
                                  </div>
                                  {limitSoc != null && (
                                    <span
                                      class="tm-soc-limit-tick"
                                      style={{ left: `${limitSoc}%` }}
                                      title={`${t(lang, 'home.limit')}: ${limitSoc}%`}
                                    />
                                  )}
                                </div>
                              );
                            })()}
                          </div>
                        </td>
                      </tr>

                      {(summary.charging_state === 'Charging' || summary.plugged_in) && (
                        <tr>
                          <th>{t(lang, 'home.charging')}</th>
                          <td class="is-tabular">
                            <div>
                              {summary.charger_power != null ? `${summary.charger_power} kW` : '—'}
                              {summary.charger_actual_current != null ? ` · ${summary.charger_actual_current} A` : ''}
                              {summary.charger_voltage != null ? ` · ${summary.charger_voltage} V` : ''}
                              {summary.charger_phases && summary.charger_phases > 1
                                ? ` · ${summary.charger_phases}~`
                                : ''}
                            </div>
                            <div class="is-size-7 has-text-grey">
                              {t(lang, 'home.added')}: {summary.charge_energy_added != null ? `${summary.charge_energy_added.toFixed(2)} kWh` : '—'}
                              {summary.charge_limit_soc != null ? ` · ${t(lang, 'home.limit')}: ${summary.charge_limit_soc}%` : ''}
                              {summary.time_to_full_charge != null && summary.time_to_full_charge > 0
                                ? ` · ${t(lang, 'home.remaining')}: ${fmtDurationHours(summary.time_to_full_charge, lang)}`
                                : ''}
                            </div>
                          </td>
                        </tr>
                      )}

                      {summary.outside_temp != null && (
                        <tr>
                          <th>{t(lang, 'home.outside_temp')}</th>
                          <td class="is-tabular">{fmtTemp(summary.outside_temp, settings.unit_of_temperature)}</td>
                        </tr>
                      )}

                      {summary.inside_temp != null && (
                        <tr>
                          <th>{t(lang, 'home.inside_temp')}</th>
                          <td class="is-tabular">{fmtTemp(summary.inside_temp, settings.unit_of_temperature)}</td>
                        </tr>
                      )}

                      {summary.odometer != null && (
                        <tr>
                          <th>{t(lang, 'home.mileage')}</th>
                          <td class="is-tabular">{fmtLen(summary.odometer, settings.unit_of_length, 0)}</td>
                        </tr>
                      )}

                      {(summary.geofence || summary.latitude != null) && (
                        <tr>
                          <th>{t(lang, 'home.location')}</th>
                          <td>
                            {summary.geofence ? (
                              <span>{summary.geofence}</span>
                            ) : (
                              <span class="is-tabular">
                                {summary.latitude?.toFixed(5)}, {summary.longitude?.toFixed(5)}
                              </span>
                            )}
                            {summary.elevation != null && (
                              <span class="ml-1 is-size-7 has-text-grey">
                                ({settings.unit_of_length === 'mi'
                                  ? `${Math.round(summary.elevation * 3.28084)} ft`
                                  : `${summary.elevation} m`})
                              </span>
                            )}
                          </td>
                        </tr>
                      )}

                      {summary.version && (
                        <tr>
                          <th>{t(lang, 'home.version')}</th>
                          <td>
                            <a
                              href={`https://www.notateslaapp.com/software-updates/version/${encodeURIComponent(
                                summary.version.split(' ')[0]
                              )}/release-notes`}
                              target="_blank"
                              rel="noreferrer"
                            >
                              {summary.version.split(' ')[0]}
                            </a>
                            {summary.update_available && summary.update_version && (
                              <span class="tag is-success is-light ml-2">
                                {t(lang, 'home.update')}: {summary.update_version}
                              </span>
                            )}
                          </td>
                        </tr>
                      )}
                    </tbody>
                  </table>
            {hasTpms && (
              <div class="tm-tpms-card">
                <TpmsChassisWidget
                  fl={summary.tpms_pressure_fl}
                  fr={summary.tpms_pressure_fr}
                  rl={summary.tpms_pressure_rl}
                  rr={summary.tpms_pressure_rr}
                  unit={settings.unit_of_pressure}
                  model={info.car.model}
                  exteriorColor={info.car.exterior_color}
                  lang={lang}
                  compact
                />
                {prefs.home_tpms_alert_enabled && (
                  <div class="tm-tpms-shortcuts">
                    <span class="tm-tpms-shortcuts-label">
                      {lang === 'zh' ? '胎压趋势' : 'Pressure trend'}
                    </span>
                    <div class="tm-tpms-pill-group">
                      {(['7d', '30d', '90d'] as const).map((r) => (
                        <button
                          key={r}
                          type="button"
                          class="tm-tpms-pill"
                          onClick={() =>
                            onOpenDashboard('teslamate-tire-pressure', id, {
                              timeRange: { range: r },
                            })
                          }
                        >
                          {lang === 'zh' ? r.replace('d', '天') : r}
                        </button>
                      ))}
                    </div>
                  </div>
                )}
              </div>
            )}
            </div>
                )}

                <div class="tm-car-actions">
                  <div class="buttons are-small mb-0">
                    <button type="button" class="button mb-0" onClick={() => onOpenDashboard('kOuP_Fggz', id)}>
                      <NavIcon name="overview" size={13} />
                      <span>{t(lang, 'home.btn_overview')}</span>
                    </button>
                    <button type="button" class="button mb-0" onClick={() => onOpenDashboard('Y8upc6ZRk', id)}>
                      <NavIcon name="drives" size={13} />
                      <span>{t(lang, 'home.btn_drives')}</span>
                    </button>
                    <button type="button" class="button mb-0" onClick={() => onOpenDashboard('TSmNYvRRk', id)}>
                      <NavIcon name="charges" size={13} />
                      <span>{t(lang, 'home.btn_charges')}</span>
                    </button>
                    <button type="button" class="button mb-0" onClick={() => onOpenDashboard('jchmRiqUfXgTM', id)}>
                      <NavIcon name="battery" size={13} />
                      <span>{t(lang, 'home.btn_battery')}</span>
                    </button>
                  </div>

                  {canSleep && (
                    <button
                      type="button"
                      disabled={busy}
                      class={`button is-small tm-car-sleep-btn ${busy ? 'is-loading' : ''}`}
                      onClick={() => onSleep(id)}
                    >
                      {t(lang, 'home.btn_try_sleep')}
                    </button>
                  )}
                  {canCancelSleep && (
                    <button
                      type="button"
                      disabled={busy}
                      class={`button is-small is-warning is-light tm-car-sleep-btn ${busy ? 'is-loading' : ''}`}
                      onClick={() => onResume(id)}
                    >
                      {t(lang, 'home.btn_cancel_sleep')}
                    </button>
                  )}
                </div>
              </div>
            </div>
          </div>
  );
}

export function HomeView({
  bootstrap,
  carId,
  lang,
  onRefreshBootstrap,
  onOpenDashboard,
}: Props) {
  const { settings, cars } = bootstrap;
  const prefs = bootstrap.feature_prefs || DEFAULT_FEATURE_PREFS;
  const c = useThemeColors();
  const [busyCar, setBusyCar] = useState<number | null>(null);
  const [incompleteMap, setIncompleteMap] = useState<Record<number, IncompleteResponse>>({});
  const [err, setErr] = useState<string | null>(null);
  const [homeData, setHomeData] = useState<Awaited<ReturnType<typeof api.homeSummary>> | null>(null);
  const [homeLoading, setHomeLoading] = useState(true);
  const [homeErr, setHomeErr] = useState<string | null>(null);
  const [homeRetryNonce, setHomeRetryNonce] = useState(0);
  const [timelineCar, setTimelineCar] = useState<{ id: number; name: string } | null>(null);
  const [tempBins, setTempBins] = useState<EfficiencyTempBin[]>([]);
  const [reordering, setReordering] = useState(false);
  const [localOrder, setLocalOrder] = useState<string[]>(
    prefs.home_card_order || DEFAULT_FEATURE_PREFS.home_card_order
  );

  useEffect(() => {
    setLocalOrder(prefs.home_card_order || DEFAULT_FEATURE_PREFS.home_card_order);
  }, [prefs.home_card_order?.join(',')]);

  const activeCars = cars.filter((c) => c.settings.enabled);
  const selectedCar =
    (carId != null ? cars.find((c) => c.car.id === carId) : undefined) ?? activeCars[0] ?? null;
  const summaryCarId = selectedCar?.car.id ?? null;

  useEffect(() => {
    const ac = new AbortController();
    activeCars
      .filter((c) => c.car.id !== summaryCarId)
      .forEach((c) => {
        dashboardsApi
          .incomplete(c.car.id, ac.signal)
          .then((res) => {
            if (!ac.signal.aborted) {
              setIncompleteMap((prev) => ({ ...prev, [c.car.id]: res }));
            }
          })
          .catch((e) => {
            if (isAbortError(e) || ac.signal.aborted) return;
          });
      });
    return () => {
      ac.abort();
    };
  }, [summaryCarId, activeCars.map((c) => c.car.id).join(',')]);

  useEffect(() => {
    if (summaryCarId == null) {
      setHomeData(null);
      setHomeErr(null);
      setHomeLoading(false);
      return;
    }
    const ac = new AbortController();
    setHomeData(null);
    setHomeErr(null);
    setHomeLoading(true);
    api
      .homeSummary(summaryCarId, ac.signal)
      .then((res) => {
        if (ac.signal.aborted) return;
        setHomeErr(null);
        setHomeData(res);
        setIncompleteMap((prev) => ({ ...prev, [summaryCarId]: res.incomplete }));
      })
      .catch((e) => {
        if (ac.signal.aborted || isAbortError(e)) return;
        setHomeErr(e?.message || String(e));
      })
      .finally(() => {
        if (!ac.signal.aborted) setHomeLoading(false);
      });
    return () => {
      ac.abort();
    };
  }, [summaryCarId, homeRetryNonce]);

  useEffect(() => {
    if (summaryCarId == null || !prefs.home_temp_card_enabled) {
      setTempBins([]);
      return;
    }
    const ac = new AbortController();
    featureApi
      .efficiencyByTemp(summaryCarId, '90d', ac.signal)
      .then((res) => {
        if (!ac.signal.aborted) setTempBins(res);
      })
      .catch(() => {
        if (!ac.signal.aborted) setTempBins([]);
      });
    return () => ac.abort();
  }, [summaryCarId, prefs.home_temp_card_enabled]);

  const visibleOrder = localOrder.filter(
    (id) => id !== 'temp_efficiency' || prefs.home_temp_card_enabled
  );

  async function moveHomeSection(visIdx: number, delta: number) {
    const targetVisIdx = visIdx + delta;
    if (targetVisIdx < 0 || targetVisIdx >= visibleOrder.length) return;
    const idA = visibleOrder[visIdx];
    const idB = visibleOrder[targetVisIdx];
    const idxA = localOrder.indexOf(idA);
    const idxB = localOrder.indexOf(idB);
    if (idxA < 0 || idxB < 0) return;
    const next = [...localOrder];
    [next[idxA], next[idxB]] = [next[idxB], next[idxA]];
    setLocalOrder(next);
    try {
      await featureApi.patchPrefs({ home_card_order: next });
      await onRefreshBootstrap();
    } catch {
      // Revert silently on error
      setLocalOrder(prefs.home_card_order || DEFAULT_FEATURE_PREFS.home_card_order);
    }
  }

  async function doSleep(carId: number) {
    setBusyCar(carId);
    setErr(null);
    try {
      await api.sleepCar(carId);
      await onRefreshBootstrap();
    } catch (e: any) {
      setErr(e?.message || String(e));
    } finally {
      setBusyCar(null);
    }
  }

  async function doResume(carId: number) {
    setBusyCar(carId);
    setErr(null);
    try {
      await api.resumeCar(carId);
      await onRefreshBootstrap();
    } catch (e: any) {
      setErr(e?.message || String(e));
    } finally {
      setBusyCar(null);
    }
  }

  if (cars.length === 0) {
    return (
      <div class="box has-text-centered py-6">
        <p class="title is-5">{t(lang, 'home.no_cars')}</p>
        <p class="subtitle is-6">{t(lang, 'home.no_cars_sub')}</p>
      </div>
    );
  }

  if (activeCars.length === 0) {
    return (
      <div class="box has-text-centered py-6">
        <p class="title is-5">{t(lang, 'home.all_disabled')}</p>
        <p class="subtitle is-6">{t(lang, 'home.all_disabled_sub')}</p>
      </div>
    );
  }

  return (
    <div>
      {err && <div class="notification is-danger is-light">{err}</div>}

      {activeCars.some((c) => {
        const inc = incompleteMap[c.car.id];
        return inc && (inc.drives.length > 0 || inc.charges.length > 0);
      }) && (
        <div class="notification is-warning is-light is-size-7 mb-4 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center" style={{ gap: '0.5rem' }}>
          <div>
            <strong>{t(lang, 'home.incomplete_title')}</strong>
            {activeCars.map((c) => {
              const inc = incompleteMap[c.car.id];
              if (!inc || (inc.drives.length === 0 && inc.charges.length === 0)) return null;
              return (
                <span key={c.car.id} class="mr-3">
                  {c.car.name || c.car.vin}:{' '}
                  {inc.drives.length > 0 && (
                    <a onClick={() => onOpenDashboard('Y8upc6ZRk', c.car.id)}>
                      {t(lang, 'home.incomplete_drives', { n: inc.drives.length })}
                    </a>
                  )}{' '}
                  {inc.charges.length > 0 && (
                    <a onClick={() => onOpenDashboard('TSmNYvRRk', c.car.id)}>
                      {t(lang, 'home.incomplete_charges', { n: inc.charges.length })}
                    </a>
                  )}
                </span>
              );
            })}
          </div>
          <span>{t(lang, 'home.incomplete_hint')}</span>
        </div>
      )}

      {activeCars.map((info) => (
        <CarCard
          key={info.car.id}
          info={info}
          settings={settings}
          prefs={prefs}
          lang={lang}
          busy={busyCar === info.car.id}
          onSleep={doSleep}
          onResume={doResume}
          onOpenTimeline={(cid, name) => setTimelineCar({ id: cid, name })}
          onOpenDashboard={onOpenDashboard}
        />
      ))}

      {summaryCarId != null && selectedCar && (() => {
        const isMi = settings.unit_of_length === 'mi';
        const distUnit = isMi ? 'mi' : 'km';
        const hasSummary = !homeLoading && !homeErr && homeData != null;

        const kpi = homeData?.kpi_30d;
        const totalDist = Number(kpi?.total_distance) || 0;
        const totalMin = Number(kpi?.total_duration_min) || 0;
        const driveCount = Number(kpi?.drive_count) || 0;
        const totalKwhUsed = Number(kpi?.total_consumption_kwh) || 0;
        const avgKwhPer100 =
          totalDist > 0.1 ? (totalKwhUsed / totalDist) * 100 : 0;

        const addedKwh = Number(kpi?.total_added_kwh) || 0;
        const totalCost = Number(kpi?.total_cost) || 0;

        const battery = homeData?.battery ?? null;
        const usableNow =
          battery?.current_capacity_kwh ??
          battery?.latest_usable_kwh ??
          null;
        const usableNew =
          battery?.usable_capacity_new_kwh ??
          battery?.original_usable_kwh ??
          null;
        const healthPct =
          battery?.health_pct ??
          (usableNow != null && usableNew != null && usableNew > 0
            ? (usableNow / usableNew) * 100
            : null);

        const recentDrives = homeData?.recent_drives ?? [];
        const recentCharges = homeData?.recent_charges ?? [];
        const summaryCarName = selectedCar.car.name || selectedCar.car.vin || `#${summaryCarId}`;
        const fmtShortDate = (raw: string | number) => {
          let input: string | number = raw;
          if (typeof raw === 'string') {
            const trimmed = raw.trim();
            input =
              trimmed.length >= 10 && !trimmed.endsWith('Z') && !/[+-]\d\d:?\d\d$/.test(trimmed)
                ? `${trimmed.replace(' ', 'T')}Z`
                : trimmed;
          }
          const d = new Date(input);
          if (Number.isNaN(d.getTime())) return String(raw).slice(0, 16);
          const mm = String(d.getMonth() + 1).padStart(2, '0');
          const dd = String(d.getDate()).padStart(2, '0');
          const hh = String(d.getHours()).padStart(2, '0');
          const mi = String(d.getMinutes()).padStart(2, '0');
          return `${mm}-${dd} ${hh}:${mi}`;
        };

        return (
          <div class="tm-home-bento">
            <div class="tm-bento-scope">
              <span>
                {cars.length > 1 && (
                  <>
                    {lang === 'zh' ? '统计车辆' : 'Summary'}: <strong>{summaryCarName}</strong>
                    {!selectedCar.settings.enabled ? ` (${t(lang, 'common.disabled')})` : ''}
                  </>
                )}
              </span>
              <button
                type="button"
                class="button is-small is-light"
                onClick={() => setReordering((v) => !v)}
              >
                {reordering ? t(lang, 'home.done') : t(lang, 'home.customize')}
              </button>
            </div>
            {homeErr && (
              <div class="notification is-warning is-light is-size-7 py-2 px-3 mb-0 is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center" style={{ gap: '0.5rem' }}>
                <span>{t(lang, 'common.load_failed')}: {homeErr}</span>
                <button
                  type="button"
                  class="button is-small is-warning"
                  onClick={() => setHomeRetryNonce((n) => n + 1)}
                >
                  {t(lang, 'common.retry')}
                </button>
              </div>
            )}
            {visibleOrder.map((secId, secIdx) => {
              const orderCtrl = reordering ? (
                <div class="tm-bento-order-bar">
                  <button type="button" class="button is-small" disabled={secIdx === 0} onClick={() => moveHomeSection(secIdx, -1)}>
                    ↑
                  </button>
                  <button type="button" class="button is-small" disabled={secIdx === visibleOrder.length - 1} onClick={() => moveHomeSection(secIdx, 1)}>
                    ↓
                  </button>
                </div>
              ) : null;

              if (secId === 'kpis') {
                return (
                  <div key="kpis">
                    {orderCtrl}
                    <div class="tm-bento-kpis">
              <div class="tm-bento-card" onClick={() => onOpenDashboard('Y8upc6ZRk', summaryCarId)}>
                <div class="tm-bento-head">
                  <div class="tm-bento-label">{t(lang, 'home.kpi_30d_distance')}</div>
                  <span class="tm-bento-icon" aria-hidden="true">
                    <NavIcon name="drives" size={14} />
                  </span>
                </div>
                <div class="tm-bento-value is-tabular">
                  {homeLoading ? (
                    <span class="tm-shimmer" style={{ width: '92px', height: '24px' }} />
                  ) : hasSummary ? (
                    <>
                      {Math.round(totalDist).toLocaleString('en-US')}{' '}
                      <span class="tm-bento-unit">{distUnit}</span>
                    </>
                  ) : (
                    '—'
                  )}
                </div>
                <div class="tm-bento-sub is-tabular">
                  {homeLoading
                    ? t(lang, 'common.loading')
                    : homeErr
                    ? t(lang, 'common.load_failed')
                    : hasSummary
                    ? t(lang, 'home.kpi_30d_drives_sub', {
                        n: driveCount,
                        h: (totalMin / 60).toFixed(1),
                      })
                    : '—'}
                </div>
              </div>

              <div class="tm-bento-card" onClick={() => onOpenDashboard('fu4SiQgWz', summaryCarId)}>
                <div class="tm-bento-head">
                  <div class="tm-bento-label">{t(lang, 'home.kpi_efficiency')}</div>
                  <span class="tm-bento-icon" aria-hidden="true">
                    <NavIcon name="efficiency" size={14} />
                  </span>
                </div>
                <div class="tm-bento-value is-tabular">
                  {homeLoading ? (
                    <span class="tm-shimmer" style={{ width: '92px', height: '24px' }} />
                  ) : hasSummary && avgKwhPer100 > 0 ? (
                    <>
                      {avgKwhPer100.toFixed(1)}{' '}
                      <span class="tm-bento-unit">kWh/100{distUnit}</span>
                    </>
                  ) : (
                    '—'
                  )}
                </div>
                <div class="tm-bento-sub is-tabular">
                  {homeLoading
                    ? t(lang, 'common.loading')
                    : homeErr
                    ? t(lang, 'common.load_failed')
                    : hasSummary
                    ? t(lang, 'home.kpi_eff_sub', { kwh: totalKwhUsed.toFixed(1) })
                    : '—'}
                </div>
              </div>

              <div class="tm-bento-card" onClick={() => onOpenDashboard('TSmNYvRRk', summaryCarId)}>
                <div class="tm-bento-head">
                  <div class="tm-bento-label">{t(lang, 'home.kpi_30d_charge')}</div>
                  <span class="tm-bento-icon" aria-hidden="true">
                    <NavIcon name="charges" size={14} />
                  </span>
                </div>
                <div class="tm-bento-value is-tabular">
                  {homeLoading ? (
                    <span class="tm-shimmer" style={{ width: '92px', height: '24px' }} />
                  ) : hasSummary ? (
                    <>
                      {addedKwh.toFixed(1)} <span class="tm-bento-unit">kWh</span>
                    </>
                  ) : (
                    '—'
                  )}
                </div>
                <div class="tm-bento-sub is-tabular">
                  {homeLoading
                    ? t(lang, 'common.loading')
                    : homeErr
                    ? t(lang, 'common.load_failed')
                    : hasSummary
                    ? t(lang, 'home.kpi_charge_sub', { cost: totalCost.toFixed(2) })
                    : '—'}
                </div>
              </div>

              <div class="tm-bento-card" onClick={() => onOpenDashboard('jchmRiqUfXgTM', summaryCarId)}>
                <div class="tm-bento-head">
                  <div class="tm-bento-label">{t(lang, 'home.kpi_battery')}</div>
                  <span class="tm-bento-icon" aria-hidden="true">
                    <NavIcon name="battery" size={14} />
                  </span>
                </div>
                <div class="tm-bento-value is-tabular">
                  {homeLoading ? (
                    <span class="tm-shimmer" style={{ width: '84px', height: '24px' }} />
                  ) : hasSummary && healthPct != null ? (
                    <>
                      {healthPct.toFixed(1)}
                      <span class="tm-bento-unit">%</span>
                    </>
                  ) : (
                    '—'
                  )}
                </div>
                <div class="tm-bento-sub is-tabular">
                  {homeLoading
                    ? t(lang, 'common.loading')
                    : homeErr
                    ? t(lang, 'common.load_failed')
                    : hasSummary
                    ? t(lang, 'home.kpi_battery_sub', {
                        kwh: usableNow != null ? usableNow.toFixed(1) : '—',
                      })
                    : '—'}
                </div>
              </div>
            </div>
                  </div>
                );
              }

              if (secId === 'temp_efficiency') {
                if (!prefs.home_temp_card_enabled) return null;
                const vals = tempBins.map((b) =>
                  Number((isMi ? b.wh_per_km * 1.609344 : b.wh_per_km).toFixed(0))
                );
                let bestIdx = -1;
                let minWh = Infinity;
                let maxWh = -Infinity;
                vals.forEach((v, i) => {
                  if (v < minWh) {
                    minWh = v;
                    bestIdx = i;
                  }
                  if (v > maxWh) maxWh = v;
                });
                const best = bestIdx >= 0 ? tempBins[bestIdx] : null;
                const spread = Number.isFinite(minWh) && Number.isFinite(maxWh) ? maxWh - minWh : 0;
                const padY = Math.max(14, spread * 0.45);
                const minY = Number.isFinite(minWh) ? Math.max(0, Math.floor((minWh - padY) / 10) * 10) : 0;
                const maxY = Number.isFinite(maxWh) ? Math.ceil((maxWh + padY) / 10) * 10 : 200;
                const maxDist = Math.max(...tempBins.map((b) => b.distance_km), 1);
                const lineColor = c.palette[0] || '#3b82f6';
                const bestColor = '#16a34a';
                const tempChartOpt = {
                  tooltip: {
                    trigger: 'axis',
                    formatter: (params: any) => {
                      const arr = Array.isArray(params) ? params : [params];
                      const p = arr[arr.length - 1];
                      const idx = p?.dataIndex ?? -1;
                      const b = tempBins[idx];
                      if (!b) return '';
                      const tempLabel =
                        settings.unit_of_temperature === 'F'
                          ? `${Math.round((b.temp_c * 9) / 5 + 32)}°F`
                          : `${b.temp_c}°C`;
                      const wh = vals[idx];
                      const dist = fmtLen(b.distance_km, settings.unit_of_length, 1);
                      return lang === 'zh'
                        ? `<div style="font-variant-numeric:tabular-nums"><strong>${tempLabel}</strong><br/>能耗：<b>${wh} Wh/${distUnit}</b><br/>行程：${b.drive_count} 次 · ${dist}</div>`
                        : `<div style="font-variant-numeric:tabular-nums"><strong>${tempLabel}</strong><br/>Efficiency: <b>${wh} Wh/${distUnit}</b><br/>Sample: ${b.drive_count} drives · ${dist}</div>`;
                    },
                  },
                  grid: { left: 10, right: 16, top: 38, bottom: 22, containLabel: true },
                  xAxis: {
                    type: 'category',
                    boundaryGap: true,
                    axisLine: { show: false },
                    axisTick: { show: false },
                    data: tempBins.map((b) =>
                      settings.unit_of_temperature === 'F'
                        ? `${Math.round((b.temp_c * 9) / 5 + 32)}°F`
                        : `${b.temp_c}°C`
                    ),
                    axisLabel: { color: c.muted, fontSize: 11, margin: 10 },
                  },
                  yAxis: [
                    {
                      type: 'value',
                      name: `Wh/${distUnit}`,
                      nameGap: 14,
                      nameTextStyle: { color: c.muted, fontSize: 11, align: 'left' },
                      min: minY,
                      max: maxY,
                      splitNumber: 4,
                      axisLine: { show: false },
                      axisTick: { show: false },
                      axisLabel: { color: c.muted, fontSize: 10 },
                      splitLine: { lineStyle: { color: c.grid, type: 'dashed' } },
                    },
                    {
                      type: 'value',
                      show: false,
                      min: 0,
                      max: maxDist * 3.4,
                    },
                  ],
                  series: [
                    {
                      name: lang === 'zh' ? '样本里程' : 'Sample distance',
                      type: 'bar',
                      yAxisIndex: 1,
                      barMaxWidth: 16,
                      silent: true,
                      itemStyle: {
                        color: c.muted,
                        opacity: 0.14,
                        borderRadius: [4, 4, 0, 0],
                      },
                      data: tempBins.map((b) => Number(b.distance_km.toFixed(1))),
                    },
                    {
                      name: `Wh/${distUnit}`,
                      type: 'line',
                      smooth: 0.35,
                      symbol: 'circle',
                      symbolSize: (_val: any, params: any) => (params.dataIndex === bestIdx ? 10 : 7),
                      lineStyle: { width: 2.5, color: lineColor },
                      itemStyle: {
                        color: lineColor,
                        borderWidth: 2,
                        borderColor: c.bg || '#ffffff',
                      },
                      areaStyle: {
                        color: {
                          type: 'linear',
                          x: 0,
                          y: 0,
                          x2: 0,
                          y2: 1,
                          colorStops: [
                            { offset: 0, color: hexAlpha(lineColor, 0.22) },
                            { offset: 1, color: hexAlpha(lineColor, 0.01) },
                          ],
                        },
                      },
                      data: vals.map((v, i) =>
                        i === bestIdx
                          ? {
                              value: v,
                              itemStyle: { color: bestColor, borderColor: c.bg || '#ffffff', borderWidth: 2 },
                              label: {
                                show: true,
                                position: 'top',
                                distance: 7,
                                formatter: `${v}`,
                                color: bestColor,
                                fontWeight: 700,
                                fontSize: 11,
                              },
                            }
                          : v
                      ),
                    },
                  ],
                };
                return (
                  <div key="temp_efficiency">
                    {orderCtrl}
                    <div class="tm-bento-panel">
                      <div class="tm-bento-panel-head" style={{ flexWrap: 'wrap', gap: '0.5rem' }}>
                        <span class="tm-bento-panel-title">{t(lang, 'home.temp_card_title')}</span>
                        <div class="tm-temp-chips">
                          {best && (
                            <span class="tm-temp-chip is-best is-tabular">
                              {lang === 'zh' ? '最佳' : 'Best'} {fmtTemp(best.temp_c, settings.unit_of_temperature)} · {vals[bestIdx]} Wh/{distUnit}
                            </span>
                          )}
                          {spread >= 5 && (
                            <span class="tm-temp-chip is-tabular">
                              {lang === 'zh' ? '温差' : 'Spread'} +{spread} Wh/{distUnit}
                            </span>
                          )}
                          <button
                            type="button"
                            class="tm-bento-link ml-1"
                            onClick={() => onOpenDashboard('fu4SiQgWz', summaryCarId)}
                          >
                            {t(lang, 'home.view_all')}
                          </button>
                        </div>
                      </div>
                      {tempBins.length === 0 ? (
                        <p class="is-size-7 has-text-grey py-3">{t(lang, 'common.no_data')}</p>
                      ) : (
                        <LazyEChart height={205} lang={lang} option={tempChartOpt} />
                      )}
                    </div>
                  </div>
                );
              }

              return (
                <div key="activity">
                  {orderCtrl}
            <div class="tm-bento-activity">
              <div class="tm-bento-panel">
                <div class="tm-bento-panel-head">
                  <span class="tm-bento-panel-title">
                    {t(lang, 'home.recent_drives')}
                    {hasSummary ? ` (${recentDrives.length})` : ''}
                  </span>
                  <button
                    type="button"
                    class="tm-bento-link"
                    onClick={() => onOpenDashboard('Y8upc6ZRk', summaryCarId)}
                  >
                    {t(lang, 'home.view_all')}
                  </button>
                </div>
                {homeLoading ? (
                  <p class="is-size-7 has-text-grey py-3">{t(lang, 'common.loading')}</p>
                ) : homeErr ? (
                  <p class="is-size-7 has-text-danger py-3">{t(lang, 'common.load_failed')}</p>
                ) : recentDrives.length === 0 ? (
                  <p class="is-size-7 has-text-grey py-3">{t(lang, 'home.no_recent')}</p>
                ) : (
                  <div class="tm-activity-list">
                    {recentDrives.map((d) => {
                      const dDist = Number(d.distance) || 0;
                      const dKwh = Number(d.consumption_kwh) || 0;
                      const eff100 = dDist > 0.1 && dKwh > 0 ? (dKwh / dDist) * 100 : null;
                      return (
                        <button
                          key={d.drive_id}
                          type="button"
                          class="tm-activity-row"
                          onClick={() =>
                            onOpenDashboard('zm7wN6Zgz', summaryCarId, {
                              vars: { drive_id: String(d.drive_id) },
                            })
                          }
                        >
                          <span class="tm-activity-icon" aria-hidden="true">
                            <NavIcon name="drives" size={14} />
                          </span>
                          <div class="tm-activity-main">
                            <span class="tm-activity-route">
                              {d.start_address || '—'} → {d.end_address || '—'}
                            </span>
                            <span class="tm-activity-meta is-tabular">
                              {fmtShortDate(d.start_date || d.start_date_ts)} · {d.duration_min ?? 0} min
                              {(d.collapsed_count ?? 0) > 0 && (
                                <span class="tag is-light is-small ml-1" title={lang === 'zh' ? '已折叠短距离挪车' : 'Short reposition drives folded'}>
                                  +{d.collapsed_count}
                                </span>
                              )}
                            </span>
                          </div>
                          <div class="tm-activity-right is-tabular">
                            <strong>
                              {dDist.toFixed(1)} {distUnit}
                            </strong>
                            <span>{eff100 != null ? `${eff100.toFixed(1)} kWh/100${distUnit}` : ''}</span>
                          </div>
                          <span class="tm-activity-arrow" aria-hidden="true">›</span>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>

              <div class="tm-bento-panel">
                <div class="tm-bento-panel-head">
                  <span class="tm-bento-panel-title">
                    {t(lang, 'home.recent_charges')}
                    {hasSummary ? ` (${recentCharges.length})` : ''}
                  </span>
                  <button
                    type="button"
                    class="tm-bento-link"
                    onClick={() => onOpenDashboard('TSmNYvRRk', summaryCarId)}
                  >
                    {t(lang, 'home.view_all')}
                  </button>
                </div>
                {homeLoading ? (
                  <p class="is-size-7 has-text-grey py-3">{t(lang, 'common.loading')}</p>
                ) : homeErr ? (
                  <p class="is-size-7 has-text-danger py-3">{t(lang, 'common.load_failed')}</p>
                ) : recentCharges.length === 0 ? (
                  <p class="is-size-7 has-text-grey py-3">{t(lang, 'home.no_recent')}</p>
                ) : (
                  <div class="tm-activity-list">
                    {recentCharges.map((c) => {
                      const added = Number(c.charge_energy_added) || 0;
                      const cost = Number(c.cost);
                      return (
                        <button
                          key={c.id}
                          type="button"
                          class="tm-activity-row"
                          onClick={() =>
                            onOpenDashboard('BHhxFeZRz', summaryCarId, {
                              vars: { charging_process_id: String(c.id) },
                            })
                          }
                        >
                          <span class="tm-activity-icon is-charge" aria-hidden="true">
                            <NavIcon name="soc" size={14} />
                          </span>
                          <div class="tm-activity-main">
                            <span class="tm-activity-route">
                              {c.location || c.charger_type || '—'} ·{' '}
                              {c.start_battery_level ?? '—'}% → {c.end_battery_level ?? '—'}%
                            </span>
                            <span class="tm-activity-meta is-tabular">
                              {fmtShortDate(c.start_date)} · {c.duration_min ?? 0} min
                              {c.charger_type && (
                                <span class="tm-charger-badge">{c.charger_type}</span>
                              )}
                            </span>
                          </div>
                          <div class="tm-activity-right is-tabular">
                            <strong>+{added.toFixed(1)} kWh</strong>
                            <span>
                              {!Number.isNaN(cost) && c.cost != null
                                ? cost.toFixed(2)
                                : c.charger_type}
                            </span>
                          </div>
                          <span class="tm-activity-arrow" aria-hidden="true">›</span>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
            </div>
                </div>
              );
            })}
          </div>
        );
      })()}

      {timelineCar && (
        <DayTimelineDrawer
          carId={timelineCar.id}
          carName={timelineCar.name}
          lang={lang}
          onClose={() => setTimelineCar(null)}
          onOpenDrive={(did) =>
            onOpenDashboard('zm7wN6Zgz', timelineCar.id, { vars: { drive_id: String(did) } })
          }
          onOpenCharge={(cid) =>
            onOpenDashboard('BHhxFeZRz', timelineCar.id, {
              vars: { charging_process_id: String(cid) },
            })
          }
        />
      )}
    </div>
  );
}
