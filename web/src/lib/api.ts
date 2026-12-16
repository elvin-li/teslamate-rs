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
  name: string;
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

export interface BootstrapData {
  settings: GlobalSettings;
  cars: CarInfo[];
  geofences: Geofence[];
  summaries: Record<string, VehicleSummary>;
  token_status: TokenStatus;
}

export function apiUrl(path: string): string {
  const clean = path.replace(/^\/+/, '');
  try {
    return new URL(clean, document.baseURI).toString();
  } catch {
    return path;
  }
}

async function req<T>(url: string, init?: RequestInit): Promise<T> {
  const res = await fetch(apiUrl(url), {
    headers: { 'Content-Type': 'application/json', ...(init?.headers || {}) },
    ...init,
  });
  if (!res.ok) {
    const txt = await res.text();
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
  drives: (carId: number, params: { from?: string; to?: string; geofence_id?: string; q?: string }) => {
    const qs = new URLSearchParams({ car_id: String(carId) });
    if (params.from) qs.set('from', params.from);
    if (params.to) qs.set('to', params.to);
    if (params.geofence_id) qs.set('geofence_id', params.geofence_id);
    if (params.q) qs.set('q', params.q);
    return req<DriveRow[]>(`/api/drives?${qs}`);
  },
  driveDetail: (driveId: number) => req<ColumnarDriveTelemetry>(`/api/drives/${driveId}`),
  charges: (carId: number, from?: string, to?: string) => {
    const qs = new URLSearchParams({ car_id: String(carId) });
    if (from) qs.set('from', from);
    if (to) qs.set('to', to);
    return req<{ items: ChargeListRow[]; summary: ChargesSummary }>(`/api/charges?${qs}`);
  },
  chargeCurve: (chargeId: number) => req<ColumnarChargeTelemetry>(`/api/charges/${chargeId}/curve`),
  patchChargeCost: (chargeId: number, body: { cost?: number; cost_per_kwh?: number }) =>
    req<{ cost: number }>(`/api/charges/${chargeId}`, { method: 'PATCH', body: JSON.stringify(body) }),
  batteryHealth: (carId: number) => req<BatteryHealthReport>(`/api/battery-health?car_id=${carId}`),
  efficiency: (carId: number) => req<EfficiencyTempBin[]>(`/api/efficiency?car_id=${carId}`),
  vampireDrain: (carId: number) => req<VampireDrainRow[]>(`/api/vampire-drain?car_id=${carId}`),
  createGeofence: (g: Omit<Geofence, 'id'>) =>
    req<Geofence>('/api/geofences', { method: 'POST', body: JSON.stringify(g) }),
  updateGeofence: (id: number, g: Omit<Geofence, 'id'>) =>
    req<Geofence>(`/api/geofences/${id}`, { method: 'PUT', body: JSON.stringify(g) }),
  deleteGeofence: (id: number) =>
    req<{ ok: boolean }>(`/api/geofences/${id}`, { method: 'DELETE' }),
  updateSettings: (patch: Partial<GlobalSettings>) =>
    req<GlobalSettings>('/api/settings', { method: 'PATCH', body: JSON.stringify(patch) }),
  saveTokens: (access_token: string, refresh_token: string) =>
    req<TokenStatus>('/api/tokens', { method: 'POST', body: JSON.stringify({ access_token, refresh_token }) }),
  refreshTokens: () => req<TokenStatus>('/api/tokens/refresh', { method: 'POST' }),
  clearTokens: () => req<TokenStatus>('/api/tokens', { method: 'DELETE' }),
};

export function fetchTimeline(
  carId: number,
  date: string,
  tzOffsetMins = localTzOffsetMins()
): Promise<DayTimeline> {
  const qs = new URLSearchParams({
    car_id: String(carId),
    date,
    tz_offset: String(tzOffsetMins),
  });
  return req<DayTimeline>(`/api/timeline?${qs}`);
}

export function fetchMonthlyReport(
  carId: number,
  month: string,
  tzOffsetMins = localTzOffsetMins()
): Promise<MonthlyReport> {
  const qs = new URLSearchParams({
    car_id: String(carId),
    month,
    tz_offset: String(tzOffsetMins),
  });
  return req<MonthlyReport>(`/api/report?${qs}`);
}

export function fetchFootprint(
  carId: number,
  month: string,
  tzOffsetMins = localTzOffsetMins()
): Promise<FootprintResponse> {
  const qs = new URLSearchParams({
    car_id: String(carId),
    month,
    tz_offset: String(tzOffsetMins),
  });
  return req<FootprintResponse>(`/api/footprint?${qs}`);
}

export function fetchDriveSpeedBands(driveId: number): Promise<DriveSpeedBandsResponse> {
  return req<DriveSpeedBandsResponse>(`/api/drives/${driveId}/speed-bands`);
}

export function fetchFrequentPlaces(
  carId: number,
  range: '30d' | '1y' | 'all' = 'all'
): Promise<FrequentPlace[]> {
  const qs = new URLSearchParams({
    car_id: String(carId),
    range,
  });
  return req<FrequentPlace[]>(`/api/places?${qs}`);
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
    req<{ closed: number; deleted: number }>('/api/maintenance/repair-orphan-drives', {
      method: 'POST',
      body: JSON.stringify({ drive_ids }),
    }),
  repairOrphanCharges: (charge_ids: number[]) =>
    req<{ completed: number; deleted: number }>('/api/maintenance/repair-orphan-charges', {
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
  return `${v.toFixed(dec)} ${unit}`;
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
