import { useEffect, useMemo, useState } from 'preact/hooks';
import { api, Geofence, TariffRuleInput } from '../lib/api';
import { useLiveSummaries } from '../lib/liveStore';
import { OsmMap } from '../components/GrafanaWidgets';
import { Lang, t } from '../lib/i18n';

function minToTime(m: number): string {
  const clamped = ((Math.round(m) % 1440) + 1440) % 1440;
  const h = String(Math.floor(clamped / 60)).padStart(2, '0');
  const min = String(clamped % 60).padStart(2, '0');
  return `${h}:${min}`;
}

function timeToMin(v: string): number {
  const [h, m] = v.split(':').map((x) => Number(x));
  if (!Number.isFinite(h) || !Number.isFinite(m)) return 0;
  return Math.max(0, Math.min(1439, h * 60 + m));
}

interface Props {
  geofences: Geofence[];
  lang: Lang;
  initialRoute?: { editId?: number; lat?: number; lon?: number; nonce: number } | null;
  onNavigateHome: () => void;
  onUpdated: () => Promise<void>;
}

const EMPTY_FORM: Omit<Geofence, 'id'> = {
  name: '',
  latitude: 31.2304,
  longitude: 121.4737,
  radius: 100,
  cost_per_unit: null,
  session_fee: null,
  billing_type: 'per_kwh',
};

function toFiniteNum(v: unknown, fallback = 0): number {
  const n = typeof v === 'number' ? v : Number(v);
  return Number.isFinite(n) ? n : fallback;
}

function toOptFiniteNum(v: unknown): number | null {
  if (v == null || v === '') return null;
  const n = typeof v === 'number' ? v : Number(v);
  return Number.isFinite(n) ? n : null;
}

function normalizeGeofence(g: Geofence): Geofence {
  return {
    ...g,
    latitude: toFiniteNum(g.latitude),
    longitude: toFiniteNum(g.longitude),
    radius: toFiniteNum(g.radius),
    cost_per_unit: toOptFiniteNum(g.cost_per_unit),
    session_fee: toOptFiniteNum(g.session_fee),
  };
}

export function GeofencesView({ geofences, lang, initialRoute, onNavigateHome, onUpdated }: Props) {
  const normalizedGeofences = useMemo(() => geofences.map(normalizeGeofence), [geofences]);
  const summaries = useLiveSummaries();
  const firstSummary = Object.values(summaries)[0];
  const [editId, setEditId] = useState<number | null>(null);
  const [form, setForm] = useState<Omit<Geofence, 'id'>>(() => ({
    ...EMPTY_FORM,
    latitude: firstSummary?.latitude ?? EMPTY_FORM.latitude,
    longitude: firstSummary?.longitude ?? EMPTY_FORM.longitude,
  }));
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const [touRules, setTouRules] = useState<TariffRuleInput[]>([]);
  const [touBusy, setTouBusy] = useState(false);
  const [touRecalc, setTouRecalc] = useState(true);

  useEffect(() => {
    if (editId == null) {
      setTouRules([]);
      return;
    }
    let cancelled = false;
    api
      .getGeofenceTariffs(editId)
      .then((res) => {
        if (!cancelled) setTouRules(res.rules || []);
      })
      .catch(() => {
        if (!cancelled) setTouRules([]);
      });
    return () => {
      cancelled = true;
    };
  }, [editId]);

  function applyPeakValleyPreset() {
    setTouRules([
      {
        label: lang === 'zh' ? '谷电 (夜间)' : 'Off-Peak',
        start_minute: 22 * 60,
        end_minute: 8 * 60,
        cost_per_kwh: 0.35,
        days_mask: 127,
      },
      {
        label: lang === 'zh' ? '峰电 (日间)' : 'Peak',
        start_minute: 8 * 60,
        end_minute: 22 * 60,
        cost_per_kwh: 0.65,
        days_mask: 127,
      },
    ]);
  }

  async function saveTouRules() {
    if (editId == null) return;
    setTouBusy(true);
    setMsg(null);
    try {
      const res = await api.saveGeofenceTariffs(editId, touRules, touRecalc);
      setTouRules(res.rules || []);
      setMsg(t(lang, 'geo.tou_saved', { n: res.rules.length, r: res.recalculated }));
    } catch (er: any) {
      setMsg(er?.message || String(er));
    } finally {
      setTouBusy(false);
    }
  }

  useEffect(() => {
    if (!initialRoute) return;
    if (initialRoute.editId != null) {
      const target = normalizedGeofences.find((g) => g.id === initialRoute.editId);
      if (target) startEdit(target);
    } else if (initialRoute.lat != null && initialRoute.lon != null) {
      setEditId(null);
      setForm({
        ...EMPTY_FORM,
        latitude: Number(initialRoute.lat.toFixed(6)),
        longitude: Number(initialRoute.lon.toFixed(6)),
      });
    }
  }, [initialRoute?.nonce, normalizedGeofences.length]);

  function startNew() {
    setEditId(null);
    setForm({
      ...EMPTY_FORM,
      latitude: firstSummary?.latitude ?? EMPTY_FORM.latitude,
      longitude: firstSummary?.longitude ?? EMPTY_FORM.longitude,
    });
  }

  function startEdit(g: Geofence) {
    setEditId(g.id);
    setForm({
      name: g.name,
      latitude: g.latitude,
      longitude: g.longitude,
      radius: g.radius,
      cost_per_unit: g.cost_per_unit,
      session_fee: g.session_fee,
      billing_type: g.billing_type,
    });
  }

  async function submitForm(e: Event) {
    e.preventDefault();
    if (!form.name.trim()) {
      setMsg('Geofence name is required.');
      return;
    }
    setBusy(true);
    setMsg(null);
    try {
      if (editId == null) {
        await api.createGeofence(form);
        setMsg(`Created "${form.name}"`);
      } else {
        await api.updateGeofence(editId, form);
        setMsg(`Updated "${form.name}"`);
      }
      await onUpdated();
      startNew();
    } catch (er: any) {
      setMsg(er?.message || String(er));
    } finally {
      setBusy(false);
    }
  }

  async function removeGeofence(g: Geofence) {
    if (!confirm(`Delete geo-fence "${g.name}"?`)) return;
    setBusy(true);
    setMsg(null);
    try {
      await api.deleteGeofence(g.id);
      if (editId === g.id) startNew();
      await onUpdated();
      setMsg(`Deleted "${g.name}"`);
    } catch (er: any) {
      setMsg(er?.message || String(er));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <nav class="breadcrumb" aria-label="breadcrumbs">
        <ul>
          <li><a onClick={onNavigateHome}>{t(lang, 'nav.home')}</a></li>
          <li class="is-active"><a aria-current="page">{t(lang, 'nav.geofences')}</a></li>
        </ul>
      </nav>

      <div class="title-with-addon">
        <h1 class="title is-4 mb-0">{t(lang, 'geo.title')}</h1>
        {editId != null && (
          <button type="button" class="button is-small is-link is-light" onClick={startNew}>
            {t(lang, 'geo.new_btn')}
          </button>
        )}
      </div>

      {msg && <div class="notification is-info is-light is-size-7 py-2">{msg}</div>}

      <div class="columns">
        <div class="column is-5">
          <div class="box p-0" style={{ overflow: 'hidden' }}>
            <OsmMap
              center={[form.latitude, form.longitude]}
              zoom={15}
              height={260}
              circleMeters={form.radius}
              clickable
              showGcjToggle
              onClickCoord={(lat, lon) =>
                setForm((prev) => ({
                  ...prev,
                  latitude: Number(lat.toFixed(6)),
                  longitude: Number(lon.toFixed(6)),
                }))
              }
            />
            <div class="px-3 py-2 is-size-7 has-text-grey">
              {t(lang, 'geo.hint_click')}
            </div>
          </div>

          <form class="box" onSubmit={submitForm}>
            <h2 class="title is-6 mb-3">
              {editId == null ? t(lang, 'geo.form_new') : t(lang, 'geo.form_edit', { id: editId })}
            </h2>

            <div class="field">
              <label class="label is-small">{t(lang, 'geo.name')}</label>
              <div class="control">
                <input
                  type="text"
                  required
                  class="input is-small"
                  value={form.name}
                  placeholder={t(lang, 'geo.name_ph')}
                  onInput={(e) => setForm({ ...form, name: (e.target as HTMLInputElement).value })}
                />
              </div>
            </div>

            <div class="columns is-mobile mb-0">
              <div class="column pb-1">
                <div class="field">
                  <label class="label is-small">{t(lang, 'geo.lat')}</label>
                  <input
                    type="number"
                    step="any"
                    required
                    class="input is-small is-tabular"
                    value={form.latitude}
                    onInput={(e) => setForm({ ...form, latitude: Number((e.target as HTMLInputElement).value) })}
                  />
                </div>
              </div>
              <div class="column pb-1">
                <div class="field">
                  <label class="label is-small">{t(lang, 'geo.lon')}</label>
                  <input
                    type="number"
                    step="any"
                    required
                    class="input is-small is-tabular"
                    value={form.longitude}
                    onInput={(e) => setForm({ ...form, longitude: Number((e.target as HTMLInputElement).value) })}
                  />
                </div>
              </div>
            </div>

            <div class="field">
              <label class="label is-small">{t(lang, 'geo.radius', { r: form.radius })}</label>
              <input
                type="range"
                min="25"
                max="1000"
                step="5"
                style={{ width: '100%' }}
                value={form.radius}
                onInput={(e) => setForm({ ...form, radius: Number((e.target as HTMLInputElement).value) })}
              />
            </div>

            <div class="columns is-multiline is-align-items-flex-end mb-2">
              <div class="column is-12-mobile is-12-tablet is-4-desktop">
                <label class="label is-small">{t(lang, 'geo.billing')}</label>
                <div class="select is-small is-fullwidth">
                  <select
                    value={form.billing_type}
                    onChange={(e) =>
                      setForm({
                        ...form,
                        billing_type: (e.target as HTMLSelectElement).value as 'per_kwh' | 'per_minute',
                      })
                    }
                  >
                    <option value="per_kwh">{t(lang, 'geo.per_kwh')}</option>
                    <option value="per_minute">{t(lang, 'geo.per_min')}</option>
                  </select>
                </div>
              </div>
              <div class="column is-6-mobile is-6-tablet is-4-desktop">
                <label class="label is-small">{t(lang, 'geo.cost_unit')}</label>
                <input
                  type="number"
                  step="any"
                  class="input is-small is-tabular"
                  value={form.cost_per_unit ?? ''}
                  placeholder="0.00"
                  onInput={(e) => {
                    const v = (e.target as HTMLInputElement).value;
                    setForm({ ...form, cost_per_unit: v === '' ? null : Number(v) });
                  }}
                />
              </div>
              <div class="column is-6-mobile is-6-tablet is-4-desktop">
                <label class="label is-small">{t(lang, 'geo.session_fee')}</label>
                <input
                  type="number"
                  step="any"
                  class="input is-small is-tabular"
                  value={form.session_fee ?? ''}
                  placeholder="0.00"
                  onInput={(e) => {
                    const v = (e.target as HTMLInputElement).value;
                    setForm({ ...form, session_fee: v === '' ? null : Number(v) });
                  }}
                />
              </div>
            </div>

            <div class="buttons">
              <button type="submit" disabled={busy} class={`button is-small is-link ${busy ? 'is-loading' : ''}`}>
                {editId == null ? t(lang, 'geo.btn_create') : t(lang, 'geo.btn_save')}
              </button>
              {editId != null && (
                <button type="button" class="button is-small" onClick={startNew}>
                  {t(lang, 'common.cancel')}
                </button>
              )}
            </div>
          </form>

          {editId != null && (
            <div class="box mt-3">
              <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-2" style={{ gap: '0.4rem' }}>
                <h3 class="title is-6 mb-0">{t(lang, 'geo.tou_title')}</h3>
                <div class="buttons mb-0">
                  <button type="button" class="button is-small is-light" onClick={applyPeakValleyPreset}>
                    {t(lang, 'geo.tou_preset_cn')}
                  </button>
                  <button
                    type="button"
                    class="button is-small is-light"
                    onClick={() =>
                      setTouRules([
                        ...touRules,
                        { label: '', start_minute: 0, end_minute: 480, cost_per_kwh: 0.5, days_mask: 127 },
                      ])
                    }
                  >
                    {t(lang, 'geo.tou_add')}
                  </button>
                </div>
              </div>
              <p class="is-size-7 has-text-grey mb-2">{t(lang, 'geo.tou_desc')}</p>

              {touRules.length === 0 ? (
                <p class="is-size-7 has-text-grey mb-2">{t(lang, 'geo.tou_empty')}</p>
              ) : (
                <div class="mb-2" style={{ display: 'flex', flexDirection: 'column', gap: '0.4rem' }}>
                  {touRules.map((rule, idx) => (
                    <div
                      key={idx}
                      class="is-flex is-flex-wrap-wrap is-align-items-center"
                      style={{ gap: '0.35rem' }}
                    >
                      <input
                        type="text"
                        class="input is-small"
                        style={{ flex: '1 1 5.5rem', minWidth: '5rem' }}
                        placeholder={t(lang, 'geo.tou_label')}
                        value={rule.label}
                        onInput={(e) => {
                          const next = [...touRules];
                          next[idx] = { ...rule, label: (e.target as HTMLInputElement).value };
                          setTouRules(next);
                        }}
                      />
                      <input
                        type="time"
                        class="input is-small is-tabular"
                        style={{ width: '6.2rem' }}
                        title={t(lang, 'geo.tou_start')}
                        value={minToTime(rule.start_minute)}
                        onChange={(e) => {
                          const next = [...touRules];
                          next[idx] = { ...rule, start_minute: timeToMin((e.target as HTMLInputElement).value) };
                          setTouRules(next);
                        }}
                      />
                      <span class="is-size-7 has-text-grey">→</span>
                      <input
                        type="time"
                        class="input is-small is-tabular"
                        style={{ width: '6.2rem' }}
                        title={t(lang, 'geo.tou_end')}
                        value={minToTime(rule.end_minute)}
                        onChange={(e) => {
                          const next = [...touRules];
                          next[idx] = { ...rule, end_minute: timeToMin((e.target as HTMLInputElement).value) };
                          setTouRules(next);
                        }}
                      />
                      <input
                        type="number"
                        step="0.001"
                        min="0"
                        class="input is-small is-tabular"
                        style={{ width: '5.2rem' }}
                        title={t(lang, 'geo.tou_rate')}
                        value={rule.cost_per_kwh}
                        onInput={(e) => {
                          const next = [...touRules];
                          next[idx] = {
                            ...rule,
                            cost_per_kwh: Math.max(0, Number((e.target as HTMLInputElement).value) || 0),
                          };
                          setTouRules(next);
                        }}
                      />
                      <button
                        type="button"
                        class="button is-small is-danger is-light"
                        onClick={() => setTouRules(touRules.filter((_, i) => i !== idx))}
                      >
                        ×
                      </button>
                    </div>
                  ))}
                </div>
              )}

              <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mt-2" style={{ gap: '0.5rem' }}>
                <label class="checkbox is-size-7">
                  <input
                    type="checkbox"
                    class="mr-1"
                    checked={touRecalc}
                    onChange={(e) => setTouRecalc((e.target as HTMLInputElement).checked)}
                  />
                  {t(lang, 'geo.tou_recalc')}
                </label>
                <button
                  type="button"
                  disabled={touBusy}
                  class={`button is-small is-link ${touBusy ? 'is-loading' : ''}`}
                  onClick={saveTouRules}
                >
                  {t(lang, 'geo.tou_save')}
                </button>
              </div>
            </div>
          )}
        </div>

        <div class="column is-7">
          <div class="box gf-table-wrap" tabIndex={0}>
            <table class="table is-striped is-hoverable is-fullwidth is-narrow is-size-7 tm-resp-table">
              <thead>
                <tr>
                  <th>{t(lang, 'geo.th_name')}</th>
                  <th>{t(lang, 'geo.th_center')}</th>
                  <th>{t(lang, 'geo.th_radius')}</th>
                  <th>{t(lang, 'geo.th_billing')}</th>
                  <th class="has-text-right">{t(lang, 'geo.th_actions')}</th>
                </tr>
              </thead>
              <tbody>
                {normalizedGeofences.length === 0 && (
                  <tr>
                    <td colSpan={5} class="has-text-centered has-text-grey py-4">
                      {t(lang, 'geo.empty')}
                    </td>
                  </tr>
                )}
                {normalizedGeofences.map((g) => (
                  <tr key={g.id}>
                    <td data-label={t(lang, 'geo.th_name')}><strong>{g.name}</strong></td>
                    <td data-label={t(lang, 'geo.th_center')} class="is-tabular">
                      {g.latitude.toFixed(5)}, {g.longitude.toFixed(5)}
                    </td>
                    <td data-label={t(lang, 'geo.th_radius')}>{g.radius} m</td>
                    <td data-label={t(lang, 'geo.th_billing')} class="is-tabular">
                      {g.cost_per_unit != null
                        ? `${g.cost_per_unit.toFixed(3)} / ${g.billing_type === 'per_minute' ? 'min' : 'kWh'}`
                        : '—'}
                      {g.session_fee ? ` + ${g.session_fee.toFixed(2)}` : ''}
                    </td>
                    <td data-label={t(lang, 'geo.th_actions')} class="has-text-right" style={{ whiteSpace: 'nowrap' }}>
                      <button type="button" class="button is-small is-light mr-1" onClick={() => startEdit(g)}>
                        {t(lang, 'common.edit')}
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        class="button is-small is-danger is-light"
                        onClick={() => removeGeofence(g)}
                      >
                        {t(lang, 'common.delete')}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      </div>
    </div>
  );
}
