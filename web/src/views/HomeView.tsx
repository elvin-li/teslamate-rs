import { useEffect, useState } from 'preact/hooks';
import {
  api,
  BootstrapData,
  dashboardsApi,
  fmtLen,
  fmtPress,
  fmtTemp,
  IncompleteResponse,
  VehicleSummary,
} from '../lib/api';
import { CarStatusIcons, OsmMap } from '../components/GrafanaWidgets';

interface Props {
  bootstrap: BootstrapData;
  summaries: Record<string, VehicleSummary>;
  onRefreshBootstrap: () => Promise<void>;
  onOpenDashboard: (uid: string, carId: number) => void;
}

function fmtStateDuration(sinceMs: number): string {
  if (!sinceMs) return '';
  const sec = Math.max(0, Math.floor((Date.now() - sinceMs) / 1000));
  const d = Math.floor(sec / 86400);
  const h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

function fmtDurationHours(hours: number | null): string {
  if (hours == null || Number.isNaN(hours) || hours <= 0) return '—';
  const totalMin = Math.round(hours * 60);
  const h = Math.floor(totalMin / 60);
  const m = totalMin % 60;
  return h > 0 ? `${h}h ${m}m` : `${m}m`;
}

function stateText(state: string): { label: string; cls: string } {
  switch (state) {
    case 'driving':
      return { label: 'driving', cls: 'has-text-warning' };
    case 'charging':
      return { label: 'charging', cls: 'has-text-danger' };
    case 'asleep':
      return { label: 'asleep', cls: 'has-text-link' };
    case 'suspended':
      return { label: 'falling asleep', cls: 'has-text-warning' };
    case 'offline':
      return { label: 'offline', cls: 'has-text-grey' };
    case 'updating':
      return { label: 'updating', cls: 'has-text-info' };
    default:
      return { label: state || 'online', cls: 'has-text-success' };
  }
}

export function HomeView({
  bootstrap,
  summaries,
  onRefreshBootstrap,
  onOpenDashboard,
}: Props) {
  const { settings, cars } = bootstrap;
  const [busyCar, setBusyCar] = useState<number | null>(null);
  const [incompleteMap, setIncompleteMap] = useState<Record<number, IncompleteResponse>>({});
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    cars.forEach((c) => {
      dashboardsApi
        .incomplete(c.car.id)
        .then((res) => setIncompleteMap((prev) => ({ ...prev, [c.car.id]: res })))
        .catch(() => {});
    });
  }, [cars.map((c) => c.car.id).join(',')]);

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
        <p class="title is-5">No Vehicles Found</p>
        <p class="subtitle is-6">Sign in with your Tesla API tokens in Settings to start logging vehicles.</p>
      </div>
    );
  }

  return (
    <div>
      {err && <div class="notification is-danger is-light">{err}</div>}

      {cars.some((c) => {
        const inc = incompleteMap[c.car.id];
        return inc && (inc.drives.length > 0 || inc.charges.length > 0);
      }) && (
        <div class="notification is-warning is-light is-size-7 mb-4">
          <strong>Incomplete Data Detected: </strong>
          {cars.map((c) => {
            const inc = incompleteMap[c.car.id];
            if (!inc || (inc.drives.length === 0 && inc.charges.length === 0)) return null;
            return (
              <span key={c.car.id} class="mr-3">
                {c.car.name || c.car.vin}:{' '}
                {inc.drives.length > 0 && (
                  <a onClick={() => onOpenDashboard('Y8upc6ZRk', c.car.id)}>
                    {inc.drives.length} drive(s)
                  </a>
                )}{' '}
                {inc.charges.length > 0 && (
                  <a onClick={() => onOpenDashboard('bh1_X5fWz', c.car.id)}>
                    {inc.charges.length} charge(s)
                  </a>
                )}
              </span>
            );
          })}
          <span class="is-pulled-right">Repair in Settings → Advanced</span>
        </div>
      )}

      {cars.map((info) => {
        const id = info.car.id;
        const summary = summaries[String(id)];
        const carName =
          summary?.display_name ||
          info.car.name ||
          `Model ${info.car.model || ''} (${info.car.vin.slice(-6)})`;
        const st = stateText(summary?.state || 'offline');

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
          <div key={id} class="car card">
            <div class="card-image">
              {summary?.latitude != null && summary?.longitude != null ? (
                <OsmMap
                  center={[summary.latitude, summary.longitude]}
                  zoom={14}
                  height={220}
                  fillParent
                  heading={summary.heading}
                  showGcjToggle
                />
              ) : (
                <div
                  class="is-flex is-align-items-center is-justify-content-center is-size-7 has-text-grey"
                  style={{ height: '100%', minHeight: '220px' }}
                >
                  Waiting for GPS position…
                </div>
              )}
            </div>

            <div class="card-content">
              <div class="media mb-4">
                <div class="media-content">
                  <p class="title is-5 mb-1" title={info.car.vin}>
                    {carName}
                  </p>
                  <p class="subtitle is-6 has-text-weight-light mb-0">
                    Model {info.car.model || '?'}{' '}
                    <span title={info.car.trim_badging || undefined}>
                      {info.car.marketing_name || info.car.trim_badging || ''}
                    </span>
                    {!info.settings.enabled && ' · (Logging disabled)'}
                  </p>
                </div>
                {summary && <CarStatusIcons car={summary} />}
              </div>

              <div class="content">
                {!summary ? (
                  <p class="is-size-7 has-text-grey">Connecting telemetry…</p>
                ) : (
                  <table class="table is-narrow is-fullwidth mb-3">
                    <tbody>
                      <tr>
                        <th>Status</th>
                        <td>
                          <span class={`has-text-weight-semibold ${st.cls}`}>{st.label}</span>
                          {summary.since_unix_ms > 0 && (
                            <span class="ml-2 is-size-7 has-text-grey">
                              for {fmtStateDuration(summary.since_unix_ms)}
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
                        <th>Range ({settings.preferred_range})</th>
                        <td class="is-tabular">
                          <span
                            class="has-tooltip-top"
                            data-tooltip={
                              projected100Km != null
                                ? `≈ ${fmtLen(projected100Km, settings.unit_of_length, 0)} at 100%`
                                : undefined
                            }
                          >
                            {fmtLen(rawRangeKm, settings.unit_of_length, 1)}
                          </span>
                          {projected100Km != null && (
                            <span class="ml-2 is-size-7 has-text-grey">
                              (≈ {fmtLen(projected100Km, settings.unit_of_length, 0)} at 100%)
                            </span>
                          )}
                        </td>
                      </tr>

                      {summary.est_battery_range_km != null && (
                        <tr>
                          <th>Estimated Range</th>
                          <td class="is-tabular">{fmtLen(summary.est_battery_range_km, settings.unit_of_length, 0)}</td>
                        </tr>
                      )}

                      <tr>
                        <th>State of Charge</th>
                        <td>
                          <div class="is-flex is-align-items-center" style={{ gap: '0.5rem' }}>
                            <strong class="is-tabular">{soc != null ? `${soc}%` : '—'}</strong>
                            {summary.usable_battery_level != null &&
                              summary.usable_battery_level !== soc && (
                                <span class="is-size-7 has-text-grey">
                                  ({summary.usable_battery_level}% usable)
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
                          <th>Charging</th>
                          <td class="is-size-7 is-tabular">
                            <div>
                              {summary.charger_power != null ? `${summary.charger_power} kW` : '—'}
                              {summary.charger_actual_current != null ? ` · ${summary.charger_actual_current} A` : ''}
                              {summary.charger_voltage != null ? ` · ${summary.charger_voltage} V` : ''}
                              {summary.charger_phases && summary.charger_phases > 1
                                ? ` · ${summary.charger_phases}~`
                                : ''}
                            </div>
                            <div class="has-text-grey">
                              Added: {summary.charge_energy_added != null ? `${summary.charge_energy_added.toFixed(2)} kWh` : '—'}
                              {summary.charge_limit_soc != null ? ` · Limit: ${summary.charge_limit_soc}%` : ''}
                              {summary.time_to_full_charge != null && summary.time_to_full_charge > 0
                                ? ` · Remaining: ${fmtDurationHours(summary.time_to_full_charge)}`
                                : ''}
                            </div>
                          </td>
                        </tr>
                      )}

                      {summary.outside_temp != null && (
                        <tr>
                          <th>Outside Temperature</th>
                          <td class="is-tabular">{fmtTemp(summary.outside_temp, settings.unit_of_temperature)}</td>
                        </tr>
                      )}

                      {summary.inside_temp != null && (
                        <tr>
                          <th>Inside Temperature</th>
                          <td class="is-tabular">{fmtTemp(summary.inside_temp, settings.unit_of_temperature)}</td>
                        </tr>
                      )}

                      {summary.odometer != null && (
                        <tr>
                          <th>Mileage</th>
                          <td class="is-tabular">{fmtLen(summary.odometer, settings.unit_of_length, 0)}</td>
                        </tr>
                      )}

                      {hasTpms && (
                        <tr>
                          <th>Tire Pressure</th>
                          <td class="is-tabular is-size-7">
                            FL {fmtPress(summary.tpms_pressure_fl, settings.unit_of_pressure)} · FR{' '}
                            {fmtPress(summary.tpms_pressure_fr, settings.unit_of_pressure)} · RL{' '}
                            {fmtPress(summary.tpms_pressure_rl, settings.unit_of_pressure)} · RR{' '}
                            {fmtPress(summary.tpms_pressure_rr, settings.unit_of_pressure)}
                          </td>
                        </tr>
                      )}

                      {(summary.geofence || summary.latitude != null) && (
                        <tr>
                          <th>Location</th>
                          <td class="is-size-7">
                            {summary.geofence ? (
                              <span>{summary.geofence}</span>
                            ) : (
                              <span class="is-tabular">
                                {summary.latitude?.toFixed(5)}, {summary.longitude?.toFixed(5)}
                              </span>
                            )}
                            {summary.elevation != null && (
                              <span class="ml-1 has-text-grey">({summary.elevation} m)</span>
                            )}
                          </td>
                        </tr>
                      )}

                      {summary.version && (
                        <tr>
                          <th>Version</th>
                          <td class="is-size-7">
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
                                Update: {summary.update_version}
                              </span>
                            )}
                          </td>
                        </tr>
                      )}
                    </tbody>
                  </table>
                )}

                <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center" style={{ gap: '0.4rem' }}>
                  <div class="buttons are-small mb-0">
                    <button type="button" class="button mb-0" onClick={() => onOpenDashboard('kOuP_Fggz', id)}>
                      Overview
                    </button>
                    <button type="button" class="button mb-0" onClick={() => onOpenDashboard('Y8upc6ZRk', id)}>
                      Drives
                    </button>
                    <button type="button" class="button mb-0" onClick={() => onOpenDashboard('bh1_X5fWz', id)}>
                      Charges
                    </button>
                    <button type="button" class="button mb-0" onClick={() => onOpenDashboard('808c6f2f-d890-4a45-aa4c-d2556b07c702', id)}>
                      Battery Health
                    </button>
                  </div>

                  {canSleep && (
                    <button
                      type="button"
                      disabled={busyCar === id}
                      class={`button is-small is-fullwidth mt-2 ${busyCar === id ? 'is-loading' : ''}`}
                      onClick={() => doSleep(id)}
                    >
                      try to sleep
                    </button>
                  )}
                  {canCancelSleep && (
                    <button
                      type="button"
                      disabled={busyCar === id}
                      class={`button is-small is-warning is-light is-fullwidth mt-2 ${busyCar === id ? 'is-loading' : ''}`}
                      onClick={() => doResume(id)}
                    >
                      cancel sleep attempt
                    </button>
                  )}
                </div>
              </div>
            </div>
          </div>
        );
      })}
    </div>
  );
}
