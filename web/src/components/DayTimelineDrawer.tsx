import { useEffect, useState } from 'preact/hooks';
import { DayTimeline, featureApi, isAbortError, localTzOffsetMins } from '../lib/api';
import { Lang, t } from '../lib/i18n';

interface Props {
  carId: number;
  carName: string;
  lang: Lang;
  onClose: () => void;
  onOpenDrive: (driveId: number) => void;
  onOpenCharge: (chargeId: number) => void;
}

function todayStr(): string {
  const now = new Date();
  const y = now.getFullYear();
  const m = String(now.getMonth() + 1).padStart(2, '0');
  const d = String(now.getDate()).padStart(2, '0');
  return `${y}-${m}-${d}`;
}

function shiftDate(dateStr: string, days: number): string {
  const dt = new Date(`${dateStr}T12:00:00`);
  if (Number.isNaN(dt.getTime())) return todayStr();
  dt.setDate(dt.getDate() + days);
  const y = dt.getFullYear();
  const m = String(dt.getMonth() + 1).padStart(2, '0');
  const d = String(dt.getDate()).padStart(2, '0');
  return `${y}-${m}-${d}`;
}

function fmtMinOfDay(min: number): string {
  const clamped = Math.max(0, Math.min(1440, Math.round(min)));
  const h = String(Math.floor(clamped / 60)).padStart(2, '0');
  const m = String(clamped % 60).padStart(2, '0');
  return `${h}:${m}`;
}

function fmtDur(min: number, lang: Lang): string {
  const total = Math.max(0, Math.round(min));
  const h = Math.floor(total / 60);
  const m = total % 60;
  if (lang === 'zh') return h > 0 ? `${h}小时${m}分` : `${m}分`;
  return h > 0 ? `${h}h ${m}m` : `${m}m`;
}

const SEG_COLOR: Record<string, string> = {
  driving: 'var(--tm-accent)',
  charging: '#22c55e',
  online: '#f59e0b',
  asleep: '#64748b',
  offline: '#94a3b8',
};

export function DayTimelineDrawer({
  carId,
  carName,
  lang,
  onClose,
  onOpenDrive,
  onOpenCharge,
}: Props) {
  const [date, setDate] = useState(todayStr);
  const [data, setData] = useState<DayTimeline | null>(null);
  const [loading, setLoading] = useState(true);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    const ac = new AbortController();
    setLoading(true);
    setErr(null);
    featureApi
      .dayTimeline(carId, date, localTzOffsetMins(), ac.signal)
      .then((res) => {
        if (!ac.signal.aborted) setData(res);
      })
      .catch((e) => {
        if (!ac.signal.aborted && !isAbortError(e)) {
          setErr(e?.message || String(e));
        }
      })
      .finally(() => {
        if (!ac.signal.aborted) setLoading(false);
      });
    return () => ac.abort();
  }, [carId, date]);

  const kindLabel = (k: string) => {
    if (k === 'driving') return lang === 'zh' ? '行驶' : 'Driving';
    if (k === 'charging') return lang === 'zh' ? '充电' : 'Charging';
    if (k === 'online') return lang === 'zh' ? '在线待机' : 'Online';
    if (k === 'asleep') return lang === 'zh' ? '休眠' : 'Asleep';
    return lang === 'zh' ? '离线' : 'Offline';
  };

  return (
    <div class="modal is-active">
      <div class="modal-background" onClick={onClose} />
      <div class="modal-card" style={{ maxWidth: '720px' }}>
        <header class="modal-card-head py-3">
          <p class="modal-card-title is-size-6">
            {t(lang, 'tl.title')} · {carName}
          </p>
          <button type="button" class="delete" aria-label="close" onClick={onClose} />
        </header>
        <section class="modal-card-body">
          <div class="is-flex is-flex-wrap-wrap is-justify-content-space-between is-align-items-center mb-3" style={{ gap: '0.5rem' }}>
            <div class="buttons has-addons mb-0">
              <button type="button" class="button is-small" onClick={() => setDate((d) => shiftDate(d, -1))}>
                ‹
              </button>
              <input
                type="date"
                class="input is-small is-tabular"
                style={{ width: '148px', borderRadius: 0 }}
                value={date}
                onInput={(e) => {
                  const v = (e.target as HTMLInputElement).value;
                  if (/^\d{4}-\d{2}-\d{2}$/.test(v)) setDate(v);
                }}
              />
              <button type="button" class="button is-small" onClick={() => setDate((d) => shiftDate(d, 1))}>
                ›
              </button>
            </div>
            <button type="button" class="button is-small is-light" onClick={() => setDate(todayStr())}>
              {t(lang, 'tl.today')}
            </button>
          </div>

          {loading ? (
            <p class="is-size-7 has-text-grey has-text-centered py-5">{t(lang, 'common.loading')}</p>
          ) : err ? (
            <div class="notification is-warning is-light is-size-7">{err}</div>
          ) : data ? (
            <>
              <div class="tm-timeline-bar mb-2" role="img" aria-label={t(lang, 'tl.title')}>
                {data.segments.map((seg, idx) => {
                  const left = (seg.start_min / 1440) * 100;
                  const width = Math.max(0.4, ((seg.end_min - seg.start_min) / 1440) * 100);
                  return (
                    <div
                      key={idx}
                      class="tm-timeline-seg"
                      title={`${kindLabel(seg.kind)} ${fmtMinOfDay(seg.start_min)}–${fmtMinOfDay(seg.end_min)} (${fmtDur(seg.duration_min, lang)})${seg.detail ? ` · ${seg.detail}` : ''}`}
                      style={{
                        left: `${left}%`,
                        width: `${width}%`,
                        background: SEG_COLOR[seg.kind] || SEG_COLOR.offline,
                      }}
                    />
                  );
                })}
              </div>
              <div class="is-flex is-justify-content-space-between is-size-7 has-text-grey is-tabular mb-3">
                <span>00:00</span>
                <span>06:00</span>
                <span>12:00</span>
                <span>18:00</span>
                <span>24:00</span>
              </div>

              <div class="tags mb-3">
                {(['driving', 'charging', 'online', 'asleep', 'offline'] as const).map((k) => (
                  <span key={k} class="tag is-light is-tabular" style={{ gap: '0.35rem' }}>
                    <span
                      style={{
                        width: '8px',
                        height: '8px',
                        borderRadius: '999px',
                        background: SEG_COLOR[k],
                        display: 'inline-block',
                      }}
                    />
                    {kindLabel(k)}: {fmtDur(data.totals_min[k], lang)}
                  </span>
                ))}
                <span class="tag is-light is-tabular">
                  {t(lang, 'tl.wakeups')}: {data.wakeup_count}
                </span>
              </div>

              {data.segments.length === 0 ? (
                <p class="is-size-7 has-text-grey has-text-centered py-4">{t(lang, 'common.no_data')}</p>
              ) : (
                <div class="tm-activity-list" style={{ maxHeight: '300px', overflowY: 'auto' }}>
                  {data.segments
                    .filter((s) => s.kind === 'driving' || s.kind === 'charging' || s.duration_min >= 5)
                    .map((s, idx) => {
                      const clickable =
                        (s.kind === 'driving' || s.kind === 'charging') && s.ref_id != null;
                      return (
                        <button
                          key={idx}
                          type="button"
                          disabled={!clickable}
                          class="tm-activity-row"
                          style={{ cursor: clickable ? 'pointer' : 'default' }}
                          onClick={() => {
                            if (s.kind === 'driving' && s.ref_id != null) {
                              onOpenDrive(s.ref_id);
                              onClose();
                            } else if (s.kind === 'charging' && s.ref_id != null) {
                              onOpenCharge(s.ref_id);
                              onClose();
                            }
                          }}
                        >
                          <span
                            style={{
                              width: '10px',
                              height: '10px',
                              borderRadius: '999px',
                              background: SEG_COLOR[s.kind] || SEG_COLOR.offline,
                              flexShrink: 0,
                            }}
                          />
                          <div class="tm-activity-main">
                            <span class="tm-activity-route">
                              {kindLabel(s.kind)}
                              {s.detail ? ` · ${s.detail}` : ''}
                            </span>
                            <span class="tm-activity-meta is-tabular">
                              {fmtMinOfDay(s.start_min)} – {fmtMinOfDay(s.end_min)}
                            </span>
                          </div>
                          <div class="tm-activity-right is-tabular">
                            <strong>{fmtDur(s.duration_min, lang)}</strong>
                          </div>
                          {clickable && <span class="tm-activity-arrow">›</span>}
                        </button>
                      );
                    })}
                </div>
              )}
            </>
          ) : null}
        </section>
        <footer class="modal-card-foot py-2 is-justify-content-flex-end">
          <button type="button" class="button is-small" onClick={onClose}>
            {t(lang, 'common.close')}
          </button>
        </footer>
      </div>
    </div>
  );
}
