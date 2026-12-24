import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { api, Geofence, TariffRule, TariffRuleInput } from '../lib/api';
import { getLiveSummariesSnapshot } from '../lib/liveStore';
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

function cleanDecimalInput(raw: string): string {
  return raw.replace(/[。，]/g, '.').replace(/[－−]/g, '-');
}

function findTouOverlap(rules: TariffRuleInput[]): { ruleIdx: number; minute: number } | null {
  const covered = new Uint8Array(7 * 1440);
  for (let idx = 0; idx < rules.length; idx++) {
    const r = rules[idx];
    const mask = r.days_mask ?? 127;
    const endNorm = r.end_minute === 1440 ? 0 : r.end_minute;
    for (let wd = 0; wd < 7; wd++) {
      if ((mask & (1 << wd)) === 0) continue;
      const segs: [number, number, number][] =
        r.start_minute === 0 && endNorm === 0
          ? [[wd, 0, 1440]]
          : r.start_minute < endNorm
          ? [[wd, r.start_minute, endNorm]]
          : [
              [wd, r.start_minute, 1440],
              [(wd + 1) % 7, 0, endNorm],
            ];
      for (const [d, s, e] of segs) {
        for (let m = s; m < e; m++) {
          const slot = d * 1440 + m;
          if (covered[slot]) return { ruleIdx: idx, minute: m };
          covered[slot] = 1;
        }
      }
    }
  }
  return null;
}

function fmtDecimalDraft(n: number | null | undefined): string {
  if (n == null || !Number.isFinite(n)) return '';
  return String(Number(n.toFixed(6)));
}

function fmtRateDisplay(n: number): string {
  const fixed4 = n.toFixed(4);
  const trimmed = fixed4.replace(/0+$/, '').replace(/\.$/, '');
  if (!trimmed.includes('.')) return n.toFixed(2);
  const decLen = trimmed.split('.')[1]?.length ?? 0;
  return decLen < 2 ? n.toFixed(2) : trimmed;
}

function parseSignedCoord(
  raw: string,
  min: number,
  max: number
): { ok: true; value: number } | { ok: false } {
  const s = cleanDecimalInput(raw).trim();
  if (!/^[+-]?(?:\d+(?:\.\d+)?|\.\d+)$/.test(s)) return { ok: false };
  const n = Number(s);
  if (!Number.isFinite(n) || n < min || n > max) return { ok: false };
  return { ok: true, value: n };
}

function parseOptNonNegDecimal(
  raw: string
): { ok: true; value: number | null } | { ok: false } {
  const s = cleanDecimalInput(raw).trim();
  if (s === '') return { ok: true, value: null };
  if (!/^(?:\d+(?:\.\d+)?|\.\d+)$/.test(s)) return { ok: false };
  const n = Number(s);
  if (!Number.isFinite(n) || n < 0) return { ok: false };
  return { ok: true, value: n };
}

function parseReqNonNegDecimal(
  raw: string
): { ok: true; value: number } | { ok: false } {
  const s = cleanDecimalInput(raw).trim();
  if (!/^(?:\d+(?:\.\d+)?|\.\d+)$/.test(s)) return { ok: false };
  const n = Number(s);
  if (!Number.isFinite(n) || n < 0) return { ok: false };
  return { ok: true, value: n };
}

interface TouRuleDraft {
  label: string;
  start_minute: number;
  end_minute: number;
  rateDraft: string;
  days_mask: number;
}

function toRuleDraft(r: TariffRuleInput | TariffRule): TouRuleDraft {
  const mask = r.days_mask ?? 127;
  return {
    label: r.label || '',
    start_minute: r.start_minute,
    end_minute: r.end_minute,
    rateDraft: fmtDecimalDraft(r.cost_per_kwh),
    days_mask: mask > 0 && mask <= 127 ? mask : 127,
  };
}

interface Props {
  geofences: Geofence[];
  lang: Lang;
  initialRoute?: { editId?: number; lat?: number; lon?: number; nonce: number } | null;
  onNavigateHome: () => void;
  onUpdated: () => Promise<void>;
}

const DEFAULT_LAT = 31.2304;
const DEFAULT_LON = 121.4737;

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
  const firstSummary = Object.values(getLiveSummariesSnapshot())[0];
  const initLat = firstSummary?.latitude ?? DEFAULT_LAT;
  const initLon = firstSummary?.longitude ?? DEFAULT_LON;

  const [editId, setEditId] = useState<number | null>(null);
  const [name, setName] = useState('');
  const [latDraft, setLatDraft] = useState(() => Number(initLat.toFixed(6)).toString());
  const [lonDraft, setLonDraft] = useState(() => Number(initLon.toFixed(6)).toString());
  const [radius, setRadius] = useState(100);
  const [billingType, setBillingType] = useState<'per_kwh' | 'per_minute'>('per_kwh');
  const [costDraft, setCostDraft] = useState('');
  const [feeDraft, setFeeDraft] = useState('');

  const [touRules, setTouRules] = useState<TouRuleDraft[]>([]);
  const [touRecalc, setTouRecalc] = useState(true);
  const [touByGeofence, setTouByGeofence] = useState<Record<number, TariffRule[]>>({});

  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);
  const [msgIsErr, setMsgIsErr] = useState(false);

  const previewCenter = useMemo<[number, number]>(() => {
    const pLat = parseSignedCoord(latDraft, -90, 90);
    const pLon = parseSignedCoord(lonDraft, -180, 180);
    return [
      pLat.ok ? pLat.value : firstSummary?.latitude ?? DEFAULT_LAT,
      pLon.ok ? pLon.value : firstSummary?.longitude ?? DEFAULT_LON,
    ];
  }, [latDraft, lonDraft, firstSummary?.latitude, firstSummary?.longitude]);

  useEffect(() => {
    let cancelled = false;
    if (normalizedGeofences.length === 0) {
      setTouByGeofence({});
      return;
    }
    Promise.all(
      normalizedGeofences.map((g) =>
        api
          .getGeofenceTariffs(g.id)
          .then((res) => [g.id, res.rules || []] as const)
          .catch(() => [g.id, [] as TariffRule[]] as const)
      )
    ).then((entries) => {
      if (cancelled) return;
      const validIds = new Set(normalizedGeofences.map((g) => g.id));
      setTouByGeofence((prev) => {
        const next: Record<number, TariffRule[]> = {};
        for (const id of validIds) {
          if (prev[id]) next[id] = prev[id];
        }
        for (const [id, rules] of entries) {
          if (validIds.has(id)) next[id] = rules;
        }
        return next;
      });
    });
    return () => {
      cancelled = true;
    };
  }, [normalizedGeofences.map((g) => g.id).join(',')]);

  useEffect(() => {
    if (editId == null) return;
    if (skipTouFetchIdRef.current === editId) {
      skipTouFetchIdRef.current = null;
      return;
    }
    let cancelled = false;
    api
      .getGeofenceTariffs(editId)
      .then((res) => {
        if (cancelled) return;
        const rules = res.rules || [];
        setTouRules(rules.map(toRuleDraft));
        setTouByGeofence((prev) => ({ ...prev, [editId]: rules }));
      })
      .catch(() => {
        if (!cancelled) setTouRules([]);
      });
    return () => {
      cancelled = true;
    };
  }, [editId]);

  function applyTwoTierPreset() {
    setTouRules([
      {
        label: lang === 'zh' ? '谷电 (夜间)' : 'Off-Peak',
        start_minute: 22 * 60,
        end_minute: 8 * 60,
        rateDraft: '0.32',
        days_mask: 127,
      },
      {
        label: lang === 'zh' ? '峰电 (日间)' : 'Peak',
        start_minute: 8 * 60,
        end_minute: 22 * 60,
        rateDraft: costDraft.trim() !== '' ? costDraft.trim() : '0.58',
        days_mask: 127,
      },
    ]);
  }

  function applyThreeTierPreset() {
    const flatBase = costDraft.trim() !== '' ? costDraft.trim() : '0.53';
    setTouRules([
      {
        label: lang === 'zh' ? '谷电' : 'Valley',
        start_minute: 23 * 60,
        end_minute: 7 * 60,
        rateDraft: '0.31',
        days_mask: 127,
      },
      {
        label: lang === 'zh' ? '平电' : 'Flat',
        start_minute: 7 * 60,
        end_minute: 17 * 60,
        rateDraft: flatBase,
        days_mask: 127,
      },
      {
        label: lang === 'zh' ? '峰电' : 'Peak',
        start_minute: 17 * 60,
        end_minute: 23 * 60,
        rateDraft: '0.82',
        days_mask: 127,
      },
    ]);
  }

  const handledRouteNonceRef = useRef<number | null>(null);
  const skipTouFetchIdRef = useRef<number | null>(null);
  useEffect(() => {
    if (!initialRoute) return;
    if (handledRouteNonceRef.current === initialRoute.nonce) return;
    if (initialRoute.editId != null) {
      const target = normalizedGeofences.find((g) => g.id === initialRoute.editId);
      if (target) {
        handledRouteNonceRef.current = initialRoute.nonce;
        startEdit(target);
      }
    } else if (initialRoute.lat != null && initialRoute.lon != null) {
      handledRouteNonceRef.current = initialRoute.nonce;
      setEditId(null);
      setName('');
      setLatDraft(initialRoute.lat.toFixed(6));
      setLonDraft(initialRoute.lon.toFixed(6));
      setRadius(100);
      setBillingType('per_kwh');
      setCostDraft('');
      setFeeDraft('');
      setTouRules([]);
    }
  }, [initialRoute?.nonce, normalizedGeofences.length]);

  function startNew() {
    const baseLat = firstSummary?.latitude ?? DEFAULT_LAT;
    const baseLon = firstSummary?.longitude ?? DEFAULT_LON;
    setEditId(null);
    setName('');
    setLatDraft(Number(baseLat.toFixed(6)).toString());
    setLonDraft(Number(baseLon.toFixed(6)).toString());
    setRadius(100);
    setBillingType('per_kwh');
    setCostDraft('');
    setFeeDraft('');
    setTouRules([]);
  }

  function startEdit(g: Geofence) {
    setEditId(g.id);
    setName(g.name);
    setLatDraft(fmtDecimalDraft(g.latitude));
    setLonDraft(fmtDecimalDraft(g.longitude));
    setRadius(g.radius);
    setBillingType(g.billing_type);
    setCostDraft(fmtDecimalDraft(g.cost_per_unit));
    setFeeDraft(fmtDecimalDraft(g.session_fee));
    const cached = touByGeofence[g.id];
    setTouRules(cached ? cached.map(toRuleDraft) : []);
  }

  async function submitForm(e: Event) {
    e.preventDefault();
    const trimmedName = name.trim();
    if (!trimmedName) {
      setMsgIsErr(true);
      setMsg(t(lang, 'geo.req_name'));
      return;
    }

    const pLat = parseSignedCoord(latDraft, -90, 90);
    const pLon = parseSignedCoord(lonDraft, -180, 180);
    if (!pLat.ok || !pLon.ok) {
      setMsgIsErr(true);
      setMsg(t(lang, 'geo.invalid_coords'));
      return;
    }

    const pCost = parseOptNonNegDecimal(costDraft);
    const pFee = parseOptNonNegDecimal(feeDraft);
    if (!pCost.ok || !pFee.ok) {
      setMsgIsErr(true);
      setMsg(t(lang, 'geo.invalid_price'));
      return;
    }

    const parsedTouRules: TariffRuleInput[] = [];
    if (billingType === 'per_kwh') {
      for (let i = 0; i < touRules.length; i++) {
        const r = touRules[i];
        const pRate = parseReqNonNegDecimal(r.rateDraft);
        const endNorm = r.end_minute === 1440 ? 0 : r.end_minute;
        if (!pRate.ok || (r.start_minute === endNorm && r.start_minute !== 0)) {
          setMsgIsErr(true);
          setMsg(t(lang, 'geo.invalid_tou', { i: i + 1 }));
          return;
        }
        parsedTouRules.push({
          label: r.label.trim(),
          start_minute: r.start_minute,
          end_minute: endNorm,
          cost_per_kwh: pRate.value,
          days_mask: r.days_mask > 0 && r.days_mask <= 127 ? r.days_mask : 127,
        });
      }
      const overlap = findTouOverlap(parsedTouRules);
      if (overlap) {
        setMsgIsErr(true);
        setMsg(
          t(lang, 'geo.tou_overlap', {
            i: overlap.ruleIdx + 1,
            time: minToTime(overlap.minute),
          })
        );
        return;
      }
    }

    const payload: Omit<Geofence, 'id'> = {
      name: trimmedName,
      latitude: pLat.value,
      longitude: pLon.value,
      radius,
      cost_per_unit: pCost.value,
      session_fee: pFee.value,
      billing_type: billingType,
    };

    setBusy(true);
    setMsg(null);
    setMsgIsErr(false);
    const wasNew = editId == null;
    try {
      const saved = wasNew
        ? await api.createGeofence(payload)
        : await api.updateGeofence(editId, payload);
      if (wasNew) {
        skipTouFetchIdRef.current = saved.id;
        setEditId(saved.id);
      }

      let recalculated = 0;
      let savedRules: TariffRule[] = [];
      try {
        if (billingType === 'per_kwh') {
          const touRes = await api.saveGeofenceTariffs(saved.id, parsedTouRules, touRecalc);
          savedRules = touRes.rules || [];
          recalculated = touRes.recalculated || 0;
        } else if (!wasNew || touRecalc) {
          const touRes = await api.saveGeofenceTariffs(saved.id, [], touRecalc);
          savedRules = touRes.rules || [];
          recalculated = touRes.recalculated || 0;
        }
      } catch (touErr) {
        if (wasNew) {
          await onUpdated().catch(() => {});
        }
        throw touErr;
      }

      setTouByGeofence((prev) => ({ ...prev, [saved.id]: savedRules }));
      await onUpdated();

      setMsgIsErr(false);
      setMsg(
        savedRules.length > 0
          ? t(lang, 'geo.saved_with_tou', {
              name: saved.name,
              n: savedRules.length,
              r: recalculated,
            })
          : t(lang, 'geo.saved_flat', {
              name: saved.name,
              r: recalculated,
            })
      );
      startNew();
    } catch (er: any) {
      setMsgIsErr(true);
      setMsg(er?.message || String(er));
    } finally {
      setBusy(false);
    }
  }

  async function removeGeofence(g: Geofence) {
    if (!confirm(t(lang, 'geo.confirm_del', { name: g.name }))) return;
    setBusy(true);
    setMsg(null);
    setMsgIsErr(false);
    try {
      await api.deleteGeofence(g.id);
      if (editId === g.id) startNew();
      await onUpdated();
      setMsg(t(lang, 'geo.deleted', { name: g.name }));
    } catch (er: any) {
      setMsgIsErr(true);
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

      {msg && (
        <div class={`notification ${msgIsErr ? 'is-danger' : 'is-info'} is-light is-size-7 py-2`}>
          {msg}
        </div>
      )}

      <div class="columns">
        <div class="column is-5">
          <div class="box p-0" style={{ overflow: 'hidden' }}>
            <OsmMap
              center={previewCenter}
              zoom={15}
              height={260}
              circleMeters={radius}
              clickable
              showGcjToggle
              onClickCoord={(lat, lon) => {
                setLatDraft(lat.toFixed(6));
                setLonDraft(lon.toFixed(6));
              }}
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
                  value={name}
                  placeholder={t(lang, 'geo.name_ph')}
                  onInput={(e) => setName((e.target as HTMLInputElement).value)}
                />
              </div>
            </div>

            <div class="columns is-mobile mb-0">
              <div class="column pb-1">
                <div class="field">
                  <label class="label is-small">{t(lang, 'geo.lat')}</label>
                  <input
                    type="text"
                    inputMode="decimal"
                    required
                    class="input is-small is-tabular"
                    value={latDraft}
                    onInput={(e) =>
                      setLatDraft(cleanDecimalInput((e.target as HTMLInputElement).value))
                    }
                  />
                </div>
              </div>
              <div class="column pb-1">
                <div class="field">
                  <label class="label is-small">{t(lang, 'geo.lon')}</label>
                  <input
                    type="text"
                    inputMode="decimal"
                    required
                    class="input is-small is-tabular"
                    value={lonDraft}
                    onInput={(e) =>
                      setLonDraft(cleanDecimalInput((e.target as HTMLInputElement).value))
                    }
                  />
                </div>
              </div>
            </div>

            <div class="field">
              <label class="label is-small">{t(lang, 'geo.radius', { r: radius })}</label>
              <input
                type="range"
                min="25"
                max="1000"
                step="5"
                style={{ width: '100%' }}
                value={radius}
                onInput={(e) => setRadius(Number((e.target as HTMLInputElement).value))}
              />
            </div>

            <div class="columns is-multiline is-align-items-flex-end mb-2">
              <div class="column is-12-mobile is-12-tablet is-4-desktop">
                <label class="label is-small">{t(lang, 'geo.billing')}</label>
                <div class="select is-small is-fullwidth">
                  <select
                    value={billingType}
                    onChange={(e) =>
                      setBillingType(
                        (e.target as HTMLSelectElement).value as 'per_kwh' | 'per_minute'
                      )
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
                  type="text"
                  inputMode="decimal"
                  class="input is-small is-tabular"
                  value={costDraft}
                  placeholder="0.53"
                  onInput={(e) =>
                    setCostDraft(cleanDecimalInput((e.target as HTMLInputElement).value))
                  }
                />
              </div>
              <div class="column is-6-mobile is-6-tablet is-4-desktop">
                <label class="label is-small">{t(lang, 'geo.session_fee')}</label>
                <input
                  type="text"
                  inputMode="decimal"
                  class="input is-small is-tabular"
                  value={feeDraft}
                  placeholder="0.00"
                  onInput={(e) =>
                    setFeeDraft(cleanDecimalInput((e.target as HTMLInputElement).value))
                  }
                />
              </div>
            </div>

            {billingType === 'per_kwh' && (
              <div
                class="mt-3 pt-3 mb-3"
                style={{ borderTop: '1px solid var(--tm-border)' }}
              >
                <div
                  class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-2"
                  style={{ gap: '0.35rem' }}
                >
                  <span class="is-size-7 has-text-weight-semibold">{t(lang, 'geo.tou_title')}</span>
                  <div class="buttons mb-0" style={{ gap: '0.25rem' }}>
                    <button
                      type="button"
                      class="button is-small is-light mb-0"
                      onClick={applyTwoTierPreset}
                    >
                      {t(lang, 'geo.tou_preset_cn')}
                    </button>
                    <button
                      type="button"
                      class="button is-small is-light mb-0"
                      onClick={applyThreeTierPreset}
                    >
                      {t(lang, 'geo.tou_preset_3')}
                    </button>
                    <button
                      type="button"
                      class="button is-small is-link is-light mb-0"
                      onClick={() =>
                        setTouRules([
                          ...touRules,
                          {
                            label: '',
                            start_minute: 0,
                            end_minute: 8 * 60,
                            rateDraft: costDraft.trim() || '0.53',
                            days_mask: 127,
                          },
                        ])
                      }
                    >
                      {t(lang, 'geo.tou_add')}
                    </button>
                    {touRules.length > 0 && (
                      <button
                        type="button"
                        class="button is-small is-light mb-0"
                        onClick={() => setTouRules([])}
                      >
                        {t(lang, 'geo.tou_clear')}
                      </button>
                    )}
                  </div>
                </div>
                <p class="is-size-7 has-text-grey mb-2">{t(lang, 'geo.tou_desc')}</p>

                {touRules.length === 0 ? (
                  <p class="is-size-7 has-text-grey mb-1">{t(lang, 'geo.tou_empty')}</p>
                ) : (
                  <div style={{ display: 'flex', flexDirection: 'column', gap: '0.4rem' }}>
                    {touRules.map((rule, idx) => {
                      const isCustomMask =
                        rule.days_mask !== 127 && rule.days_mask !== 31 && rule.days_mask !== 96;
                      return (
                        <div
                          key={idx}
                          class="is-flex is-flex-wrap-wrap is-align-items-center"
                          style={{ gap: '0.3rem' }}
                        >
                          <input
                            type="text"
                            class="input is-small"
                            style={{ flex: '1 1 4.8rem', minWidth: '4.5rem' }}
                            placeholder={t(lang, 'geo.tou_label')}
                            value={rule.label}
                            onInput={(e) => {
                              const next = [...touRules];
                              next[idx] = { ...rule, label: (e.target as HTMLInputElement).value };
                              setTouRules(next);
                            }}
                          />
                          <div class="select is-small" style={{ flexShrink: 0 }}>
                            <select
                              value={rule.days_mask}
                              onChange={(e) => {
                                const next = [...touRules];
                                next[idx] = {
                                  ...rule,
                                  days_mask: Number((e.target as HTMLSelectElement).value) || 127,
                                };
                                setTouRules(next);
                              }}
                            >
                              <option value={127}>{t(lang, 'geo.tou_days_all')}</option>
                              <option value={31}>{t(lang, 'geo.tou_days_wk')}</option>
                              <option value={96}>{t(lang, 'geo.tou_days_we')}</option>
                              {isCustomMask && (
                                <option value={rule.days_mask}>
                                  {t(lang, 'geo.tou_days_custom')} ({rule.days_mask})
                                </option>
                              )}
                            </select>
                          </div>
                          <input
                            type="time"
                            class="input is-small is-tabular"
                            style={{ width: '5.8rem' }}
                            title={t(lang, 'geo.tou_start')}
                            value={minToTime(rule.start_minute)}
                            onChange={(e) => {
                              const next = [...touRules];
                              next[idx] = {
                                ...rule,
                                start_minute: timeToMin((e.target as HTMLInputElement).value),
                              };
                              setTouRules(next);
                            }}
                          />
                          <span class="is-size-7 has-text-grey">→</span>
                          <input
                            type="time"
                            class="input is-small is-tabular"
                            style={{ width: '5.8rem' }}
                            title={t(lang, 'geo.tou_end')}
                            value={minToTime(rule.end_minute)}
                            onChange={(e) => {
                              const next = [...touRules];
                              next[idx] = {
                                ...rule,
                                end_minute: timeToMin((e.target as HTMLInputElement).value),
                              };
                              setTouRules(next);
                            }}
                          />
                          <input
                            type="text"
                            inputMode="decimal"
                            class="input is-small is-tabular"
                            style={{ width: '4.9rem' }}
                            placeholder="0.53"
                            title={t(lang, 'geo.tou_rate')}
                            value={rule.rateDraft}
                            onInput={(e) => {
                              const next = [...touRules];
                              next[idx] = {
                                ...rule,
                                rateDraft: cleanDecimalInput((e.target as HTMLInputElement).value),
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
                      );
                    })}
                  </div>
                )}
              </div>
            )}

            <div class="field mb-3">
              <label class="checkbox is-size-7">
                <input
                  type="checkbox"
                  checked={touRecalc}
                  onChange={(e) => setTouRecalc((e.target as HTMLInputElement).checked)}
                />
                <span>{t(lang, 'geo.tou_recalc')}</span>
              </label>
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
                {normalizedGeofences.map((g) => {
                  const rules = touByGeofence[g.id] || [];
                  const minTou = rules.length > 0 ? Math.min(...rules.map((r) => r.cost_per_kwh)) : null;
                  const maxTou = rules.length > 0 ? Math.max(...rules.map((r) => r.cost_per_kwh)) : null;
                  return (
                    <tr key={g.id}>
                      <td data-label={t(lang, 'geo.th_name')}><strong>{g.name}</strong></td>
                      <td data-label={t(lang, 'geo.th_center')} class="is-tabular">
                        {g.latitude.toFixed(5)}, {g.longitude.toFixed(5)}
                      </td>
                      <td data-label={t(lang, 'geo.th_radius')}>{g.radius} m</td>
                      <td data-label={t(lang, 'geo.th_billing')} class="is-tabular">
                        {rules.length > 0 && minTou != null && maxTou != null ? (
                          <span>
                            <span class="tag is-link is-light is-small mr-1">
                              {t(lang, 'geo.tou_badge', { n: rules.length })}
                            </span>
                            {minTou === maxTou
                              ? `${fmtRateDisplay(minTou)} / kWh`
                              : `${fmtRateDisplay(minTou)}~${fmtRateDisplay(maxTou)} / kWh`}
                          </span>
                        ) : g.cost_per_unit != null ? (
                          `${fmtRateDisplay(g.cost_per_unit)} / ${g.billing_type === 'per_minute' ? 'min' : 'kWh'}`
                        ) : (
                          '—'
                        )}
                        {g.session_fee ? ` + ${fmtRateDisplay(g.session_fee)}` : ''}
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
                  );
                })}
              </tbody>
            </table>
          </div>
        </div>
      </div>
    </div>
  );
}
