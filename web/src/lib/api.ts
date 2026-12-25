export interface GlobalSettings {
  id: number;
  unit_of_length: 'km' | 'mi';
  unit_of_temperature: 'C' | 'F';
  unit_of_pressure: 'bar' | 'psi';
  preferred_range: 'ideal' | 'rated';
  base_url: string | null;
  language: string;
  theme_mode: string;
}

export interface CarSettings {
  id: number;
  suspend_min: number;
  suspend_after_idle_min: number;
  req_not_unlocked: boolean;
  free_supercharging: boolean;
  use_streaming_api: boolean;
  enabled: boolean;
  lfp_battery: boolean;
  usable_kwh_new?: number | null;
}

export interface CarInfo {
  car: {
    id: number;
    vin: string;
    name: string | null;
    model: string | null;
    efficiency: number | null;
    trim_badging: string | null;
    marketing_name: string | null;
    exterior_color: string | null;
    wheel_type?: string | null;
    spoiler_type?: string | null;
  };
  settings: CarSettings;
}

export interface VehicleSummary {
  car_id: number;
  vin: string;
  model: string | null;
  display_name: string | null;
  state: string;
  since_unix_ms: number;
  healthy: boolean;
  latitude: number | null;
  longitude: number | null;
  heading: number | null;
  elevation: number | null;
  speed: number | null;
  power: number | null;
  odometer: number | null;
  shift_state: string | null;
  battery_level: number | null;
  usable_battery_level: number | null;
  ideal_battery_range_km: number | null;
  est_battery_range_km: number | null;
  rated_battery_range_km: number | null;
  charging_state: string | null;
  charge_energy_added: number | null;
  charger_power: number | null;
  charger_phases: number | null;
  charger_actual_current: number | null;
  charger_voltage: number | null;
  charge_port_door_open: boolean | null;
  plugged_in: boolean | null;
  charge_limit_soc: number | null;
  time_to_full_charge: number | null;
  outside_temp: number | null;
  inside_temp: number | null;
  is_climate_on: boolean | null;
  is_preconditioning: boolean | null;
  locked: boolean | null;
  sentry_mode: boolean | null;
  is_user_present: boolean | null;
  doors_open: boolean | null;
  windows_open: boolean | null;
  trunk_open: boolean | null;
  frunk_open: boolean | null;
  service_mode: boolean | null;
  version: string | null;
  update_available: boolean | null;
  update_version: string | null;
  tpms_pressure_fl: number | null;
  tpms_pressure_fr: number | null;
  tpms_pressure_rl: number | null;
  tpms_pressure_rr: number | null;
  geofence: string | null;
}

export interface Geofence {
  id: number;
  name: string;
  latitude: number;
  longitude: number;
  radius: number;
  cost_per_unit: number | null;
  session_fee: number | null;
  billing_type: 'per_kwh' | 'per_minute';
}

export interface DrivePickerRow {
  drive_id: number;
  start_date: string;
  distance: number | null;
  start_address: string | null;
  end_address: string | null;
}

export interface DriveRow {
  drive_id: number;
  start_date_ts: number;
  end_date_ts: number;
  start_date: string;
  start_address: string | null;
  end_address: string | null;
  duration_min: number | null;
  duration_str: string | null;
  distance: number | null;
  start_battery_level: number | null;
  end_battery_level: number | null;
  outside_temp: number | null;
  speed_avg: number | null;
  speed_max: number | null;
  power_max: number | null;
  efficiency: number | null;
  consumption_kwh: number | null;
  consumption_wh_per_distance: number | null;
}

export interface ColumnarDriveTelemetry {
  drive_id: number;
  ts: number[];
  speed: (number | null)[];
  power: (number | null)[];
  soc: (number | null)[];
  elev: (number | null)[];
  lat: number[];
  lon: number[];
  outside_temp: (number | null)[];
  inside_temp: (number | null)[];
  tpms_fl: (number | null)[];
  tpms_fr: (number | null)[];
  tpms_rl: (number | null)[];
  tpms_rr: (number | null)[];
  start_km?: number | null;
  end_km?: number | null;
  distance_km?: number | null;
  duration_min?: number | null;
  ascent?: number | null;
  descent?: number | null;
  speed_max?: number | null;
  power_max?: number | null;
  power_min?: number | null;
  energy_consumed_kwh?: number | null;
  energy_recovered_kwh?: number | null;
  avg_speed_kmh?: number | null;
  total_points?: number;
  sampled?: boolean;
}

export interface ChargeListRow {
  id: number;
  car_id: number;
  start_date: string;
  end_date: string | null;
  duration_min: number | null;
  charge_energy_added: number | null;
  charge_energy_used: number | null;
  start_battery_level: number | null;
  end_battery_level: number | null;
  outside_temp_avg: number | null;
  cost: number | null;
  geofence_id: number | null;
  location: string | null;
  charger_type: string;
}

export interface ChargesSummary {
  total_added_kwh: number;
  total_used_kwh: number;
  total_cost: number;
  home_kwh: number;
  supercharger_kwh: number;
  dc_other_kwh: number;
  ac_other_kwh: number;
  monthly: { month: string; energy_kwh: number; cost: number }[];
}

export interface ColumnarChargeTelemetry {
  charge_id: number;
  ts: number[];
  power: (number | null)[];
  voltage: (number | null)[];
  current: (number | null)[];
  soc: (number | null)[];
  energy_added: (number | null)[];
  outside_temp: (number | null)[];
  battery_heater: (boolean | null)[];
  ideal_range_km?: (number | null)[];
  rated_range_km?: (number | null)[];
  latitude?: number | null;
  longitude?: number | null;
  location?: string | null;
  cost?: number | null;
  duration_min?: number | null;
  charge_energy_added?: number | null;
  charge_energy_used?: number | null;
  start_battery_level?: number | null;
  end_battery_level?: number | null;
  start_ideal_range_km?: number | null;
  end_ideal_range_km?: number | null;
  start_rated_range_km?: number | null;
  end_rated_range_km?: number | null;
  outside_temp_avg?: number | null;
  avg_power_kw?: number | null;
  total_points?: number;
  sampled?: boolean;
}

export interface HalfMonthBatteryPoint {
  period: string;
  median_kwh: number;
  health_pct: number | null;
  odometer_km: number | null;
  sample_count: number;
}

export interface BatteryHealthReport {
  points: { ts_ms: number; usable_kwh: number; max_range_km: number; odometer_km: number }[];
  regression_slope_kwh_per_day: number | null;
  regression_intercept_kwh: number | null;
  slope_per_year?: number | null;
  intercept?: number | null;
  latest_usable_kwh: number | null;
  original_usable_kwh: number | null;
  current_capacity_kwh?: number | null;
  usable_capacity_new_kwh?: number | null;
  usable_kwh_new_custom?: number | null;
  health_pct?: number | null;
  degradation_pct: number | null;
  charge_cycles?: number | null;
  total_energy_added_kwh?: number;
  half_month_series?: HalfMonthBatteryPoint[];
  loss_pct_per_year?: number | null;
  loss_pct_per_10k_km?: number | null;
  projected_80pct_km?: number | null;
  projected_100k_km_kwh?: number | null;
  projected_100k_km_pct?: number | null;
  projected_200k_km_kwh?: number | null;
  projected_200k_km_pct?: number | null;
}

export interface TimelineSegment {
  kind: 'driving' | 'charging' | 'online' | 'asleep' | 'offline' | string;
  start_min: number;
  end_min: number;
  duration_min: number;
  detail: string | null;
  ref_id: number | null;
}

export interface DayTimeline {
  date: string;
  wakeup_count: number;
  totals_min: {
    driving: number;
    charging: number;
    online: number;
    asleep: number;
    offline: number;
  };
  segments: TimelineSegment[];
}

export interface MonthlyOverview {
  distance_km: number;
  drive_duration_min: number;
  drive_count: number;
  energy_used_kwh: number;
  energy_added_kwh: number;
  charge_count: number;
  total_cost: number;
  cost_per_kwh: number;
  cost_per_100km: number;
  efficiency_wh_km: number;
}

export interface MonthlySplitBucket {
  kind: string;
  count: number;
  energy_kwh: number;
  cost: number;
}

export interface MonthlyDailyItem {
  date: string;
  distance_km: number;
  energy_added_kwh: number;
}

export interface MonthlyTrend12mItem {
  month: string;
  distance_km: number;
  energy_used_kwh: number;
  energy_added_kwh: number;
  total_cost: number;
  efficiency_wh_km: number;
}

export interface MonthlyRecords {
  longest_drive_id: number | null;
  longest_drive_km: number | null;
  top_speed_kmh: number | null;
  most_expensive_charge_cost: number | null;
  fastest_charge_kw: number | null;
}

export interface MonthlyReport {
  month: string;
  overview: MonthlyOverview;
  previous: MonthlyOverview | null;
  split: MonthlySplitBucket[];
  daily: MonthlyDailyItem[];
  trends_12m: MonthlyTrend12mItem[];
  records: MonthlyRecords;
}

export interface FootprintResponse {
  drives_count: number;
  total_points: number;
  segments: [number, number][][];
}

export interface SpeedBandItem {
  band: string;
  duration_sec: number;
  distance_km: number;
  energy_kwh: number;
  wh_per_km: number | null;
  distance_pct: number;
}

export interface DriveSpeedBandsResponse {
  drive_id: number;
  bands: SpeedBandItem[];
}

export interface FrequentPlace {
  loc_key?: string;
  source_keys?: string[];
  name: string;
  custom_name?: string | null;
  pinned_home?: boolean;
  hidden?: boolean;
  charge_category?: 'auto' | 'home' | 'supercharger' | 'other' | string;
  arrivals: number;
  total_stay_hours: number;
  charge_count: number;
  charge_energy_kwh: number;
  charge_cost: number;
  latitude: number | null;
  longitude: number | null;
}

export interface ImportStatusResponse {
  enabled?: boolean;
  running?: boolean;
  import_dir?: string | null;
  status?: string;
  available_files?: number;
  completed_files?: number;
  pending_files?: number;
  latest_run?: {
    id?: number;
    status?: string;
    timezone?: string;
    inserted_at?: string;
    updated_at?: string;
  } | null;
  imported_rows?: number;
  rejected_rows?: number;
  message?: string | null;
}

export function localTzOffsetMins(): number {
  const off = -new Date().getTimezoneOffset();
  return off === 0 ? 0 : off;
}

export interface EfficiencyTempBin {
  temp_c: number;
  wh_per_km: number;
  drive_count: number;
  distance_km: number;
}

export interface VampireDrainRow {
  start_date_ts: number;
  end_date_ts: number;
  start_date: string;
  end_date: string;
  duration: number;
  standby: number;
  soc_diff: number | null;
  range_diff: number | null;
  consumption: number | null;
  avg_power: number | null;
  range_lost_per_hour: number | null;
}

export interface TokenStatus {
  has_tokens: boolean;
  encryption_configured: boolean;
  access_expires_unix: number | null;
  updated_at: string | null;
}

export interface TeslaAccountCarLink {
  car_id: number;
  car_name: string | null;
  vin: string | null;
  remote_eid: number;
  manual_override: boolean;
  active: boolean;
  last_seen_at: string;
}

export interface TeslaAccountSummary {
  id: number;
  label: string;
  region: 'cn' | 'global' | string;
  enabled: boolean;
  is_primary: boolean;
  has_tokens: boolean;
  access_expires_unix: number | null;
  last_synced_at: string | null;
  last_error: string | null;
  updated_at: string;
  cars: TeslaAccountCarLink[];
}

export interface MqttStatus {
  enabled: boolean;
  connected: boolean;
  host: string;
  port: number;
  discovery_enabled: boolean;
  last_publish_unix: number | null;
  last_error: string | null;
}

export interface TariffRule {
  id: number;
  geofence_id: number;
  label: string;
  start_minute: number;
  end_minute: number;
  cost_per_kwh: number;
  days_mask: number;
}

export interface TariffRuleInput {
  label: string;
  start_minute: number;
  end_minute: number;
  cost_per_kwh: number;
  days_mask?: number;
}

export interface FeaturePrefs {
  repark_collapse_enabled: boolean;
  repark_max_gap_min: number;
  repark_max_distance_km: number;
  mcp_enabled: boolean;
  mcp_require_token: boolean;
  web_push_enabled: boolean;
  push_on_drive_end: boolean;
  push_on_monthly_report: boolean;
  push_on_parking_drain: boolean;
  push_parking_drain_pct: number;
  weather_enabled: boolean;
  journeys_enabled: boolean;
  year_review_enabled: boolean;
  places_custom_enabled: boolean;
  device_tokens_enabled: boolean;
  home_day_timeline_enabled: boolean;
  home_temp_card_enabled: boolean;
  home_tpms_alert_enabled: boolean;
  home_tpms_low_bar: number;
  home_card_order: string[];
  share_cards_enabled: boolean;
}

export const DEFAULT_FEATURE_PREFS: FeaturePrefs = {
  repark_collapse_enabled: true,
  repark_max_gap_min: 10,
  repark_max_distance_km: 1.0,
  mcp_enabled: false,
  mcp_require_token: true,
  web_push_enabled: false,
  push_on_drive_end: true,
  push_on_monthly_report: true,
  push_on_parking_drain: false,
  push_parking_drain_pct: 3.0,
  weather_enabled: true,
  journeys_enabled: true,
  year_review_enabled: true,
  places_custom_enabled: true,
  device_tokens_enabled: true,
  home_day_timeline_enabled: true,
  home_temp_card_enabled: true,
  home_tpms_alert_enabled: true,
  home_tpms_low_bar: 2.6,
  home_card_order: ['kpis', 'temp_efficiency', 'activity'],
  share_cards_enabled: true,
};

export interface BootstrapData {
  settings: GlobalSettings;
  cars: CarInfo[];
  geofences: Geofence[];
  summaries: Record<string, VehicleSummary>;
  token_status: TokenStatus;
  accounts?: TeslaAccountSummary[];
  mqtt_status?: MqttStatus;
  feature_prefs?: FeaturePrefs;
  auth_role?: 'admin' | 'readonly';
}

export function apiUrl(path: string): string {
  const clean = path.replace(/^\/+/, '');
  try {
    return new URL(clean, document.baseURI).toString();
  } catch {
    return path;
  }
}

export function isAbortError(err: unknown): boolean {
  return Boolean(err && typeof err === 'object' && (err as any).name === 'AbortError');
}

function waitAbortable(ms: number, signal?: AbortSignal): Promise<void> {
  if (signal?.aborted) {
    return Promise.reject(new DOMException('Aborted', 'AbortError'));
  }
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      signal?.removeEventListener('abort', onAbort);
      resolve();
    }, ms);
    const onAbort = () => {
      clearTimeout(timer);
      reject(new DOMException('Aborted', 'AbortError'));
    };
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}

async function req<T>(url: string, init?: RequestInit): Promise<T> {
  const target = apiUrl(url);
  const method = (init?.method || 'GET').toUpperCase();
  const opts: RequestInit = {
    ...init,
    headers: { 'Content-Type': 'application/json', ...(init?.headers || {}) },
  };
  let res = await fetch(target, opts);
  if (
    (method === 'GET' || method === 'HEAD') &&
    (res.status === 502 || res.status === 503 || res.status === 504) &&
    !opts.signal?.aborted
  ) {
    await waitAbortable(600, opts.signal ?? undefined);
    res = await fetch(target, opts);
  }
  if (!res.ok) {
    const txt = await res.text();
    if (txt.trimStart().startsWith('<')) {
      throw new Error(`HTTP ${res.status} — service temporarily unavailable, please retry`);
    }
    throw new Error(txt || `HTTP ${res.status}`);
  }
  return res.json();
}

export const api = {
  bootstrap: () => req<BootstrapData>('/api/bootstrap'),
  live: (carId: number) => req<VehicleSummary>(`/api/cars/${carId}/live`),
  sleepCar: (carId: number) => req<{ ok: boolean }>(`/api/cars/${carId}/sleep`, { method: 'POST' }),
  resumeCar: (carId: number) => req<{ ok: boolean }>(`/api/cars/${carId}/resume`, { method: 'POST' }),
  updateCarSettings: (carId: number, patch: Partial<CarSettings>) =>
    req<CarSettings>(`/api/cars/${carId}/settings`, { method: 'PATCH', body: JSON.stringify(patch) }),
  drives: (
    carId: number,
    params: {
      from?: string;
      to?: string;
      range?: string;
      geofence_id?: string;
      q?: string;
      include_reduced_range?: boolean;
    }
  ) => {
    const qs = new URLSearchParams({ car_id: String(carId) });
    if (params.from) qs.set('from', params.from);
    if (params.to) qs.set('to', params.to);
    if (params.range) qs.set('range', params.range);
    if (params.geofence_id) qs.set('geofence_id', params.geofence_id);
    if (params.q) qs.set('q', params.q);
    if (params.include_reduced_range === false) qs.set('include_reduced_range', 'false');
    return req<DriveRow[]>(`/api/drives?${qs}`);
  },
  drivesPicker: (
    carId: number,
    params: { from?: string; to?: string; range?: string },
    signal?: AbortSignal
  ) => {
    const qs = new URLSearchParams({ car_id: String(carId) });
    if (params.from) qs.set('from', params.from);
    if (params.to) qs.set('to', params.to);
    if (params.range) qs.set('range', params.range);
    return req<DrivePickerRow[]>(`/api/drives/picker?${qs}`, { signal });
  },
  driveDetail: (driveId: number, signal?: AbortSignal) =>
    req<ColumnarDriveTelemetry>(`/api/drives/${driveId}`, { signal }),
  charges: (carId: number, from?: string, to?: string, range?: string, signal?: AbortSignal) => {
    const qs = new URLSearchParams({ car_id: String(carId) });
    if (from) qs.set('from', from);
    if (to) qs.set('to', to);
    if (range) qs.set('range', range);
    return req<{ items: ChargeListRow[]; summary: ChargesSummary }>(`/api/charges?${qs}`, { signal });
  },
  chargeCurve: (chargeId: number, signal?: AbortSignal) =>
    req<ColumnarChargeTelemetry>(`/api/charges/${chargeId}/curve`, { signal }),
  patchChargeCost: (
    chargeId: number,
    body: { cost?: number; cost_per_kwh?: number; clear?: boolean }
  ) =>
    req<{ cost: number | null }>(`/api/charges/${chargeId}`, {
      method: 'PATCH',
      body: JSON.stringify(body),
    }),
  batteryHealth: (carId: number) => req<BatteryHealthReport>(`/api/battery-health?car_id=${carId}`),
  homeSummary: (carId: number, signal?: AbortSignal) =>
    req<{
      incomplete: IncompleteResponse;
      kpi_30d: {
        drive_count: number;
        total_distance: number;
        total_duration_min: number;
        total_consumption_kwh: number;
        total_added_kwh: number;
        total_cost: number;
      };
      recent_drives: {
        drive_id: number;
        start_date: string;
        start_date_ts: number;
        duration_min: number | null;
        distance: number;
        consumption_kwh: number | null;
        start_address: string | null;
        end_address: string | null;
        collapsed_count?: number;
        collapsed_drive_ids?: number[];
      }[];
      recent_charges: {
        id: number;
        start_date: string;
        duration_min: number | null;
        charge_energy_added: number | null;
        cost: number | null;
        start_battery_level: number | null;
        end_battery_level: number | null;
        location: string | null;
        charger_type: string;
      }[];
      battery: BatteryHealthReport;
    }>(`/api/home-summary?car_id=${carId}`, { signal }),
  createGeofence: (g: Omit<Geofence, 'id'>) =>
    req<Geofence>('/api/geofences', { method: 'POST', body: JSON.stringify(g) }),
  updateGeofence: (id: number, g: Omit<Geofence, 'id'>) =>
    req<Geofence>(`/api/geofences/${id}`, { method: 'PUT', body: JSON.stringify(g) }),
  deleteGeofence: (id: number) =>
    req<{ ok: boolean }>(`/api/geofences/${id}`, { method: 'DELETE' }),
  getGeofenceTariffs: (id: number) =>
    req<{ rules: TariffRule[] }>(`/api/geofences/${id}/tariffs`),
  saveGeofenceTariffs: (id: number, rules: TariffRuleInput[], recalculate = false) =>
    req<{ rules: TariffRule[]; recalculated: number }>(`/api/geofences/${id}/tariffs`, {
      method: 'PUT',
      body: JSON.stringify({ rules, recalculate }),
    }),
  updateSettings: (patch: Partial<GlobalSettings>) =>
    req<GlobalSettings>('/api/settings', { method: 'PATCH', body: JSON.stringify(patch) }),
};

export const accountsApi = {
  list: () => req<TeslaAccountSummary[]>('/api/accounts'),
  create: (body: {
    label?: string;
    region?: string;
    access_token: string;
    refresh_token: string;
    is_primary?: boolean;
  }) => req<TeslaAccountSummary>('/api/accounts', { method: 'POST', body: JSON.stringify(body) }),
  update: (
    id: number,
    patch: {
      label?: string;
      region?: string;
      access_token?: string;
      refresh_token?: string;
      enabled?: boolean;
      is_primary?: boolean;
    }
  ) => req<TeslaAccountSummary>(`/api/accounts/${id}`, { method: 'PATCH', body: JSON.stringify(patch) }),
  delete: (id: number) => req<TeslaAccountSummary[]>(`/api/accounts/${id}`, { method: 'DELETE' }),
  refresh: (id: number) => req<TeslaAccountSummary>(`/api/accounts/${id}/refresh`, { method: 'POST' }),
  sync: (id: number) =>
    req<{ ok: boolean; synced_cars: number; accounts: TeslaAccountSummary[] }>(`/api/accounts/${id}/sync`, {
      method: 'POST',
    }),
  assignCarAccount: (carId: number, accountId: number | null) =>
    req<TeslaAccountSummary[]>(`/api/cars/${carId}/account`, {
      method: 'PUT',
      body: JSON.stringify({ account_id: accountId }),
    }),
};

export function fetchMonthlyReport(
  carId: number,
  month: string,
  tzOffsetMins = localTzOffsetMins(),
  signal?: AbortSignal
): Promise<MonthlyReport> {
  const qs = new URLSearchParams({
    car_id: String(carId),
    month,
    tz_offset: String(tzOffsetMins),
  });
  return req<MonthlyReport>(`/api/report?${qs}`, { signal });
}

export function fetchFootprint(
  carId: number,
  month: string,
  tzOffsetMins = localTzOffsetMins(),
  signal?: AbortSignal
): Promise<FootprintResponse> {
  const qs = new URLSearchParams({
    car_id: String(carId),
    month,
    tz_offset: String(tzOffsetMins),
  });
  return req<FootprintResponse>(`/api/footprint?${qs}`, { signal });
}

export function fetchDriveSpeedBands(driveId: number, signal?: AbortSignal): Promise<DriveSpeedBandsResponse> {
  return req<DriveSpeedBandsResponse>(`/api/drives/${driveId}/speed-bands`, { signal });
}

export function fetchFrequentPlaces(
  carId: number,
  range: '7d' | '30d' | '90d' | '6M' | '1y' | 'all' = 'all',
  month?: string,
  signal?: AbortSignal
): Promise<FrequentPlace[]> {
  const qs = new URLSearchParams({
    car_id: String(carId),
  });
  if (month) {
    qs.set('month', month);
    qs.set('tz_offset', String(localTzOffsetMins()));
  } else {
    qs.set('range', range);
  }
  return req<FrequentPlace[]>(`/api/places?${qs}`, { signal });
}

export function fetchImportStatus(): Promise<ImportStatusResponse> {
  return req<ImportStatusResponse>('/api/import/status');
}

export function triggerImport(tzOffsetMins = localTzOffsetMins()): Promise<ImportStatusResponse> {
  return req<ImportStatusResponse>('/api/import/run', {
    method: 'POST',
    body: JSON.stringify({ tz_offset: tzOffsetMins }),
  });
}

export interface BackupFileInfo {
  filename: string;
  size_bytes: number;
  modified_unix: number;
  compressed: boolean;
}

export interface BackupsStatusResponse {
  enabled: boolean;
  running: boolean;
  pg_dump_available: boolean;
  backup_dir: string | null;
  schedule_hours: number;
  retention_count: number;
  message: string | null;
  files: BackupFileInfo[];
}

export interface BackupVerifyResult {
  ok: boolean;
  filename: string;
  compressed_bytes: number;
  uncompressed_bytes: number;
  has_schema_migrations: boolean;
  has_positions: boolean;
  message: string;
}

export interface DbTableStats {
  table_name: string;
  row_estimate: number;
  total_bytes: number;
}

export interface MaintenanceReport {
  health: {
    database_bytes: number;
    tables: DbTableStats[];
    orphan_drives_count: number;
    orphan_charges_count: number;
    short_drives_count: number;
  };
  orphan_drives: {
    id: number;
    car_id: number;
    start_date: string;
    positions_count: number;
    distance_km: number | null;
  }[];
  orphan_charges: {
    id: number;
    car_id: number;
    start_date: string;
    charges_count: number;
    energy_added_kwh: number | null;
  }[];
  short_drives: {
    id: number;
    start_date: string;
    end_date: string | null;
    duration_min: number | null;
    distance_km: number | null;
    start_address: string | null;
  }[];
  merge_drive_candidates: {
    first_id: number;
    second_id: number;
    first_start: string;
    second_end: string;
    gap_min: number;
    gap_meters: number | null;
    combined_distance_km: number;
    start_address: string | null;
    end_address: string | null;
  }[];
  merge_charge_candidates: {
    first_id: number;
    second_id: number;
    first_start: string;
    second_end: string;
    gap_min: number;
    location: string | null;
    combined_energy_kwh: number;
  }[];
}

export const dataApi = {
  backups: () => req<BackupsStatusResponse>('/api/backups'),
  createBackup: () => req<BackupsStatusResponse>('/api/backups', { method: 'POST' }),
  verifyBackup: (filename: string) =>
    req<BackupVerifyResult>(`/api/backups/${encodeURIComponent(filename)}/verify`, { method: 'POST' }),
  deleteBackup: (filename: string) =>
    req<BackupsStatusResponse>(`/api/backups/${encodeURIComponent(filename)}`, { method: 'DELETE' }),
  backupDownloadUrl: (filename: string) =>
    apiUrl(`/api/backups/${encodeURIComponent(filename)}/download`),
  maintenanceReport: (carId: number) =>
    req<MaintenanceReport>(`/api/maintenance/report?car_id=${carId}`),
  mergeDrives: (drive_ids: number[]) =>
    req<{ kept_drive_id: number; merged_count: number; reassigned_positions: number; distance_km: number | null }>(
      '/api/maintenance/merge-drives',
      { method: 'POST', body: JSON.stringify({ drive_ids }) }
    ),
  mergeCharges: (charge_ids: number[]) =>
    req<{ kept_charge_id: number; merged_count: number; energy_added_kwh: number | null; total_cost: number | null }>(
      '/api/maintenance/merge-charges',
      { method: 'POST', body: JSON.stringify({ charge_ids }) }
    ),
  deleteDrives: (drive_ids: number[]) =>
    req<{ deleted: number }>('/api/maintenance/delete-drives', {
      method: 'POST',
      body: JSON.stringify({ drive_ids }),
    }),
  deleteCharges: (charge_ids: number[]) =>
    req<{ deleted: number }>('/api/maintenance/delete-charges', {
      method: 'POST',
      body: JSON.stringify({ charge_ids }),
    }),
  repairOrphanDrives: (drive_ids: number[]) =>
    req<{ closed: number; deleted: number; skipped?: number }>('/api/maintenance/repair-orphan-drives', {
      method: 'POST',
      body: JSON.stringify({ drive_ids }),
    }),
  repairOrphanCharges: (charge_ids: number[]) =>
    req<{ completed: number; deleted: number; skipped?: number }>('/api/maintenance/repair-orphan-charges', {
      method: 'POST',
      body: JSON.stringify({ charge_ids }),
    }),
  mergeCars: (source_car_id: number, target_car_id: number, delete_source = true) =>
    req<{ moved_drives: number; moved_charges: number; moved_positions: number }>(
      '/api/maintenance/merge-cars',
      { method: 'POST', body: JSON.stringify({ source_car_id, target_car_id, delete_source }) }
    ),
};

export function fmtLen(km: number | null | undefined, unit: 'km' | 'mi', dec = 1): string {
  if (km == null || Number.isNaN(km)) return '—';
  const v = unit === 'mi' ? km / 1.60934 : km;
  return `${v.toLocaleString('en-US', { minimumFractionDigits: dec, maximumFractionDigits: dec })} ${unit}`;
}

export function fmtTemp(c: number | null | undefined, unit: 'C' | 'F'): string {
  if (c == null || Number.isNaN(c)) return '—';
  const v = unit === 'F' ? (c * 9) / 5 + 32 : c;
  return `${v.toFixed(1)} °${unit}`;
}

export function fmtPress(bar: number | null | undefined, unit: 'bar' | 'psi'): string {
  if (bar == null || Number.isNaN(bar)) return '—';
  const v = unit === 'psi' ? bar * 14.50377 : bar;
  return `${v.toFixed(unit === 'psi' ? 1 : 2)} ${unit}`;
}

// ============================================================================
// Complete Grafana-parity Dashboards API
// ============================================================================

export type RangePreset = '6h' | '12h' | '24h' | '7d' | '30d' | '90d' | '6M' | '1y' | 'all' | 'custom';

export interface TimeRangeQuery {
  range?: string;
  from?: string;
  to?: string;
  nonce?: number;
}

export interface OverviewPoint {
  ts_ms: number;
  battery_level: number | null;
  usable_battery_level: number | null;
  range_km: number | null;
  outside_temp: number | null;
  inside_temp: number | null;
}

export interface OverviewChargePoint {
  ts_ms: number;
  charger_power: number | null;
  charger_voltage: number | null;
  charger_actual_current: number | null;
}

export interface OverviewStateSpan {
  state: string;
  start_ms: number;
  end_ms: number;
}

export interface OverviewDashboard {
  battery_level: number | null;
  usable_battery_level: number | null;
  ac_voltage: number | null;
  charger_power: number | null;
  driver_temp_setting: number | null;
  outside_temp: number | null;
  inside_temp: number | null;
  consumption_net_wh_km: number | null;
  consumption_gross_wh_km: number | null;
  total_distance_km: number;
  range_km: number | null;
  est_range_km: number | null;
  firmware: string | null;
  odometer_km: number | null;
  charge_level_series: OverviewPoint[];
  charging_details_series: OverviewChargePoint[];
  state_spans: OverviewStateSpan[];
}

export interface SpeedHistogramBucket {
  speed_bucket_kmh: number;
  sample_count: number;
}

export interface TopDestinationRow {
  destination: string;
  visit_count: number;
  total_distance_km: number;
}

export interface DriveStatsDashboard {
  drive_count: number;
  total_distance_km: number;
  total_energy_kwh: number;
  median_distance_km: number;
  avg_distance_per_day_km: number;
  avg_energy_per_day_kwh: number;
  max_speed_kmh: number | null;
  longest_drive_km: number | null;
  longest_drive_duration_min: number | null;
  extrapolated_monthly_km: number;
  extrapolated_annual_km: number;
  speed_histogram: SpeedHistogramBucket[];
  top_destinations: TopDestinationRow[];
}

export interface ChargeHeatmapCell {
  weekday: number;
  hour: number;
  charge_count: number;
  energy_added_kwh: number;
}

export interface ChargeDeltaPoint {
  ts_ms: number;
  soc_delta: number;
  energy_added_kwh: number;
  charge_type: string;
}

export interface ChargingStationMapPoint {
  location: string;
  latitude: number;
  longitude: number;
  energy_added_kwh: number;
  charge_count: number;
  total_cost: number;
}

export interface DcCurveBin {
  soc: number;
  avg_power_kw: number;
  max_power_kw: number;
  sample_count: number;
}

export interface ChargeTypeSummaryRow {
  charge_type: string;
  count: number;
  energy_added_kwh: number;
  energy_used_kwh: number;
  duration_min: number;
  total_cost: number;
}

export interface ChargingStatsDashboard {
  total_charges: number;
  total_energy_added_kwh: number;
  total_energy_used_kwh: number;
  suc_cost: number;
  total_cost: number;
  cost_per_100km: number | null;
  cost_per_kwh: number | null;
  cost_per_kwh_dc: number | null;
  cost_per_kwh_ac: number | null;
  heatmap: ChargeHeatmapCell[];
  deltas: ChargeDeltaPoint[];
  ac_dc_breakdown: ChargeTypeSummaryRow[];
  stations_map: ChargingStationMapPoint[];
  dc_curve: DcCurveBin[];
  top_stations_energy: ChargingStationMapPoint[];
  top_stations_cost: ChargingStationMapPoint[];
}

export interface EfficiencyTrendPoint {
  month: string;
  wh_per_km: number;
  distance_km: number;
  drive_count: number;
}

export interface SpeedEfficiencyBucket {
  speed_bucket_kmh: number;
  distance_km: number;
  wh_per_km: number;
  drive_count: number;
}

export interface DerivedEfficiencyRow {
  factor: number;
  charge_count: number;
}

export interface EfficiencyDashboard {
  car_efficiency: number | null;
  charges_count: number;
  energy_added_kwh: number;
  energy_used_kwh: number;
  net_consumption_wh_km: number | null;
  gross_consumption_wh_km: number | null;
  logged_distance_km: number;
  by_temperature: EfficiencyTempBin[];
  monthly_trend: EfficiencyTrendPoint[];
  by_speed: SpeedEfficiencyBucket[];
  derived_ideal: DerivedEfficiencyRow[];
  derived_rated: DerivedEfficiencyRow[];
}

export interface BatteryHealthDashboard {
  report: BatteryHealthReport;
  total_drives: number;
  logged_distance_km: number;
  total_charges: number;
  ac_energy_kwh: number;
  dc_energy_kwh: number;
  current_soc: number | null;
  usable_soc: number | null;
  current_range_km: number | null;
  max_range_new_km: number | null;
  efficiency: number | null;
  current_stored_kwh: number | null;
}

export interface TripDriveItem {
  id: number;
  start_date: string;
  end_date: string | null;
  start_address: string | null;
  end_address: string | null;
  distance_km: number | null;
  duration_min: number | null;
  speed_max: number | null;
}

export interface TripChargeItem {
  id: number;
  start_date: string;
  location: string | null;
  charge_energy_added: number | null;
  cost: number | null;
  duration_min: number | null;
  latitude: number | null;
  longitude: number | null;
}

export interface TripPoint {
  ts_ms: number;
  battery_level: number | null;
  range_km: number | null;
  elevation: number | null;
}

export interface TripDashboard {
  distance_km: number;
  drive_count: number;
  charge_count: number;
  energy_used_kwh: number;
  energy_added_kwh: number;
  total_cost: number;
  driving_min: number;
  charging_min: number;
  parked_min: number;
  max_speed_kmh: number | null;
  ascent_m: number;
  descent_m: number;
  route_segments: [number, number][][];
  state_spans: OverviewStateSpan[];
  drives: TripDriveItem[];
  charges: TripChargeItem[];
  series: TripPoint[];
}

export interface MileagePoint {
  ts_ms: number;
  odometer_km: number;
}

export interface ProjectedRangePoint {
  ts_ms: number;
  odometer_km: number | null;
  battery_level: number | null;
  outside_temp: number | null;
  projected_100_km: number | null;
}

export interface StateBreakdown {
  state: string;
  duration_min: number;
  pct: number;
}

export interface StatesDashboard {
  current_state: string | null;
  last_change: string | null;
  parked_pct: number;
  breakdown: StateBreakdown[];
  spans: OverviewStateSpan[];
}

export interface StatisticsRow {
  period: string;
  drives_count: number;
  distance_km: number;
  drive_energy_kwh: number;
  efficiency_wh_km: number | null;
  charges_count: number;
  energy_added_kwh: number;
  charge_cost: number;
}

export interface TempSeriesPoint {
  ts_ms: number;
  outside_temp: number | null;
  inside_temp: number | null;
}

export interface TempCandlestickDay {
  day: string;
  min_c: number;
  p15_c: number;
  median_c: number;
  p85_c: number;
  max_c: number;
}

export interface TemperaturesDashboard {
  outside_min: number | null;
  outside_max: number | null;
  inside_min: number | null;
  inside_max: number | null;
  series: TempSeriesPoint[];
  charging_outside: TempSeriesPoint[];
  daily_candlestick: TempCandlestickDay[];
}

export interface TimelineEventRow {
  kind: 'drive' | 'charge' | 'update' | string;
  ref_id: number;
  start_date: string;
  end_date: string | null;
  duration_min: number | null;
  origin: string | null;
  destination: string | null;
  start_soc: number | null;
  end_soc: number | null;
  distance_km: number | null;
  energy_kwh: number | null;
}

export interface NameCountRow {
  name: string;
  count: number;
}

export interface LocationAddressRow {
  id: number;
  display_name: string | null;
  city: string | null;
  state: string | null;
  country: string | null;
  visits: number;
  last_visited: string;
}

export interface LocationsDashboard {
  addresses_count: number;
  cities_count: number;
  states_count: number;
  countries_count: number;
  top_cities: NameCountRow[];
  top_states: NameCountRow[];
  last_visited: LocationAddressRow[];
  top_addresses: LocationAddressRow[];
}

export interface VisitedGeoPin {
  city: string | null;
  country: string | null;
  latitude: number;
  longitude: number;
  visits: number;
}

export interface VisitedDashboard {
  countries_count: number;
  states_count: number;
  cities_count: number;
  pins: VisitedGeoPin[];
  countries: NameCountRow[];
  cities: NameCountRow[];
  city_days: NameCountRow[];
}

export interface UpdateHistoryItem {
  id: number;
  version: string | null;
  start_date: string;
  end_date: string | null;
  duration_min: number | null;
  since_prev_days: number | null;
}

export interface UpdatesDashboard {
  total_updates: number;
  median_interval_days: number | null;
  updates: UpdateHistoryItem[];
}

export interface IndexStatsRow {
  table_name: string;
  index_name: string;
  index_bytes: number;
  idx_scan: number;
}

export interface DatabaseInfoDashboard {
  pg_version: string;
  database_bytes: number;
  shared_buffers: string;
  timezone: string;
  current_odometer_km: number | null;
  total_drives: number;
  total_charges: number;
  total_updates: number;
  incomplete_drives: number;
  incomplete_charges: number;
  tables: DbTableStats[];
  indexes: IndexStatsRow[];
}

export interface IncompleteItem {
  id: number;
  start_date: string;
  count: number;
}

export interface IncompleteResponse {
  drives: IncompleteItem[];
  charges: IncompleteItem[];
}

export const dashboardsApi = {
  incomplete: (carId: number, signal?: AbortSignal) =>
    req<IncompleteResponse>(`/api/incomplete?car_id=${carId}`, { signal }),
};

// ============================================================================
// Generic Grafana Engine & Incremental Cloud Backup APIs
// ============================================================================

export interface GrafanaDashboardListItem {
  uid: string;
  title: string;
  folder: string;
  source: string;
  tags: string[];
  panel_count: number;
}

export interface GrafanaTemplateVarOption {
  value: string;
  text: string;
}

export interface GrafanaTemplateVar {
  name: string;
  label: string | null;
  kind: string;
  hide: number;
  multi: boolean;
  include_all: boolean;
  all_value: string | null;
  current: string | null;
  options: GrafanaTemplateVarOption[];
}

export interface NormalizedTarget {
  ref_id: string;
  raw_sql: string;
  format: string | null;
  shared_panel_id: number | null;
}

export interface NormalizedPanel {
  id: number;
  panel_type: string;
  title: string;
  description: string | null;
  grid_pos: { x: number; y: number; w: number; h: number };
  time_from?: string | null;
  options: any;
  field_config: any;
  transformations: any[];
  datasource_shared: boolean;
  targets: NormalizedTarget[];
  collapsed: boolean;
  parent_row_id: number | null;
}

export interface NormalizedDashboard {
  uid: string;
  title: string;
  folder: string;
  tags: string[];
  source: string;
  time_from: string;
  time_to: string;
  templating: GrafanaTemplateVar[];
  panels: NormalizedPanel[];
}

export interface ColumnDef {
  name: string;
  kind: 'time' | 'number' | 'boolean' | 'string' | string;
}

export interface ColumnarDataFrame {
  ref_id: string;
  columns: ColumnDef[];
  cols: any[][];
  row_count: number;
  elapsed_ms: number;
  error: string | null;
}

export interface PanelQueryResult {
  panel_id: number;
  frames: ColumnarDataFrame[];
  error: string | null;
  shared_from_panel_id: number | null;
}

export interface GrafanaQueryResponse {
  uid: string;
  from_ms: number;
  to_ms: number;
  resolved_vars: Record<string, string>;
  resolved_var_texts?: Record<string, string>;
  panels: Record<string, PanelQueryResult>;
  elapsed_ms: number;
  cached: boolean;
}

const dashDefCache = new Map<string, NormalizedDashboard>();
const dashDefInflight = new Map<string, Promise<NormalizedDashboard>>();
let dashDefCacheEpoch = 0;

function invalidateDashDefCache(): void {
  dashDefCacheEpoch += 1;
  dashDefCache.clear();
  dashDefInflight.clear();
}

function withAbortSignal<T>(promise: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) return promise;
  if (signal.aborted) {
    return Promise.reject(new DOMException('Aborted', 'AbortError'));
  }
  return new Promise<T>((resolve, reject) => {
    const onAbort = () => reject(new DOMException('Aborted', 'AbortError'));
    signal.addEventListener('abort', onAbort, { once: true });
    promise.then(
      (val) => {
        signal.removeEventListener('abort', onAbort);
        resolve(val);
      },
      (err) => {
        signal.removeEventListener('abort', onAbort);
        reject(err);
      }
    );
  });
}

function localIanaTzName(): string | undefined {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || undefined;
  } catch {
    return undefined;
  }
}

export const grafanaApi = {
  list: () => req<GrafanaDashboardListItem[]>('/api/grafana/dashboards'),
  get: (uid: string, signal?: AbortSignal) => {
    const cached = dashDefCache.get(uid);
    if (cached) return Promise.resolve(cached);
    let inflight = dashDefInflight.get(uid);
    if (!inflight) {
      const epoch = dashDefCacheEpoch;
      const p = req<NormalizedDashboard>(`/api/grafana/dashboards/${encodeURIComponent(uid)}`)
        .then((d) => {
          if (epoch === dashDefCacheEpoch) {
            dashDefCache.set(uid, d);
          }
          return d;
        })
        .finally(() => {
          if (dashDefInflight.get(uid) === p) {
            dashDefInflight.delete(uid);
          }
        });
      dashDefInflight.set(uid, p);
      inflight = p;
    }
    return withAbortSignal(inflight, signal);
  },
  prefetch: (uid: string) => {
    grafanaApi.get(uid).catch(() => {});
  },
  query: (
    uid: string,
    body: {
      from_ms?: number;
      to_ms?: number;
      vars?: Record<string, string>;
      tz_offset_mins?: number;
      tz_name?: string;
      panel_ids?: number[];
    },
    signal?: AbortSignal
  ) =>
    req<GrafanaQueryResponse>(`/api/grafana/dashboards/${encodeURIComponent(uid)}/query`, {
      method: 'POST',
      body: JSON.stringify({
        tz_offset_mins: localTzOffsetMins(),
        tz_name: localIanaTzName(),
        ...body,
      }),
      signal,
    }),
  syncUpstream: async () => {
    const res = await req<{ synced: number }>('/api/grafana/sync-upstream', { method: 'POST' });
    invalidateDashDefCache();
    return res;
  },
  importJson: async (raw: any) => {
    const res = await req<GrafanaDashboardListItem>('/api/grafana/import', {
      method: 'POST',
      body: JSON.stringify(raw),
    });
    invalidateDashDefCache();
    return res;
  },
  deleteCustom: async (uid: string) => {
    const res = await req<{ ok: boolean }>(`/api/grafana/dashboards/${encodeURIComponent(uid)}`, {
      method: 'DELETE',
    });
    invalidateDashDefCache();
    return res;
  },
};

export type CloudProvider = 'gcs' | 'gdrive' | 's3' | 'webdav';

export interface MaskedCloudBackupConfig {
  provider: CloudProvider;
  enabled: boolean;
  encrypt: boolean;
  prefix: string;
  gcs_bucket: string;
  has_gcs_service_account_json: boolean;
  gdrive_client_id: string;
  has_gdrive_client_secret: boolean;
  has_gdrive_refresh_token: boolean;
  gdrive_folder_id: string;
  s3_endpoint: string;
  s3_region: string;
  s3_bucket: string;
  s3_access_key_id: string;
  has_s3_secret_access_key: boolean;
  s3_force_path_style: boolean;
  webdav_url: string;
  webdav_username: string;
  has_webdav_password: boolean;
}

export interface CloudBackupProgress {
  running: boolean;
  phase: string;
  chunks_total: number;
  chunks_uploaded: number;
  chunks_reused: number;
  bytes_uploaded: number;
  total_raw_bytes: number;
  dedup_pct: number;
  message: string | null;
}

export interface CloudSnapshotManifest {
  id: string;
  created_at: string;
  schema_version: number | null;
  encrypted: boolean;
  total_raw_bytes: number;
  uploaded_bytes: number;
  total_chunks: number;
  uploaded_chunks: number;
  reused_chunks: number;
  dedup_pct: number;
  chunks: string[];
}

export const cloudBackupApi = {
  getConfig: () => req<MaskedCloudBackupConfig>('/api/cloud-backup/config'),
  putConfig: (patch: Record<string, any>) =>
    req<MaskedCloudBackupConfig>('/api/cloud-backup/config', {
      method: 'PUT',
      body: JSON.stringify(patch),
    }),
  test: () => req<{ ok: boolean; message: string }>('/api/cloud-backup/test', { method: 'POST' }),
  status: () => req<CloudBackupProgress>('/api/cloud-backup/status'),
  run: () => req<CloudBackupProgress>('/api/cloud-backup/run', { method: 'POST' }),
  snapshots: () => req<CloudSnapshotManifest[]>('/api/cloud-backup/snapshots'),
  verify: (id: string) =>
    req<{ ok: boolean; id: string; chunks_verified: number; total_raw_bytes: number }>(
      `/api/cloud-backup/snapshots/${encodeURIComponent(id)}/verify`,
      { method: 'POST' }
    ),
  downloadUrl: (id: string) =>
    apiUrl(`/api/cloud-backup/snapshots/${encodeURIComponent(id)}/download`),
  deleteSnapshot: (id: string) =>
    req<{ ok: boolean }>(`/api/cloud-backup/snapshots/${encodeURIComponent(id)}`, {
      method: 'DELETE',
    }),
  prune: () =>
    req<{ deleted_chunks: number; kept_chunks: number }>('/api/cloud-backup/prune', {
      method: 'POST',
    }),
};

// ---------------------------------------------------------------------------
// Feature Preferences, Day Timeline, Temp Efficiency, Journeys, Year Review,
// Places Overrides, Cached Weather, Device Tokens & Web Push
// ---------------------------------------------------------------------------

export const featureApi = {
  getPrefs: () => req<FeaturePrefs>('/api/feature-prefs'),
  patchPrefs: (patch: Partial<FeaturePrefs>) =>
    req<FeaturePrefs>('/api/feature-prefs', {
      method: 'PATCH',
      body: JSON.stringify(patch),
    }),
  dayTimeline: (carId: number, date?: string, tzOffset?: number, signal?: AbortSignal) => {
    const qs = new URLSearchParams({ car_id: String(carId) });
    if (date) qs.set('date', date);
    if (tzOffset != null) qs.set('tz_offset', String(tzOffset));
    return req<DayTimeline>(`/api/timeline?${qs}`, { signal });
  },
  efficiencyByTemp: (carId: number, range = '90d', signal?: AbortSignal) =>
    req<EfficiencyTempBin[]>(`/api/efficiency-temp?car_id=${carId}&range=${encodeURIComponent(range)}`, { signal }),
};

export interface JourneyLeg {
  drive_id: number;
  start_date: string;
  end_date: string | null;
  duration_min: number;
  distance: number;
  consumption_kwh: number;
  start_address: string | null;
  end_address: string | null;
}

export interface JourneySummary {
  id: number;
  car_id: number;
  title: string;
  notes: string;
  drive_count: number;
  drive_ids: number[];
  start_date: string | null;
  end_date: string | null;
  start_date_ts_ms: number | null;
  start_address: string | null;
  end_address: string | null;
  start_lat: number | null;
  start_lon: number | null;
  distance: number;
  duration_min: number;
  consumption_kwh: number;
  efficiency_wh_per_dist: number;
  charge_count: number;
  charge_energy_kwh: number;
  legs: JourneyLeg[];
}

export interface JourneySuggestion {
  suggested_title: string;
  drive_ids: number[];
  start_date: string;
  end_date: string;
  distance_km: number;
  duration_min: number;
  start_address: string | null;
  end_address: string | null;
}

export interface JourneyRoute {
  journey_id: number;
  segments: [number, number][][];
  stops: [number, number][];
}

export const journeysApi = {
  list: (carId: number, signal?: AbortSignal) =>
    req<JourneySummary[]>(`/api/journeys?car_id=${carId}`, { signal }),
  suggestions: (carId: number, maxGapHours = 6, minTotalKm = 20, signal?: AbortSignal) =>
    req<JourneySuggestion[]>(
      `/api/journeys/suggestions?car_id=${carId}&max_gap_hours=${maxGapHours}&min_total_km=${minTotalKm}`,
      { signal }
    ),
  create: (body: { car_id: number; title: string; notes?: string; drive_ids: number[] }) =>
    req<{ id: number }>('/api/journeys', { method: 'POST', body: JSON.stringify(body) }),
  update: (id: number, patch: { title?: string; notes?: string; drive_ids?: number[] }) =>
    req<{ ok: boolean }>(`/api/journeys/${id}`, { method: 'PATCH', body: JSON.stringify(patch) }),
  remove: (id: number) => req<{ ok: boolean }>(`/api/journeys/${id}`, { method: 'DELETE' }),
  route: (id: number, signal?: AbortSignal) =>
    req<JourneyRoute>(`/api/journeys/${id}/route`, { signal }),
};

export interface YearReviewReport {
  year: number;
  available_years: number[];
  overview: {
    distance_km: number;
    drive_count: number;
    drive_duration_min: number;
    energy_used_kwh: number;
    efficiency_wh_km: number;
    active_days: number;
    longest_streak_days: number;
    charge_count: number;
    energy_added_kwh: number;
    total_cost: number;
    cost_per_kwh: number;
  };
  charge_split: MonthlySplitBucket[];
  monthly: {
    month: string;
    distance_km: number;
    energy_used_kwh: number;
    energy_added_kwh: number;
    cost: number;
    efficiency_wh_km: number;
  }[];
  records: {
    longest_drive_id: number | null;
    longest_drive_km: number | null;
    busiest_month: string | null;
    busiest_month_km: number | null;
    busiest_day: string | null;
    busiest_day_km: number | null;
    top_speed_kmh: number | null;
    fastest_charge_kw: number | null;
    coldest_temp_c: number | null;
    hottest_temp_c: number | null;
  };
  top_places: FrequentPlace[];
  battery_snapshot: {
    start_kwh: number | null;
    end_kwh: number | null;
    health_pct: number | null;
    loss_pct_per_year: number | null;
    loss_pct_per_10k_km: number | null;
    projected_100k_km_pct: number | null;
    projected_200k_km_pct: number | null;
    projected_80pct_km: number | null;
  };
}

export const yearReviewApi = {
  get: (carId: number, year?: number, tzOffset?: number, signal?: AbortSignal) => {
    const qs = new URLSearchParams({ car_id: String(carId) });
    if (year != null) qs.set('year', String(year));
    if (tzOffset != null) qs.set('tz_offset', String(tzOffset));
    return req<YearReviewReport>(`/api/year-review?${qs}`, { signal });
  },
};

export interface WeatherPoint {
  grid_lat: number;
  grid_lon: number;
  hour_utc: string;
  temp_c: number | null;
  weather_code: number | null;
  precip_mm: number | null;
  wind_kmh: number | null;
  condition: string;
}

export const weatherApi = {
  lookup: (lat: number, lon: number, tsMs: number, signal?: AbortSignal) =>
    req<WeatherPoint | null>(
      `/api/weather?lat=${encodeURIComponent(lat)}&lon=${encodeURIComponent(lon)}&ts_ms=${Math.round(tsMs)}`,
      { signal }
    ),
};

export const placesApi = {
  list: (
    carId: number,
    opts?: { range?: string; month?: string; limit?: number; includeHidden?: boolean },
    signal?: AbortSignal
  ) => {
    const qs = new URLSearchParams({
      car_id: String(carId),
      tz_offset: String(localTzOffsetMins()),
    });
    if (opts?.range) qs.set('range', opts.range);
    if (opts?.month) qs.set('month', opts.month);
    if (opts?.limit) qs.set('limit', String(opts.limit));
    if (opts?.includeHidden) qs.set('include_hidden', 'true');
    return req<FrequentPlace[]>(`/api/places?${qs}`, { signal });
  },
  saveOverride: (input: {
    loc_key: string;
    custom_name?: string | null;
    pinned_home?: boolean;
    hidden?: boolean;
    charge_category?: 'auto' | 'home' | 'supercharger' | 'other';
  }) =>
    req<any>('/api/places/override', { method: 'PUT', body: JSON.stringify(input) }),
  resetOverride: (locKey: string) =>
    req<{ ok: boolean }>(`/api/places/override/${encodeURIComponent(locKey)}`, { method: 'DELETE' }),
};

export interface DeviceTokenSummary {
  id: number;
  label: string;
  token_prefix: string;
  scope: 'readonly' | 'mcp' | string;
  created_at: string;
  last_used_at: string | null;
  expires_at: string | null;
  revoked_at: string | null;
}

export interface PairingCodeSummary {
  id: number;
  label: string;
  scope: 'readonly' | 'mcp' | string;
  expires_at: string;
  redeemed_at: string | null;
  created_at: string;
}

export const deviceTokensApi = {
  list: () =>
    req<{ tokens: DeviceTokenSummary[]; pairing_codes: PairingCodeSummary[] }>('/api/device-tokens'),
  createToken: (body: { label: string; scope: 'readonly' | 'mcp'; expires_days?: number | null }) =>
    req<{ token: string; meta: DeviceTokenSummary }>('/api/device-tokens', {
      method: 'POST',
      body: JSON.stringify(body),
    }),
  revokeToken: (id: number) =>
    req<{ ok: boolean }>(`/api/device-tokens/${id}`, { method: 'DELETE' }),
  createPairingCode: (body: { label: string; scope: 'readonly' | 'mcp'; ttl_minutes?: number }) =>
    req<{ code: string; meta: PairingCodeSummary }>('/api/device-tokens/pairing-codes', {
      method: 'POST',
      body: JSON.stringify(body),
    }),
  deletePairingCode: (id: number) =>
    req<{ ok: boolean }>(`/api/device-tokens/pairing-codes/${id}`, { method: 'DELETE' }),
};

export interface PushSubSummary {
  id: number;
  endpoint_host: string;
  label: string;
  car_id: number | null;
  enabled: boolean;
  created_at: string;
  last_sent_at: string | null;
  last_error: string | null;
}

export const pushApi = {
  getConfig: () =>
    req<{ vapid_public_key: string; subscriptions: PushSubSummary[] }>('/api/push/config'),
  subscribe: (body: {
    endpoint: string;
    p256dh: string;
    auth: string;
    label?: string;
    car_id?: number | null;
  }) => req<{ id: number; ok: boolean }>('/api/push/subscribe', { method: 'POST', body: JSON.stringify(body) }),
  deleteSub: (id: number) => req<{ ok: boolean }>(`/api/push/subscriptions/${id}`, { method: 'DELETE' }),
  sendTest: () => req<{ results: { sub_id: number; ok: boolean; status?: number; error?: string }[] }>('/api/push/test', { method: 'POST' }),
};
