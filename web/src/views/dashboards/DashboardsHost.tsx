import { useEffect, useState } from 'preact/hooks';
import { CarInfo, Geofence, GlobalSettings, TimeRangeQuery } from '../../lib/api';
import { TimeRangeBar } from '../../components/GrafanaWidgets';
import {
  ChargeLevelDashboardView,
  MileageDashboardView,
  OverviewDashboardView,
  ProjectedRangeDashboardView,
  StatesDashboardView,
  TemperaturesDashboardView,
} from './OverviewAndSeriesDashboards';
import {
  DrivesDashboardView,
  DriveStatsDashboardView,
  TimelineDashboardView,
  TripDashboardView,
} from './DrivesAndTripDashboards';
import {
  ChargesDashboardView,
  ChargingStatsDashboardView,
  StatisticsDashboardView,
} from './ChargesAndStatsDashboards';
import {
  BatteryHealthDashboardView,
  DatabaseInfoDashboardView,
  EfficiencyDashboardView,
  LocationsDashboardView,
  MonthlyReportDashboardView,
  UpdatesDashboardView,
  VampireDrainDashboardView,
  VisitedDashboardView,
} from './BatteryEfficiencyGeoDashboards';

export interface DashboardEntry {
  slug: string;
  title: string;
  supportsRange: boolean;
}

export const DASHBOARD_CATALOG: DashboardEntry[] = [
  { slug: 'battery-health', title: 'Battery Health', supportsRange: false },
  { slug: 'charge-level', title: 'Charge Level', supportsRange: true },
  { slug: 'charges', title: 'Charges', supportsRange: true },
  { slug: 'charging-stats', title: 'Charging Stats', supportsRange: true },
  { slug: 'database-info', title: 'Database Information', supportsRange: false },
  { slug: 'drive-stats', title: 'Drive Stats', supportsRange: true },
  { slug: 'drives', title: 'Drives', supportsRange: true },
  { slug: 'efficiency', title: 'Efficiency', supportsRange: true },
  { slug: 'locations', title: 'Locations', supportsRange: true },
  { slug: 'mileage', title: 'Mileage', supportsRange: true },
  { slug: 'monthly-report', title: 'Monthly Report', supportsRange: false },
  { slug: 'overview', title: 'Overview', supportsRange: true },
  { slug: 'projected-range', title: 'Projected Range', supportsRange: true },
  { slug: 'states', title: 'States', supportsRange: true },
  { slug: 'statistics', title: 'Statistics', supportsRange: false },
  { slug: 'temperatures', title: 'Temperatures', supportsRange: true },
  { slug: 'timeline', title: 'Timeline', supportsRange: true },
  { slug: 'trip', title: 'Trip', supportsRange: true },
  { slug: 'updates', title: 'Updates', supportsRange: false },
  { slug: 'vampire-drain', title: 'Vampire Drain', supportsRange: false },
  { slug: 'visited', title: 'Visited', supportsRange: true },
];

interface Props {
  slug: string;
  carId: number;
  cars: CarInfo[];
  settings: GlobalSettings;
  geofences: Geofence[];
  onNavigateHome: () => void;
  onSelectDashboard: (slug: string) => void;
  onSelectCarId: (carId: number) => void;
}

export function DashboardsHost({
  slug,
  carId,
  cars,
  settings,
  geofences,
  onNavigateHome,
  onSelectDashboard,
  onSelectCarId,
}: Props) {
  const [timeRange, setTimeRange] = useState<TimeRangeQuery>({ range: '30d' });
  const [drillDriveId, setDrillDriveId] = useState<number | null>(null);
  const [drillChargeId, setDrillChargeId] = useState<number | null>(null);

  useEffect(() => {
    if (slug !== 'drives') setDrillDriveId(null);
    if (slug !== 'charges') setDrillChargeId(null);
  }, [slug]);

  const entry = DASHBOARD_CATALOG.find((d) => d.slug === slug) || DASHBOARD_CATALOG.find((d) => d.slug === 'overview')!;

  return (
    <div class="space-y-4">
      <div class="tm-card px-4 py-3 flex flex-wrap items-center justify-between gap-3">
        <div class="flex flex-wrap items-center gap-2 text-sm">
          <button
            type="button"
            class="tm-link cursor-pointer bg-transparent border-0 p-0 text-sm"
            onClick={onNavigateHome}
          >
            Home
          </button>
          <span style={{ color: 'var(--tm-text-muted)' }}>/</span>
          <span style={{ color: 'var(--tm-text-muted)' }}>Dashboards</span>
          <span style={{ color: 'var(--tm-text-muted)' }}>/</span>
          <select
            aria-label="Dashboard selector"
            class="tm-select text-xs font-semibold"
            value={entry.slug}
            onChange={(e) => onSelectDashboard((e.target as HTMLSelectElement).value)}
          >
            {DASHBOARD_CATALOG.map((d) => (
              <option key={d.slug} value={d.slug}>
                {d.title}
              </option>
            ))}
          </select>

          {cars.length > 1 && (
            <select
              aria-label="Vehicle selector"
              class="tm-select text-xs ml-1"
              value={carId}
              onChange={(e) => onSelectCarId(Number((e.target as HTMLSelectElement).value))}
            >
              {cars.map((c) => (
                <option key={c.car.id} value={c.car.id}>
                  {c.car.name || c.car.vin}
                </option>
              ))}
            </select>
          )}
        </div>

        {entry.supportsRange && <TimeRangeBar value={timeRange} onChange={setTimeRange} />}
      </div>

      {entry.slug === 'overview' && (
        <OverviewDashboardView carId={carId} settings={settings} timeRange={timeRange} />
      )}
      {entry.slug === 'states' && (
        <StatesDashboardView carId={carId} settings={settings} timeRange={timeRange} />
      )}
      {entry.slug === 'charge-level' && (
        <ChargeLevelDashboardView carId={carId} settings={settings} timeRange={timeRange} />
      )}
      {entry.slug === 'mileage' && (
        <MileageDashboardView carId={carId} settings={settings} timeRange={timeRange} />
      )}
      {entry.slug === 'projected-range' && (
        <ProjectedRangeDashboardView carId={carId} settings={settings} timeRange={timeRange} />
      )}
      {entry.slug === 'temperatures' && (
        <TemperaturesDashboardView carId={carId} settings={settings} timeRange={timeRange} />
      )}
      {entry.slug === 'drives' && (
        <DrivesDashboardView
          carId={carId}
          settings={settings}
          timeRange={timeRange}
          geofences={geofences}
          initialDriveId={drillDriveId}
        />
      )}
      {entry.slug === 'drive-stats' && (
        <DriveStatsDashboardView carId={carId} settings={settings} timeRange={timeRange} />
      )}
      {entry.slug === 'trip' && (
        <TripDashboardView carId={carId} settings={settings} timeRange={timeRange} />
      )}
      {entry.slug === 'timeline' && (
        <TimelineDashboardView
          carId={carId}
          settings={settings}
          timeRange={timeRange}
          onOpenDrive={(id) => {
            setDrillDriveId(id);
            onSelectDashboard('drives');
          }}
          onOpenCharge={(id) => {
            setDrillChargeId(id);
            onSelectDashboard('charges');
          }}
        />
      )}
      {entry.slug === 'charges' && (
        <ChargesDashboardView
          carId={carId}
          settings={settings}
          timeRange={timeRange}
          initialChargeId={drillChargeId}
        />
      )}
      {entry.slug === 'charging-stats' && (
        <ChargingStatsDashboardView carId={carId} settings={settings} timeRange={timeRange} />
      )}
      {entry.slug === 'statistics' && (
        <StatisticsDashboardView carId={carId} settings={settings} />
      )}
      {entry.slug === 'battery-health' && (
        <BatteryHealthDashboardView carId={carId} settings={settings} />
      )}
      {entry.slug === 'efficiency' && (
        <EfficiencyDashboardView carId={carId} settings={settings} timeRange={timeRange} />
      )}
      {entry.slug === 'vampire-drain' && (
        <VampireDrainDashboardView carId={carId} settings={settings} />
      )}
      {entry.slug === 'locations' && (
        <LocationsDashboardView carId={carId} settings={settings} timeRange={timeRange} />
      )}
      {entry.slug === 'visited' && (
        <VisitedDashboardView carId={carId} settings={settings} timeRange={timeRange} />
      )}
      {entry.slug === 'updates' && <UpdatesDashboardView carId={carId} />}
      {entry.slug === 'database-info' && (
        <DatabaseInfoDashboardView carId={carId} settings={settings} />
      )}
      {entry.slug === 'monthly-report' && (
        <MonthlyReportDashboardView carId={carId} settings={settings} />
      )}
    </div>
  );
}
