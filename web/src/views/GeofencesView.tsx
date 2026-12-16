import { useState } from 'preact/hooks';
import { api, Geofence, VehicleSummary } from '../lib/api';
import { OsmMap } from '../components/GrafanaWidgets';

interface Props {
  geofences: Geofence[];
  summaries: Record<string, VehicleSummary>;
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

export function GeofencesView({ geofences, summaries, onUpdated }: Props) {
  const firstSummary = Object.values(summaries)[0];
  const [editId, setEditId] = useState<number | null>(null);
  const [form, setForm] = useState<Omit<Geofence, 'id'>>(() => ({
    ...EMPTY_FORM,
    latitude: firstSummary?.latitude ?? EMPTY_FORM.latitude,
    longitude: firstSummary?.longitude ?? EMPTY_FORM.longitude,
  }));
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<string | null>(null);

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
    if (!confirm(`Delete geofence "${g.name}"?`)) return;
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
    <div class="space-y-5">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h1 class="text-xl font-semibold" style={{ color: 'var(--tm-text-strong)' }}>
          Geo-Fences
        </h1>
        {editId != null && (
          <button type="button" class="tm-btn text-xs" onClick={startNew}>
            + Create New Geo-Fence
          </button>
        )}
      </div>

      {msg && (
        <div class="tm-card px-4 py-2 text-xs" style={{ borderColor: 'var(--tm-link)' }}>
          {msg}
        </div>
      )}

      <div class="grid gap-5 lg:grid-cols-12">
        {/* Interactive Map + Create/Edit Form */}
        <div class="lg:col-span-5 space-y-3">
          <div class="tm-card overflow-hidden">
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
            <div class="px-3 py-1.5 text-[11px]" style={{ color: 'var(--tm-text-muted)' }}>
              Click anywhere on map to pick WGS-84 coordinates (GCJ-02 auto-converts back).
            </div>
          </div>

          <form class="tm-card p-4 space-y-3 text-sm" onSubmit={submitForm}>
            <div class="font-semibold" style={{ color: 'var(--tm-text-strong)' }}>
              {editId == null ? 'New Geo-Fence' : `Edit Geo-Fence #${editId}`}
            </div>

            <label class="block space-y-1">
              <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Name</span>
              <input
                type="text"
                required
                class="tm-input w-full"
                value={form.name}
                placeholder="Home / Work / Supercharger"
                onInput={(e) => setForm({ ...form, name: (e.target as HTMLInputElement).value })}
              />
            </label>

            <div class="grid grid-cols-2 gap-2">
              <label class="block space-y-1">
                <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Latitude</span>
                <input
                  type="number"
                  step="any"
                  required
                  class="tm-input w-full font-mono"
                  value={form.latitude}
                  onInput={(e) =>
                    setForm({ ...form, latitude: Number((e.target as HTMLInputElement).value) })
                  }
                />
              </label>
              <label class="block space-y-1">
                <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Longitude</span>
                <input
                  type="number"
                  step="any"
                  required
                  class="tm-input w-full font-mono"
                  value={form.longitude}
                  onInput={(e) =>
                    setForm({ ...form, longitude: Number((e.target as HTMLInputElement).value) })
                  }
                />
              </label>
            </div>

            <label class="block space-y-1">
              <div class="flex justify-between text-xs" style={{ color: 'var(--tm-text-muted)' }}>
                <span>Radius</span>
                <span class="font-mono">{form.radius} m</span>
              </div>
              <input
                type="range"
                min="25"
                max="1000"
                step="5"
                class="w-full"
                value={form.radius}
                onInput={(e) =>
                  setForm({ ...form, radius: Number((e.target as HTMLInputElement).value) })
                }
              />
            </label>

            <div class="grid grid-cols-3 gap-2">
              <label class="block space-y-1">
                <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Billing</span>
                <select
                  class="tm-select w-full"
                  value={form.billing_type}
                  onChange={(e) =>
                    setForm({
                      ...form,
                      billing_type: (e.target as HTMLSelectElement).value as 'per_kwh' | 'per_minute',
                    })
                  }
                >
                  <option value="per_kwh">Per kWh</option>
                  <option value="per_minute">Per min</option>
                </select>
              </label>
              <label class="block space-y-1">
                <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Cost / unit</span>
                <input
                  type="number"
                  step="any"
                  class="tm-input w-full font-mono"
                  value={form.cost_per_unit ?? ''}
                  placeholder="0.00"
                  onInput={(e) => {
                    const v = (e.target as HTMLInputElement).value;
                    setForm({ ...form, cost_per_unit: v === '' ? null : Number(v) });
                  }}
                />
              </label>
              <label class="block space-y-1">
                <span class="text-xs" style={{ color: 'var(--tm-text-muted)' }}>Session fee</span>
                <input
                  type="number"
                  step="any"
                  class="tm-input w-full font-mono"
                  value={form.session_fee ?? ''}
                  placeholder="0.00"
                  onInput={(e) => {
                    const v = (e.target as HTMLInputElement).value;
                    setForm({ ...form, session_fee: v === '' ? null : Number(v) });
                  }}
                />
              </label>
            </div>

            <div class="flex gap-2 pt-1">
              <button type="submit" disabled={busy} class="tm-btn tm-btn-primary">
                {busy ? 'Saving…' : editId == null ? 'Create' : 'Save'}
              </button>
              {editId != null && (
                <button type="button" class="tm-btn" onClick={startNew}>
                  Cancel
                </button>
              )}
            </div>
          </form>
        </div>

        {/* Geo-Fences List Table matching geofence_live/index.html.heex */}
        <div class="lg:col-span-7 tm-card p-3 table-wrap">
          <table class="tm-table tm-resp-table">
            <thead>
              <tr>
                <th>Name</th>
                <th>Position</th>
                <th>Radius</th>
                <th>Charging Cost</th>
                <th class="text-right">Actions</th>
              </tr>
            </thead>
            <tbody>
              {geofences.length === 0 && (
                <tr>
                  <td colSpan={5} class="text-center py-6" style={{ color: 'var(--tm-text-muted)' }}>
                    No geo-fences configured yet.
                  </td>
                </tr>
              )}
              {geofences.map((g) => (
                <tr key={g.id} class="is-hoverable">
                  <td data-label="Name" class="font-medium" style={{ color: 'var(--tm-text-strong)' }}>
                    {g.name}
                  </td>
                  <td data-label="Position" class="font-mono text-xs">
                    {g.latitude.toFixed(5)}, {g.longitude.toFixed(5)}
                  </td>
                  <td data-label="Radius">{g.radius} m</td>
                  <td data-label="Charging Cost" class="text-xs">
                    {g.cost_per_unit != null ? `${g.cost_per_unit.toFixed(3)} / ${g.billing_type === 'per_minute' ? 'min' : 'kWh'}` : '—'}
                    {g.session_fee ? ` + ${g.session_fee.toFixed(2)}` : ''}
                  </td>
                  <td data-label="Actions" class="text-right space-x-1.5">
                    <button type="button" class="tm-btn py-1 px-2 text-xs" onClick={() => startEdit(g)}>
                      Edit
                    </button>
                    <button
                      type="button"
                      disabled={busy}
                      class="tm-btn tm-btn-danger py-1 px-2 text-xs"
                      onClick={() => removeGeofence(g)}
                    >
                      Delete
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}
