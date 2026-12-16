import { useEffect, useRef, useState } from 'preact/hooks';
import {
  api,
  BootstrapData,
  grafanaApi,
  GrafanaDashboardListItem,
  VehicleSummary,
} from './lib/api';
import { TmLogoSvg } from './components/GrafanaWidgets';
import { Lang, normalizeLang, t, translateDashboardTitle } from './lib/i18n';
import { HomeView } from './views/HomeView';
import { GeofencesView } from './views/GeofencesView';
import { SettingsView } from './views/SettingsView';
import { DashboardsHost } from './views/dashboards/DashboardsHost';

type Section = 'home' | 'dashboards' | 'geofences' | 'settings';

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
  const [dashUid, setDashUid] = useState<string>('kOuP_Fggz');
  const [dashList, setDashList] = useState<GrafanaDashboardListItem[]>([]);
  const [boot, setBoot] = useState<BootstrapData | null>(null);
  const [carId, setCarId] = useState<number | null>(null);
  const [summaries, setSummaries] = useState<Record<string, VehicleSummary>>({});
  const [wsConnected, setWsConnected] = useState(false);
  const [burgerOpen, setBurgerOpen] = useState(false);
  const [dashOpen, setDashOpen] = useState(false);
  const [styleTheme, setStyleTheme] = useState<string>(
    () => (typeof localStorage !== 'undefined' && localStorage.getItem('tm-theme-style')) || 'default'
  );
  const [langOverride, setLangOverride] = useState<Lang | null>(() => {
    if (typeof localStorage !== 'undefined') {
      const saved = localStorage.getItem('tm-lang');
      if (saved === 'zh' || saved === 'en') return saved;
    }
    return null;
  });
  const dropdownRef = useRef<HTMLDivElement>(null);
  const dashMenuRef = useRef<HTMLDivElement>(null);

  const lang: Lang = langOverride ?? normalizeLang(boot?.settings.language);

  useEffect(() => {
    document.documentElement.lang = lang;
    try {
      localStorage.setItem('tm-lang', lang);
    } catch {
      // ignore
    }
  }, [lang]);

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

  async function refreshBootstrap() {
    const [data, list] = await Promise.all([
      api.bootstrap(),
      grafanaApi.list().catch(() => []),
    ]);
    setBoot(data);
    setDashList(list);
    setSummaries((prev) => ({ ...prev, ...data.summaries }));
    if (data.cars.length > 0) {
      const preferred =
        data.cars.find((c) => c.settings.enabled)?.car.id ?? data.cars[0].car.id;
      setCarId((prev) =>
        prev != null && data.cars.some((c) => c.car.id === prev) ? prev : preferred
      );
    }
  }

  useEffect(() => {
    if (dashOpen && dashMenuRef.current) {
      dashMenuRef.current.scrollTop = 0;
    }
  }, [dashOpen]);

  useEffect(() => {
    refreshBootstrap();
  }, []);

  useEffect(() => {
    if (dashOpen && dashMenuRef.current) {
      dashMenuRef.current.scrollTop = 0;
    }
  }, [dashOpen]);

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
      const activeCarId =
    carId ??
    boot?.cars.find((c) => c.settings.enabled)?.car.id ??
    boot?.cars[0]?.car.id ??
    1;

  return () => mq.removeEventListener('change', apply);
    }
  }, [boot?.settings.theme_mode, styleTheme]);

  useEffect(() => {
    if (dashOpen && dashMenuRef.current) {
      dashMenuRef.current.scrollTop = 0;
    }
  }, [dashOpen]);

  useEffect(() => {
    function onDocClick(ev: MouseEvent) {
      if (dropdownRef.current && !dropdownRef.current.contains(ev.target as Node)) {
        setDashOpen(false);
      }
    }
    function onKey(ev: KeyboardEvent) {
      if (ev.key === 'Escape') {
        setDashOpen(false);
        setBurgerOpen(false);
      }
    }
    document.addEventListener('mousedown', onDocClick);
    document.addEventListener('keydown', onKey);
    const activeCarId =
    carId ??
    boot?.cars.find((c) => c.settings.enabled)?.car.id ??
    boot?.cars[0]?.car.id ??
    1;

  return () => {
      document.removeEventListener('mousedown', onDocClick);
      document.removeEventListener('keydown', onKey);
    };
  }, []);

  useEffect(() => {
    if (dashOpen && dashMenuRef.current) {
      dashMenuRef.current.scrollTop = 0;
    }
  }, [dashOpen]);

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

  function openDashboard(uid: string, cid?: number) {
    if (cid != null) setCarId(cid);
    setDashUid(uid);
    setSection('dashboards');
    setDashOpen(false);
    setBurgerOpen(false);
  }

  if (!boot) {
    return (
      <section class="section">
        <div class="container has-text-centered is-size-6 has-text-grey">Loading TeslaMate…</div>
      </section>
    );
  }

  // Match upstream: show primary dashboards in main navbar dropdown (internal kept in dashboard switcher)
  const navDashboards = dashList.filter((d) => d.folder !== 'Internal');

  const activeCarId =
    carId ??
    boot?.cars.find((c) => c.settings.enabled)?.car.id ??
    boot?.cars[0]?.car.id ??
    1;

  return (
    <>
      <nav class="navbar is-dark" role="navigation" aria-label="main navigation">
        <div class="container">
          <div class="navbar-brand">
            <a
              class="navbar-item"
              onClick={() => {
                setSection('home');
                setDashOpen(false);
                setBurgerOpen(false);
              }}
            >
              <TmLogoSvg height={16} />
              <span
                class={`ws-dot ${wsConnected ? 'is-online' : 'is-offline'}`}
                title={wsConnected ? t(lang, 'nav.ws_connected') : t(lang, 'nav.ws_reconnecting')}
              />
            </a>

            <a
              role="button"
              class={`navbar-burger burger ${burgerOpen ? 'is-active' : ''}`}
              aria-label="menu"
              aria-expanded={burgerOpen}
              onClick={() => setBurgerOpen((b) => !b)}
            >
              <span aria-hidden="true" />
              <span aria-hidden="true" />
              <span aria-hidden="true" />
            </a>
          </div>

          <div class={`navbar-menu ${burgerOpen ? 'is-active' : ''}`}>
            <div class="navbar-end">
              <div
                ref={dropdownRef}
                class={`navbar-item has-dropdown ${dashOpen ? 'is-active' : ''}`}
              >
                <a
                  class="navbar-link is-arrowless"
                  aria-expanded={dashOpen}
                  onClick={() => setDashOpen((v) => !v)}
                >
                  <span>{t(lang, 'nav.dashboards')} ▾</span>
                </a>
                <div ref={dashMenuRef} class="navbar-dropdown is-boxed">
                  {navDashboards.map((d) => (
                    <a
                      key={d.uid}
                      class={`navbar-item ${section === 'dashboards' && dashUid === d.uid ? 'is-active' : ''}`}
                      onClick={() => openDashboard(d.uid)}
                    >
                      {translateDashboardTitle(lang, d.title)}
                    </a>
                  ))}
                  <hr class="navbar-divider" />
                  <a
                    class={`navbar-item ${section === 'dashboards' && dashUid === 'monthly-report' ? 'is-active' : ''}`}
                    onClick={() => openDashboard('monthly-report')}
                  >
                    {t(lang, 'nav.monthly_report')}
                  </a>
                </div>
              </div>

              <a
                class={`navbar-item mr-4 ${section === 'geofences' ? 'is-active' : ''}`}
                onClick={() => {
                  setSection('geofences');
                  setDashOpen(false);
                  setBurgerOpen(false);
                }}
              >
                {t(lang, 'nav.geofences')}
              </a>

              <a
                class={`navbar-item mr-2 ${section === 'settings' ? 'is-active' : ''}`}
                onClick={() => {
                  setSection('settings');
                  setDashOpen(false);
                  setBurgerOpen(false);
                }}
              >
                {t(lang, 'nav.settings')}
              </a>

              <a
                class="navbar-item mr-2 is-size-7"
                title={t(lang, 'nav.lang_title')}
                onClick={() => toggleLanguage()}
              >
                {t(lang, 'nav.lang_toggle')}
              </a>
            </div>
          </div>
        </div>
      </nav>

      <main role="main" class="section">
        <div class={section === 'dashboards' ? 'container is-fluid tm-dash-container' : 'container'}>
          {section === 'home' && (
            <HomeView
              bootstrap={boot}
              summaries={summaries}
              lang={lang}
              onRefreshBootstrap={refreshBootstrap}
              onOpenDashboard={openDashboard}
            />
          )}

          {section === 'dashboards' && (
            <DashboardsHost
              uid={dashUid}
              dashboards={dashList}
              carId={activeCarId}
              cars={boot.cars}
              settings={boot.settings}
              lang={lang}
              onNavigateHome={() => setSection('home')}
              onSelectDashboard={(u) => setDashUid(u)}
              onSelectCarId={(cid) => setCarId(cid)}
            />
          )}

          {section === 'geofences' && (
            <GeofencesView
              geofences={boot.geofences}
              summaries={summaries}
              lang={lang}
              onNavigateHome={() => setSection('home')}
              onUpdated={refreshBootstrap}
            />
          )}

          {section === 'settings' && (
            <SettingsView
              bootstrap={boot}
              selectedCarId={activeCarId}
              styleTheme={styleTheme}
              lang={lang}
              onChangeLang={toggleLanguage}
              onChangeStyleTheme={setStyleTheme}
              onSelectCarId={(cid) => setCarId(cid)}
              onNavigateHome={() => setSection('home')}
              onUpdated={refreshBootstrap}
            />
          )}
        </div>
      </main>

      <footer class="footer">
        <div class="content has-text-centered is-size-7">
          {t(lang, 'footer.tagline')}
        </div>
      </footer>
    </>
  );
}
