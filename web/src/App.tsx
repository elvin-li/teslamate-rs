import type { ComponentType } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import {
  api,
  BootstrapData,
  grafanaApi,
  GrafanaDashboardListItem,
  TimeRangeQuery,
} from './lib/api';
import { initLiveSummaries, patchLiveSummary, useLiveCarSummary } from './lib/liveStore';
import { preloadOsmMap, TmLogoSvg } from './components/GrafanaWidgets';
import { preloadEChart } from './components/LazyEChart';
import { NavIcon, NavIconName, TeslaBrandEmblem, TeslaVehicleSvg } from './components/TeslaIcons';
import { Lang, normalizeLang, t, translateDashboardTitle, translateVehicleState } from './lib/i18n';
import { HomeView } from './views/HomeView';

type DashboardsHostProps = Parameters<typeof import('./views/dashboards/DashboardsHost').DashboardsHost>[0];
type GeofencesViewProps = Parameters<typeof import('./views/GeofencesView').GeofencesView>[0];
type SettingsViewProps = Parameters<typeof import('./views/SettingsView').SettingsView>[0];

function makeLazyView<P extends object>(loader: () => Promise<ComponentType<P>>) {
  let cached: ComponentType<P> | null = null;
  let pending: Promise<ComponentType<P>> | null = null;
  const load = () => {
    if (cached) return Promise.resolve(cached);
    if (!pending) {
      pending = loader()
        .then((comp) => {
          cached = comp;
          return comp;
        })
        .catch((err) => {
          pending = null;
          throw err;
        });
    }
    return pending;
  };
  const LazyView = function LazyView(props: P) {
    const [Mod, setMod] = useState<ComponentType<P> | null>(() => cached);
    const [failed, setFailed] = useState(false);
    const [attempt, setAttempt] = useState(0);
    useEffect(() => {
      if (Mod && attempt === 0) return;
      let alive = true;
      setFailed(false);
      load()
        .then((comp) => {
          if (alive) setMod(() => comp);
        })
        .catch(() => {
          if (alive) setFailed(true);
        });
      return () => {
        alive = false;
      };
    }, [attempt]);
    if (failed) {
      return (
        <div class="box has-text-centered py-5">
          <p class="has-text-danger is-size-7 mb-3">Failed to load view chunk.</p>
          <button
            type="button"
            class="button is-small is-primary is-light"
            onClick={() => setAttempt((n) => n + 1)}
          >
            Retry
          </button>
        </div>
      );
    }
    if (!Mod) {
      return (
        <div class="box tm-skeleton-card" aria-busy="true">
          <span class="tm-shimmer" style={{ width: '32%', height: '16px' }} />
          <span class="tm-shimmer" style={{ width: '100%', height: '120px' }} />
        </div>
      );
    }
    return <Mod {...props} />;
  } as ((props: P) => any) & { preload: () => void };
  LazyView.preload = () => {
    load().catch(() => {});
  };
  return LazyView;
}

const LazyDashboardsHost = makeLazyView<DashboardsHostProps>(() =>
  import('./views/dashboards/DashboardsHost').then((m) => m.DashboardsHost)
);
const LazyGeofencesView = makeLazyView<GeofencesViewProps>(() =>
  import('./views/GeofencesView').then((m) => m.GeofencesView)
);
const LazySettingsView = makeLazyView<SettingsViewProps>(() =>
  import('./views/SettingsView').then((m) => m.SettingsView)
);

function SidebarCarHead({
  car,
  lang,
  collapsed,
}: {
  car: BootstrapData['cars'][number]['car'];
  lang: Lang;
  collapsed: boolean;
}) {
  const summary = useLiveCarSummary(car.id);
  const st = summary ? translateVehicleState(lang, summary.state) : null;
  const soc = summary?.battery_level ?? null;
  const socCls =
    summary?.state === 'charging' || summary?.charging_state === 'Charging'
      ? 'is-charging'
      : soc != null && soc <= 10
      ? 'is-critical'
      : soc != null && soc <= 20
      ? 'is-low'
      : '';
  return (
    <div class="tm-car-head">
      <TeslaVehicleSvg
        model={car.model}
        exteriorColor={car.exterior_color}
        vin={car.vin}
        marketingName={car.marketing_name}
        wheelType={car.wheel_type}
        state={summary?.state}
        width={collapsed ? 40 : 58}
      />
      <div class="tm-car-meta">
        <div class="tm-car-name">{car.name || car.vin}</div>
        <div class="tm-car-sub is-tabular">
          <span class={`tm-state-dot is-${summary?.state || 'offline'}`} aria-hidden="true" />
          <span>{st ? st.label : '—'}</span>
          {soc != null ? ` · ${soc}%` : ''}
        </div>
        {soc != null && (
          <div class="tm-car-mini-soc" aria-hidden="true">
            <div
              class={`tm-car-mini-soc-fill ${socCls}`}
              style={{ width: `${Math.max(2, Math.min(100, soc))}%` }}
            />
          </div>
        )}
      </div>
    </div>
  );
}

type Section = 'home' | 'dashboards' | 'geofences' | 'settings';

const LEGACY_STYLE_THEME_MAP: Record<string, string> = {
  default: 'default',
  graphite: 'graphite',
  ocean: 'ocean',
  forest: 'forest',
  sunset: 'sunset',
  lavender: 'lavender',
  midnight: 'ocean',
  nord: 'graphite',
  crimson: 'graphite',
  emerald: 'forest',
  amber: 'sunset',
};

function normalizeStyleTheme(raw: string | null | undefined): string {
  if (!raw) return 'default';
  return LEGACY_STYLE_THEME_MAP[raw] ?? 'default';
}

export const THEME_SWATCHES = [
  { id: 'default', color: '#1e4ed8', accentDark: '#5b9bff', bgDark: '#090b10', surfaceDark: '#11141c', bgLight: '#f6f7f9', surfaceLight: '#ffffff', labelKey: 'set.style_default' },
  { id: 'graphite', color: '#1f1f23', accentDark: '#e5e5ea', bgDark: '#0a0a0c', surfaceDark: '#131316', bgLight: '#f5f5f4', surfaceLight: '#ffffff', labelKey: 'set.style_graphite' },
  { id: 'ocean', color: '#0b6ea8', accentDark: '#56b4e9', bgDark: '#091017', surfaceDark: '#111a24', bgLight: '#f2f7fa', surfaceLight: '#ffffff', labelKey: 'set.style_ocean' },
  { id: 'forest', color: '#16805c', accentDark: '#4fd1a5', bgDark: '#0a110e', surfaceDark: '#121c18', bgLight: '#f3f8f5', surfaceLight: '#ffffff', labelKey: 'set.style_forest' },
  { id: 'sunset', color: '#c85a3b', accentDark: '#f09474', bgDark: '#120f10', surfaceDark: '#1b1617', bgLight: '#faf6f2', surfaceLight: '#ffffff', labelKey: 'set.style_sunset' },
  { id: 'lavender', color: '#6344d4', accentDark: '#a78bfa', bgDark: '#0c0b12', surfaceDark: '#15131f', bgLight: '#f6f5fa', surfaceLight: '#ffffff', labelKey: 'set.style_lavender' },
] as const;

interface SidebarDashSpec {
  uid: string;
  icon: NavIconName;
}

const DRIVING_GROUP: SidebarDashSpec[] = [
  { uid: 'kOuP_Fggz', icon: 'overview' },
  { uid: 'Y8upc6ZRk', icon: 'drives' },
  { uid: '_7WkNSyWk', icon: 'stats' },
  { uid: 'FkUpJpQZk', icon: 'trip' },
  { uid: 'SUBgwtigz', icon: 'timeline' },
  { uid: 'xo4BNRkZz', icon: 'states' },
  { uid: 'zm7wN6Zgz', icon: 'drive-detail' },
];

const CHARGING_GROUP: SidebarDashSpec[] = [
  { uid: 'jchmRiqUfXgTM', icon: 'battery' },
  { uid: 'WopVO_mgz', icon: 'soc' },
  { uid: 'TSmNYvRRk', icon: 'charges' },
  { uid: '-pkIkhmRz', icon: 'charge-stats' },
  { uid: 'zhHx2Fggk', icon: 'vampire' },
  { uid: 'riqUfXgRz', icon: 'range' },
  { uid: 'BHhxFeZRz', icon: 'charge-detail' },
];

const ANALYTICS_GROUP: SidebarDashSpec[] = [
  { uid: 'fu4SiQgWz', icon: 'efficiency' },
  { uid: 'teslamate-temperatures', icon: 'temp' },
  { uid: 'teslamate-tire-pressure', icon: 'tire' },
  { uid: '1EZnXszMk', icon: 'calendar' },
  { uid: 'NjtMTFggz', icon: 'mileage' },
  { uid: 'RG_DxSmgk', icon: 'map' },
  { uid: 'ZzhF-aRWz', icon: 'pin' },
  { uid: 'IiC07mgWz', icon: 'update' },
];

const HIDDEN_DASH_UIDS = new Set(['lBIoQIggk', 'be2m9kga7b8qoc']);

function resolveTheme(mode: string | undefined): 'dark' | 'light' {
  if (mode === 'light') return 'light';
  if (mode === 'dark') return 'dark';
  if (typeof window !== 'undefined' && window.matchMedia('(prefers-color-scheme: light)').matches) {
    return 'light';
  }
  return 'dark';
}

function parseHashRoute(): {
  section: Section;
  dashUid?: string;
  geoEditId?: number;
  geoLat?: number;
  geoLon?: number;
} {
  if (typeof window === 'undefined') return { section: 'home' };
  const raw = (window.location.hash || '').replace(/^#\/?/, '');
  const [path, qs] = raw.split('?');
  const params = new URLSearchParams(qs || '');
  if (!path || path === '') return { section: 'home' };
  if (path.startsWith('dashboards/')) {
    const rawUid = path.slice('dashboards/'.length);
    let uid = rawUid;
    try {
      uid = decodeURIComponent(rawUid);
    } catch {
      uid = rawUid;
    }
    return { section: 'dashboards', dashUid: uid || 'kOuP_Fggz' };
  }
  if (path === 'dashboards') return { section: 'dashboards', dashUid: 'kOuP_Fggz' };
  if (path.startsWith('geo-fences')) {
    const mEdit = /^geo-fences\/(\d+)\/edit$/.exec(path);
    const lat = params.get('lat') ? Number(params.get('lat')) : undefined;
    const lng = params.get('lng') || params.get('lon');
    const lon = lng ? Number(lng) : undefined;
    return {
      section: 'geofences',
      geoEditId: mEdit ? Number(mEdit[1]) : undefined,
      geoLat: Number.isFinite(lat) ? lat : undefined,
      geoLon: Number.isFinite(lon) ? lon : undefined,
    };
  }
  if (path === 'settings') return { section: 'settings' };
  return { section: 'home' };
}

export function App() {
  const initialRoute = parseHashRoute();
  const [section, setSection] = useState<Section>(initialRoute.section);
  const [dashUid, setDashUid] = useState<string>(initialRoute.dashUid || 'kOuP_Fggz');
  const [dashInit, setDashInit] = useState<{
    uid: string;
    vars?: Record<string, string>;
    timeRange?: TimeRangeQuery;
    nonce: number;
  } | null>(null);
  const [geoInit, setGeoInit] = useState<{
    editId?: number;
    lat?: number;
    lon?: number;
    nonce: number;
  } | null>(() =>
    initialRoute.section === 'geofences' &&
    (initialRoute.geoEditId != null || (initialRoute.geoLat != null && initialRoute.geoLon != null))
      ? {
          editId: initialRoute.geoEditId,
          lat: initialRoute.geoLat,
          lon: initialRoute.geoLon,
          nonce: 1,
        }
      : null
  );
  const [dashList, setDashList] = useState<GrafanaDashboardListItem[]>([]);
  const [boot, setBoot] = useState<BootstrapData | null>(null);
  const [bootErr, setBootErr] = useState<string | null>(null);
  const [carId, setCarId] = useState<number | null>(null);
  const [wsConnected, setWsConnected] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [navLayout, setNavLayout] = useState<'sidebar' | 'classic'>(() =>
    typeof localStorage !== 'undefined' && localStorage.getItem('tm-nav-layout') === 'classic'
      ? 'classic'
      : 'sidebar'
  );
  const [dashOpen, setDashOpen] = useState(false);
  const [burgerOpen, setBurgerOpen] = useState(false);
  const dashMenuRef = useRef<HTMLDivElement>(null);
  const [sidebarCollapsed, setSidebarCollapsed] = useState<boolean>(
    () => typeof localStorage !== 'undefined' && localStorage.getItem('tm-sidebar-collapsed') === '1'
  );
  const [styleTheme, setStyleTheme] = useState<string>(() => {
    if (typeof localStorage === 'undefined') return 'default';
    const raw = localStorage.getItem('tm-theme-style');
    const normalized = normalizeStyleTheme(raw);
    if (raw && normalized !== raw) {
      try {
        localStorage.setItem('tm-theme-style', normalized);
      } catch {
        // ignore storage errors
      }
    }
    return normalized;
  });
  const [density, setDensity] = useState<'comfortable' | 'compact' | 'large'>(() => {
    const saved = typeof localStorage !== 'undefined' ? localStorage.getItem('tm-density') : null;
    return saved === 'compact' || saved === 'large' ? saved : 'comfortable';
  });
  const [defaultGcj, setDefaultGcj] = useState<boolean>(
    () => typeof localStorage !== 'undefined' && localStorage.getItem('tm-map-gcj') === '1'
  );
  const [langOverride, setLangOverride] = useState<Lang | null>(() => {
    if (typeof localStorage !== 'undefined') {
      const saved = localStorage.getItem('tm-lang');
      if (saved === 'zh' || saved === 'en') return saved;
    }
    return null;
  });

  const lang: Lang = langOverride ?? normalizeLang(boot?.settings.language);
  const resolvedThemeMode = resolveTheme(boot?.settings.theme_mode);

  useEffect(() => {
    document.documentElement.lang = lang;
    try {
      localStorage.setItem('tm-lang', lang);
    } catch {
      // ignore
    }
  }, [lang]);

  useEffect(() => {
    document.documentElement.setAttribute('data-density', density);
    try {
      localStorage.setItem('tm-density', density);
    } catch {
      // ignore
    }
  }, [density]);

  function updateSidebarCollapsed(next: boolean) {
    setSidebarCollapsed(next);
    try {
      localStorage.setItem('tm-sidebar-collapsed', next ? '1' : '0');
    } catch {
      // ignore
    }
  }

  function updateNavLayout(next: 'sidebar' | 'classic') {
    setNavLayout(next);
    setDashOpen(false);
    setBurgerOpen(false);
    setDrawerOpen(false);
    try {
      localStorage.setItem('tm-nav-layout', next);
    } catch {
      // ignore
    }
  }

  function updateDefaultGcj(next: boolean) {
    setDefaultGcj(next);
    try {
      localStorage.setItem('tm-map-gcj', next ? '1' : '0');
      window.dispatchEvent(new CustomEvent('tm-map-gcj-change'));
    } catch {
      // ignore
    }
  }

  async function toggleLanguage(nextLang?: Lang) {
    const target: Lang = nextLang ?? (lang === 'zh' ? 'en' : 'zh');
    setLangOverride(target);
    try {
      await api.updateSettings({ language: target });
      await refreshBootstrap();
    } catch {
      // keep optimistic UI language
    }
  }

  async function toggleThemeMode() {
    const next = resolvedThemeMode === 'dark' ? 'light' : 'dark';
    try {
      await api.updateSettings({ theme_mode: next });
      await refreshBootstrap();
    } catch {
      document.documentElement.setAttribute('data-theme', next);
    }
  }

  const bootSeqRef = useRef(0);
  async function refreshBootstrap() {
    const seq = ++bootSeqRef.current;
    try {
      const [data, list] = await Promise.all([
        api.bootstrap(),
        grafanaApi.list().catch(() => []),
      ]);
      if (seq !== bootSeqRef.current) return;
      setBootErr(null);
      setBoot(data);
      setDashList(list);
      initLiveSummaries(data.summaries);
      if (data.cars.length > 0) {
        const preferred =
          data.cars.find((c) => c.settings.enabled)?.car.id ?? data.cars[0].car.id;
        setCarId((prev) =>
          prev != null && data.cars.some((c) => c.car.id === prev) ? prev : preferred
        );
      }
    } catch (e: any) {
      if (seq !== bootSeqRef.current) return;
      setBootErr(e?.message || String(e));
    }
  }

  useEffect(() => {
    refreshBootstrap();
    if (section === 'home') {
      preloadOsmMap();
      preloadEChart();
    } else if (section === 'dashboards') {
      LazyDashboardsHost.preload();
      preloadEChart();
      if (!['monthly-report', 'journeys', 'year-review'].includes(dashUid)) {
        grafanaApi.prefetch(dashUid);
      }
    } else if (section === 'geofences') {
      LazyGeofencesView.preload();
      preloadOsmMap();
    } else if (section === 'settings') {
      LazySettingsView.preload();
    }
    const onHash = () => {
      const r = parseHashRoute();
      setSection(r.section);
      if (r.dashUid) setDashUid(r.dashUid);
      if (
        r.section === 'geofences' &&
        (r.geoEditId != null || (r.geoLat != null && r.geoLon != null))
      ) {
        setGeoInit({
          editId: r.geoEditId,
          lat: r.geoLat,
          lon: r.geoLon,
          nonce: Date.now(),
        });
      }
    };
    window.addEventListener('hashchange', onHash);
    return () => window.removeEventListener('hashchange', onHash);
  }, []);

  useEffect(() => {
    const curDash = dashList.find((d) => d.uid === dashUid);
    const pageName =
      section === 'home'
        ? t(lang, 'nav.home')
        : section === 'dashboards'
        ? dashUid === 'monthly-report'
          ? t(lang, 'nav.monthly_report')
          : translateDashboardTitle(lang, curDash?.title || dashUid)
        : section === 'geofences'
        ? t(lang, 'nav.geofences')
        : t(lang, 'nav.settings');
    document.title = `${pageName} · TeslaMate`;
  }, [section, dashUid, dashList, lang]);

  useEffect(() => {
    const mode = boot?.settings.theme_mode;
    const apply = () => {
      const resolved = resolveTheme(mode);
      document.documentElement.setAttribute('data-theme', resolved);
      document.documentElement.setAttribute('data-style-theme', styleTheme);
      const meta = document.querySelector('meta[name="color-scheme"]');
      if (meta) {
        meta.setAttribute('content', mode === 'light' || mode === 'dark' ? mode : 'light dark');
      }
      try {
        if (mode) localStorage.setItem('tm-theme-mode', mode);
        localStorage.setItem('tm-theme-style', styleTheme);
      } catch {
        // ignore storage errors
      }
    };
    apply();
    if (mode === 'system' && typeof window !== 'undefined') {
      const mq = window.matchMedia('(prefers-color-scheme: light)');
      mq.addEventListener('change', apply);
      return () => mq.removeEventListener('change', apply);
    }
  }, [boot?.settings.theme_mode, styleTheme]);

  useEffect(() => {
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape') {
        setDrawerOpen(false);
        setDashOpen(false);
        setBurgerOpen(false);
      }
    };
    const onOutside = (ev: MouseEvent) => {
      if (dashMenuRef.current && !dashMenuRef.current.contains(ev.target as Node)) {
        setDashOpen(false);
      }
    };
    document.addEventListener('keydown', onKey);
    document.addEventListener('mousedown', onOutside);
    return () => {
      document.removeEventListener('keydown', onKey);
      document.removeEventListener('mousedown', onOutside);
    };
  }, []);

  useEffect(() => {
    let closed = false;
    let timer: number | undefined;
    let ws: WebSocket | null = null;
    let retryAttempt = 0;
    function connect() {
      if (closed) return;
      const wsUrl = new URL('ws/live', document.baseURI);
      wsUrl.protocol = wsUrl.protocol === 'https:' ? 'wss:' : 'ws:';
      const cur = new WebSocket(wsUrl.toString());
      ws = cur;
      cur.onopen = () => {
        if (closed || cur !== ws) return;
        retryAttempt = 0;
        setWsConnected(true);
      };
      cur.onmessage = (ev) => {
        if (closed || cur !== ws) return;
        try {
          const msg = JSON.parse(ev.data);
          if (msg && msg.car_id != null) {
            patchLiveSummary(String(msg.car_id), msg.summary ?? msg);
          }
        } catch {
          // ignore
        }
      };
      cur.onerror = () => {
        try {
          cur.close();
        } catch {
          // ignore
        }
      };
      cur.onclose = () => {
        if (ws !== cur) return;
        ws = null;
        setWsConnected(false);
        if (!closed) {
          const baseMs = Math.min(30000, 2000 * Math.pow(2, Math.min(retryAttempt, 4)));
          const jitterMs = Math.floor(Math.random() * 800);
          retryAttempt += 1;
          timer = window.setTimeout(connect, baseMs + jitterMs);
        }
      };
    }
    const onVisibility = () => {
      if (!closed && document.visibilityState === 'visible' && !ws) {
        if (timer) {
          clearTimeout(timer);
          timer = undefined;
        }
        retryAttempt = 0;
        connect();
      }
    };
    document.addEventListener('visibilitychange', onVisibility);
    connect();
    return () => {
      closed = true;
      document.removeEventListener('visibilitychange', onVisibility);
      if (timer) clearTimeout(timer);
      if (ws) {
        ws.onopen = null;
        ws.onmessage = null;
        ws.onerror = null;
        ws.onclose = null;
        ws.close();
        ws = null;
      }
    };
  }, []);

  function navigateSection(next: Section, hashStr: string) {
    setSection(next);
    setDrawerOpen(false);
    setDashOpen(false);
    setBurgerOpen(false);
    if (typeof window !== 'undefined') {
      window.location.hash = hashStr;
    }
  }

  function openDashboard(
    uid: string,
    cid?: number,
    opts?: { vars?: Record<string, string>; timeRange?: TimeRangeQuery }
  ) {
    if (cid != null) setCarId(cid);
    const hasOpts = Boolean(opts && (opts.vars || opts.timeRange));
    setDashInit((prev) => ({
      uid,
      vars: hasOpts ? opts?.vars : undefined,
      timeRange: hasOpts ? opts?.timeRange : undefined,
      nonce: Math.max(Date.now(), (prev?.nonce ?? 0) + 1),
    }));
    setDashUid(uid);
    navigateSection('dashboards', `#/dashboards/${encodeURIComponent(uid)}`);
  }

  function handleGeofenceLink(href: string) {
    const cleaned = href.replace(/^https?:\/\/[^/]+/i, '').replace(/^#?\//, '');
    const [path, qs] = cleaned.split('?');
    const params = new URLSearchParams(qs || '');
    const mEdit = /geo-fences\/(\d+)\/edit/.exec(path);
    const lat = params.get('lat') ? Number(params.get('lat')) : undefined;
    const lng = params.get('lng') || params.get('lon');
    const lon = lng ? Number(lng) : undefined;
    setGeoInit({
      editId: mEdit ? Number(mEdit[1]) : undefined,
      lat: Number.isFinite(lat) ? lat : undefined,
      lon: Number.isFinite(lon) ? lon : undefined,
      nonce: Date.now(),
    });
    const hash = mEdit
      ? `#/geo-fences/${mEdit[1]}/edit`
      : lat != null && lon != null
      ? `#/geo-fences/new?lat=${lat}&lng=${lon}`
      : '#/geo-fences';
    navigateSection('geofences', hash);
  }

  if (!boot) {
    return (
      <section class="section">
        <div class="container has-text-centered is-size-6 has-text-grey">
          {bootErr ? (
            <div class="notification is-danger is-light is-inline-block" style={{ maxWidth: '480px' }}>
              <p class="mb-2">{bootErr}</p>
              <button
                type="button"
                class="button is-small is-danger is-outlined"
                onClick={() => {
                  setBootErr(null);
                  refreshBootstrap();
                }}
              >
                {lang === 'zh' ? '重试' : 'Retry'}
              </button>
            </div>
          ) : (
            t(lang, 'common.loading')
          )}
        </div>
      </section>
    );
  }

  const dashByUid = new Map(dashList.map((d) => [d.uid, d]));
  const knownGroupedUids = new Set([
    ...DRIVING_GROUP.map((x) => x.uid),
    ...CHARGING_GROUP.map((x) => x.uid),
    ...ANALYTICS_GROUP.map((x) => x.uid),
    'jchmDbInfo',
  ]);
  const extraCustomDashboards = dashList.filter(
    (d) => !HIDDEN_DASH_UIDS.has(d.uid) && !knownGroupedUids.has(d.uid)
  );
  const sidebarDashboards = dashList.filter((d) => !HIDDEN_DASH_UIDS.has(d.uid));

  const activeCarId =
    carId ??
    boot.cars.find((c) => c.settings.enabled)?.car.id ??
    boot.cars[0]?.car.id ??
    1;
  const activeCarObj = boot.cars.find((c) => c.car.id === activeCarId) || boot.cars[0];

  const mobilePageTitle =
    section === 'home'
      ? t(lang, 'nav.home')
      : section === 'dashboards'
      ? dashUid === 'monthly-report'
        ? t(lang, 'nav.monthly_report')
        : dashUid === 'journeys'
        ? t(lang, 'nav.journeys')
        : dashUid === 'year-review'
        ? t(lang, 'nav.year_review')
        : translateDashboardTitle(lang, dashByUid.get(dashUid)?.title || dashUid)
      : section === 'geofences'
      ? t(lang, 'nav.geofences')
      : t(lang, 'nav.settings');

  const mainViews = (
    <>
      {section === 'home' && (
        <HomeView
          bootstrap={boot}
          carId={activeCarId}
          lang={lang}
          onRefreshBootstrap={refreshBootstrap}
          onOpenDashboard={openDashboard}
        />
      )}

      {section === 'dashboards' && (
        <LazyDashboardsHost
          uid={dashUid}
          dashboards={sidebarDashboards}
          carId={activeCarId}
          cars={boot.cars}
          settings={boot.settings}
          prefs={boot.feature_prefs}
          lang={lang}
          showDashboardSelect={navLayout === 'classic'}
          initialVars={dashInit?.uid === dashUid ? dashInit.vars : undefined}
          initialTimeRange={dashInit?.uid === dashUid ? dashInit.timeRange : undefined}
          initNonce={dashInit?.uid === dashUid ? dashInit.nonce : 0}
          onNavigateHome={() => navigateSection('home', '#/')}
          onSelectDashboard={(u, opts) => openDashboard(u, undefined, opts)}
          onSelectCarId={(cid) => setCarId(cid)}
          onOpenGeofenceLink={handleGeofenceLink}
        />
      )}

      {section === 'geofences' && (
        <LazyGeofencesView
          geofences={boot.geofences}
          lang={lang}
          initialRoute={geoInit}
          onNavigateHome={() => navigateSection('home', '#/')}
          onUpdated={refreshBootstrap}
        />
      )}

      {section === 'settings' && (
        <LazySettingsView
          bootstrap={boot}
          selectedCarId={activeCarId}
          resolvedTheme={resolvedThemeMode}
          styleTheme={styleTheme}
          density={density}
          navLayout={navLayout}
          defaultGcj={defaultGcj}
          lang={lang}
          onChangeLang={toggleLanguage}
          onChangeStyleTheme={setStyleTheme}
          onChangeDensity={setDensity}
          onChangeNavLayout={updateNavLayout}
          onChangeDefaultGcj={updateDefaultGcj}
          onSelectCarId={(cid) => setCarId(cid)}
          onOpenDrive={(cid, did) => openDashboard('zm7wN6Zgz', cid, { vars: { drive_id: String(did) } })}
          onNavigateHome={() => navigateSection('home', '#/')}
          onUpdated={refreshBootstrap}
        />
      )}
    </>
  );

  if (navLayout === 'classic') {
    return (
      <>
        <nav class="navbar is-dark" role="navigation" aria-label="main navigation">
          <div class="container">
            <div class="navbar-brand">
              <a
                class="navbar-item"
                style={{ gap: '0.5rem' }}
                onClick={() => navigateSection('home', '#/')}
              >
                <TeslaBrandEmblem size={22} />
                <TmLogoSvg height={13} />
                <span
                  class={`ws-dot ${wsConnected ? 'is-online' : 'is-offline'}`}
                  title={wsConnected ? t(lang, 'nav.ws_connected') : t(lang, 'nav.ws_reconnecting')}
                />
              </a>

              <a
                role="button"
                class={`navbar-burger ${burgerOpen ? 'is-active' : ''}`}
                aria-label="menu"
                aria-expanded={burgerOpen}
                onClick={() => setBurgerOpen((v) => !v)}
              >
                <span aria-hidden="true" />
                <span aria-hidden="true" />
                <span aria-hidden="true" />
                <span aria-hidden="true" />
              </a>
            </div>

            <div class={`navbar-menu ${burgerOpen ? 'is-active' : ''}`}>
              <div class="navbar-start">
                <div
                  ref={dashMenuRef}
                  class={`navbar-item has-dropdown ${dashOpen ? 'is-active' : ''}`}
                >
                  <a
                    class="navbar-link"
                    onClick={(e) => {
                      e.preventDefault();
                      setDashOpen((v) => !v);
                    }}
                  >
                    {t(lang, 'nav.dashboards')}
                  </a>
                  {dashOpen && (
                    <div class="navbar-dropdown tm-dash-dropdown">
                      <a
                        class={`navbar-item ${
                          section === 'dashboards' && dashUid === 'monthly-report' ? 'is-active' : ''
                        }`}
                        onClick={() => openDashboard('monthly-report')}
                      >
                        {t(lang, 'nav.monthly_report')}
                      </a>
                      {boot.feature_prefs?.year_review_enabled !== false && (
                        <a
                          class={`navbar-item ${
                            section === 'dashboards' && dashUid === 'year-review' ? 'is-active' : ''
                          }`}
                          onClick={() => openDashboard('year-review')}
                        >
                          {t(lang, 'nav.year_review')}
                        </a>
                      )}
                      <hr class="navbar-divider" />
                      {sidebarDashboards.map((d) => (
                        <a
                          key={d.uid}
                          class={`navbar-item ${section === 'dashboards' && dashUid === d.uid ? 'is-active' : ''}`}
                          onClick={() => openDashboard(d.uid)}
                        >
                          {translateDashboardTitle(lang, d.title)}
                        </a>
                      ))}
                    </div>
                  )}
                </div>

                <a
                  class={`navbar-item ${section === 'geofences' ? 'is-active' : ''}`}
                  onClick={() => {
                    setGeoInit(null);
                    navigateSection('geofences', '#/geo-fences');
                  }}
                >
                  {t(lang, 'nav.geofences')}
                </a>

                <a
                  class={`navbar-item ${section === 'settings' ? 'is-active' : ''}`}
                  onClick={() => navigateSection('settings', '#/settings')}
                >
                  {t(lang, 'nav.settings')}
                </a>
              </div>

              <div class="navbar-end">
                <div class="navbar-item" style={{ gap: '0.45rem' }}>
                  <button
                    type="button"
                    class="tm-mini-btn"
                    title={resolvedThemeMode === 'dark' ? t(lang, 'nav.theme_light') : t(lang, 'nav.theme_dark')}
                    onClick={toggleThemeMode}
                  >
                    <NavIcon name={resolvedThemeMode === 'dark' ? 'sun' : 'moon'} size={14} />
                    <span>
                      {resolvedThemeMode === 'dark' ? t(lang, 'nav.theme_light') : t(lang, 'nav.theme_dark')}
                    </span>
                  </button>
                  <button
                    type="button"
                    class="tm-mini-btn"
                    title={t(lang, 'nav.lang_title')}
                    onClick={() => toggleLanguage()}
                  >
                    <NavIcon name="globe" size={14} />
                    <span>{t(lang, 'nav.lang_toggle')}</span>
                  </button>
                </div>
              </div>
            </div>
          </div>
        </nav>

        <main role="main" class="section">
          <div class="container">{mainViews}</div>
        </main>

        <footer class="footer">
          <div class="content has-text-centered is-size-7">{t(lang, 'footer.tagline')}</div>
        </footer>
      </>
    );
  }

  return (
    <div class="tm-shell">
      <div
        class={`tm-sidebar-backdrop ${drawerOpen ? 'is-open' : ''}`}
        onClick={() => setDrawerOpen(false)}
      />

      <aside
        class={`tm-sidebar ${sidebarCollapsed ? 'is-collapsed' : ''} ${
          drawerOpen ? 'is-mobile-open' : ''
        }`}
        aria-label="Primary Sidebar"
      >
        <div class="tm-sidebar-brand">
          <a class="tm-brand-link" onClick={() => navigateSection('home', '#/')}>
            <TeslaBrandEmblem size={24} />
            <span class="tm-brand-wordmark">
              <TmLogoSvg height={13} />
              <span
                class={`ws-dot ${wsConnected ? 'is-online' : 'is-offline'}`}
                title={wsConnected ? t(lang, 'nav.ws_connected') : t(lang, 'nav.ws_reconnecting')}
              />
            </span>
          </a>

          <button
            type="button"
            class="tm-icon-btn is-hidden-touch"
            title={sidebarCollapsed ? t(lang, 'nav.expand') : t(lang, 'nav.collapse')}
            onClick={() => updateSidebarCollapsed(!sidebarCollapsed)}
          >
            <NavIcon name={sidebarCollapsed ? 'chevron-right' : 'chevron-left'} size={15} />
          </button>

          <button
            type="button"
            class="tm-icon-btn is-hidden-desktop"
            title={t(lang, 'common.close')}
            onClick={() => setDrawerOpen(false)}
          >
            <NavIcon name="close" size={15} />
          </button>
        </div>

        {activeCarObj && (
          <div class="tm-car-switcher">
            <SidebarCarHead car={activeCarObj.car} lang={lang} collapsed={sidebarCollapsed} />

            {!sidebarCollapsed && boot.cars.length > 1 && (
              <div class="tm-car-pills" role="group" aria-label="Select vehicle">
                {[...boot.cars]
                  .sort((a, b) => Number(b.settings.enabled) - Number(a.settings.enabled) || a.car.id - b.car.id)
                  .map((c) => {
                    const isActive = c.car.id === activeCarId;
                    const modelTag = c.car.model ? ` · ${c.car.model}` : '';
                    return (
                      <button
                        key={c.car.id}
                        type="button"
                        class={`tm-car-pill ${isActive ? 'is-active' : ''}`}
                        style={!c.settings.enabled ? { opacity: 0.6 } : undefined}
                        title={
                          (c.car.name || c.car.vin) +
                          (!c.settings.enabled ? ` (${t(lang, 'common.disabled')})` : '')
                        }
                        onClick={() => setCarId(c.car.id)}
                      >
                        {(c.car.name || c.car.vin).slice(0, 10)}
                        {modelTag}
                      </button>
                    );
                  })}
              </div>
            )}
          </div>
        )}

        <nav class="tm-nav-scroll" aria-label="Sidebar Navigation">
          <div class="tm-nav-group">
            <div class="tm-nav-group-title">{t(lang, 'nav.group_main')}</div>
            <button
              type="button"
              class={`tm-nav-item ${section === 'home' ? 'is-active' : ''}`}
              title={t(lang, 'nav.home')}
              onClick={() => navigateSection('home', '#/')}
            >
              <NavIcon name="home" size={16} />
              <span class="tm-nav-label">{t(lang, 'nav.home')}</span>
            </button>
            <button
              type="button"
              class={`tm-nav-item ${section === 'dashboards' && dashUid === 'monthly-report' ? 'is-active' : ''}`}
              title={t(lang, 'nav.monthly_report')}
              onClick={() => openDashboard('monthly-report')}
            >
              <NavIcon name="report" size={16} />
              <span class="tm-nav-label">{t(lang, 'nav.monthly_report')}</span>
            </button>
            {boot.feature_prefs?.year_review_enabled !== false && (
              <button
                type="button"
                class={`tm-nav-item ${section === 'dashboards' && dashUid === 'year-review' ? 'is-active' : ''}`}
                title={t(lang, 'nav.year_review')}
                onClick={() => openDashboard('year-review')}
              >
                <NavIcon name="calendar" size={16} />
                <span class="tm-nav-label">{t(lang, 'nav.year_review')}</span>
              </button>
            )}
          </div>

          <div class="tm-nav-group">
            <div class="tm-nav-group-title">{t(lang, 'nav.group_driving')}</div>
            {DRIVING_GROUP.map((item) => {
              const d = dashByUid.get(item.uid);
              if (!d) return null;
              const label = translateDashboardTitle(lang, d.title);
              return (
                <button
                  key={item.uid}
                  type="button"
                  class={`tm-nav-item ${section === 'dashboards' && dashUid === item.uid ? 'is-active' : ''}`}
                  title={label}
                  onClick={() => openDashboard(item.uid)}
                >
                  <NavIcon name={item.icon} size={16} />
                  <span class="tm-nav-label">{label}</span>
                </button>
              );
            })}
          </div>

          <div class="tm-nav-group">
            <div class="tm-nav-group-title">{t(lang, 'nav.group_charging')}</div>
            {CHARGING_GROUP.map((item) => {
              const d = dashByUid.get(item.uid);
              if (!d) return null;
              const label = translateDashboardTitle(lang, d.title);
              return (
                <button
                  key={item.uid}
                  type="button"
                  class={`tm-nav-item ${section === 'dashboards' && dashUid === item.uid ? 'is-active' : ''}`}
                  title={label}
                  onClick={() => openDashboard(item.uid)}
                >
                  <NavIcon name={item.icon} size={16} />
                  <span class="tm-nav-label">{label}</span>
                </button>
              );
            })}
          </div>

          <div class="tm-nav-group">
            <div class="tm-nav-group-title">{t(lang, 'nav.group_analytics')}</div>
            {ANALYTICS_GROUP.map((item) => {
              const d = dashByUid.get(item.uid);
              if (!d) return null;
              const label = translateDashboardTitle(lang, d.title);
              return (
                <button
                  key={item.uid}
                  type="button"
                  class={`tm-nav-item ${section === 'dashboards' && dashUid === item.uid ? 'is-active' : ''}`}
                  title={label}
                  onClick={() => openDashboard(item.uid)}
                >
                  <NavIcon name={item.icon} size={16} />
                  <span class="tm-nav-label">{label}</span>
                </button>
              );
            })}
            {extraCustomDashboards.map((d) => {
              const label = translateDashboardTitle(lang, d.title);
              return (
                <button
                  key={d.uid}
                  type="button"
                  class={`tm-nav-item ${section === 'dashboards' && dashUid === d.uid ? 'is-active' : ''}`}
                  title={label}
                  onClick={() => openDashboard(d.uid)}
                >
                  <NavIcon name="overview" size={16} />
                  <span class="tm-nav-label">{label}</span>
                </button>
              );
            })}
          </div>

          <div class="tm-nav-group">
            <div class="tm-nav-group-title">{t(lang, 'nav.group_system')}</div>
            <button
              type="button"
              class={`tm-nav-item ${section === 'geofences' ? 'is-active' : ''}`}
              title={t(lang, 'nav.geofences')}
              onClick={() => {
                setGeoInit(null);
                navigateSection('geofences', '#/geo-fences');
              }}
            >
              <NavIcon name="geofence" size={16} />
              <span class="tm-nav-label">{t(lang, 'nav.geofences')}</span>
            </button>
            {dashByUid.has('jchmDbInfo') && (
              <button
                type="button"
                class={`tm-nav-item ${section === 'dashboards' && dashUid === 'jchmDbInfo' ? 'is-active' : ''}`}
                title={translateDashboardTitle(lang, dashByUid.get('jchmDbInfo')!.title)}
                onClick={() => openDashboard('jchmDbInfo')}
              >
                <NavIcon name="database" size={16} />
                <span class="tm-nav-label">
                  {translateDashboardTitle(lang, dashByUid.get('jchmDbInfo')!.title)}
                </span>
              </button>
            )}
            <button
              type="button"
              class={`tm-nav-item ${section === 'settings' ? 'is-active' : ''}`}
              title={t(lang, 'nav.settings')}
              onClick={() => navigateSection('settings', '#/settings')}
            >
              <NavIcon name="settings" size={16} />
              <span class="tm-nav-label">{t(lang, 'nav.settings')}</span>
            </button>
          </div>
        </nav>

        <div class="tm-sidebar-footer">
          {!sidebarCollapsed && boot.mqtt_status?.enabled && (
            <button
              type="button"
              class="tm-mini-btn mb-2"
              style={{ width: '100%', justifyContent: 'space-between' }}
              title={`${boot.mqtt_status.host}:${boot.mqtt_status.port}${
                boot.mqtt_status.last_error ? ` · ${boot.mqtt_status.last_error}` : ''
              }`}
              onClick={() => navigateSection('settings', '#/settings')}
            >
              <span class="is-flex is-align-items-center" style={{ gap: '0.4rem' }}>
                <span class={`ws-dot ${boot.mqtt_status.connected ? 'is-online' : 'is-offline'}`} />
                <span class="tm-footer-label">MQTT / HA</span>
              </span>
              <span class="is-size-7 has-text-grey">
                {boot.mqtt_status.connected ? t(lang, 'mqtt.connected') : t(lang, 'mqtt.disconnected')}
              </span>
            </button>
          )}
          <div class="tm-footer-actions">
            <button
              type="button"
              class="tm-mini-btn"
              title={resolvedThemeMode === 'dark' ? t(lang, 'nav.theme_light') : t(lang, 'nav.theme_dark')}
              onClick={toggleThemeMode}
            >
              <NavIcon name={resolvedThemeMode === 'dark' ? 'sun' : 'moon'} size={14} />
              <span class="tm-footer-label">
                {resolvedThemeMode === 'dark' ? t(lang, 'nav.theme_light') : t(lang, 'nav.theme_dark')}
              </span>
            </button>

            <button
              type="button"
              class="tm-mini-btn"
              title={t(lang, 'nav.lang_title')}
              onClick={() => toggleLanguage()}
            >
              <NavIcon name="globe" size={14} />
              <span class="tm-footer-label">{t(lang, 'nav.lang_toggle')}</span>
            </button>
          </div>
        </div>
      </aside>

      <div class="tm-main">
        <header class="tm-mobile-bar">
          <div class="is-flex is-align-items-center" style={{ gap: '0.55rem', minWidth: 0 }}>
            <button
              type="button"
              class="tm-icon-btn"
              aria-label={t(lang, 'nav.menu')}
              onClick={() => setDrawerOpen(true)}
            >
              <NavIcon name="menu" size={16} />
            </button>
            <TeslaBrandEmblem size={20} />
            <strong class="is-size-6 is-truncated">{mobilePageTitle}</strong>
            <span
              class={`ws-dot ${wsConnected ? 'is-online' : 'is-offline'}`}
              style={{ marginLeft: '2px' }}
              title={wsConnected ? t(lang, 'nav.ws_connected') : t(lang, 'nav.ws_reconnecting')}
            />
          </div>
          <div class="is-flex is-align-items-center" style={{ gap: '0.35rem' }}>
            <button type="button" class="tm-icon-btn" onClick={toggleThemeMode}>
              <NavIcon name={resolvedThemeMode === 'dark' ? 'sun' : 'moon'} size={15} />
            </button>
            <button type="button" class="tm-mini-btn" onClick={() => toggleLanguage()}>
              {t(lang, 'nav.lang_toggle')}
            </button>
          </div>
        </header>

        <main role="main" class="tm-content">
          {mainViews}
        </main>

        <footer class="footer">
          <div class="content has-text-centered is-size-7">
            {t(lang, 'footer.tagline')}
          </div>
        </footer>
      </div>
    </div>
  );
}
