import { useEffect, useState } from 'preact/hooks';
import {
  api,
  BatteryHealthReport,
  BootstrapData,
  CarInfo,
  ChargeListRow,
  ChargesSummary,
  dashboardsApi,
  DriveRow,
  fmtLen,
  fmtPress,
  fmtTemp,
  GlobalSettings,
  IncompleteResponse,
  TimeRangeQuery,
} from '../lib/api';
import { useLiveCarSummary } from '../lib/liveStore';
import { CarStatusIcons, OsmMap } from '../components/GrafanaWidgets';
import { formatTeslaModelLabel, TeslaVehicleSvg, TpmsChassisWidget } from '../components/TeslaIcons';
import { Lang, t, translateVehicleState } from '../lib/i18n';

interface Props {
  bootstrap: BootstrapData;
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

interface CarCardProps {
  info: CarInfo;
  settings: GlobalSettings;
  lang: Lang;
  busy: boolean;
  onSleep: (id: number) => void;
  onResume: (id: number) => void;
  onOpenDashboard: Props['onOpenDashboard'];
}

function CarCard({
  info,
  settings,
  lang,
  busy,
  onSleep,
  onResume,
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
            <p class="title is-5 mb-1" title={info.car.vin}>
              {carName}
            </p>
            <p class="subtitle is-6 has-text-weight-light mb-0">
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
                    <span class={`has-text-weight-semibold ${st.cls}`}>{st.label}</span>
                    {summary.since_unix_ms > 0 && (
                      <span class="ml-2 is-size-7 has-text-grey">
                        {t(lang, 'home.for_duration')} {fmtStateDuration(summary.since_unix_ms, lang)}
                      </span>
                    )}
                    {summary.state === 'driving' && summary.speed != null && (
                      <span class="ml-2 is-tabular is-size-7">
                        {fmtLen(summary.speed, settings.unit_of_length, 0)}/h
                        {summary.power != null ? ` · ${summary.power} kW` : ''}
                      </span>
                    )}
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
                          <div class="is-flex is-align-items-center" style={{ gap: '0.5rem' }}>
                            <strong class="is-tabular">{soc != null ? `${soc}%` : '—'}</strong>
                            {summary.usable_battery_level != null &&
                              summary.usable_battery_level !== soc && (
                                <span class="is-size-7 has-text-grey">
                                  ({summary.usable_battery_level}% {t(lang, 'home.usable')})
                                </span>
                              )}
                            {soc != null && (
                              <progress
                                class={`progress is-small mb-0 ${soc > 20 ? 'is-success' : 'is-warning'}`}
                                style={{ maxWidth: '120px' }}
                                value={soc}
                                max={100}
                              />
                            )}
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
                              <span class="ml-1 is-size-7 has-text-grey">({summary.elevation} m)</span>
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
              </div>
            )}
            </div>
                )}

                <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center" style={{ gap: '0.5rem' }}>
                  <div class="buttons are-small mb-0">
                    <button type="button" class="button mb-0" onClick={() => onOpenDashboard('kOuP_Fggz', id)}>
                      {t(lang, 'home.btn_overview')}
                    </button>
                    <button type="button" class="button mb-0" onClick={() => onOpenDashboard('Y8upc6ZRk', id)}>
                      {t(lang, 'home.btn_drives')}
                    </button>
                    <button type="button" class="button mb-0" onClick={() => onOpenDashboard('TSmNYvRRk', id)}>
                      {t(lang, 'home.btn_charges')}
                    </button>
                    <button type="button" class="button mb-0" onClick={() => onOpenDashboard('jchmRiqUfXgTM', id)}>
                      {t(lang, 'home.btn_battery')}
                    </button>
                  </div>

                  {canSleep && (
                    <button
                      type="button"
                      disabled={busy}
                      class={`button is-small is-fullwidth ${busy ? 'is-loading' : ''}`}
                      onClick={() => onSleep(id)}
                    >
                      {t(lang, 'home.btn_try_sleep')}
                    </button>
                  )}
                  {canCancelSleep && (
                    <button
                      type="button"
                      disabled={busy}
                      class={`button is-small is-warning is-light is-fullwidth ${busy ? 'is-loading' : ''}`}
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
  lang,
  onRefreshBootstrap,
  onOpenDashboard,
}: Props) {
  const { settings, cars } = bootstrap;
  const [busyCar, setBusyCar] = useState<number | null>(null);
  const [incompleteMap, setIncompleteMap] = useState<Record<number, IncompleteResponse>>({});
  const [err, setErr] = useState<string | null>(null);
  const [drives30d, setDrives30d] = useState<DriveRow[]>([]);
  const [drivesLoading, setDrivesLoading] = useState(true);
  const [charges30d, setCharges30d] = useState<{ items: ChargeListRow[]; summary: ChargesSummary | null }>({
    items: [],
    summary: null,
  });
  const [battery, setBattery] = useState<BatteryHealthReport | null>(null);

  const activeCars = cars.filter((c) => c.settings.enabled);
  const primaryCarId = activeCars[0]?.car.id ?? null;

  useEffect(() => {
    activeCars.forEach((c) => {
      dashboardsApi
        .incomplete(c.car.id)
        .then((res) => setIncompleteMap((prev) => ({ ...prev, [c.car.id]: res })))
        .catch(() => {});
    });
  }, [activeCars.map((c) => c.car.id).join(',')]);

  useEffect(() => {
    if (primaryCarId == null) return;
    let cancelled = false;
    setDrivesLoading(true);
    api
      .drives(primaryCarId, { range: '30d', include_reduced_range: false })
      .then((rows) => {
        if (!cancelled) setDrives30d(Array.isArray(rows) ? rows : []);
      })
      .catch(() => {})
      .finally(() => {
        if (!cancelled) setDrivesLoading(false);
      });
    api
      .charges(primaryCarId, undefined, undefined, '30d')
      .then((res) => {
        if (!cancelled) {
          setCharges30d({
            items: Array.isArray(res?.items) ? res.items : [],
            summary: res?.summary ?? null,
          });
        }
      })
      .catch(() => {});
    api
      .batteryHealth(primaryCarId)
      .then((rep) => {
        if (!cancelled) setBattery(rep ?? null);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [primaryCarId]);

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
          lang={lang}
          busy={busyCar === info.car.id}
          onSleep={doSleep}
          onResume={doResume}
          onOpenDashboard={onOpenDashboard}
        />
      ))}

      {primaryCarId != null && (() => {
        const isMi = settings.unit_of_length === 'mi';
        const distUnit = isMi ? 'mi' : 'km';

        // `/api/drives` already returns distance in `settings.unit_of_length`.
        const totalDist = drives30d.reduce((acc, d) => acc + (Number(d.distance) || 0), 0);
        const totalMin = drives30d.reduce((acc, d) => acc + (Number(d.duration_min) || 0), 0);
        const totalKwhUsed = drives30d.reduce((acc, d) => acc + (Number(d.consumption_kwh) || 0), 0);
        const avgKwhPer100 =
          totalDist > 0.1 ? (totalKwhUsed / totalDist) * 100 : 0;

        const addedKwh = Number(charges30d.summary?.total_added_kwh) ||
          charges30d.items.reduce((acc, c) => acc + (Number(c.charge_energy_added) || 0), 0);
        const totalCost = Number(charges30d.summary?.total_cost) ||
          charges30d.items.reduce((acc, c) => acc + (Number(c.cost) || 0), 0);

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

        const recentDrives = [...drives30d]
          .sort((a, b) => (b.start_date_ts || 0) - (a.start_date_ts || 0))
          .slice(0, 5);
        const recentCharges = charges30d.items.slice(0, 5);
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
            <div class="tm-bento-kpis">
              <div class="tm-bento-card" onClick={() => onOpenDashboard('Y8upc6ZRk', primaryCarId)}>
                <div class="tm-bento-label">{t(lang, 'home.kpi_30d_distance')}</div>
                <div class="tm-bento-value is-tabular">
                  {drivesLoading ? '…' : Math.round(totalDist).toLocaleString('en-US')}{' '}
                  <span class="tm-bento-unit">{distUnit}</span>
                </div>
                <div class="tm-bento-sub is-tabular">
                  {drivesLoading
                    ? t(lang, 'common.loading')
                    : t(lang, 'home.kpi_30d_drives_sub', {
                        n: drives30d.length,
                        h: (totalMin / 60).toFixed(1),
                      })}
                </div>
              </div>

              <div class="tm-bento-card" onClick={() => onOpenDashboard('fu4SiQgWz', primaryCarId)}>
                <div class="tm-bento-label">{t(lang, 'home.kpi_efficiency')}</div>
                <div class="tm-bento-value is-tabular">
                  {drivesLoading ? '…' : avgKwhPer100 > 0 ? avgKwhPer100.toFixed(1) : '—'}{' '}
                  <span class="tm-bento-unit">kWh/100{distUnit}</span>
                </div>
                <div class="tm-bento-sub is-tabular">
                  {drivesLoading ? t(lang, 'common.loading') : t(lang, 'home.kpi_eff_sub', { kwh: totalKwhUsed.toFixed(1) })}
                </div>
              </div>

              <div class="tm-bento-card" onClick={() => onOpenDashboard('TSmNYvRRk', primaryCarId)}>
                <div class="tm-bento-label">{t(lang, 'home.kpi_30d_charge')}</div>
                <div class="tm-bento-value is-tabular">
                  {addedKwh.toFixed(1)} <span class="tm-bento-unit">kWh</span>
                </div>
                <div class="tm-bento-sub is-tabular">
                  {t(lang, 'home.kpi_charge_sub', { cost: lang === 'zh' ? `¥ ${totalCost.toFixed(2)}` : totalCost.toFixed(2) })}
                </div>
              </div>

              <div class="tm-bento-card" onClick={() => onOpenDashboard('jchmRiqUfXgTM', primaryCarId)}>
                <div class="tm-bento-label">{t(lang, 'home.kpi_battery')}</div>
                <div class="tm-bento-value is-tabular">
                  {healthPct != null ? healthPct.toFixed(1) : '—'}
                  {healthPct != null && <span class="tm-bento-unit">%</span>}
                </div>
                <div class="tm-bento-sub is-tabular">
                  {t(lang, 'home.kpi_battery_sub', {
                    kwh: usableNow != null ? usableNow.toFixed(1) : '—',
                  })}
                </div>
              </div>
            </div>

            <div class="tm-bento-activity">
              <div class="tm-bento-panel">
                <div class="tm-bento-panel-head">
                  <span class="tm-bento-panel-title">
                    {t(lang, 'home.recent_drives')} ({recentDrives.length})
                  </span>
                  <button
                    type="button"
                    class="tm-bento-link"
                    onClick={() => onOpenDashboard('Y8upc6ZRk', primaryCarId)}
                  >
                    {t(lang, 'home.view_all')}
                  </button>
                </div>
                {drivesLoading ? (
                  <p class="is-size-7 has-text-grey py-3">{t(lang, 'common.loading')}</p>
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
                            onOpenDashboard('zm7wN6Zgz', primaryCarId, {
                              vars: { drive_id: String(d.drive_id) },
                            })
                          }
                        >
                          <div class="tm-activity-main">
                            <span class="tm-activity-route">
                              {d.start_address || '—'} → {d.end_address || '—'}
                            </span>
                            <span class="tm-activity-meta is-tabular">
                              {fmtShortDate(d.start_date || d.start_date_ts)} · {d.duration_min ?? 0} min
                            </span>
                          </div>
                          <div class="tm-activity-right is-tabular">
                            <strong>
                              {dDist.toFixed(1)} {distUnit}
                            </strong>
                            <span>{eff100 != null ? `${eff100.toFixed(1)} kWh/100${distUnit}` : ''}</span>
                          </div>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>

              <div class="tm-bento-panel">
                <div class="tm-bento-panel-head">
                  <span class="tm-bento-panel-title">
                    {t(lang, 'home.recent_charges')} ({recentCharges.length})
                  </span>
                  <button
                    type="button"
                    class="tm-bento-link"
                    onClick={() => onOpenDashboard('TSmNYvRRk', primaryCarId)}
                  >
                    {t(lang, 'home.view_all')}
                  </button>
                </div>
                {recentCharges.length === 0 ? (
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
                            onOpenDashboard('BHhxFeZRz', primaryCarId, {
                              vars: { charging_process_id: String(c.id) },
                            })
                          }
                        >
                          <div class="tm-activity-main">
                            <span class="tm-activity-route">
                              {c.location || c.charger_type || '—'} ·{' '}
                              {c.start_battery_level ?? '—'}% → {c.end_battery_level ?? '—'}%
                            </span>
                            <span class="tm-activity-meta is-tabular">
                              {fmtShortDate(c.start_date)} · {c.duration_min ?? 0} min
                            </span>
                          </div>
                          <div class="tm-activity-right is-tabular">
                            <strong>+{added.toFixed(1)} kWh</strong>
                            <span>
                              {!Number.isNaN(cost) && c.cost != null
                                ? lang === 'zh'
                                  ? `¥ ${cost.toFixed(2)}`
                                  : cost.toFixed(2)
                                : c.charger_type}
                            </span>
                          </div>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
            </div>
          </div>
        );
      })()}
    </div>
  );
}
