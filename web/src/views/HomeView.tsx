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
  onOpenDashboard: (slug: string, carId: number) => void;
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

function stateLabel(state: string): { text: string; color: string } {
  switch (state) {
    case 'driving':
      return { text: 'driving', color: 'var(--tm-orange)' };
    case 'charging':
      return { text: 'charging', color: 'var(--tm-red)' };
    case 'asleep':
      return { text: 'asleep', color: 'var(--tm-blue)' };
    case 'suspended':
      return { text: 'falling asleep', color: 'var(--tm-yellow)' };
    case 'offline':
      return { text: 'offline', color: 'var(--tm-text-muted)' };
    case 'updating':
      return { text: 'updating', color: 'var(--tm-purple)' };
    default:
      return { text: state || 'online', color: 'var(--tm-green)' };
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
      <div class="tm-card p-6 text-center">
        <div class="text-base font-semibold mb-2">No Vehicles Found</div>
        <p class="text-sm mb-4" style={{ color: 'var(--tm-text-muted)' }}>
          Sign in with your Tesla OAuth tokens in Settings to start logging vehicles.
        </p>
      </div>
    );
  }

  return (
    <div class="space-y-4">
      {err && (
        <div
          class="tm-card px-4 py-2 text-sm"
          style={{ borderColor: 'var(--tm-red)', color: 'var(--tm-red)' }}
        >
          {err}
        </div>
      )}

      {cars.some((c) => {
        const inc = incompleteMap[c.car.id];
        return inc && (inc.drives.length > 0 || inc.charges.length > 0);
      }) && (
        <div class="tm-card px-4 py-2.5 flex flex-wrap items-center justify-between gap-2 text-xs">
          <div class="flex items-center gap-2">
            <span class="font-semibold" style={{ color: 'var(--tm-yellow)' }}>
              Incomplete Data Detected:
            </span>
            {cars.map((c) => {
              const inc = incompleteMap[c.car.id];
              if (!inc || (inc.drives.length === 0 && inc.charges.length === 0)) return null;
              return (
                <span key={c.car.id} class="inline-flex items-center gap-2">
                  <span>{c.car.name || c.car.vin}:</span>
                  {inc.drives.length > 0 && (
                    <button
                      type="button"
                      class="tm-link cursor-pointer bg-transparent border-0 p-0 text-xs"
                      onClick={() => onOpenDashboard('drives', c.car.id)}
                    >
                      {inc.drives.length} incomplete drive(s)
                    </button>
                  )}
                  {inc.charges.length > 0 && (
                    <button
                      type="button"
                      class="tm-link cursor-pointer bg-transparent border-0 p-0 text-xs"
                      onClick={() => onOpenDashboard('charges', c.car.id)}
                    >
                      {inc.charges.length} incomplete charge(s)
                    </button>
                  )}
                </span>
              );
            })}
          </div>
          <span style={{ color: 'var(--tm-text-muted)' }}>Open Drives / Charges or Data &amp; Backups to close/repair</span>
        </div>
      )}

      <div class="grid gap-5 md:grid-cols-2">
        {cars.map((info) => {
          const id = info.car.id;
          const summary = summaries[String(id)];
          const carName = summary?.display_name || info.car.name || `Model ${info.car.model || ''} (${info.car.vin.slice(-6)})`;
          const st = stateLabel(summary?.state || 'offline');

          const rawRangeKm =
            settings.preferred_range === 'rated'
              ? (summary?.rated_battery_range_km ?? summary?.ideal_battery_range_km ?? null)
              : (summary?.ideal_battery_range_km ?? summary?.rated_battery_range_km ?? null);

          const soc = summary?.battery_level ?? null;
          const projected100Km =
            rawRangeKm != null && soc != null && soc >= 5
              ? (rawRangeKm / soc) * 100
              : null;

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
            <article key={id} class="tm-car-card overflow-hidden">
              {/* Top 175px embedded OpenStreetMap matching car_live/summary.html.heex */}
              {summary?.latitude != null && summary?.longitude != null ? (
                <OsmMap
                  center={[summary.latitude, summary.longitude]}
                  zoom={14}
                  height={175}
                  heading={summary.heading}
                  showGcjToggle
                />
              ) : (
                <div
                  class="flex items-center justify-center text-xs"
                  style={{ height: '175px', background: 'var(--tm-surface-2)', color: 'var(--tm-text-muted)' }}
                >
                  Waiting for GPS position…
                </div>
              )}

              {/* Card Header: Name + Status Icons */}
              <div
                class="px-4 py-3 border-b flex items-center justify-between gap-2"
                style={{ borderColor: 'var(--tm-border)' }}
              >
                <div>
                  <div class="text-lg font-semibold leading-tight" style={{ color: 'var(--tm-text-strong)' }}>
                    {carName}
                  </div>
                  <div class="text-xs mt-0.5" style={{ color: 'var(--tm-text-muted)' }}>
                    {info.car.marketing_name || `Model ${info.car.model || '?'}`}
                    {info.car.trim_badging ? ` · ${info.car.trim_badging}` : ''}
                    {!info.settings.enabled && ' · (Logging disabled)'}
                  </div>
                </div>
                {summary && <CarStatusIcons car={summary} />}
              </div>

              {/* Body: 2-Column Property Table */}
              <div class="px-4 py-2">
                {!summary ? (
                  <div class="py-6 text-center text-xs" style={{ color: 'var(--tm-text-muted)' }}>
                    Connecting telemetry…
                  </div>
                ) : (
                  <table class="tm-table text-sm">
                    <tbody>
                      <tr>
                        <td class="w-40 font-medium" style={{ color: 'var(--tm-text-muted)' }}>Status</td>
                        <td>
                          <span class="font-semibold" style={{ color: st.color }}>
                            {st.text}
                          </span>
                          {summary.since_unix_ms > 0 && (
                            <span class="ml-2 text-xs" style={{ color: 'var(--tm-text-muted)' }}>
                              for {fmtStateDuration(summary.since_unix_ms)}
                            </span>
                          )}
                          {summary.state === 'driving' && summary.speed != null && (
                            <span class="ml-2 font-mono text-xs">
                              {fmtLen(summary.speed, settings.unit_of_length, 0)}/h
                              {summary.power != null ? ` · ${summary.power} kW` : ''}
                            </span>
                          )}
                        </td>
                      </tr>

                      <tr>
                        <td class="font-medium" style={{ color: 'var(--tm-text-muted)' }}>
                          Range ({settings.preferred_range})
                        </td>
                        <td>
                          <span
                            title={
                              projected100Km != null
                                ? `≈ ${fmtLen(projected100Km, settings.unit_of_length, 0)} at 100%`
                                : undefined
                            }
                            class="font-medium"
                          >
                            {fmtLen(rawRangeKm, settings.unit_of_length, 1)}
                          </span>
                          {projected100Km != null && (
                            <span class="ml-2 text-xs" style={{ color: 'var(--tm-text-muted)' }}>
                              (≈ {fmtLen(projected100Km, settings.unit_of_length, 0)} at 100%)
                            </span>
                          )}
                          {summary.est_battery_range_km != null && (
                            <span class="ml-2 text-xs" style={{ color: 'var(--tm-text-muted)' }}>
                              · est. {fmtLen(summary.est_battery_range_km, settings.unit_of_length, 0)}
                            </span>
                          )}
                        </td>
                      </tr>

                      <tr>
                        <td class="font-medium" style={{ color: 'var(--tm-text-muted)' }}>State of Charge</td>
                        <td>
                          <div class="flex items-center gap-2">
                            <span class="font-semibold" style={{ color: 'var(--tm-text-strong)' }}>
                              {soc != null ? `${soc}%` : '—'}
                            </span>
                            {summary.usable_battery_level != null &&
                              summary.usable_battery_level !== soc && (
                                <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>
                                  ({summary.usable_battery_level}% usable)
                                </span>
                              )}
                            {soc != null && (
                              <div
                                class="flex-1 max-w-[120px] h-2 rounded-xs overflow-hidden"
                                style={{ background: 'var(--tm-surface-2)' }}
                              >
                                <div
                                  class="h-full"
                                  style={{
                                    width: `${Math.min(100, Math.max(0, soc))}%`,
                                    background:
                                      soc > 20 ? 'var(--tm-green)' : 'var(--tm-orange)',
                                  }}
                                />
                              </div>
                            )}
                          </div>
                        </td>
                      </tr>

                      {(summary.charging_state === 'Charging' || summary.plugged_in) && (
                        <tr>
                          <td class="font-medium" style={{ color: 'var(--tm-text-muted)' }}>Charging</td>
                          <td class="text-xs space-y-0.5">
                            <div>
                              {summary.charger_power != null ? `${summary.charger_power} kW` : '—'}
                              {summary.charger_actual_current != null ? ` · ${summary.charger_actual_current} A` : ''}
                              {summary.charger_voltage != null ? ` · ${summary.charger_voltage} V` : ''}
                              {summary.charger_phases && summary.charger_phases > 1
                                ? ` · ${summary.charger_phases}~`
                                : ''}
                            </div>
                            <div style={{ color: 'var(--tm-text-muted)' }}>
                              Added: {summary.charge_energy_added != null ? `${summary.charge_energy_added.toFixed(2)} kWh` : '—'}
                              {summary.charge_limit_soc != null ? ` · Limit: ${summary.charge_limit_soc}%` : ''}
                              {summary.time_to_full_charge != null && summary.time_to_full_charge > 0
                                ? ` · Remaining: ${fmtDurationHours(summary.time_to_full_charge)}`
                                : ''}
                            </div>
                          </td>
                        </tr>
                      )}

                      {(summary.outside_temp != null || summary.inside_temp != null) && (
                        <tr>
                          <td class="font-medium" style={{ color: 'var(--tm-text-muted)' }}>Temperature</td>
                          <td class="text-xs">
                            <span>Outside: {fmtTemp(summary.outside_temp, settings.unit_of_temperature)}</span>
                            <span class="mx-2" style={{ color: 'var(--tm-text-muted)' }}>·</span>
                            <span>Inside: {fmtTemp(summary.inside_temp, settings.unit_of_temperature)}</span>
                          </td>
                        </tr>
                      )}

                      {summary.odometer != null && (
                        <tr>
                          <td class="font-medium" style={{ color: 'var(--tm-text-muted)' }}>Mileage</td>
                          <td class="font-mono text-xs">
                            {fmtLen(summary.odometer, settings.unit_of_length, 0)}
                          </td>
                        </tr>
                      )}

                      {hasTpms && (
                        <tr>
                          <td class="font-medium" style={{ color: 'var(--tm-text-muted)' }}>Tire Pressure</td>
                          <td class="font-mono text-xs">
                            <span>FL {fmtPress(summary.tpms_pressure_fl, settings.unit_of_pressure)}</span>
                            <span class="mx-1.5">·</span>
                            <span>FR {fmtPress(summary.tpms_pressure_fr, settings.unit_of_pressure)}</span>
                            <span class="mx-1.5">·</span>
                            <span>RL {fmtPress(summary.tpms_pressure_rl, settings.unit_of_pressure)}</span>
                            <span class="mx-1.5">·</span>
                            <span>RR {fmtPress(summary.tpms_pressure_rr, settings.unit_of_pressure)}</span>
                          </td>
                        </tr>
                      )}

                      {(summary.geofence || summary.latitude != null) && (
                        <tr>
                          <td class="font-medium" style={{ color: 'var(--tm-text-muted)' }}>Location</td>
                          <td class="text-xs">
                            {summary.geofence ? (
                              <span class="font-medium">{summary.geofence}</span>
                            ) : (
                              <span class="font-mono">
                                {summary.latitude?.toFixed(5)}, {summary.longitude?.toFixed(5)}
                              </span>
                            )}
                            {summary.elevation != null && (
                              <span class="ml-2" style={{ color: 'var(--tm-text-muted)' }}>
                                ({summary.elevation} m)
                              </span>
                            )}
                          </td>
                        </tr>
                      )}

                      {summary.version && (
                        <tr>
                          <td class="font-medium" style={{ color: 'var(--tm-text-muted)' }}>Version</td>
                          <td class="text-xs">
                            <a
                              class="tm-link font-mono"
                              href={`https://www.notateslaapp.com/software-updates/version/${encodeURIComponent(
                                summary.version.split(' ')[0]
                              )}/release-notes`}
                              target="_blank"
                              rel="noreferrer"
                            >
                              {summary.version.split(' ')[0]}
                            </a>
                            {summary.update_available && summary.update_version && (
                              <span
                                class="ml-2 px-1.5 py-0.5 rounded text-[11px]"
                                style={{ background: 'rgba(115, 191, 105, 0.16)', color: 'var(--tm-green)' }}
                              >
                                Update: {summary.update_version}
                              </span>
                            )}
                          </td>
                        </tr>
                      )}
                    </tbody>
                  </table>
                )}
              </div>

              {/* Card Footer Actions */}
              <div
                class="px-4 py-2.5 border-t flex flex-wrap items-center justify-between gap-2"
                style={{ borderColor: 'var(--tm-border)', background: 'var(--tm-surface-2)' }}
              >
                <div class="flex flex-wrap gap-1.5">
                  <button
                    type="button"
                    class="tm-btn text-xs py-1 px-2.5"
                    onClick={() => onOpenDashboard('overview', id)}
                  >
                    Overview
                  </button>
                  <button
                    type="button"
                    class="tm-btn text-xs py-1 px-2.5"
                    onClick={() => onOpenDashboard('drives', id)}
                  >
                    Drives
                  </button>
                  <button
                    type="button"
                    class="tm-btn text-xs py-1 px-2.5"
                    onClick={() => onOpenDashboard('charges', id)}
                  >
                    Charges
                  </button>
                  <button
                    type="button"
                    class="tm-btn text-xs py-1 px-2.5"
                    onClick={() => onOpenDashboard('battery-health', id)}
                  >
                    Battery Health
                  </button>
                </div>

                <div>
                  {canSleep && (
                    <button
                      type="button"
                      disabled={busyCar === id}
                      class="tm-btn text-xs py-1 px-3"
                      onClick={() => doSleep(id)}
                    >
                      {busyCar === id ? 'Suspending…' : 'try to sleep'}
                    </button>
                  )}
                  {canCancelSleep && (
                    <button
                      type="button"
                      disabled={busyCar === id}
                      class="tm-btn text-xs py-1 px-3"
                      onClick={() => doResume(id)}
                    >
                      {busyCar === id ? 'Resuming…' : 'cancel sleep attempt'}
                    </button>
                  )}
                </div>
              </div>
            </article>
          );
        })}
      </div>
    </div>
  );
}
