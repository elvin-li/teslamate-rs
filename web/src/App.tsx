import { useEffect, useRef, useState } from 'preact/hooks';
import { api, BootstrapData, VehicleSummary } from './lib/api';
import { TmLogoSvg } from './components/GrafanaWidgets';
import { HomeView } from './views/HomeView';
import { GeofencesView } from './views/GeofencesView';
import { SettingsView } from './views/SettingsView';
import { DataManagementView } from './views/DataManagementView';
import { DASHBOARD_CATALOG, DashboardsHost } from './views/dashboards/DashboardsHost';

type Section = 'home' | 'dashboards' | 'geofences' | 'data' | 'settings';

function resolveTheme(mode: string | undefined): 'dark' | 'light' {
  if (mode === 'light') return 'light';
  if (mode === 'dark') return 'dark';
  if (typeof window !== 'undefined' && window.matchMedia('(prefers-color-scheme: light)').matches) {
    return 'light';
  }
  return 'dark';
}

export function App() {
  const [section, setSection] = useState<Section>('home');
  const [dashSlug, setDashSlug] = useState<string>('overview');
  const [boot, setBoot] = useState<BootstrapData | null>(null);
  const [carId, setCarId] = useState<number>(1);
  const [summaries, setSummaries] = useState<Record<string, VehicleSummary>>({});
  const [wsConnected, setWsConnected] = useState(false);
  const [dashOpen, setDashOpen] = useState(false);
  const dropdownRef = useRef<HTMLDivElement>(null);

  async function refreshBootstrap() {
    const data = await api.bootstrap();
    setBoot(data);
    setSummaries((prev) => ({ ...prev, ...data.summaries }));
    if (data.cars.length > 0) {
      const preferred =
        data.cars.find((c) => c.settings.enabled)?.car.id ?? data.cars[0].car.id;
      setCarId((prev) => (data.cars.some((c) => c.car.id === prev) ? prev : preferred));
    }
  }

  useEffect(() => {
    refreshBootstrap();
  }, []);

  useEffect(() => {
    const mode = boot?.settings.theme_mode;
    const apply = () => {
      document.documentElement.setAttribute('data-theme', resolveTheme(mode));
    };
    apply();
    if (mode === 'system' && typeof window !== 'undefined') {
      const mq = window.matchMedia('(prefers-color-scheme: light)');
      mq.addEventListener('change', apply);
      return () => mq.removeEventListener('change', apply);
    }
  }, [boot?.settings.theme_mode]);

  useEffect(() => {
    function onDocClick(ev: MouseEvent) {
      if (dropdownRef.current && !dropdownRef.current.contains(ev.target as Node)) {
        setDashOpen(false);
      }
    }
    function onKey(ev: KeyboardEvent) {
      if (ev.key === 'Escape') setDashOpen(false);
    }
    document.addEventListener('mousedown', onDocClick);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('mousedown', onDocClick);
      document.removeEventListener('keydown', onKey);
    };
  }, []);

  useEffect(() => {
    let closed = false;
    let timer: number | undefined;
    function connect() {
      const wsUrl = new URL('ws/live', document.baseURI);
      wsUrl.protocol = wsUrl.protocol === 'https:' ? 'wss:' : 'ws:';
      const ws = new WebSocket(wsUrl.toString());
      ws.onopen = () => setWsConnected(true);
      ws.onmessage = (ev) => {
        try {
          const sum = JSON.parse(ev.data) as VehicleSummary;
          setSummaries((prev) => ({ ...prev, [String(sum.car_id)]: sum }));
        } catch {
          // ignore
        }
      };
      ws.onclose = () => {
        setWsConnected(false);
        if (!closed) timer = window.setTimeout(connect, 3000);
      };
    }
    connect();
    return () => {
      closed = true;
      if (timer) clearTimeout(timer);
    };
  }, []);

  function openDashboard(slug: string, cid?: number) {
    if (cid != null) setCarId(cid);
    setDashSlug(slug);
    setSection('dashboards');
    setDashOpen(false);
  }

  if (!boot) {
    return (
      <div class="min-h-screen flex items-center justify-center text-sm" style={{ color: 'var(--tm-text-muted)' }}>
        Loading TeslaMate…
      </div>
    );
  }

  return (
    <div class="min-h-screen flex flex-col">
      <nav class="tm-navbar" aria-label="main navigation">
        <div class="tm-navbar-inner">
          <div class="flex items-center gap-3">
            <button
              type="button"
              onClick={() => {
                setSection('home');
                setDashOpen(false);
              }}
              class="flex items-center gap-2 bg-transparent border-0 p-0 cursor-pointer text-white hover:opacity-90"
              title="TeslaMate Home"
            >
              <TmLogoSvg height={16} />
            </button>
            <span
              class={`inline-block h-2 w-2 rounded-full ${wsConnected ? 'bg-emerald-400' : 'bg-zinc-500'}`}
              title={wsConnected ? 'Live Telemetry WebSocket Connected' : 'WebSocket Reconnecting'}
            />
          </div>

          <div class="flex items-center gap-1 sm:gap-2 text-sm">
            {/* Dashboards Dropdown matching layout/root.html.heex */}
            <div ref={dropdownRef} class="relative">
              <button
                type="button"
                aria-expanded={dashOpen}
                onClick={() => setDashOpen((v) => !v)}
                class={`px-2.5 py-1.5 rounded text-xs sm:text-sm font-medium cursor-pointer bg-transparent border-0 transition-colors flex items-center gap-1 ${
                  section === 'dashboards' ? 'text-white bg-white/10' : 'text-[#d8d9da] hover:text-white hover:bg-white/5'
                }`}
              >
                <span>Dashboards</span>
                <span class="text-[10px]">▾</span>
              </button>
              {dashOpen && (
                <div
                  class="absolute right-0 mt-1 w-56 max-h-[75vh] overflow-y-auto rounded shadow-xl border py-1 z-50"
                  style={{
                    background: 'var(--tm-surface)',
                    borderColor: 'var(--tm-border-strong)',
                  }}
                >
                  {DASHBOARD_CATALOG.map((d) => (
                    <button
                      key={d.slug}
                      type="button"
                      onClick={() => openDashboard(d.slug)}
                      class={`w-full text-left px-3 py-1.5 text-xs cursor-pointer border-0 bg-transparent transition-colors block ${
                        section === 'dashboards' && dashSlug === d.slug
                          ? 'font-semibold'
                          : ''
                      }`}
                      style={{
                        color:
                          section === 'dashboards' && dashSlug === d.slug
                            ? 'var(--tm-link)'
                            : 'var(--tm-text)',
                      }}
                    >
                      {d.title}
                    </button>
                  ))}
                </div>
              )}
            </div>

            <button
              type="button"
              onClick={() => {
                setSection('geofences');
                setDashOpen(false);
              }}
              class={`px-2.5 py-1.5 rounded text-xs sm:text-sm font-medium cursor-pointer bg-transparent border-0 transition-colors ${
                section === 'geofences' ? 'text-white bg-white/10' : 'text-[#d8d9da] hover:text-white hover:bg-white/5'
              }`}
            >
              Geo-Fences
            </button>

            <button
              type="button"
              onClick={() => {
                setSection('data');
                setDashOpen(false);
              }}
              class={`px-2.5 py-1.5 rounded text-xs sm:text-sm font-medium cursor-pointer bg-transparent border-0 transition-colors ${
                section === 'data' ? 'text-white bg-white/10' : 'text-[#d8d9da] hover:text-white hover:bg-white/5'
              }`}
            >
              Data &amp; Backups
            </button>

            <button
              type="button"
              onClick={() => {
                setSection('settings');
                setDashOpen(false);
              }}
              class={`px-2.5 py-1.5 rounded text-xs sm:text-sm font-medium cursor-pointer bg-transparent border-0 transition-colors ${
                section === 'settings' ? 'text-white bg-white/10' : 'text-[#d8d9da] hover:text-white hover:bg-white/5'
              }`}
            >
              Settings
            </button>
          </div>
        </div>
      </nav>

      <main class="flex-1 tm-container w-full">
        {section === 'home' && (
          <HomeView
            bootstrap={boot}
            summaries={summaries}
            onRefreshBootstrap={refreshBootstrap}
            onOpenDashboard={openDashboard}
          />
        )}

        {section === 'dashboards' && (
          <DashboardsHost
            slug={dashSlug}
            carId={carId}
            cars={boot.cars}
            settings={boot.settings}
            geofences={boot.geofences}
            onNavigateHome={() => setSection('home')}
            onSelectDashboard={(s) => setDashSlug(s)}
            onSelectCarId={(cid) => setCarId(cid)}
          />
        )}

        {section === 'geofences' && (
          <GeofencesView
            geofences={boot.geofences}
            summaries={summaries}
            onUpdated={refreshBootstrap}
          />
        )}

        {section === 'data' && (
          <DataManagementView
            carId={carId}
            cars={boot.cars}
            onCarsChanged={refreshBootstrap}
          />
        )}

        {section === 'settings' && (
          <SettingsView
            bootstrap={boot}
            selectedCarId={carId}
            onSelectCarId={(cid) => setCarId(cid)}
            onUpdated={refreshBootstrap}
          />
        )}
      </main>
    </div>
  );
}
